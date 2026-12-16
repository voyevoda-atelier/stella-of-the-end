//! `saveg.dat` (`BOWG`), `system.dat` (`BOWX`) et écriture atomique des fichiers.
//!
//! - `saveg.dat` : 1 marques de lecture (script → rangs des balises lues), 2 variables
//!   `g.` (les tables des scripts y sont en Pluto) ;
//! - `system.dat` : 1 variables `s.` du moteur (réglages, et aussi des renseignements sur
//!   la machine que le moteur repose lui-même au lancement).

use crate::archive::{Genre, Objet, R, Valeur, objet_vide};
use std::io::Write;
use std::path::Path;

fn texte(b: &[u8]) -> String {
    String::from_utf8_lossy(b).into_owned()
}

fn paires(v: Option<&Valeur>) -> Vec<(String, Vec<u8>)> {
    v.and_then(Valeur::liste)
        .unwrap_or(&[])
        .iter()
        .filter_map(|p| {
            let t = p.liste()?;
            Some((texte(t.first()?.octets()?), t.get(1)?.octets()?.to_vec()))
        })
        .collect()
}

fn valeur_paires(xs: &[(String, Vec<u8>)]) -> Valeur {
    Valeur::Liste(xs.iter().map(|(k, v)| Valeur::Tuple(vec![Valeur::chaine(k), Valeur::Chaine(v.clone())])).collect())
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Globales {
    /// Script → rangs des balises déjà lues.
    pub marques: Vec<(String, Vec<u32>)>,
    /// Variables `g.`, valeurs telles qu'en fichier.
    pub variables: Vec<(String, Vec<u8>)>,
}

impl Globales {
    pub fn lire(octets: &[u8]) -> R<Globales> {
        let r = crate::archive::lire_attendu(octets, Genre::Global)?;
        let marques = r
            .champ(1)
            .and_then(Valeur::liste)
            .unwrap_or(&[])
            .iter()
            .filter_map(|p| {
                let t = p.liste()?;
                Some((texte(t.first()?.octets()?), t.get(1)?.liste()?.iter().filter_map(Valeur::u32).collect()))
            })
            .collect();
        Ok(Globales { marques, variables: paires(r.champ(2)) })
    }

    pub fn vers_objet(&self) -> Objet {
        let mut r = objet_vide("global");
        r.poser(
            1,
            Valeur::Liste(
                self.marques
                    .iter()
                    .map(|(k, v)| Valeur::Tuple(vec![Valeur::chaine(k), Valeur::Liste(v.iter().map(|x| Valeur::U32(*x)).collect())]))
                    .collect(),
            ),
        );
        r.poser(2, valeur_paires(&self.variables));
        r
    }

    pub fn ecrire(&self) -> R<Vec<u8>> {
        crate::archive::ecrire(Genre::Global, &self.vers_objet())
    }
}

pub fn lire_systeme(octets: &[u8]) -> R<Vec<(String, Vec<u8>)>> {
    let r = crate::archive::lire_attendu(octets, Genre::Systeme)?;
    Ok(paires(r.champ(1)))
}

pub fn ecrire_systeme(variables: &[(String, Vec<u8>)]) -> R<Vec<u8>> {
    let mut r = objet_vide("systeme");
    r.poser(1, valeur_paires(variables));
    crate::archive::ecrire(Genre::Systeme, &r)
}

/// Variables `s.` que le moteur repose lui-même (machine, chemins, version, état du
/// moment) : lues dans `system.dat` mais jamais rétablies, pour qu'un fichier venu d'une
/// autre machine ne les fausse pas.
pub const SYSTEME_NON_RESTAUREES: &[&str] = &[
    "s.savepath",
    "s.datapath",
    "s.copyright",
    "s.engineversion",
    "s.builddate",
    "s.savedataversion",
    "s.minimumsupportversion",
    "s.windowsversion",
    "s.windowsfeaturelevel",
    "s.windowstouch",
    "s.llp64",
    "s.current_message_layer",
    "s.status.controlskip",
    "s.status.commandskip",
    "s.status.automode",
    "s.status.windowbutton",
    "s.status.avoid",
];

pub fn systeme_restauree(nom: &str) -> bool {
    nom.starts_with("s.") && !SYSTEME_NON_RESTAUREES.contains(&nom)
}

/// Écrit `octets` dans `chemin` sans jamais laisser un fichier à moitié écrit : fichier
/// temporaire du même dossier, vidé sur le disque, puis renommé par-dessus l'ancien. Une
/// coupure laisse soit l'ancien fichier, soit le nouveau.
pub fn ecrire_atomique(chemin: &Path, octets: &[u8]) -> std::io::Result<()> {
    let dossier = chemin.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or(Path::new("."));
    std::fs::create_dir_all(dossier)?;
    let nom = chemin.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let tmp = dossier.join(format!(".{nom}.{}.tmp", std::process::id()));
    let r = (|| {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(octets)?;
        f.sync_all()?;
        drop(f);
        std::fs::rename(&tmp, chemin)?;
        // Le renommage lui-même est rendu durable en vidant le dossier.
        if let Ok(d) = std::fs::File::open(dossier) {
            let _ = d.sync_all();
        }
        Ok(())
    })();
    if r.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    r
}

#[cfg(test)]
mod essais {
    use super::*;

    #[test]
    fn globales_systeme_atomique() {
        let g = Globales { marques: vec![("a.iet".into(), vec![3, 2, 1, 0])], variables: vec![("g.x".into(), b"1".to_vec())] };
        let d = g.ecrire().unwrap();
        assert_eq!(Globales::lire(&d).unwrap(), g);
        let s = vec![("s.sevol".to_string(), b"900".to_vec())];
        assert_eq!(lire_systeme(&ecrire_systeme(&s).unwrap()).unwrap(), s);
        assert!(systeme_restauree("s.sevol") && !systeme_restauree("s.savepath") && !systeme_restauree("g.x"));
        let dir = std::env::temp_dir().join(format!("stella-sauvegarde-essai-{}", std::process::id()));
        let p = dir.join("saveg.dat");
        ecrire_atomique(&p, &d).unwrap();
        ecrire_atomique(&p, &d).unwrap();
        assert_eq!(std::fs::read(&p).unwrap(), d);
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
