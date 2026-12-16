//! Système de fichiers du jeu : archives pf8 et fichiers libres du dossier du joueur.
//!
//! Accès par chemin sans tenir compte de la casse ni du sens des barres, comme sous
//! Windows. Ordre de priorité retenu (aucun recouvrement n'existe dans Stella of The End,
//! où `.pfs` et `.pfs.000` se partagent 1 267 et 5 205 fichiers distincts) :
//!
//! 1. archives, la plus haute extension numérique l'emportant (`X.pfs.001` sur
//!    `X.pfs.000`, elle-même sur `X.pfs`), à la manière d'un correctif ;
//! 2. fichiers libres du dossier du jeu (exécutable, DLL, `movie/`), qui ne servent qu'à
//!    défaut d'entrée d'archive.
//!
//! Rien n'est jamais écrit dans le dossier du joueur.

use crate::pf8::Archive;
use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};

/// Clé de recherche : minuscules, barres « / », sans « ./ » ni « / » de tête.
pub fn normaliser(chemin: &str) -> String {
    let mut s = chemin.replace('\\', "/").to_lowercase();
    while s.contains("//") {
        s = s.replace("//", "/");
    }
    let mut t = s.as_str();
    loop {
        if let Some(r) = t.strip_prefix("./") {
            t = r;
        } else if let Some(r) = t.strip_prefix('/') {
            t = r;
        } else {
            break;
        }
    }
    t.to_string()
}

/// Où se trouve un fichier.
#[derive(Debug, Clone)]
pub enum Origine {
    Archive { archive: usize, entree: usize },
    Libre(PathBuf),
}

pub struct Vfs {
    pub dossier: PathBuf,
    pub archives: Vec<Archive>,
    table: HashMap<String, (usize, usize)>,
    /// Dossier de sauvegarde, seul dossier hors du jeu lisible par chemin absolu (les
    /// scripts y nomment les vignettes par `s.savepath`).
    sauvegardes: Option<PathBuf>,
}

/// Rang d'une archive : (nom de base, suffixe numérique ; -1 pour `.pfs` lui-même).
fn rang_archive(nom: &str) -> Option<(String, i64)> {
    let bas = nom.to_lowercase();
    if bas.ends_with(".pfs") {
        return Some((bas, -1));
    }
    let (base, suf) = bas.rsplit_once('.')?;
    if base.ends_with(".pfs") && !suf.is_empty() && suf.bytes().all(|c| c.is_ascii_digit()) {
        return Some((base.to_string(), suf.parse().ok()?));
    }
    None
}

impl Vfs {
    /// Ouvre toutes les archives `*.pfs` et `*.pfs.NNN` du dossier du jeu.
    pub fn ouvrir(dossier: &Path) -> io::Result<Vfs> {
        let mut trouvees = Vec::new();
        for e in std::fs::read_dir(dossier)? {
            let e = e?;
            if !e.file_type()?.is_file() {
                continue;
            }
            let nom = e.file_name().to_string_lossy().to_string();
            if let Some(r) = rang_archive(&nom) {
                trouvees.push((r, e.path()));
            }
        }
        trouvees.sort();
        let mut archives = Vec::new();
        for (_, p) in trouvees {
            archives.push(Archive::ouvrir(&p)?);
        }
        let mut table = HashMap::new();
        for (ia, a) in archives.iter().enumerate() {
            for (ie, e) in a.entrees.iter().enumerate() {
                // L'archive ouverte en dernier (suffixe le plus haut) l'emporte.
                table.insert(normaliser(&e.nom), (ia, ie));
            }
        }
        Ok(Vfs { dossier: dossier.to_path_buf(), archives, table, sauvegardes: None })
    }

    /// Rend lisible le dossier de sauvegarde par son chemin absolu.
    pub fn monter_sauvegardes(&mut self, dossier: &Path) {
        self.sauvegardes = Some(dossier.to_path_buf());
    }

    /// Chemin réel d'un fichier du dossier de sauvegarde, si `chemin` (absolu, tel que les
    /// scripts le forment) y mène ; rien hors de ce dossier.
    pub fn chemin_sauvegarde(&self, chemin: &str) -> Option<PathBuf> {
        let d = self.sauvegardes.as_ref()?;
        let base = d.to_string_lossy().replace('\\', "/");
        let c = chemin.replace('\\', "/");
        let reste = c.strip_prefix(base.trim_end_matches('/'))?;
        let reste = reste.strip_prefix('/')?;
        if reste.is_empty() || reste.split('/').any(|m| m.is_empty() || m == "." || m == "..") {
            return None;
        }
        Some(d.join(reste))
    }

    /// Nombre d'entrées visibles (après priorité).
    pub fn nombre(&self) -> usize {
        self.table.len()
    }

    /// Cherche un fichier libre dans le dossier du jeu, sans tenir compte de la casse.
    fn libre(&self, cle: &str) -> Option<PathBuf> {
        let mut p = self.dossier.clone();
        for morceau in cle.split('/') {
            if morceau.is_empty() || morceau == "." || morceau == ".." {
                return None;
            }
            let direct = p.join(morceau);
            if direct.exists() {
                p = direct;
                continue;
            }
            let mut trouve = None;
            for e in std::fs::read_dir(&p).ok()?.flatten() {
                if e.file_name().to_string_lossy().to_lowercase() == morceau {
                    trouve = Some(e.path());
                    break;
                }
            }
            p = trouve?;
        }
        p.is_file().then_some(p)
    }

    pub fn origine(&self, chemin: &str) -> Option<Origine> {
        if let Some(p) = self.chemin_sauvegarde(chemin) {
            return p.is_file().then_some(Origine::Libre(p));
        }
        let cle = normaliser(chemin);
        if let Some(&(archive, entree)) = self.table.get(&cle) {
            return Some(Origine::Archive { archive, entree });
        }
        self.libre(&cle).map(Origine::Libre)
    }

    pub fn existe(&self, chemin: &str) -> bool {
        self.origine(chemin).is_some()
    }

    pub fn lire(&self, chemin: &str) -> io::Result<Vec<u8>> {
        match self.origine(chemin) {
            Some(Origine::Archive { archive, entree }) => self.archives[archive].lire(entree),
            Some(Origine::Libre(p)) => std::fs::read(p),
            None => Err(io::Error::new(io::ErrorKind::NotFound, format!("fichier absent : {chemin}"))),
        }
    }

    /// Chemin réel d'un fichier libre (vidéos lues en continu, par exemple).
    pub fn chemin_libre(&self, chemin: &str) -> Option<PathBuf> {
        self.libre(&normaliser(chemin))
    }

    /// Toutes les entrées d'archive visibles : (archive, entrée).
    pub fn entrees(&self) -> impl Iterator<Item = (usize, usize)> + '_ {
        let mut v: Vec<_> = self.table.values().copied().collect();
        v.sort();
        v.into_iter()
    }
}

#[cfg(test)]
mod essais {
    use super::*;

    #[test]
    fn normalisation() {
        assert_eq!(normaliser("System\\First.IET"), "system/first.iet");
        assert_eq!(normaliser("./image//bg/a.png"), "image/bg/a.png");
        assert_eq!(normaliser("/script.ini"), "script.ini");
    }

    /// Seul le dossier de sauvegarde monté est lisible par chemin absolu.
    #[test]
    fn dossier_de_sauvegarde() {
        let base = std::env::temp_dir().join(format!("stella-vfs-{}", std::process::id()));
        let (jeu, sav) = (base.join("jeu"), base.join("sav"));
        std::fs::create_dir_all(&jeu).unwrap();
        std::fs::create_dir_all(&sav).unwrap();
        std::fs::write(sav.join("save0001.png"), b"x").unwrap();
        std::fs::write(base.join("dehors.png"), b"y").unwrap();
        let mut v = Vfs::ouvrir(&jeu).unwrap();
        let s = sav.to_string_lossy().to_string();
        assert!(!v.existe(&format!("{s}/save0001.png")), "rien avant le montage");
        v.monter_sauvegardes(&sav);
        assert_eq!(v.lire(&format!("{s}/save0001.png")).unwrap(), b"x");
        assert_eq!(v.lire(&format!("{}\\save0001.png", s.replace('/', "\\"))).unwrap(), b"x");
        assert!(!v.existe(&format!("{s}/save0002.png")));
        assert!(!v.existe(&format!("{s}/../dehors.png")), "pas de remontée");
        assert!(!v.existe(&format!("{s}x/save0001.png")), "préfixe exact");
        assert!(!v.existe(&base.join("dehors.png").to_string_lossy()), "rien d'autre du disque");
        assert!(v.chemin_sauvegarde(&s).is_none());
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn rangs() {
        assert_eq!(rang_archive("Jeu.pfs"), Some(("jeu.pfs".into(), -1)));
        assert_eq!(rang_archive("Jeu.pfs.000"), Some(("jeu.pfs".into(), 0)));
        assert_eq!(rang_archive("Jeu.pfs.012"), Some(("jeu.pfs".into(), 12)));
        assert_eq!(rang_archive("Jeu.exe"), None);
        let mut v = vec![rang_archive("a.pfs.001"), rang_archive("a.pfs"), rang_archive("a.pfs.000")];
        v.sort();
        assert_eq!(v[0].as_ref().unwrap().1, -1);
        assert_eq!(v[2].as_ref().unwrap().1, 1);
    }
}

impl Vfs {
    /// CRC-32 (polynôme IEEE, celui de zlib) d'un fichier du jeu.
    pub fn crc32(&self, chemin: &str) -> io::Result<u32> {
        Ok(crc32fast::hash(&self.lire(chemin)?))
    }
}
