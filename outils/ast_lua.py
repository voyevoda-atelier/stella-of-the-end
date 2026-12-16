"""Lecture des scènes Artemis (.ast) : littéraux de table Lua 5.1.

Lit les fichiers du joueur ; ne contient aucune donnée du jeu.
"""
import re

_jeton = re.compile(r"""
    (?P<espace>\s+|--\[\[.*?\]\]|--[^\n]*)
  | (?P<longue>\[(?P<eq>=*)\[.*?\](?P=eq)\])
  | (?P<chaine>"(?:\\.|[^"\\])*"|'(?:\\.|[^'\\])*')
  | (?P<nombre>-?0[xX][0-9a-fA-F]+|-?\d+\.?\d*(?:[eE][-+]?\d+)?|-?\.\d+)
  | (?P<nom>[A-Za-z_][A-Za-z_0-9]*)
  | (?P<signe>[{}\[\]=,;])
""", re.S | re.X)

_echap = {"n": "\n", "t": "\t", "r": "\r", "\\": "\\", '"': '"', "'": "'", "a": "\a", "b": "\b", "f": "\f", "v": "\v", "\n": "\n"}


def _chaine(s):
    corps, out, i = s[1:-1], [], 0
    while i < len(corps):
        c = corps[i]
        if c == "\\":
            n = corps[i + 1]
            if n.isdigit():
                m = re.match(r"\d{1,3}", corps[i + 1:]).group()
                out.append(chr(int(m)))
                i += 1 + len(m)
                continue
            out.append(_echap.get(n, n))
            i += 2
            continue
        out.append(c)
        i += 1
    return "".join(out)


def jetons(texte):
    pos = 0
    while pos < len(texte):
        m = _jeton.match(texte, pos)
        if not m:
            raise ValueError(f"caractère inattendu à {pos}: {texte[pos:pos+20]!r}")
        pos = m.end()
        g = m.lastgroup
        if g == "espace":
            continue
        if g == "longue":
            v = m.group()
            n = len(m.group("eq")) + 2
            v = v[n:-n]
            if v.startswith("\n"):
                v = v[1:]
            yield ("s", v)
        elif g == "chaine":
            yield ("s", _chaine(m.group()))
        elif g == "nombre":
            t = m.group()
            yield ("n", int(t, 16) if "x" in t.lower() else (float(t) if any(c in t for c in ".eE") else int(t)))
        elif g == "nom":
            t = m.group()
            yield ("b", {"true": True, "false": False, "nil": None}[t]) if t in ("true", "false", "nil") else ("i", t)
        else:
            yield ("p", m.group())


class Table:
    """Table Lua : partie séquence (liste) et partie dictionnaire, ordre gardé."""
    def __init__(self):
        self.seq, self.dic = [], {}

    def get(self, k, d=None):
        return self.dic.get(k, d)

    def __repr__(self):
        return f"Table(seq={self.seq!r}, dic={self.dic!r})"


def lire(texte):
    js = list(jetons(texte))
    i = 0

    def valeur():
        nonlocal i
        t, v = js[i]
        if t == "p" and v == "{":
            return table()
        i += 1
        return v

    def table():
        nonlocal i
        i += 1  # {
        tb = Table()
        while True:
            t, v = js[i]
            if t == "p" and v == "}":
                i += 1
                return tb
            if t == "p" and v in ",;":
                i += 1
                continue
            if t == "i" and js[i + 1] == ("p", "="):
                i += 2
                tb.dic[v] = valeur()
            elif t == "p" and v == "[":
                i += 1
                k = valeur()
                assert js[i] == ("p", "]")
                assert js[i + 1] == ("p", "=")
                i += 2
                tb.dic[k] = valeur()
            else:
                tb.seq.append(valeur())

    racine = {}
    while i < len(js):
        t, v = js[i]
        assert t == "i" and js[i + 1] == ("p", "="), js[i:i + 3]
        i += 2
        racine[v] = valeur()
    return racine
