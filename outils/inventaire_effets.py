"""Inventaire des effets visuels demandés par les scènes de Stella of The End.

Usage : python3 -I inventaire_effets.py <dossier pfs extrait>
Lit `script/*.ast` (scènes) et compte, par commande, les attributs qui mènent à un
shader (`style`, `rule`, `colortone`…), avec la première scène où les voir.
N'écrit rien et ne contient aucune donnée du jeu.
"""
import collections
import glob
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import ast_lua  # noqa: E402

# (commande, attribut) qui décident d'un effet (image/shader.lua, image/image_sys.lua).
CLES = [("bg", "style"), ("fg", "style"), ("fg", "scolor"), ("colortone", "style"), ("colortone", "no"),
        ("bg", "rule"), ("extrans", "rule"), ("cgdel", "rule"), ("flash", "style"), ("bg", "atyle"),
        ("bg", "blur"), ("fg", "blur"), ("bg", "effect"), ("fg", "effect")]


def main(racine):
    comptes = collections.defaultdict(collections.Counter)
    premiere = {}
    for f in sorted(glob.glob(os.path.join(racine, "script", "*.ast"))):
        scene = os.path.basename(f)[:-4]
        r = ast_lua.lire(open(f, encoding="utf-8").read())
        for nom_bloc, bloc in sorted(r["ast"].dic.items()):
            for x in bloc.seq:
                if not (isinstance(x, ast_lua.Table) and x.seq):
                    continue
                cmd = x.seq[0]
                for (c, a) in CLES:
                    if c == cmd and a in x.dic:
                        v = str(x.dic[a])
                        comptes[(c, a)][v] += 1
                        premiere.setdefault((c, a, v), f"{scene} {nom_bloc}")
    for (c, a), vals in comptes.items():
        print(f"## {c}.{a}")
        for v, n in vals.most_common():
            print(f"  {n:4d}  {v:12s}  première : {premiere[(c, a, v)]}")


if __name__ == "__main__":
    main(sys.argv[1])
