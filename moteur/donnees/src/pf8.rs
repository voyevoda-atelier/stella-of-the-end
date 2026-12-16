//! Archives Artemis « pf8 » (`.pfs`, `.pfs.000`, `.pfs.001`…).
//!
//! Disposition (lue dans les fichiers, voir `docs/file-formats.md`) :
//!
//! ```text
//! "pf8"                       3 octets
//! taille de l'index           u32 LE
//! index (taille octets) :
//!   nombre d'entrées          u32
//!   par entrée : longueur du nom (u32), nom UTF-8 avec « \ », u32 à 0,
//!                position (u32, depuis le début du fichier), taille (u32)
//!   (suivi d'une table de positions que le lecteur n'utilise pas)
//! ```
//!
//! Le contenu de chaque fichier est masqué par un OU exclusif avec le SHA-1 de l'index
//! (20 octets, répétés depuis le premier octet de chaque fichier). La clé est donc tirée
//! de l'archive elle-même : rien n'est pris dans l'exécutable.

use sha1::{Digest, Sha1};
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// Une entrée de l'index.
#[derive(Debug, Clone)]
pub struct Entree {
    /// Nom tel qu'il est écrit dans l'archive, barres « \ » changées en « / ».
    pub nom: String,
    pub position: u32,
    pub taille: u32,
}

/// Une archive ouverte en lecture.
pub struct Archive {
    pub chemin: PathBuf,
    pub entrees: Vec<Entree>,
    cle: [u8; 20],
    fichier: Mutex<File>,
}

fn u32_le(d: &[u8], p: usize) -> io::Result<u32> {
    d.get(p..p + 4)
        .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "index pf8 tronqué"))
}

impl Archive {
    pub fn ouvrir(chemin: &Path) -> io::Result<Archive> {
        let mut f = File::open(chemin)?;
        let mut tete = [0u8; 7];
        f.read_exact(&mut tete)?;
        if &tete[..3] != b"pf8" {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("{} : signature pf8 absente", chemin.display()),
            ));
        }
        let taille = u32::from_le_bytes([tete[3], tete[4], tete[5], tete[6]]) as usize;
        let mut index = vec![0u8; taille];
        f.read_exact(&mut index)?;
        let cle: [u8; 20] = Sha1::digest(&index).into();
        let n = u32_le(&index, 0)? as usize;
        let mut p = 4;
        let mut entrees = Vec::with_capacity(n);
        for _ in 0..n {
            let l = u32_le(&index, p)? as usize;
            let nom = index
                .get(p + 4..p + 4 + l)
                .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "nom pf8 tronqué"))?;
            let nom = String::from_utf8(nom.to_vec())
                .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "nom pf8 non UTF-8"))?
                .replace('\\', "/");
            p += 4 + l;
            let position = u32_le(&index, p + 4)?;
            let taille = u32_le(&index, p + 8)?;
            p += 12;
            entrees.push(Entree { nom, position, taille });
        }
        Ok(Archive { chemin: chemin.to_path_buf(), entrees, cle, fichier: Mutex::new(f) })
    }

    /// Contenu démasqué de l'entrée `i`.
    pub fn lire(&self, i: usize) -> io::Result<Vec<u8>> {
        let e = &self.entrees[i];
        let mut d = vec![0u8; e.taille as usize];
        {
            let mut f = self.fichier.lock().unwrap_or_else(|p| p.into_inner());
            f.seek(SeekFrom::Start(e.position as u64))?;
            f.read_exact(&mut d)?;
        }
        demasquer(&mut d, &self.cle);
        Ok(d)
    }
}

/// OU exclusif avec la clé répétée depuis le premier octet.
pub fn demasquer(d: &mut [u8], cle: &[u8; 20]) {
    for (bloc, _) in d.chunks_mut(20).zip(0..) {
        for (o, k) in bloc.iter_mut().zip(cle.iter()) {
            *o ^= k;
        }
    }
}

#[cfg(test)]
mod essais {
    use super::*;

    /// Archive synthétique construite ici, pour se passer des données du joueur.
    fn fabriquer(fichiers: &[(&str, &[u8])]) -> Vec<u8> {
        let mut index = Vec::new();
        index.extend((fichiers.len() as u32).to_le_bytes());
        let mut tailles_noms = 0;
        for (nom, _) in fichiers {
            tailles_noms += 16 + nom.len();
        }
        let debut = 7 + 4 + tailles_noms;
        let mut pos = debut;
        for (nom, c) in fichiers {
            index.extend((nom.len() as u32).to_le_bytes());
            index.extend(nom.as_bytes());
            index.extend(0u32.to_le_bytes());
            index.extend((pos as u32).to_le_bytes());
            index.extend((c.len() as u32).to_le_bytes());
            pos += c.len();
        }
        let cle: [u8; 20] = Sha1::digest(&index).into();
        let mut a = b"pf8".to_vec();
        a.extend((index.len() as u32).to_le_bytes());
        a.extend(&index);
        for (_, c) in fichiers {
            let mut c = c.to_vec();
            demasquer(&mut c, &cle);
            a.extend(c);
        }
        a
    }

    #[test]
    fn aller_retour() {
        let long: Vec<u8> = (0..1000u32).map(|i| (i * 7) as u8).collect();
        let a = fabriquer(&[("system\\first.iet", b"*top\n[stop]\n"), ("vide", b""), ("gros", &long)]);
        let dir = std::env::temp_dir().join(format!("stella-pf8-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("essai.pfs");
        std::fs::write(&p, a).unwrap();
        let ar = Archive::ouvrir(&p).unwrap();
        assert_eq!(ar.entrees[0].nom, "system/first.iet");
        assert_eq!(ar.lire(0).unwrap(), b"*top\n[stop]\n");
        assert_eq!(ar.lire(1).unwrap(), b"");
        assert_eq!(ar.lire(2).unwrap(), long);
        std::fs::remove_dir_all(&dir).ok();
    }
}
