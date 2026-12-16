"""Lecture des archives Artemis « pf8 » : liste ou extrait. Usage : python3 -I pf8.py <archive> [dossier]"""
import hashlib,os,struct,sys
def lire(chemin):
    f=open(chemin,'rb'); assert f.read(3)==b'pf8'
    taille=struct.unpack('<I',f.read(4))[0]; idx=f.read(taille); cle=hashlib.sha1(idx).digest()
    n=struct.unpack_from('<I',idx,0)[0]; p=4; e=[]
    for _ in range(n):
        l=struct.unpack_from('<I',idx,p)[0]; nom=idx[p+4:p+4+l].decode('utf-8'); p+=4+l
        z,off,sz=struct.unpack_from('<III',idx,p); p+=12; e.append((nom.replace('\\','/'),off,sz))
    return f,cle,e
def contenu(f,cle,off,sz):
    f.seek(off); d=f.read(sz); k=(cle*(sz//20+1))[:sz]
    return (int.from_bytes(d,'little')^int.from_bytes(k,'little')).to_bytes(sz,'little') if sz else b''
if __name__=='__main__':
    f,cle,e=lire(sys.argv[1])
    if len(sys.argv)<3:
        for x in e: print(*x,sep='\t')
    else:
        rac=os.path.realpath(sys.argv[2])
        for nom,off,sz in e:
            c=os.path.realpath(os.path.join(rac,nom)); assert c.startswith(rac+os.sep),nom
            os.makedirs(os.path.dirname(c),exist_ok=True); open(c,'wb').write(contenu(f,cle,off,sz))
        print(len(e),'fichiers')
