"""Accès en lecture seule aux fichiers du jeu du joueur : archives Artemis `.pfs`, `.pfs.000`…
et fichiers libres du dossier (vidéos `movie/*.dat`). Les noms sont comparés sans casse,
comme le fait le moteur (`stella_donnees::vfs::normaliser`).
"""

import hashlib
import os
import struct


def normaliser(chemin):
    s = chemin.replace('\\', '/').lower()
    while '//' in s:
        s = s.replace('//', '/')
    while s.startswith('./') or s.startswith('/'):
        s = s[2:] if s.startswith('./') else s[1:]
    return s


class Jeu:
    def __init__(self, dossier):
        self.dossier = dossier
        self.index = {}  # nom normalisé -> (chemin archive | None, position, taille, nom d'origine)
        archives = sorted(f for f in os.listdir(dossier) if '.pfs' in f.lower())
        if not archives:
            raise SystemExit(f'aucune archive .pfs dans {dossier}')
        for a in archives:
            chemin = os.path.join(dossier, a)
            with open(chemin, 'rb') as f:
                if f.read(3) != b'pf8':
                    continue
                taille = struct.unpack('<I', f.read(4))[0]
                idx = f.read(taille)
            cle = hashlib.sha1(idx).digest()
            n = struct.unpack_from('<I', idx, 0)[0]
            p = 4
            for _ in range(n):
                l = struct.unpack_from('<I', idx, p)[0]
                nom = idx[p + 4:p + 4 + l].decode('utf-8').replace('\\', '/')
                p += 4 + l
                _z, off, sz = struct.unpack_from('<III', idx, p)
                p += 12
                self.index[normaliser(nom)] = (chemin, cle, off, sz, nom)
        for rac, _ds, fs in os.walk(dossier):
            for f in fs:
                if '.pfs' in f.lower():
                    continue
                complet = os.path.join(rac, f)
                rel = os.path.relpath(complet, dossier).replace(os.sep, '/')
                self.index.setdefault(normaliser(rel), (None, None, 0, os.path.getsize(complet), rel))

    def existe(self, nom):
        return normaliser(nom) in self.index

    def noms(self):
        return [v[4] for v in self.index.values()]

    def lire(self, nom):
        e = self.index.get(normaliser(nom))
        if e is None:
            raise FileNotFoundError(nom)
        chemin, cle, off, sz, rel = e
        if chemin is None:
            with open(os.path.join(self.dossier, rel), 'rb') as f:
                return f.read()
        with open(chemin, 'rb') as f:
            f.seek(off)
            d = f.read(sz)
        k = (cle * (sz // 20 + 1))[:sz]
        return (int.from_bytes(d, 'little') ^ int.from_bytes(k, 'little')).to_bytes(sz, 'little') if sz else b''

    def texte(self, nom):
        return self.lire(nom).decode('utf-8', errors='replace')
