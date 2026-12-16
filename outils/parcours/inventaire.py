#!/usr/bin/env python3
"""Inventaire statique de Stella of The End face au moteur Artemis réécrit.

Lit le jeu du joueur (archives `.pfs` d'origine, en lecture seule) et les sources du moteur,
puis relève :

1. les commandes des 76 scènes `.ast` et leur traitement (fonction Lua `tags.X` ou balise native) ;
2. les balises natives appelées par les scripts Lua, `.iet` et `.asb`, comparées aux bras de
   `hote/src/natives.rs` (traitée, partielle, absente) ;
3. les paramètres des balises natives que le moteur ne lit nulle part ;
4. les méthodes de `e`, les appels `callnative`, les commandes `exec`, les fonctions
   `var system=…`, les variables système `s.…` lues par les scripts ;
5. les courbes d'animation (`ease`), règles de transition et shaders ;
6. les fichiers cités (images, sons, voix, vidéos, règles, interface) et leur présence dans le
   jeu, profil `windows`, langue anglaise.

Pour chaque manque : nombre d'emplois, premier emploi (fichier:ligne), première scène dans
l'ordre de l'histoire quand le manque est atteint depuis une commande de scène (graphe d'appels
Lua approché : appels par nom, pas les appels dynamiques `_G[x]`, `tags[nm]`), et gravité.

Usage :
    python3 -I inventaire.py --jeu <dossier du jeu> [--moteur <dossier moteur>] [--sortie <dossier>]

`--jeu` peut être remplacé par la variable d'environnement STELLA_JEU. Les rapports
(`inventaire.md`, `inventaire.json`) citent des noms de fichiers du jeu : les garder hors du
dépôt (le dossier `prive/` est ignoré par git).
"""

import argparse
import collections
import json
import os
import re
import sys

ICI = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, ICI)
sys.path.insert(0, os.path.dirname(ICI))
from jeu import Jeu, normaliser  # noqa: E402
from lua_table import Expr, lire_fichier_lua  # noqa: E402
import asb  # noqa: E402

LANGUE = 'en'
PLATEFORME = 'windows'


# ------------------------------------------------------------------------------ outils texte

def ligne_de(texte, pos):
    return texte.count('\n', 0, pos) + 1


def sans_commentaires(src):
    """Remplace les commentaires Lua par des espaces (positions et lignes gardées)."""
    out = []
    i, n = 0, len(src)
    while i < n:
        c = src[i]
        if c in '"\'':
            j = i + 1
            while j < n and src[j] != c:
                if src[j] == '\\':
                    j += 1
                if src[j] == '\n':
                    break
                j += 1
            out.append(src[i:j + 1])
            i = j + 1
            continue
        m = re.match(r'\[(=*)\[', src[i:i + 12]) if c == '[' else None
        if m:
            fin = ']' + m.group(1) + ']'
            j = src.find(fin, i + len(m.group(0)))
            j = n if j < 0 else j + len(fin)
            out.append(src[i:j])
            i = j
            continue
        if src.startswith('--', i):
            m = re.match(r'--\[(=*)\[', src[i:i + 14])
            if m:
                fin = ']' + m.group(1) + ']'
                j = src.find(fin, i)
                j = n if j < 0 else j + len(fin)
            else:
                j = src.find('\n', i)
                j = n if j < 0 else j
            out.append(re.sub(r'[^\n]', ' ', src[i:j]))
            i = j
            continue
        out.append(c)
        i += 1
    return ''.join(out)


def table_litterale(src, debut):
    """`src[debut] == '{'` : (texte de la table, clés de premier niveau, premier élément)."""
    prof = 0
    i = debut
    n = len(src)
    elements = []
    courant = debut + 1
    while i < n:
        c = src[i]
        if c in '"\'':
            j = i + 1
            while j < n and src[j] != c:
                if src[j] == '\\':
                    j += 1
                j += 1
            i = j + 1
            continue
        if c == '[' and re.match(r'\[=*\[', src[i:i + 10]):
            m = re.match(r'\[(=*)\[', src[i:])
            j = src.find(']' + m.group(1) + ']', i)
            i = n if j < 0 else j + len(m.group(0))
            continue
        if c in '({[':
            prof += 1
        elif c in ')}]':
            prof -= 1
            if prof == 0:
                elements.append(src[courant:i])
                break
        elif c in ',;' and prof == 1:
            elements.append(src[courant:i])
            courant = i + 1
        i += 1
    cles = []
    premier = None
    rang = 0
    for el in elements:
        el = el.strip()
        if not el:
            continue
        m = re.match(r'^([A-Za-z_]\w*)\s*=(?!=)', el)
        if m:
            cles.append((m.group(1), el[m.end():].strip()))
        else:
            rang += 1
            if rang == 1:
                premier = el
    return src[debut:i + 1], cles, premier


def chaine_litterale(expr):
    if expr is None:
        return None
    m = re.fullmatch(r'\s*"([^"\\]*)"\s*|\s*\'([^\'\\]*)\'\s*', expr)
    if m:
        return m.group(1) if m.group(1) is not None else m.group(2)
    return None


# ------------------------------------------------------------------------------ le moteur

class Moteur:
    """Ce que le moteur réécrit sait traiter, lu dans ses sources."""

    def __init__(self, dossier):
        self.dossier = dossier
        self.sources = {}
        for crate in ('hote', 'scene', 'texte', 'rendu', 'donnees', 'appli'):
            d = os.path.join(dossier, crate, 'src')
            for rac, _ds, fs in os.walk(d):
                for f in fs:
                    if f.endswith('.rs'):
                        p = os.path.join(rac, f)
                        self.sources[os.path.relpath(p, dossier)] = open(p, encoding='utf-8').read()
        self.generiques = set()
        self.natives = self._natives()
        self.generiques = {n for g in self.generiques for n in g}
        # Balises lues par le lecteur de scripts (moteur.rs) et non par natives.rs.
        for n in ('if', 'elseif', 'elsif', 'else', '/if', 'endif', 'lua', '/lua'):
            self.natives.setdefault(n, ('traitée', 'hote/src/moteur.rs', 'lecteur de scripts'))
        self.methodes = set(re.findall(r'ajouter\(\s*"(\w+)"', self._src('hote/src/objet_e.rs')))
        for m in re.findall(r'for\s+(?:nom|n)\s+in\s+\[([^\]]+)\]', self._src('hote/src/objet_e.rs')):
            self.methodes |= set(re.findall(r'"(\w+)"', m))
        self.litteraux = set()
        for s in self.sources.values():
            self.litteraux |= set(re.findall(r'"([A-Za-z_][\w.]*)"', s))
        self.var_system = set(self._bras(self._fonction('hote/src/systeme.rs', 'fonction')))
        self.exec = set(self._bras(self._fonction('hote/src/natives.rs', 'exec')))
        steam = self._fonction('hote/src/steam.rs', 'appel_natif')
        self.callnative = set(self._bras(steam)) | set(self._bras(self._fonction('hote/src/natives.rs', 'appel_natif')))
        self.vars_s = set(re.findall(r'"(s\.[\w.]+)"', ''.join(self.sources.get(k, '') for k in self.sources if k.startswith('hote/'))))
        tw = self._src('scene/src/tween.rs')
        c = self._fonction('scene/src/tween.rs', 'courbe') or tw
        self.formes = set(re.findall(r'"(\w+)"\s*=>', c))
        self.sens = {s for s in self.formes if s in ('in', 'out', 'inout', 'outin')}
        self.formes -= self.sens
        self.courbes_directes = {'', 'none', 'linear'}

    def _src(self, rel):
        return self.sources.get(rel, '')

    def _fonction(self, rel, nom):
        s = self._src(rel)
        m = re.search(r'\bfn\s+' + nom + r'\b[^{]*\{', s)
        if not m:
            return ''
        prof = 0
        for i in range(m.end() - 1, len(s)):
            if s[i] == '{':
                prof += 1
            elif s[i] == '}':
                prof -= 1
                if prof == 0:
                    return s[m.start():i + 1]
        return s[m.start():]

    @staticmethod
    def _bras(code):
        return re.findall(r'"([^"\n]+)"\s*(?:\||=>|if\b)', code)

    def _natives(self):
        """Bras du `match nom` de `natives::executer` : nom -> (état, ligne, raison)."""
        rel = 'hote/src/natives.rs'
        s = self._src(rel)
        m = re.search(r'pub fn executer\b', s)
        if not m:
            return {}
        debut = m.start()
        lignes = s[debut:].split('\n')
        l0 = ligne_de(s, debut)
        bras = []  # (noms, ligne, garde, corps)
        motif = []
        en_motif = False
        garde = False
        for k, ln in enumerate(lignes):
            if re.match(r'^ {8}fn |^}', ln) and k > 0:
                break
            if re.match(r'^ {8}(\| )?"', ln) or (en_motif and re.match(r'^ {8}\|', ln)):
                if not en_motif:
                    motif = []
                    debut_bras = k
                en_motif = True
                motif += re.findall(r'"([^"]+)"', ln.split('=>')[0].split(' if ')[0])
                if '=>' in ln:
                    garde = ' if ' in ln.split('=>')[0]
                    bras.append([motif, l0 + debut_bras, garde, []])
                    en_motif = False
                continue
            if re.match(r'^ {8}_\s*=>', ln):
                bras.append([['_'], l0 + k, False, []])
                continue
            if bras:
                bras[-1][3].append(ln)
        out = {}
        self.generiques = set()
        for noms, ligne, garde, corps in bras:
            texte = '\n'.join(corps)
            if garde:
                etat, raison = 'partielle', 'bras gardé par une condition'
            else:
                rr = re.findall(r'\|\|\s*"([^"]+)"', texte) + re.findall(r'\|\|\s*format!\("([^"{]+)', texte)
                rr += re.findall(r'manque\(\s*"[^"]+",\s*"([^"]+)"', texte)
                partiel = [r for r in rr if re.search(r'non rendu|jamais émis|non fait|sans effet|pas encore|non pris', r)]
                if partiel:
                    etat, raison = 'partielle', partiel[0]
                elif 'manque(' in texte:
                    etat, raison = 'traitée', ''
                else:
                    etat, raison = 'traitée', ''
                if 'manque(' in texte and not partiel and 'Effets non rendus' not in texte and '"effet"' in texte:
                    etat, raison = 'partielle', 'effet noté, pas rendu'
            if re.search(r'for \(k, v\) in &b\.params', texte):
                self.generiques.add(tuple(noms))
            for nm in noms:
                if nm == '_':
                    continue
                out.setdefault(nm, (etat, f'{rel}:{ligne}', raison))
        return out

    def courbe_connue(self, nom):
        if nom in self.courbes_directes:
            return True
        m = re.fullmatch(r'ease(\w+?)_(\w+)', nom)
        return bool(m and m.group(1) in self.sens and m.group(2) in self.formes)


# ------------------------------------------------------------------------------ les scripts du jeu

class FonctionLua:
    def __init__(self, nom, fichier, ligne, corps):
        self.nom = nom
        self.fichier = fichier
        self.ligne = ligne
        self.corps = corps


class Scripts:
    def __init__(self, jeu):
        self.jeu = jeu
        noms = sorted(jeu.noms(), key=normaliser)
        self.lua = {n: sans_commentaires(jeu.texte(n)) for n in noms if n.lower().endswith('.lua') and n.lower().startswith('system/')}
        self.tbl = {n: jeu.texte(n) for n in noms if n.lower().endswith('.tbl')}
        self.iet = {n: jeu.texte(n) for n in noms if n.lower().endswith('.iet')}
        self.asb = {}
        for n in noms:
            if n.lower().endswith('.asb'):
                self.asb[n] = asb.lire(jeu.lire(n))
        self.ast = {}
        for n in noms:
            if n.lower().startswith('script/') and n.lower().endswith('.ast'):
                self.ast[n] = lire_fichier_lua(jeu.texte(n))['ast']
        self.fonctions = {}
        for f, src in self.lua.items():
            defs = list(re.finditer(r'^(?:local\s+)?function\s+([\w.:]+)\s*\(', src, re.M))
            for k, d in enumerate(defs):
                fin = defs[k + 1].start() if k + 1 < len(defs) else len(src)
                nom = d.group(1).replace(':', '.')
                self.fonctions.setdefault(nom, FonctionLua(nom, f, ligne_de(src, d.start()), src[d.start():fin]))
            for d in re.finditer(r'^\s*(tags\.\w+|tags\["[^"]+"\])\s*=\s*function', src, re.M):
                nom = d.group(1).replace('["', '.').replace('"]', '')
                self.fonctions.setdefault(nom, FonctionLua(nom, f, ligne_de(src, d.start()), src[d.start():d.start() + 4000]))
        self.tags_lua = {n[5:] for n in self.fonctions if n.startswith('tags.')}
        self.globales = {n for n in self.fonctions if '.' not in n}

    def ordre_scenes(self):
        """Scènes dans l'ordre de l'histoire (`excall` du flux), puis les autres."""
        ordre = []
        for n, ast in self.ast.items():
            if 'シナリオフロー' in n:
                for _bn, b in sorted((k, v) for k, v in ast.items() if k != 'label'):
                    for k in sorted(x for x in b if isinstance(x, int)):
                        c = b[k]
                        if isinstance(c, dict) and c.get(1) == 'excall' and c.get('file'):
                            f = f"script/{c['file']}.ast"
                            if f not in ordre:
                                ordre.append(f)
        for n in sorted(self.ast):
            if n not in ordre:
                ordre.append(n)
        return ordre


def commandes_ast(ast):
    """(bloc, rang, commande) dans l'ordre des blocs, puis les voix du texte."""
    for bn in sorted(k for k in ast if k != 'label'):
        b = ast[bn]
        for k in sorted(x for x in b if isinstance(x, int)):
            c = b[k]
            if isinstance(c, dict):
                yield bn, b.get('line'), c
        t = b.get('text')
        if isinstance(t, dict):
            for _i, v in sorted((x for x in (t.get('vo') or {}).items() if isinstance(x[0], int))):
                if isinstance(v, dict):
                    yield bn, b.get('line'), v
            for _i, page in sorted((x for x in (t.get(LANGUE) or {}).items() if isinstance(x[0], int))):
                if isinstance(page, dict):
                    for _j, el in sorted(x for x in page.items() if isinstance(x[0], int)):
                        if isinstance(el, dict):
                            yield bn, b.get('line'), el


APPELS = re.compile(r'\b(e:tag|e:enqueueTag|tag|eqtag|estag)\s*(\(\s*)?\{')


def sites_natifs(scripts):
    """Balises écrites en littéral dans le Lua : (nom, fichier, ligne, clés, fonction englobante, forme)."""
    sites = []
    for f, src in scripts.lua.items():
        defs = [(d.start(), d.group(1).replace(':', '.')) for d in re.finditer(r'^(?:local\s+)?function\s+([\w.:]+)\s*\(', src, re.M)]
        for m in APPELS.finditer(src):
            pos = m.end() - 1
            _t, cles, premier = table_litterale(src, pos)
            nom = chaine_litterale(premier)
            if nom is None:
                continue
            fonction = None
            for d, n in defs:
                if d <= m.start():
                    fonction = n
                else:
                    break
            sites.append((nom, f, ligne_de(src, m.start()), cles, fonction, m.group(1)))
    for f, src in scripts.iet.items():
        for m in re.finditer(r'^\s*\[([^\s\]]+)([^\]]*)\]', src, re.M):
            cles = [(k, v) for k, v in re.findall(r'(\w+)\s*=\s*("[^"]*"|\S+)', m.group(2))]
            sites.append((m.group(1), f, ligne_de(src, m.start()), cles, None, 'iet'))
    for f, ins in scripts.asb.items():
        for i in ins:
            if i[0] != '*':
                sites.append((i[0], f, i[1], [(k, f'"{v}"') for k, v in i[2]], None, 'asb'))
    return sites


# ------------------------------------------------------------------------------ résolution des fichiers

class Resolution:
    def __init__(self, jeu, scripts):
        self.jeu = jeu
        brut = lire_fichier_lua(scripts.tbl.get(f'system/table/list_{PLATEFORME}.tbl', ''))
        tbl = brut.get('init', brut)
        self.init = tbl
        self.pieces_fg = [k for k in (tbl.get('fgid') or {'file': 0, 'face': 1})]
        mp = tbl.get('mpath', {})
        sysv = tbl.get('system', {})
        self.image = sysv.get('image_path', 'image/')
        self.son = sysv.get('sound_path', 'sound/')
        self.film = sysv.get('movie_path', 'movie/')
        self.ext_film = sysv.get('movie_ext', '.dat')
        self.ui = sysv.get('ui_path', 'pc/') + LANGUE + '/'
        self.magiques = {}
        for k, v in (mp.get('image') or {}).items():
            self.magiques[k] = self.image + v
        for k, v in (mp.get('sound') or {}).items():
            self.magiques[k] = self.son + v
        self.suffixe = (tbl.get('langadd') or {}).get(LANGUE, '_' + LANGUE)
        self.magiques.setdefault('ui', self.ui.rstrip('/'))
        # Règles qui sont des shaders (`ex.shaderrule` de image/shader.lua) : nom -> shader.
        self.regles_shader = {}
        for f, src in scripts.lua.items():
            m = re.search(r'ex\.shaderrule\s*=\s*\{(.*?)\n\}', src, re.S)
            if m:
                for k, sh in re.findall(r'^\s*(\w+)\s*=\s*\{\s*"(\w+)"', m.group(1), re.M):
                    self.regles_shader[k] = sh
        self.blur = (sysv.get('blur_path') or 'pc/', sysv.get('blur_exp') or '.hlsl')
        self.par_radical = collections.defaultdict(list)
        for n in jeu.noms():
            r = normaliser(n).rsplit('/', 1)[-1].rsplit('.', 1)[0]
            self.par_radical[r].append(n)

    def magique(self, chemin):
        if chemin.startswith(':'):
            nom, _, reste = chemin[1:].partition('/')
            if nom in self.magiques:
                return self.magiques[nom] + ('/' + reste if reste else '')
        return chemin

    def chercher(self, candidats):
        for c in candidats:
            if self.jeu.existe(c):
                return c
        return None

    def images(self, base):
        out = []
        for suf in (self.suffixe, ''):
            for ext in ('', '.png', '.ipt', '.ogv', '.jpg'):
                out.append(base + suf + ext)
        return out

    def ailleurs(self, nom):
        r = normaliser(nom).rsplit('/', 1)[-1].rsplit('.', 1)[0]
        return self.par_radical.get(r, [])[:3]


def fichiers_commande(res, c):
    """Fichiers qu'une commande de scène fait lire : liste de (genre, nom cité, candidats)."""
    nom = c.get(1)
    out = []

    def img(chemin, f):
        out.append(('image', f, res.images(res.magique(chemin + f))))

    if nom == 'evset' and isinstance(c.get('file'), str):
        # Galerie : la base de l'image est rangée sous :ev/ (fichier ou découpage .ipt).
        f = c['file']
        out.append(('image', f, res.images(res.magique((c.get('path') or ':ev/') + f)) + res.images(res.magique(':ev/' + f))))
    elif nom in ('bg', 'cg', 'ev') and isinstance(c.get('file'), str):
        path = c.get('path') or ':bg/'
        f = c['file']
        if str(c.get('movie', '0')) not in ('0', 'None'):
            out.append(('vidéo de couche', f, [res.magique(path + f + '.ogv')]))
        else:
            img(path, f)
    elif nom == 'fg' and isinstance(c.get('file'), str):
        path = c.get('path') or ':fg/'
        for k in res.pieces_fg:
            if isinstance(c.get(k), str):
                img(path, c[k])
    elif nom == 'fgf' and isinstance(c.get('frame'), str):
        out.append(('image', c['frame'], res.images(res.magique(':fgf/' + c['frame'])) + res.images(res.magique(':mask/' + c['frame']))
                    + [res.magique(':ani/' + c['frame'] + '.ogv')]))
    elif nom == 'se' and isinstance(c.get('file'), str):
        out.append(('son', c['file'], [res.magique(f':{d}/' + c['file'] + '.ogg') for d in ('se', 'sysse', 'vo')]))
    elif nom == 'vo' and isinstance(c.get('file'), str):
        out.append(('voix', c['file'], [res.magique(':vo/' + c['file'] + '.ogg')]))
    elif nom == 'bgm' and isinstance(c.get('file'), str):
        out.append(('musique', c['file'], [res.magique(':bgm/' + c['file'] + s + '.ogg') for s in ('', '_a')]))
    elif nom == 'movie' and isinstance(c.get('file'), str):
        f = c['file']
        out.append(('vidéo', f, [res.film + f + '_' + LANGUE + res.ext_film, res.film + f + res.ext_film]))
    if isinstance(c.get('rule'), str) and nom in ('bg', 'cg', 'ev', 'cgdel', 'extrans', 'fg', 'trans', 'uitrans'):
        r = c['rule']
        if r in res.regles_shader:
            sh = res.regles_shader[r]
            out.append(('règle (shader)', r, [f'system/shader/{res.blur[0]}{sh}{res.blur[1]}']))
        else:
            alias = res.init.get(r)
            if isinstance(alias, dict):
                alias = alias.get(1)
            base = alias if isinstance(alias, str) else r
            out.append(('règle', r, res.images(res.magique(':rule/' + base)) + res.images(res.magique(':mask/' + base))))
    return out


# ------------------------------------------------------------------------------ inventaire

GRAVITE = {'bloquant': 0, 'grave': 1, 'moyen': 2, 'faible': 3, 'info': 4}

# Gravités établies en lisant les scripts (le graphe d'appels seul ne sait pas qu'une branche ne
# sert que sur console, mobile ou en débogage). (catégorie, nom) -> (gravité, raison).
GRAVITE_CONNUE = {
    ('balise native', 'save'): ('grave', 'sauvegarde de partie (fichier) : jalon 2'),
    ('balise native partielle', 'save'): ('grave', 'sauvegarde de partie avec file=… non faite : jalon 2'),
    ('balise native', 'load'): ('grave', 'chargement de partie : jalon 2'),
    ('balise native', 'takess'): ('moyen', 'vignette de sauvegarde'),
    ('balise native', 'savess'): ('moyen', 'vignette de sauvegarde'),
    ('balise native', 'file'): ('moyen', 'suppression de fichier de sauvegarde (adv/fileio.lua)'),
    ('balise native', 'yesno'): ('moyen', 'dialogue oui/non natif (fin de relecture de scène, ui.asb)'),
    ('balise native', 'openbrowser'): ('info', 'lien web'),
    ('balise native', 'httpget'): ('info', 'tweet, réseau'),
    ('balise native', 'httppost'): ('info', 'tweet, réseau'),
    ('balise native', 'purchase'): ('info', 'achat intégré mobile, hors profil windows'),
    ('balise native', 'debugToolConverter'): ('info', 'débogage'),
    ('balise native', 'debugConvertStart'): ('info', 'débogage'),
    ('balise native', 'val'): ('info', 'branche Switch (game.sw)'),
    ('balise native', 'ruby'): ('info', 'ruby : aucun dans le texte anglais'),
    ('balise native', '/ruby'): ('info', 'ruby : aucun dans le texte anglais'),
    ('méthode de e', 'callOeAPI'): ('info', 'PlayStation (trophées, captures)'),
    ('méthode de e', 'debugSkip'): ('info', 'débogage'),
    ('méthode de e', 'callShellExecute'): ('info', 'ouvre un fichier ou un lien hors du jeu'),
    ('méthode de e', 'initNis'): ('faible', 'mise à l\'échelle NVIDIA (NIS), réglage Windows'),
    ('méthode de e', 'restoreFontCache'): ('faible', 'cache de polices de l\'original'),
    ('méthode de e', 'convertEncoding'): ('faible', 'conversion UTF-8/Shift-JIS (code_sjis, code_utf8)'),
    ('variable système', 's.androidmodel'): ('info', 'boutique mobile'),
    ('variable système', 's.androidversion'): ('info', 'boutique mobile'),
    ('variable système', 's.wasm_sync_current'): ('info', 'version WebAssembly'),
    ('variable système', 's.wasm_sync_status'): ('info', 'version WebAssembly'),
    ('variable système', 's.wasm_sync_total'): ('info', 'version WebAssembly'),
    ('variable système', 's.copyright'): ('faible', 'texte de l\'écran « info »'),
    ('var system', 'get_trophy_status'): ('info', 'trophées console'),
    ('callnative', 'SetWindowPosition'): ('info', 'fenêtre Windows'),
    ('callnative', 'SetWindowSize'): ('info', 'fenêtre Windows'),
    ('callnative', 'GetWindowPosition'): ('info', 'fenêtre Windows'),
    ('callnative', 'GetConsolePosition'): ('info', 'console de débogage'),
    ('callnative', 'SetConsolePosition'): ('info', 'console de débogage'),
    ('callnative', 'setwndsize'): ('info', 'fenêtre Windows'),
}
for _p in ('shader', 'shaderconstant', 'red', 'green', 'blue', 'shadertexture', 'textureUser', 'weights', 'radius', 'rote',
           'counts', 'fade'):
    GRAVITE_CONNUE[('paramètre non lu', 'lyprop.' + _p)] = ('moyen', 'shaders des scènes (colortone, flash, transitions radiales sig_240/250)')


class Manques:
    def __init__(self):
        self.liste = []

    def ajouter(self, categorie, nom, gravite, emplois, premier, scene, detail):
        self.liste.append(dict(categorie=categorie, nom=nom, gravite=gravite, emplois=emplois, premier=premier,
                               scene=scene, detail=detail))


def inventorier(jeu, moteur):
    scripts = Scripts(jeu)
    res = Resolution(jeu, scripts)
    ordre = scripts.ordre_scenes()
    rang_scene = {s: i for i, s in enumerate(ordre)}
    manques = Manques()
    rapport = {'scenes': len(scripts.ast), 'lua': len(scripts.lua), 'tbl': len(scripts.tbl), 'iet': len(scripts.iet),
               'asb': len(scripts.asb)}

    # 1. Commandes des scènes
    cmd = collections.OrderedDict()
    for s in ordre:
        for bn, ln, c in commandes_ast(scripts.ast[s]):
            nm = c.get(1)
            d = cmd.setdefault(nm, {'emplois': 0, 'scenes': set(), 'premiere': f'{s}:{ln}', 'params': collections.Counter()})
            d['emplois'] += 1
            d['scenes'].add(s)
            for k in c:
                if k != 1:
                    d['params'][k] += 1
    tableau_cmd = []
    for nm, d in cmd.items():
        if nm in scripts.tags_lua:
            f = scripts.fonctions['tags.' + nm]
            traitement = f'Lua tags.{nm} ({f.fichier}:{f.ligne})'
        elif nm in moteur.natives:
            traitement = 'balise native : ' + moteur.natives[nm][0]
        else:
            traitement = 'ABSENTE (ni tags Lua ni balise native)'
            manques.ajouter('commande de scène', nm, 'bloquant', d['emplois'], d['premiere'], d['premiere'].split(':')[0],
                            'passée à e:tag par scriptMainloop, inconnue du moteur')
        tableau_cmd.append(dict(nom=nm, emplois=d['emplois'], scenes=len(d['scenes']), premiere=d['premiere'],
                                traitement=traitement, params=dict(d['params'].most_common())))
    rapport['commandes'] = tableau_cmd

    # Graphe d'appels approché : fonction -> fonctions et balises qu'elle cite.
    sites = sites_natifs(scripts)
    natifs_par_fonction = collections.defaultdict(set)
    for nom, f, ln, cles, fonction, forme in sites:
        if fonction:
            natifs_par_fonction[fonction.replace(':', '.')].add(nom)
    appels = {}
    ident = re.compile(r'\b([A-Za-z_][\w.]*)\s*[\(\{"]')
    for nom, fn in scripts.fonctions.items():
        cites = set()
        for m in ident.finditer(fn.corps):
            x = m.group(1)
            if x in scripts.fonctions and x != nom:
                cites.add(x)
            elif x.startswith('e.'):
                pass
        for m in re.finditer(r'\{\s*"(\w+)"', fn.corps):  # estag{"nom", …}
            x = m.group(1)
            if x in scripts.fonctions:
                cites.add(x)
            elif 'tags.' + x in scripts.fonctions:
                cites.add('tags.' + x)
        for m in re.finditer(r'\be:(\w+)', fn.corps):
            cites.add('e:' + m.group(1))
        appels[nom] = cites

    def atteints(depart):
        vus = set()
        pile = [depart]
        while pile:
            x = pile.pop()
            if x in vus:
                continue
            vus.add(x)
            pile.extend(appels.get(x, ()))
        return vus

    # Première scène (ordre de l'histoire) pour chaque balise native / méthode atteinte.
    premiere_scene = {}
    for nm, d in cmd.items():
        racine = 'tags.' + nm
        if racine not in scripts.fonctions:
            continue
        scene = min(d['scenes'], key=lambda s: rang_scene.get(s, 1e9))
        for f in atteints(racine):
            cles = set(natifs_par_fonction.get(f, ()))
            if f.startswith('e:'):
                cles = {f}
            for nat in cles:
                if nat not in premiere_scene or rang_scene.get(scene, 1e9) < rang_scene.get(premiere_scene[nat], 1e9):
                    premiere_scene[nat] = scene
    # Boucle de lecture : fonctions appelées par les scripts à balises (.asb/.iet).
    boucle = set()
    for nom, f, ln, cles, fonction, forme in sites:
        if forme in ('asb', 'iet') and nom == 'calllua':
            fn = dict(cles).get('function', '').strip('"')
            boucle |= atteints(fn)
    natifs_boucle = set()
    for f in boucle:
        natifs_boucle |= natifs_par_fonction.get(f, set())
        if f.startswith('e:'):
            natifs_boucle.add(f)
    premiere_histoire = next((s for s in ordre if 'シナリオフロー' not in s), ordre[0] if ordre else '')

    def scene_de(nat):
        if nat in premiere_scene:
            return premiere_scene[nat]
        if nat in natifs_boucle:
            return f'boucle .asb (dès {premiere_histoire})'
        return 'hors scènes (démarrage, menus, système)'

    # 2. Balises natives
    natifs = collections.OrderedDict()
    for nom, f, ln, cles, fonction, forme in sites:
        if forme in ('estag',) or nom in scripts.globales or nom in scripts.tags_lua:
            # estag{"x"} : x peut être une fonction Lua ; seules les balises qui n'en sont pas comptent.
            if nom in scripts.globales or nom in scripts.tags_lua:
                continue
        d = natifs.setdefault(nom, {'emplois': 0, 'premier': f'{f}:{ln}', 'params': collections.Counter(),
                                    'site_param': {}})
        d['emplois'] += 1
        for k, v in cles:
            d['params'][k] += 1
            d['site_param'].setdefault(k, f'{f}:{ln}')
    tableau_nat = []
    for nom, d in natifs.items():
        etat = moteur.natives.get(nom)
        scene = scene_de(nom)
        dans_scene = not scene.startswith('hors')
        if etat is None:
            statut = 'absente'
            grav = 'grave' if dans_scene else 'moyen'
            manques.ajouter('balise native', nom, grav, d['emplois'], d['premier'], scene,
                            'tombe dans le bras par défaut de natives::executer (consignée, sans effet)')
        else:
            statut = etat[0] + (f' : {etat[2]}' if etat[2] else '')
            if etat[0] == 'partielle':
                manques.ajouter('balise native partielle', nom, 'moyen' if dans_scene else 'faible', d['emplois'],
                                d['premier'], scene, f'{etat[2]} ({etat[1]})')
        tableau_nat.append(dict(nom=nom, emplois=d['emplois'], premier=d['premier'], scene=scene, statut=statut,
                                params=dict(d['params'].most_common())))
        # 3. Paramètres jamais lus par le moteur
        if etat is not None and nom != 'calllua':
            for k, n in d['params'].items():
                if k in ('eq', 'id', 'handler', 'function') or k in moteur.litteraux:
                    continue
                if nom in moteur.generiques:
                    manques.ajouter('paramètre rangé sans effet', f'{nom}.{k}', 'info', n, d['site_param'][k], scene,
                                    'rangé tel quel par le moteur, jamais relu')
                else:
                    manques.ajouter('paramètre non lu', f'{nom}.{k}', 'faible', n, d['site_param'][k], scene,
                                    'aucune chaîne littérale de ce nom dans les sources du moteur')
    rapport['natives'] = tableau_nat
    rapport['natives_moteur'] = sorted(moteur.natives)

    # 4. Méthodes de e
    meth = collections.OrderedDict()
    for f, src in scripts.lua.items():
        for m in re.finditer(r'\be:(\w+)\s*[\(\{"\']', src):
            d = meth.setdefault(m.group(1), {'emplois': 0, 'premier': f'{f}:{ligne_de(src, m.start())}'})
            d['emplois'] += 1
    tableau_meth = []
    for nom, d in meth.items():
        ok = nom in moteur.methodes
        scene = scene_de('e:' + nom)
        tableau_meth.append(dict(nom=nom, emplois=d['emplois'], premier=d['premier'], traitee=ok, scene=scene))
        if not ok:
            manques.ajouter('méthode de e', nom, 'grave' if not scene.startswith('hors') else 'moyen', d['emplois'],
                            d['premier'], scene, 'méthode absente de objet_e.rs : répond nil')
    rapport['methodes'] = tableau_meth

    # callnative, exec, var system
    def litteraux_param(balise, cle):
        out = collections.OrderedDict()
        for nom, f, ln, cles, fonction, forme in sites:
            if nom != balise:
                continue
            for k, v in cles:
                if k == cle:
                    s = chaine_litterale(v) if forme not in ('asb', 'iet') else v.strip('"')
                    if s is None:
                        s = f'<expression {v.strip()[:40]}>'
                    d = out.setdefault(s, {'emplois': 0, 'premier': f'{f}:{ln}', 'scene': scene_de(balise)})
                    d['emplois'] += 1
        return out

    for balise, cle, connus, cat, grav in (
            ('callnative', 'method', moteur.callnative, 'callnative', 'faible'),
            ('exec', 'command', moteur.exec, 'exec', 'moyen'),
            ('var', 'system', moteur.var_system, 'var system', 'moyen')):
        lst = litteraux_param(balise, cle)
        rapport[cat] = [dict(nom=k, **v, traite=(k in connus)) for k, v in lst.items()]
        for k, v in lst.items():
            if k not in connus and not k.startswith('<'):
                manques.ajouter(cat, k, grav, v['emplois'], v['premier'], v['scene'], f'{balise} {cle}={k} non traité')

    # Variables système lues par les scripts
    vs = collections.OrderedDict()
    for f, src in scripts.lua.items():
        for m in re.finditer(r'e:var\(\s*"(s\.[\w.]+)"', src):
            d = vs.setdefault(m.group(1), {'emplois': 0, 'premier': f'{f}:{ligne_de(src, m.start())}'})
            d['emplois'] += 1
    for f, ins in scripts.asb.items():
        for i in ins:
            if i[0] == '*':
                continue
            for k, v in i[2]:
                for x in re.findall(r'\$(s\.[\w.]+)', v):
                    d = vs.setdefault(x, {'emplois': 0, 'premier': f'{f}:{i[1]}'})
                    d['emplois'] += 1
    rapport['variables_systeme'] = []
    for k, v in vs.items():
        ok = k in moteur.vars_s
        rapport['variables_systeme'].append(dict(nom=k, **v, posee=ok))
        if not ok:
            manques.ajouter('variable système', k, 'moyen', v['emplois'], v['premier'], '', 'jamais posée par le moteur : vaut "0"')

    # 5. Effets : courbes, règles, shaders, styles
    courbes = collections.OrderedDict()
    for nom, f, ln, cles, fonction, forme in sites:
        for k, v in cles:
            if k == 'ease':
                s = chaine_litterale(v) if forme not in ('asb', 'iet') else v.strip('"')
                if s is not None:
                    d = courbes.setdefault(s, {'emplois': 0, 'premier': f'{f}:{ln}'})
                    d['emplois'] += 1
    for f, t in scripts.tbl.items():
        for m in re.finditer(r'\bease\s*=\s*"([^"]*)"', t):
            d = courbes.setdefault(m.group(1), {'emplois': 0, 'premier': f'{f}:{ligne_de(t, m.start())}'})
            d['emplois'] += 1
    rapport['courbes'] = [dict(nom=k, **v, connue=moteur.courbe_connue(k)) for k, v in courbes.items()]
    for k, v in courbes.items():
        if not moteur.courbe_connue(k):
            manques.ajouter('courbe', k, 'moyen', v['emplois'], v['premier'], '', 'courbe inconnue de scene/src/tween.rs')
    ease_ast = collections.Counter()
    for s in ordre:
        for bn, ln, c in commandes_ast(scripts.ast[s]):
            if 'ease' in c:
                ease_ast[str(c['ease'])] += 1
    rapport['courbes_scenes'] = dict(ease_ast)

    shaders = collections.OrderedDict()
    for nom, f, ln, cles, fonction, forme in sites:
        if nom == 'lyshader':
            for k, v in cles:
                if k == 'file':
                    s = chaine_litterale(v) or f'<expression {v.strip()[:50]}>'
                    d = shaders.setdefault(s, {'emplois': 0, 'premier': f'{f}:{ln}'})
                    d['emplois'] += 1
    rapport['shaders'] = [dict(nom=k, **v, existe=(k.startswith('<') or jeu.existe(k))) for k, v in shaders.items()]
    shaders_fichiers = sorted(n for n in jeu.noms() if normaliser(n).startswith('system/shader/pc/') and '/dx11/' not in normaliser(n))
    rapport['shaders_jeu'] = shaders_fichiers

    styles = collections.defaultdict(collections.Counter)
    for s in ordre:
        for bn, ln, c in commandes_ast(scripts.ast[s]):
            for k in ('style', 'mode', 'dir', 'disp', 'func'):
                if k in c and c.get(1) in ('bg', 'fg', 'flash', 'colortone', 'quake', 'fgf', 'ex', 'cgdel'):
                    styles[f"{c.get(1)}.{k}"][str(c[k])] += 1
    rapport['valeurs_effets'] = {k: dict(v) for k, v in styles.items()}

    # 6. Fichiers des scènes
    fichiers = collections.OrderedDict()
    for s in ordre:
        for bn, ln, c in commandes_ast(scripts.ast[s]):
            for genre, nom, cands in fichiers_commande(res, c):
                cle = (genre, nom)
                d = fichiers.setdefault(cle, {'emplois': 0, 'premier': f'{s}:{ln}', 'trouve': res.chercher(cands),
                                               'candidats': cands})
                d['emplois'] += 1
    par_genre = collections.Counter()
    absents_genre = collections.Counter()
    for (genre, nom), d in fichiers.items():
        par_genre[genre] += 1
        if d['trouve'] is None:
            absents_genre[genre] += 1
            ail = res.ailleurs(nom)
            grav = 'faible'
            detail = "absent du jeu d'origine sous ce nom : " + ', '.join(d['candidats'][:3])
            if ail:
                grav = 'moyen'
                detail += ' ; même nom ailleurs (résolution à vérifier) : ' + ', '.join(ail)
            manques.ajouter(f'fichier de scène ({genre})', nom, grav, d['emplois'], d['premier'],
                            d['premier'].split(':')[0], detail)
    rapport['fichiers_scenes'] = {g: {'cites': par_genre[g], 'absents': absents_genre[g]} for g in par_genre}

    # Fichiers cités en littéral dans le Lua (balises et chemins « :x/… »)
    lit = collections.OrderedDict()
    for f, src in scripts.lua.items():
        for m in re.finditer(r'"(:[a-z0-9]+/[^"]+)"(\s*\.\.)?', src):
            if m.group(2):
                continue
            ch = m.group(1)
            d = lit.setdefault(ch, {'emplois': 0, 'premier': f'{f}:{ligne_de(src, m.start())}'})
            d['emplois'] += 1
    rapport['fichiers_lua'] = []
    for ch, d in lit.items():
        r = res.magique(ch)
        complet = not r.endswith('/')
        trouve = res.chercher(res.images(r) + [r + '.ogg']) if complet else r
        rapport['fichiers_lua'].append(dict(nom=ch, resolu=r, trouve=trouve, **d))
        if complet and trouve is None:
            ail = res.ailleurs(ch)
            manques.ajouter('fichier cité par le Lua', ch, 'moyen' if ail else 'faible', d['emplois'], d['premier'], '',
                            'résolu en ' + r + " : absent du jeu d'origine" + ('' if not ail else ' ; même nom ailleurs : ' + ', '.join(ail)))

    # Fichiers d'interface des tables (profil windows, anglais)
    ui = collections.OrderedDict()
    for t in (f'system/table/list_{PLATEFORME}.tbl', f'system/table/list_{PLATEFORME}_{LANGUE}.tbl'):
        src = scripts.tbl.get(t, '')
        for m in re.finditer(r'\b(file|base|clip_file|mask|thumb)\s*=\s*"([^"]+)"', src):
            nom = m.group(2)
            d = ui.setdefault(nom, {'emplois': 0, 'premier': f'{t}:{ligne_de(src, m.start())}'})
            d['emplois'] += 1
    rapport['fichiers_ui'] = []
    for nom, d in ui.items():
        base = res.magique(nom)
        cands = res.images(res.ui + base) + res.images(base) + res.images('pc/' + base) + res.images(res.image + base) + [base + '.ogg']
        trouve = res.chercher(cands)
        rapport['fichiers_ui'].append(dict(nom=nom, trouve=trouve, **d))
        if trouve is None:
            ail = res.ailleurs(nom)
            manques.ajouter("fichier d'interface", nom, 'faible' if not ail else 'info', d['emplois'], d['premier'], '',
                            'introuvable sous ' + res.ui + (' ; même nom ailleurs : ' + ', '.join(ail) if ail else ''))

    # Répliques attendues
    total = collections.Counter()
    for s in ordre:
        for bn, b in scripts.ast[s].items():
            if bn == 'label':
                continue
            t = b.get('text')
            if isinstance(t, dict):
                for k in ('ja', 'en', 'cn', 'vo'):
                    if k in t:
                        total[k] += 1
                for k in ('clickpass', 'hide', 'pagebreak'):
                    if t.get(k):
                        total[k] += 1
    rapport['repliques'] = dict(total)

    # Valeurs « $expression » des scripts à balises : le moteur ne fait qu'une lecture de variable.
    for f, ins in scripts.asb.items():
        for i in ins:
            if i[0] == '*':
                continue
            for k, v in i[2]:
                if v.startswith('$') and re.search(r"[=!<>+\-*/&|']", v[1:]):
                    manques.ajouter('expression $ dans une balise', f'{i[0]} {k}="{v}"', 'grave', 1, f'{f}:{i[1]}', '',
                                    "le moteur lit « $… » comme un seul nom de variable (hote/src/moteur.rs, "
                                    "executer_instruction) : l'expression n'est pas calculée")
    for m in manques.liste:
        g = GRAVITE_CONNUE.get((m['categorie'], m['nom']))
        if g:
            m['gravite'], m['detail'] = g[0], g[1] + ' ; ' + m['detail']

    manques.liste.sort(key=lambda m: (GRAVITE[m['gravite']], -m['emplois'], m['categorie'], m['nom']))
    rapport['manques'] = manques.liste
    rapport['ordre_scenes'] = ordre
    return rapport


# ------------------------------------------------------------------------------ rapport texte

def markdown(r):
    o = []
    w = o.append
    w('# Inventaire statique : Stella of The End face au moteur réécrit\n')
    w(f"Profil `{PLATEFORME}`, langue `{LANGUE}`. {r['scenes']} scènes `.ast`, {r['lua']} fichiers Lua, {r['tbl']} tables, "
      f"{r['iet']} `.iet`, {r['asb']} `.asb`.\n")
    rp = r['repliques']
    w(f"Répliques : {rp.get('en', 0)} en anglais ({rp.get('ja', 0)} en japonais, {rp.get('cn', 0)} en chinois), "
      f"{rp.get('vo', 0)} blocs avec voix, {rp.get('clickpass', 0)} sans clic (`clickpass`), {rp.get('hide', 0)} masquées (`hide`).\n")
    w('## Manques, du plus grave au moins grave\n')
    w('| gravité | catégorie | nom | emplois | premier emploi | première scène | détail |')
    w('|---|---|---|---|---|---|---|')
    for m in r['manques']:
        w(f"| {m['gravite']} | {m['categorie']} | `{m['nom']}` | {m['emplois']} | {m['premier']} | {m['scene']} | {m['detail']} |")
    w('\n## Commandes des scènes\n')
    w('| commande | emplois | scènes | première | traitement |')
    w('|---|---|---|---|---|')
    for c in sorted(r['commandes'], key=lambda c: -c['emplois']):
        w(f"| `{c['nom']}` | {c['emplois']} | {c['scenes']} | {c['premiere']} | {c['traitement']} |")
    w('\n## Balises natives citées par les scripts\n')
    w('| balise | emplois (sites) | premier site | première scène | état dans natives.rs |')
    w('|---|---|---|---|---|')
    for c in sorted(r['natives'], key=lambda c: (not c['statut'].startswith('absente'), not c['statut'].startswith('partielle'), -c['emplois'])):
        w(f"| `{c['nom']}` | {c['emplois']} | {c['premier']} | {c['scene']} | {c['statut']} |")
    w('\n## Méthodes de `e`\n')
    w('| méthode | emplois | premier | traitée | première scène |')
    w('|---|---|---|---|---|')
    for c in sorted(r['methodes'], key=lambda c: (c['traitee'], -c['emplois'])):
        w(f"| `{c['nom']}` | {c['emplois']} | {c['premier']} | {'oui' if c['traitee'] else 'NON'} | {c['scene']} |")
    for cat in ('callnative', 'exec', 'var system'):
        w(f'\n## `{cat}`\n')
        for c in r[cat]:
            w(f"- `{c['nom']}` : {c['emplois']} emploi(s), {c['premier']}, {'traité' if c['traite'] else 'NON traité'}")
    w('\n## Variables système lues\n')
    for c in r['variables_systeme']:
        w(f"- `{c['nom']}` : {c['emplois']}, {c['premier']}, {'posée' if c['posee'] else 'jamais posée'}")
    w('\n## Courbes (`ease`) des balises natives et des tables\n')
    for c in r['courbes']:
        w(f"- `{c['nom']}` : {c['emplois']}, {c['premier']}, {'connue' if c['connue'] else 'INCONNUE'}")
    w(f"\nValeurs `ease` des scènes (traduites par le Lua) : {r['courbes_scenes']}\n")
    w('\n## Shaders cités\n')
    for c in r['shaders']:
        w(f"- `{c['nom']}` : {c['emplois']}, {c['premier']}, {'présent' if c['existe'] else 'ABSENT'}")
    w('\n## Valeurs d\'effets des scènes\n')
    for k, v in sorted(r['valeurs_effets'].items()):
        w(f'- `{k}` : {v}')
    w('\n## Fichiers cités par les scènes\n')
    for g, d in r['fichiers_scenes'].items():
        w(f"- {g} : {d['cites']} cités, {d['absents']} absents")
    n_ui = len(r['fichiers_ui'])
    a_ui = sum(1 for x in r['fichiers_ui'] if not x['trouve'])
    n_l = len(r['fichiers_lua'])
    a_l = sum(1 for x in r['fichiers_lua'] if not x['trouve'])
    w(f'- interface (tables) : {n_ui} cités, {a_ui} introuvables')
    w(f'- chemins « :x/… » du Lua : {n_l} cités, {a_l} introuvables')
    return '\n'.join(o) + '\n'


def principal():
    ap = argparse.ArgumentParser(description=__doc__.split('\n')[0])
    ap.add_argument('--jeu', default=os.environ.get('STELLA_JEU'), help='dossier du jeu (archives .pfs)')
    ap.add_argument('--moteur', default=os.path.join(ICI, '..', '..', 'moteur'))
    ap.add_argument('--sortie', default=os.path.join(ICI, '..', '..', 'prive', 'inventaire'))
    a = ap.parse_args()
    if not a.jeu:
        ap.error('--jeu ou STELLA_JEU requis')
    jeu = Jeu(a.jeu)
    moteur = Moteur(os.path.abspath(a.moteur))
    r = inventorier(jeu, moteur)
    os.makedirs(a.sortie, exist_ok=True)
    with open(os.path.join(a.sortie, 'inventaire.json'), 'w', encoding='utf-8') as f:
        json.dump(r, f, ensure_ascii=False, indent=1, default=lambda x: sorted(x) if isinstance(x, set) else str(x))
    with open(os.path.join(a.sortie, 'inventaire.md'), 'w', encoding='utf-8') as f:
        f.write(markdown(r))
    g = collections.Counter(m['gravite'] for m in r['manques'])
    print(f"{len(r['manques'])} manques : " + ', '.join(f'{k} {g[k]}' for k in GRAVITE if g[k]))
    print('rapport :', os.path.abspath(os.path.join(a.sortie, 'inventaire.md')))


if __name__ == '__main__':
    principal()
