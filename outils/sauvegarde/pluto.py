#!/usr/bin/env python3
"""Prototype : lecture et écriture du format Pluto (Lua 5.1, x86-64) des tables du jeu.

Chaque valeur : u32 « première fois » (0 = renvoi), u32 numéro ; nil = (0, 0).
Première fois : u32 type (1 booléen, 3 nombre, 4 chaîne, 5 table…), puis :
booléen u32 ; nombre f64 ; chaîne u64 longueur + octets ;
table : u32 0 (pas de __persist), métatable, puis paires clé/valeur, terminées par nil.
Les nombres et chaînes égaux sont écrits une fois puis renvoyés (table des références de Pluto).
"""
import struct, sys

class Lecteur:
    def __init__(self, d): self.d = d; self.p = 0; self.refs = {}
    def u32(self):
        v = struct.unpack_from('<I', self.d, self.p)[0]; self.p += 4; return v
    def valeur(self):
        prem = self.u32(); ref = self.u32()
        if prem == 0:
            if ref == 0: return ('nil',)
            return ('ref', ref)
        t = self.u32()
        if t == 1: v = ('bool', self.u32())
        elif t == 3:
            v = ('num', struct.unpack_from('<d', self.d, self.p)[0]); self.p += 8
        elif t == 4:
            n = struct.unpack_from('<Q', self.d, self.p)[0]; self.p += 8
            v = ('str', self.d[self.p:self.p + n]); self.p += n
        elif t == 5:
            if self.u32() != 0: raise ValueError('__persist non géré')
            meta = self.valeur(); paires = []
            v = ('table', ref, meta, paires)
            self.refs[ref] = v
            while True:
                k = self.valeur()
                if k == ('nil',): break
                paires.append((k, self.valeur()))
            return v
        else:
            raise ValueError('type %d à %d' % (t, self.p))
        self.refs[ref] = v
        return ('def', ref, v)

class Ecrivain:
    def __init__(self): self.o = bytearray(); self.n = 0
    def valeur(self, v):
        o = self.o
        if v[0] == 'nil': o += struct.pack('<II', 0, 0); return
        if v[0] == 'ref': o += struct.pack('<II', 0, v[1]); return
        if v[0] == 'def':
            _, ref, x = v
            self.n += 1; assert self.n == ref
            o += struct.pack('<II', 1, ref)
            if x[0] == 'bool': o += struct.pack('<II', 1, x[1])
            elif x[0] == 'num': o += struct.pack('<I', 3) + struct.pack('<d', x[1])
            elif x[0] == 'str': o += struct.pack('<IQ', 4, len(x[1])) + x[1]
            return
        if v[0] == 'table':
            _, ref, meta, paires = v
            self.n += 1; assert self.n == ref
            o += struct.pack('<IIII', 1, ref, 5, 0)
            self.valeur(meta)
            for k, x in paires: self.valeur(k); self.valeur(x)
            o += struct.pack('<II', 0, 0)

def lire(d):
    l = Lecteur(d); v = l.valeur()
    if l.p != len(d): raise ValueError('reste %d octets' % (len(d) - l.p))
    return v

def ecrire(v):
    e = Ecrivain(); e.valeur(v); return bytes(e.o)

def stats(v, acc):
    acc[v[0]] = acc.get(v[0], 0) + 1
    if v[0] == 'def': acc[v[2][0]] = acc.get(v[2][0], 0) + 1
    if v[0] == 'table':
        stats(v[2], acc)
        for k, x in v[3]: stats(k, acc); stats(x, acc)
    return acc
