"""Lecture des scripts Artemis compilés (.asb) : une ligne JSON par instruction.
Usage : python3 -I asb.py <fichier.asb>
Format : "ASB\\0", un octet 0, nombre d'instructions (u32), puis par instruction son type
(u32 ; 1 étiquette : nom ; 0 balise : nom, ligne u32, nombre de paramètres u32, clé/valeur).
Chaîne : longueur u32, octets UTF-8, octet 0 final."""
import json,struct,sys
def lire(d):
    assert d[:4]==b'ASB\0'
    n=struct.unpack_from('<I',d,5)[0]; p=9; out=[]
    def u():
        nonlocal p
        v=struct.unpack_from('<I',d,p)[0]; p+=4; return v
    def s():
        nonlocal p
        l=u(); v=d[p:p+l]; assert d[p+l]==0; p+=l+1; return v.decode('utf-8')
    for _ in range(n):
        t=u()
        if t==1: out.append(['*',s()])
        elif t==0:
            nom=s(); ligne=u(); k=u(); out.append([nom,ligne,[[s(),s()] for _ in range(k)]])
        else: raise ValueError('type %d à %d'%(t,p-4))
    assert p==len(d),'octets en trop'
    return out
if __name__=='__main__':
    for i in lire(open(sys.argv[1],'rb').read()): print(json.dumps(i,ensure_ascii=False,separators=(',',':')))
