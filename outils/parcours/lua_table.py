"""Lecture d'un littéral de table Lua 5.1 (fichiers .ast et .tbl d'Artemis), sans interpréteur.

Prend en charge ce qu'emploient ces fichiers : tables, chaînes "…", '…' et [[…]] / [=[…]=],
nombres, true/false/nil, clés `nom=`, `["nom"]=`, `[n]=`, commentaires `--`, et des
affectations de premier niveau `nom = valeur`. Les expressions (concaténations, appels)
ne sont pas évaluées : elles sont rendues telles quelles dans un objet `Expr`.
"""

import re


class Expr(str):
    """Fragment non évalué (expression Lua)."""


class Lecteur:
    def __init__(self, s):
        self.s = s
        self.i = 0
        self.n = len(s)

    def blancs(self):
        s, n = self.s, self.n
        while self.i < n:
            c = s[self.i]
            if c in ' \t\r\n﻿':
                self.i += 1
            elif s.startswith('--', self.i):
                m = re.match(r'--\[(=*)\[', s[self.i:self.i + 20])
                if m:
                    fin = ']' + m.group(1) + ']'
                    j = s.find(fin, self.i + len(m.group(0)))
                    self.i = n if j < 0 else j + len(fin)
                else:
                    j = s.find('\n', self.i)
                    self.i = n if j < 0 else j + 1
            else:
                break

    def regarder(self):
        self.blancs()
        return self.s[self.i] if self.i < self.n else ''

    def attendre(self, c):
        self.blancs()
        if not self.s.startswith(c, self.i):
            raise ValueError(f'« {c} » attendu à {self.ligne()} : {self.s[self.i:self.i + 40]!r}')
        self.i += len(c)

    def ligne(self):
        return self.s.count('\n', 0, self.i) + 1

    def chaine(self):
        s = self.s
        q = s[self.i]
        if q == '[':
            m = re.match(r'\[(=*)\[', s[self.i:])
            fin = ']' + m.group(1) + ']'
            d = self.i + len(m.group(0))
            j = s.find(fin, d)
            t = s[d:j]
            if t.startswith('\n'):
                t = t[1:]
            self.i = j + len(fin)
            return t
        self.i += 1
        out = []
        while True:
            c = s[self.i]
            if c == q:
                self.i += 1
                break
            if c == '\\':
                d = s[self.i + 1]
                esc = {'n': '\n', 't': '\t', 'r': '\r', '\\': '\\', '"': '"', "'": "'", '\n': '\n', 'a': '\a', 'b': '\b'}
                if d in esc:
                    out.append(esc[d])
                    self.i += 2
                    continue
                m = re.match(r'\d{1,3}', s[self.i + 1:])
                if m:
                    out.append(chr(int(m.group(0))))
                    self.i += 1 + len(m.group(0))
                    continue
                out.append(d)
                self.i += 2
                continue
            out.append(c)
            self.i += 1
        return ''.join(out)

    def valeur(self):
        c = self.regarder()
        if c == '{':
            return self.table()
        if c == '(':
            prof = 0
            j = self.i
            while j < self.n:
                if self.s[j] == '(':
                    prof += 1
                elif self.s[j] == ')':
                    prof -= 1
                    if prof == 0:
                        break
                j += 1
            brut = self.s[self.i:j + 1]
            self.i = j + 1
            return self.suite_expr(Expr(brut))
        if c in '"\'' or (c == '[' and re.match(r'\[=*\[', self.s[self.i:self.i + 10])):
            v = self.chaine()
            return self.suite_expr(v)
        m = re.match(r'-?(0x[0-9a-fA-F]+|\d+\.?\d*(?:[eE][-+]?\d+)?|\.\d+)', self.s[self.i:])
        if m:
            self.i += len(m.group(0))
            t = m.group(0)
            v = int(t, 16) if 'x' in t.lower() else (float(t) if any(x in t for x in '.eE') else int(t))
            return self.suite_expr(v)
        m = re.match(r'[A-Za-z_][A-Za-z_0-9.:]*', self.s[self.i:])
        if m:
            self.i += len(m.group(0))
            w = m.group(0)
            if w == 'true':
                return True
            if w == 'false':
                return False
            if w == 'nil':
                return None
            return self.suite_expr(Expr(w))
        raise ValueError(f'valeur illisible à la ligne {self.ligne()} : {self.s[self.i:self.i + 40]!r}')

    def suite_expr(self, v):
        """Concaténations ou opérations : on garde le texte brut."""
        debut = self.i
        self.blancs()
        if self.s.startswith('..', self.i) or (self.i < self.n and self.s[self.i] in '+*/(' ):
            # Jusqu'au prochain séparateur de table au même niveau.
            prof = 0
            j = self.i
            while j < self.n:
                c = self.s[j]
                if c in '({[':
                    prof += 1
                elif c in ')}]':
                    if prof == 0:
                        break
                    prof -= 1
                elif c in ',;' and prof == 0:
                    break
                elif c == '\n' and prof == 0:
                    break
                j += 1
            brut = (repr(v) if not isinstance(v, str) else v) + self.s[self.i:j]
            self.i = j
            return Expr(brut)
        self.i = debut
        return v

    def table(self):
        self.attendre('{')
        tab = {}
        rang = 1
        while True:
            c = self.regarder()
            if c == '}':
                self.i += 1
                return tab
            if c == '[' and not re.match(r'\[=*\[', self.s[self.i:self.i + 10]):
                self.i += 1
                k = self.valeur()
                self.attendre(']')
                self.attendre('=')
                tab[k] = self.valeur()
            else:
                m = re.match(r'([A-Za-z_\u0080-￿][\w\u0080-￿]*)\s*=(?!=)', self.s[self.i:])
                if m:
                    self.i += len(m.group(0))
                    tab[m.group(1)] = self.valeur()
                else:
                    tab[rang] = self.valeur()
                    rang += 1
            c = self.regarder()
            if c in ',;':
                self.i += 1


def lire_fichier_lua(texte):
    """Affectations de premier niveau `nom = valeur` → dict."""
    r = Lecteur(texte)
    out = {}
    while True:
        r.blancs()
        if r.i >= r.n:
            return out
        m = re.match(r'(?:local\s+)?([A-Za-z_][\w.]*)\s*=(?!=)', r.s[r.i:])
        if not m:
            raise ValueError(f'affectation attendue à la ligne {r.ligne()} : {r.s[r.i:r.i + 40]!r}')
        r.i += len(m.group(0))
        out[m.group(1)] = r.valeur()
