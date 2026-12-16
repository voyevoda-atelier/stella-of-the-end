//! Lecture et décodage des images hors du fil de rendu.
//!
//! Des fils de travail lisent les fichiers (dans leur propre ouverture des archives du
//! jeu) et décodent les PNG ; le fil de rendu ne fait plus que l'envoi au GPU. Deux files :
//! les images du rendu en cours passent avant celles demandées à l'avance. Une image dont
//! le rendu a besoin est attendue si un fil la traite déjà ; si elle attend encore son
//! tour, le fil de rendu la reprend et la décode lui-même (jamais plus tard qu'un
//! chargement direct). Le résultat est le même qu'un chargement direct : seul le moment
//! du travail change.

use crate::image::{self, Image};
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::Instant;
use stella_donnees::vfs::Vfs;

/// Image lue et décodée (ou l'erreur, au même texte qu'un chargement direct), avec les
/// temps de lecture et de décodage en ms.
pub struct Resultat {
    pub image: Result<Image, String>,
    pub ms_lecture: f64,
    pub ms_decodage: f64,
}

/// Lit et décode un fichier de l'archive (même code pour les fils et le chargement direct).
pub fn charger(vfs: &Vfs, chemin: &str) -> Resultat {
    let t0 = Instant::now();
    let lu = vfs.lire(chemin).map_err(|e| e.to_string());
    let t1 = Instant::now();
    let image = lu.and_then(|o| image::lire_png(&o));
    let t2 = Instant::now();
    Resultat { image, ms_lecture: (t1 - t0).as_secs_f64() * 1000.0, ms_decodage: (t2 - t1).as_secs_f64() * 1000.0 }
}

/// Travail partagé avec les fils.
#[derive(Default)]
struct Files {
    urgent: VecDeque<String>,
    fond: VecDeque<String>,
    fermee: bool,
    /// Application en arrière-plan : les fils finissent l'image en cours puis attendent.
    suspendu: bool,
}

type Partage = Arc<(Mutex<Files>, Condvar)>;

pub struct Chargeur {
    files: Partage,
    retour: Receiver<(String, Resultat)>,
    /// Demandés aux fils, pas encore revenus.
    en_cours: HashSet<String>,
    /// Revenus, pas encore envoyés au GPU (ordre d'arrivée, pour en oublier les plus vieux).
    prets: HashMap<String, Resultat>,
    ordre: VecDeque<String>,
    /// Octets des images de `prets` (RGBA).
    octets_prets: usize,
    /// Borne de `prets` : au-delà, les plus anciennes sont oubliées (relues au besoin).
    pub budget_prets: usize,
}

impl Chargeur {
    /// `fils` fils de travail ; les archives sont rouvertes depuis `dossier` par le premier
    /// fil qui en a besoin (le fil de rendu n'attend pas cette ouverture).
    pub fn nouveau(dossier: PathBuf, fils: usize) -> Chargeur {
        let files: Partage = Arc::new((Mutex::new(Files::default()), Condvar::new()));
        let (renvoi, retour) = channel();
        let vfs: Arc<OnceLock<Option<Vfs>>> = Arc::new(OnceLock::new());
        for i in 0..fils.max(1) {
            let (files, renvoi, vfs, dossier) = (files.clone(), renvoi.clone(), vfs.clone(), dossier.clone());
            let _ = std::thread::Builder::new().name(format!("stella-images-{i}")).spawn(move || {
                loop {
                    let chemin = {
                        let (m, cv) = &*files;
                        let Ok(mut f) = m.lock() else { return };
                        loop {
                            if f.fermee {
                                return;
                            }
                            if !f.suspendu
                                && let Some(c) = f.urgent.pop_front().or_else(|| f.fond.pop_front())
                            {
                                break c;
                            }
                            f = match cv.wait(f) {
                                Ok(f) => f,
                                Err(_) => return,
                            };
                        }
                    };
                    let r = match vfs.get_or_init(|| Vfs::ouvrir(&dossier).ok()) {
                        Some(v) => charger(v, &chemin),
                        None => Resultat { image: Err(format!("archives illisibles depuis {}", dossier.display())), ms_lecture: 0.0, ms_decodage: 0.0 },
                    };
                    if renvoi.send((chemin, r)).is_err() {
                        return;
                    }
                }
            });
        }
        Chargeur {
            files,
            retour,
            en_cours: HashSet::new(),
            prets: HashMap::new(),
            ordre: VecDeque::new(),
            octets_prets: 0,
            budget_prets: 128 << 20,
        }
    }

    pub fn connu(&self, chemin: &str) -> bool {
        self.en_cours.contains(chemin) || self.prets.contains_key(chemin)
    }

    /// Confie `chemin` aux fils (`urgent` : pour le rendu en cours, passe devant les
    /// images demandées à l'avance ; une demande d'avance déjà en file devient urgente).
    pub fn demander(&mut self, chemin: &str, urgent: bool) {
        if self.prets.contains_key(chemin) {
            return;
        }
        let (m, cv) = &*self.files;
        let Ok(mut f) = m.lock() else { return };
        if self.en_cours.contains(chemin) {
            if urgent && let Some(i) = f.fond.iter().position(|c| c == chemin) {
                let c = f.fond.remove(i).unwrap();
                f.urgent.push_back(c);
            }
            return;
        }
        if urgent {
            f.urgent.push_back(chemin.to_string());
        } else {
            f.fond.push_back(chemin.to_string());
        }
        self.en_cours.insert(chemin.to_string());
        cv.notify_one();
    }

    fn ranger(&mut self, chemin: String, r: Resultat) {
        self.en_cours.remove(&chemin);
        if let Ok(im) = &r.image {
            self.octets_prets += im.pixels.len();
        }
        self.ordre.push_back(chemin.clone());
        self.prets.insert(chemin, r);
        // Les plus anciennes au-delà du budget sont oubliées (relues si on les redemande).
        while self.octets_prets > self.budget_prets
            && let Some(c) = self.ordre.pop_front()
        {
            if let Some(r) = self.prets.remove(&c)
                && let Ok(im) = &r.image
            {
                self.octets_prets -= im.pixels.len();
            }
        }
    }

    /// Range ce qui est revenu, sans attendre.
    pub fn recevoir(&mut self) {
        while let Ok((c, r)) = self.retour.try_recv() {
            self.ranger(c, r);
        }
    }

    /// Retire le résultat de `chemin`. S'il est en cours dans un fil, il est attendu ; s'il
    /// attend encore son tour, il est retiré de la file et `None` est rendu (le fil de rendu
    /// le charge alors lui-même) ; `None` aussi s'il n'a pas été demandé.
    pub fn prendre(&mut self, chemin: &str) -> Option<Resultat> {
        self.recevoir();
        if !self.prets.contains_key(chemin) && self.en_cours.contains(chemin) {
            let traite = {
                let Ok(mut f) = self.files.0.lock() else { return None };
                if let Some(i) = f.urgent.iter().position(|c| c == chemin) {
                    f.urgent.remove(i);
                    false
                } else if let Some(i) = f.fond.iter().position(|c| c == chemin) {
                    f.fond.remove(i);
                    false
                } else {
                    // Pris par un fil (ou déjà rendu, pas encore reçu).
                    true
                }
            };
            if !traite {
                self.en_cours.remove(chemin);
                return None;
            }
            while !self.prets.contains_key(chemin) {
                match self.retour.recv() {
                    Ok((c, r)) => self.ranger(c, r),
                    Err(_) => {
                        self.en_cours.clear();
                        break;
                    }
                }
            }
        }
        let r = self.prets.remove(chemin)?;
        if let Ok(im) = &r.image {
            self.octets_prets -= im.pixels.len();
        }
        if let Some(i) = self.ordre.iter().position(|c| c == chemin) {
            self.ordre.remove(i);
        }
        Some(r)
    }

    /// Arrête (`true`) ou relance le travail des fils : en arrière-plan, aucun décodage.
    /// Une image en cours est finie ; les demandes en file attendent la reprise (le fil de
    /// rendu reprend lui-même celles dont il a besoin, comme toujours).
    pub fn suspendre(&self, oui: bool) {
        if let Ok(mut f) = self.files.0.lock() {
            f.suspendu = oui;
        }
        self.files.1.notify_all();
    }

    /// Oublie les images prêtes et les demandes d'avance en file (mémoire basse).
    pub fn vider(&mut self) {
        if let Ok(mut f) = self.files.0.lock() {
            for c in f.fond.drain(..) {
                self.en_cours.remove(&c);
            }
        }
        self.recevoir();
        self.prets.clear();
        self.ordre.clear();
        self.octets_prets = 0;
    }

    /// Octets (RGBA) des images prêtes, pas encore envoyées au GPU.
    pub fn octets_prets(&self) -> usize {
        self.octets_prets
    }

    /// Un résultat prêt (le plus ancien), pour l'envoyer au GPU à l'avance.
    pub fn prendre_un_pret(&mut self) -> Option<(String, Resultat)> {
        self.recevoir();
        let c = self.ordre.front()?.clone();
        let r = self.prendre(&c)?;
        Some((c, r))
    }
}

impl Drop for Chargeur {
    fn drop(&mut self) {
        // Les fils s'arrêtent après leur travail en cours.
        if let Ok(mut f) = self.files.0.lock() {
            f.fermee = true;
            f.urgent.clear();
            f.fond.clear();
        }
        self.files.1.notify_all();
    }
}

#[cfg(test)]
mod essais {
    use super::*;
    use crate::image::ecrire_png;

    /// Images fabriquées ici (aucun fichier du jeu) : un fil rend exactement ce que rend
    /// un chargement direct, erreurs comprises ; une demande pas encore commencée est
    /// rendue au fil de rendu.
    #[test]
    fn meme_resultat_qu_un_chargement_direct() {
        let d = std::env::temp_dir().join(format!("stella-chargeur-{}", std::process::id()));
        std::fs::create_dir_all(d.join("image")).unwrap();
        for i in 0..6u8 {
            let pixels = (0..64 * 48).flat_map(|k| [i, (k % 251) as u8, (k / 7 % 256) as u8, 255 - i]).collect();
            ecrire_png(&d.join(format!("image/a{i}.png")), &Image { largeur: 64, hauteur: 48, pixels }).unwrap();
        }
        std::fs::write(d.join("image/casse.png"), b"pas un png").unwrap();
        let vfs = Vfs::ouvrir(&d).unwrap();
        let mut c = Chargeur::nouveau(d.clone(), 2);
        let noms: Vec<String> = (0..6).map(|i| format!("image/a{i}.png")).chain(["image/casse.png".into(), "image/absente.png".into()]).collect();
        for (k, n) in noms.iter().enumerate() {
            c.demander(n, k % 2 == 0);
        }
        for n in &noms {
            let direct = charger(&vfs, n);
            let r = c.prendre(n).unwrap_or_else(|| charger(&vfs, n));
            match (direct.image, r.image) {
                (Ok(a), Ok(b)) => assert!(a.pixels == b.pixels && a.largeur == b.largeur && a.hauteur == b.hauteur, "{n}"),
                (Err(a), Err(b)) => assert_eq!(a, b, "{n}"),
                _ => panic!("{n} : résultats différents"),
            }
        }
        assert!(c.en_cours.is_empty() && c.prets.is_empty());
        // Suspendu : rien n'est décodé ; repris : tout arrive.
        c.suspendre(true);
        for n in &noms[..3] {
            c.demander(n, false);
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
        c.recevoir();
        assert!(c.prets.is_empty(), "aucun décodage pendant la suspension");
        c.suspendre(false);
        for _ in 0..500 {
            c.recevoir();
            if c.prets.len() == 3 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert_eq!(c.prets.len(), 3, "décodage repris");
        c.vider();
        assert!(c.prets.is_empty() && c.octets_prets() == 0 && c.en_cours.is_empty());
        drop(c);
        let _ = std::fs::remove_dir_all(&d);
    }
}
