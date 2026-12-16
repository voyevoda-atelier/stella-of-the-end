#!/usr/bin/env python3
"""Builds the Android launcher icon of Stella of The End from the player's own copy of the game.

    python3 -I outils/icones.py <game folder> <output folder>

<game folder> holds Stella_of_The_End.pfs and Stella_of_The_End.pfs.000; nothing is written
there. The pictures are read straight from those archives (outils/pf8.py); the repository holds
no picture of the game. android/compiler.sh runs this script when STELLA_JEU is set.

The icon is the game's own (the executable's icon) redone at full size from the layers of the
title screen, with the logo. Output:
  <output>/res/   Android resources: mipmap-* (background, foreground, monochrome) and an
                  adaptive icon of 108 dp whose centre (72 dp) is visible.

Only cropping, cutting out along the game's own alpha, scaling and placing: nothing is drawn or
generated. Needs numpy and ffmpeg.
"""
import os
import struct
import subprocess
import sys

import numpy as np

ICI = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, ICI)
import pf8  # noqa: E402

COTE = 1536          # 108 dp
VISIBLE = 1024       # 72 dp, au centre
C = COTE / 2
DENSITES = {"mdpi": 1, "hdpi": 1.5, "xhdpi": 2, "xxhdpi": 3, "xxxhdpi": 4}
ADAPTATIVE = """<?xml version="1.0" encoding="utf-8"?>
<adaptive-icon xmlns:android="http://schemas.android.com/apk/res/android">
    <background android:drawable="@mipmap/ic_launcher_background" />
    <foreground android:drawable="@mipmap/ic_launcher_foreground" />
    <monochrome android:drawable="@mipmap/ic_launcher_monochrome" />
</adaptive-icon>
"""


# ---------------------------------------------------------------- lecture des images du joueur

class Jeu:
    def __init__(self, dossier):
        self.dossier = dossier
        self.entrees = {}
        for nom in ("Stella_of_The_End.pfs", "Stella_of_The_End.pfs.000"):
            f, cle, e = pf8.lire(os.path.join(dossier, nom))
            for chemin, off, sz in e:
                self.entrees[chemin.lower()] = (f, cle, off, sz)

    def octets(self, chemin):
        f, cle, off, sz = self.entrees[chemin.lower()]
        return pf8.contenu(f, cle, off, sz)

    def image(self, chemin):
        return decoder(self.octets(chemin))


def ffmpeg(args, entree=None):
    return subprocess.run(["ffmpeg", "-v", "error", *args], input=entree, capture_output=True,
                          check=True).stdout


def decoder(octets):
    """PNG → tableau flottant RGBA (0..1), couleurs non prémultipliées."""
    taille = ffmpeg(["-f", "png_pipe", "-i", "-", "-f", "rawvideo", "-pix_fmt", "rgba64le", "-frames:v", "1", "-"], octets)
    w, h = struct.unpack(">II", octets[16:24])
    return np.frombuffer(taille, "<u2").reshape(h, w, 4).astype(np.float32) / 65535


def enregistrer(img, chemin, alpha=True):
    img = np.clip(img, 0, 1)
    if not alpha:
        img = img[..., :3]
    fmt = "rgba64le" if alpha else "rgb48le"
    h, w = img.shape[:2]
    ffmpeg(["-y", "-f", "rawvideo", "-pix_fmt", fmt, "-s", f"{w}x{h}", "-i", "-", "-frames:v", "1",
            "-pix_fmt", "rgba" if alpha else "rgb24", chemin], (img * 65535 + 0.5).astype("<u2").tobytes())


def redim(img, w, h):
    """Mise à l'échelle lanczos en alpha prémultiplié (pas de franges sur les bords détourés)."""
    pm = img.copy()
    pm[..., :3] *= pm[..., 3:]
    o = ffmpeg(["-f", "rawvideo", "-pix_fmt", "rgba64le", "-s", f"{img.shape[1]}x{img.shape[0]}", "-i", "-",
                "-vf", f"scale={w}:{h}:flags=lanczos+accurate_rnd+full_chroma_int", "-f", "rawvideo",
                "-pix_fmt", "rgba64le", "-"], (np.clip(pm, 0, 1) * 65535).astype("<u2").tobytes())
    r = np.frombuffer(o, "<u2").reshape(h, w, 4).astype(np.float32) / 65535
    a = r[..., 3:]
    r[..., :3] = np.where(a > 1e-4, r[..., :3] / np.maximum(a, 1e-4), 0)
    return np.clip(r, 0, 1)


# ---------------------------------------------------------------- composition

def toile():
    return np.zeros((COTE, COTE, 4), np.float32)


def poser(dst, src, echelle, x, y):
    """Pose src mis à l'échelle avec son coin haut-gauche en (x, y) de la toile (alpha « over »)."""
    w, h = max(1, round(src.shape[1] * echelle)), max(1, round(src.shape[0] * echelle))
    s = redim(src, w, h)
    x, y = round(x), round(y)
    x0, y0, x1, y1 = max(x, 0), max(y, 0), min(x + w, dst.shape[1]), min(y + h, dst.shape[0])
    if x0 >= x1 or y0 >= y1:
        return dst
    a = s[y0 - y:y1 - y, x0 - x:x1 - x]
    b = dst[y0:y1, x0:x1]
    aa, ab = a[..., 3:], b[..., 3:]
    ao = aa + ab * (1 - aa)
    b[..., :3] = np.where(ao > 1e-5, (a[..., :3] * aa + b[..., :3] * ab * (1 - aa)) / np.maximum(ao, 1e-5), 0)
    b[..., 3:] = ao
    return dst


def remplir(dst, src, echelle, x, y):
    """Comme poser, pour un fond opaque : au-delà de ses bords l'image est prolongée en miroir
    (cela ne se voit que quand le lanceur déplace les calques)."""
    h, w = src.shape[:2]
    x0, y0 = int(np.floor(-x / echelle)) - 2, int(np.floor(-y / echelle)) - 2
    x1, y1 = int(np.ceil((COTE - x) / echelle)) + 2, int(np.ceil((COTE - y) / echelle)) + 2
    g, d, hh, b = max(0, -x0), max(0, x1 - w), max(0, -y0), max(0, y1 - h)
    assert max(g, d) < w and max(hh, b) < h, "image trop petite pour la prolonger en miroir"
    grand = np.pad(src, ((hh, b), (g, d), (0, 0)), mode="symmetric")
    part = grand[y0 + hh:y1 + hh, x0 + g:x1 + g]
    return poser(dst, part, echelle, x + x0 * echelle, y + y0 * echelle)


def recadrer(img, x, y, w, h):
    return img[y:y + h, x:x + w]


def logo_sans_devise(logo):
    """Le logo du titre sans la devise en petits caractères (illisible sur une icône) :
    idéogrammes (lignes 0..231) et « Stella of The End » (lignes 238..262)."""
    return logo[:263]


def mono_alpha(img):
    m = np.ones_like(img)
    m[..., 3] = img[..., 3]
    return m


# ---------------------------------------------------------------- l'icône
# Repères mesurés sur les images du jeu (recalage de l'icône de l'exécutable sur les calques du
# titre : elle montre char01 recadré à (912, 34), 727 px de côté, sur le ciel bg.png recadré à
# (562, 62), 1067 px, avec les oiseaux de char02 et le logo).

def icone(j):
    """L'icône de l'exécutable, refaite avec les calques HD du titre dans le même cadrage."""
    t = "pc/en/title/"
    k = VISIBLE / 727
    fond = remplir(toile(), j.image(t + "bg.png"), VISIBLE / 1067, 256 - 562 * VISIBLE / 1067,
                   256 - 62 * VISIBLE / 1067)
    oiseaux = recadrer(j.image(t + "char02.png"), 440, 0, 340, 240)
    poser(fond, oiseaux, 0.24 * 4 * 0.9, 256 + 70 + (440 * 0.24 - 98) * 4, 256 + 70 + (0 * 0.24 - 1) * 4)
    avant = poser(toile(), j.image(t + "char01.png"), k, 256 - 912 * k, 256 - 34 * k)
    logo = logo_sans_devise(j.image(t + "logo.png"))
    lk = 600 / 672
    poser(avant, logo, lk, C - 672 * lk / 2, 890)
    # monochrome : le logo seul, en grand (les traits de l'illustration ne se lisent plus à 60 px)
    return fond, avant, mono_alpha(logo_grand(j))


def logo_grand(j):
    """Idéogrammes du logo sur 800 px et « Stella of The End » agrandi dessous, centrés."""
    logo = j.image("pc/en/title/logo.png")
    ideo, sous_titre = logo[:232], recadrer(logo, 196, 234, 278, 30)
    lk, sk = 800 / 672, 560 / 278
    t = poser(toile(), ideo, lk, C - 336 * lk, 600)
    return poser(t, sous_titre, sk, C - 139 * sk, 600 + 232 * lk + 22)


def logo_grand(j):
    """Idéogrammes du logo sur 800 px et « Stella of The End » agrandi dessous, centrés."""
    logo = j.image("pc/en/title/logo.png")
    ideo, sous_titre = logo[:232], recadrer(logo, 196, 234, 278, 30)
    lk, sk = 800 / 672, 560 / 278
    t = poser(toile(), ideo, lk, C - 336 * lk, 600)
    return poser(t, sous_titre, sk, C - 139 * sk, 600 + 232 * lk + 22)


# ---------------------------------------------------------------- ressources Android

def ressources(dossier, fond, avant, mono):
    res = os.path.join(dossier, "res")
    for nom, kk in DENSITES.items():
        d = os.path.join(res, "mipmap-" + nom)
        os.makedirs(d, exist_ok=True)
        t = round(108 * kk)
        f = redim(fond, t, t)
        f[..., 3] = 1
        enregistrer(f, os.path.join(d, "ic_launcher_background.png"), alpha=False)
        enregistrer(redim(avant, t, t), os.path.join(d, "ic_launcher_foreground.png"))
        enregistrer(redim(mono, t, t), os.path.join(d, "ic_launcher_monochrome.png"))
    d = os.path.join(res, "mipmap-anydpi-v26")
    os.makedirs(d, exist_ok=True)
    with open(os.path.join(d, "ic_launcher.xml"), "w") as f:
        f.write(ADAPTATIVE)


# ---------------------------------------------------------------- principal

def main():
    if len(sys.argv) != 3:
        sys.exit(__doc__)
    jeu, sortie = os.path.abspath(sys.argv[1]), os.path.abspath(sys.argv[2])
    j = Jeu(jeu)
    os.makedirs(sortie, exist_ok=True)
    fond, avant, mono = icone(j)
    fond[..., 3] = 1
    ressources(sortie, fond, avant, mono)
    print("icône :", os.path.join(sortie, "res"))


if __name__ == "__main__":
    main()
