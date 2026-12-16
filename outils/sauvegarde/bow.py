#!/usr/bin/env python3
"""Prototype : lecture et réécriture des sauvegardes d'Artemis (BOWS, BOWG, BOWX).

Format (Rev.3137, lu dans l'exécutable) :
- en-tête : « BOW » + une lettre (S partie, G global, X système), u32 1003, u32 taille décompressée ;
- puis zlib (niveau 9) de : données, puis répertoire des objets, puis u32 position du répertoire ;
- répertoire : u32 n, puis n fois (u32 début de l'objet, u32 k, k paires (u32 champ, u32 position)) ;
  les objets y sont rangés dans l'ordre où ils se ferment ; les paires dans l'ordre d'une table
  boost::unordered_map copiée (voir ordre_repertoire).

Usage : bow.py <fichier> [--json] [--verifier]
"""
import bisect, json, math, struct, sys, zlib

SIG = {b'BOWS': 'partie', b'BOWG': 'global', b'BOWX': 'systeme'}

# ------------------------------------------------------------------ conteneur
def lire_conteneur(octets):
    sig = octets[:4]
    if sig not in SIG:
        raise ValueError('signature inconnue %r' % sig)
    version, taille = struct.unpack_from('<II', octets, 4)
    z = zlib.decompressobj()
    brut = z.decompress(octets[12:])
    if not z.eof or z.unused_data or len(brut) != taille:
        raise ValueError('flux zlib incomplet ou taille fausse')
    return sig, version, brut

def ecrire_conteneur(sig, version, brut):
    return sig + struct.pack('<II', version, len(brut)) + zlib.compress(brut, 9)

def lire_repertoire(brut):
    pos = struct.unpack_from('<I', brut, len(brut) - 4)[0]
    q = pos
    def u():
        nonlocal q
        v = struct.unpack_from('<I', brut, q)[0]; q += 4; return v
    reps = []
    for _ in range(u()):
        debut = u(); k = u()
        reps.append((debut, [(u(), u()) for _ in range(k)]))
    if q != len(brut) - 4:
        raise ValueError('répertoire : reste %d octets' % (len(brut) - 4 - q))
    return brut[:pos], reps

# ------------------------------------------------------------------ ordre boost
PREMIERS = [5, 11, 17, 29, 37, 53, 67, 79, 97, 131, 193, 257, 389, 521, 769, 1031, 1543, 2053, 3079,
            6151, 12289, 24593, 49157, 98317, 196613, 393241, 786433, 1572869, 3145739, 6291469]
def premier(n): return PREMIERS[bisect.bisect_left(PREMIERS, n)]

def _ajouter(lst, nb, k):
    b = k % nb
    for i, x in enumerate(lst):
        if x % nb == b:
            lst.insert(i, k); return
    lst.insert(0, k)

def _rehacher(lst, nb):
    out = []
    for k in lst:
        b = k % nb
        for i, x in enumerate(out):
            if x % nb == b:
                out.insert(i, k); break
        else:
            out.append(k)
    return out

def ordre_repertoire(champs, racine):
    """Ordre des paires d'un objet dont les champs ont été posés dans l'ordre `champs`."""
    nb = 5 if racine else 11
    lst = []
    for k in champs:
        if k in lst: continue
        n = len(lst) + 1
        if n > nb:
            nouveau = 17 if nb == 5 else premier(max(n, len(lst) + (len(lst) >> 1)) + 1)
            nb = nouveau; lst = _rehacher(lst, nb)
        _ajouter(lst, nb, k)
    copie = []
    nbc = premier(len(lst) + 1)
    for k in lst: _ajouter(copie, nbc, k)
    return copie

# ------------------------------------------------------------------ schémas
# Types : 'u8' 'u32' 'i32' 'str' ; ('obj', nom|None) ; ('liste', T) ; ('tup', T1, T2, ...)
L = lambda t: ('liste', t)
T = lambda *t: ('tup',) + t
O = lambda n=None: ('obj', n)
S = 'str'
SCHEMAS = {
    'balise': {2: 'i32', 3: S, 4: L(T(S, S))},
    'police': dict([(35, 'u32')] + [(i, 'u32') for i in (3, 4, 5, 6, 10, 7, 8)] + [(9, 'u8')]
                   + [(i, 'u32') for i in (11, 12, 13, 14)] + [(15, 'u8')] + [(i, 'u32') for i in (16, 17, 18, 19)]
                   + [(1, S), (2, S)] + [(i, 'u32') for i in (20, 37, 38, 21, 39, 40, 22, 23, 24, 33, 34, 25, 26, 27, 28, 29)]
                   + [(30, 'u8'), (31, 'u8'), (36, 'u32')]),
    'tween_texte': {10: 'u32', 5: 'u32', 8: 'u8', 4: 'u32', 3: 'u32', 7: 'u32', 6: 'u32', 9: 'u8', 2: 'u32', 1: 'u8'},
    'curseur': {1: 'u32', 2: 'u32', 3: S, 4: 'u32', 6: L(O()), 8: O()},
    'marque': {1: 'u8', 2: S},
    'objet9': {1: 'u8', 2: 'u8', 3: 'u8', 4: S, 5: S, 6: 'u32', 7: 'u32', 8: 'u32', 9: 'u32'},
    'variables': {1: L('u8'), 2: L(T(S, S)), 3: L(O())},
    'roles': {1: L(T('u32', L('u32')))},
    'couches_texte': {7: L(O()), 1: L(L(O())), 2: L(L(O())), 3: L(O('tween_texte')), 4: L(O('tween_texte')),
                      5: L(O('tween_texte')), 6: L(O('tween_texte'))},
}
# Racine d'une partie, dans l'ordre d'écriture.
SCHEMAS['partie'] = {
    1: 'u8', 72: 'u8', 19: L(T(S, O('marque'))), 2: 'u8', 73: 'u8', 74: 'u8', 36: L(S), 71: 'u8',
    3: O('curseur'), 4: L(O('curseur')), 6: 'u8', 51: S, 7: 'u8', 8: 'u32', 5: 'u32', 9: 'u32', 39: 'u32',
    57: 'u8', 58: 'u8', 35: L(S), 68: 'u8', 81: S, 82: 'u32', 11: S, 12: L(S), 63: O('police'),
    13: L(T(S, L(O('tween_texte')))), 14: L(T(S, L(O('tween_texte')))), 59: L(T(S, L(O('tween_texte')))),
    60: L(T(S, L(O('tween_texte')))), 15: 'u8', 16: L(S), 62: S, 52: 'u8', 61: 'u8', 17: 'u8', 37: L(S),
    20: L(T(S, O())), 18: L(T(S, O())), 79: 'u32', 56: L(T('u32', O())), 78: L(T('u32', O())),
    40: O(), 41: O(), 42: O(), 43: O(), 44: O(), 45: O(), 46: O(), 47: O(), 48: O(), 49: O(),
    83: L(T('u32', O())), 77: O(), 33: O(), 34: S, 38: S, 50: S, 69: S, 70: S, 84: S, 80: S,
    24: L(T(S, L(O()))), 25: L(T(S, L(O()))), 66: L(T(S, O())), 67: L(T(S, O())), 75: L(T(S, O())),
    76: L(T(S, O())), 26: L(T(S, L(O()))), 53: L(T(S, O())), 28: 'u8', 29: O(), 65: O(), 30: O(), 64: L(S),
    31: O('couches_texte'),
}
SCHEMAS['global'] = {1: L(T(S, L('u32'))), 2: L(T(S, S))}
SCHEMAS['systeme'] = {1: L(T(S, S))}

def type_par_champs(ids):
    ids = set(ids)
    for nom, sch in SCHEMAS.items():
        if nom in ('partie', 'global', 'systeme'): continue
        if ids == set(sch): return nom
    return None

# ------------------------------------------------------------------ lecture typée
class Lecteur:
    def __init__(self, donnees, reps):
        self.d = donnees; self.reps = reps; self.pris = [False] * len(reps)
        self.par_debut = {}
        for i, (deb, _) in enumerate(reps):
            self.par_debut.setdefault(deb, []).append(i)

    def objet_a(self, pos, borne):
        cands = [i for i in self.par_debut.get(pos, []) if i < borne and not self.pris[i]]
        if not cands: raise ValueError('aucun objet à la position %d' % pos)
        i = max(cands); self.pris[i] = True
        return i

    def lire_objet(self, i, nom):
        debut, paires = self.reps[i]
        if nom is None:
            nom = type_par_champs(c for c, _ in paires)
            if nom is None: raise ValueError('objet %d : champs inconnus %s' % (debut, sorted(c for c, _ in paires)))
        sch = SCHEMAS[nom]
        champs = []; fin = debut
        for c, p in sorted(paires, key=lambda x: x[1]):
            if c not in sch: raise ValueError('objet %s@%d : champ %d absent du schéma' % (nom, debut, c))
            if p != fin: raise ValueError('objet %s@%d : champ %d à %d, attendu %d' % (nom, debut, c, p, fin))
            v, fin = self.lire_valeur(sch[c], p, i)
            champs.append([c, v])
        return {'type': nom, 'champs': champs}, fin

    def lire_valeur(self, t, p, borne):
        d = self.d
        if t == 'u8': return d[p], p + 1
        if t == 'u32': return struct.unpack_from('<I', d, p)[0], p + 4
        if t == 'i32': return struct.unpack_from('<i', d, p)[0], p + 4
        if t == S:
            n = struct.unpack_from('<I', d, p)[0]
            b = d[p + 4:p + 4 + n]
            if len(b) != n: raise ValueError('chaîne tronquée à %d' % p)
            return b.decode('latin-1'), p + 4 + n
        if t[0] == 'obj':
            i = self.objet_a(p, borne)
            return self.lire_objet(i, t[1])
        if t[0] == 'liste':
            n = struct.unpack_from('<I', d, p)[0]; p += 4; out = []
            for _ in range(n):
                v, p = self.lire_valeur(t[1], p, borne); out.append(v)
            return out, p
        if t[0] == 'tup':
            out = []
            for x in t[1:]:
                v, p = self.lire_valeur(x, p, borne); out.append(v)
            return out, p
        raise ValueError(t)

def lire(octets):
    sig, version, brut = lire_conteneur(octets)
    donnees, reps = lire_repertoire(brut)
    lec = Lecteur(donnees, reps)
    racine = len(reps) - 1
    if reps[racine][0] != 0: raise ValueError('racine absente')
    lec.pris[racine] = True
    arbre, fin = lec.lire_objet(racine, SIG[sig])
    if fin != len(donnees): raise ValueError('données : %d octets non lus' % (len(donnees) - fin))
    if not all(lec.pris): raise ValueError('%d objets non lus' % lec.pris.count(False))
    return SIG[sig], version, arbre

# ------------------------------------------------------------------ écriture typée
class Ecrivain:
    def __init__(self):
        self.d = bytearray(); self.pile = []; self.reps = []
    def debut_objet(self):
        self.pile.append((len(self.d), []))
    def fin_objet(self):
        debut, champs = self.pile.pop()
        pos = dict(champs)
        ordre = ordre_repertoire([c for c, _ in champs], racine=not self.pile)
        self.reps.append((debut, [(c, pos[c]) for c in ordre]))
    def champ(self, c):
        self.pile[-1][1].append((c, len(self.d)))
    def valeur(self, v, t):
        if t == 'u8': self.d.append(v)
        elif t == 'u32': self.d += struct.pack('<I', v)
        elif t == 'i32': self.d += struct.pack('<i', v)
        elif t == S:
            b = v.encode('latin-1'); self.d += struct.pack('<I', len(b)) + b
        elif t[0] == 'obj': self.objet(v)
        elif t[0] == 'liste':
            self.d += struct.pack('<I', len(v))
            for x in v: self.valeur(x, t[1])
        elif t[0] == 'tup':
            for x, tt in zip(v, t[1:]): self.valeur(x, tt)
    def objet(self, o):
        sch = SCHEMAS[o['type']]
        self.debut_objet()
        for c, v in o['champs']:
            self.champ(c); self.valeur(v, sch[c])
        self.fin_objet()
    def terminer(self):
        pos = len(self.d)
        self.d += struct.pack('<I', len(self.reps))
        for debut, paires in self.reps:
            self.d += struct.pack('<II', debut, len(paires))
            for c, p in paires: self.d += struct.pack('<II', c, p)
        self.d += struct.pack('<I', pos)
        return bytes(self.d)

def ecrire_brut(arbre):
    e = Ecrivain(); e.objet(arbre); return e.terminer()

if __name__ == '__main__':
    f = sys.argv[1]
    octets = open(f, 'rb').read()
    sig, version, brut = lire_conteneur(octets)
    genre, version, arbre = lire(octets)
    if '--json' in sys.argv:
        print(json.dumps({'genre': genre, 'version': version, 'racine': arbre}, ensure_ascii=False, indent=1))
    if '--verifier' in sys.argv:
        b2 = ecrire_brut(arbre)
        print(f, genre, 'décompressé', len(brut), 'réécrit identique :', b2 == brut)
        if b2 != brut:
            i = next(i for i in range(min(len(b2), len(brut))) if b2[i] != brut[i])
            print(' premier écart à', i, 'sur', len(brut))
