//! Suivi de l'état de scène : compare `scene.sons` d'une image à l'autre et en tire les
//! commandes du mélangeur, en chargeant les fichiers demandés (hors du fil audio).
//!
//! Conventions de l'état de scène (posées par l'hôte, `hote/src/sons.rs`) :
//! - piste `bgm` : musique courante ; `bgm.ancienne` : musique qui s'éteint pendant un
//!   fondu enchaîné (`sxfade`) ; `se.<id>` : canal d'effet ou de voix (`seplay id=…`) ;
//! - une piste est identifiée par son fichier et son instant de début : si l'un change,
//!   c'est une nouvelle lecture (l'ancienne est coupée net, comme `seplay` sur un canal
//!   occupé) ;
//! - `Son::sortie` : fondu de sortie suivi de l'arrêt ; `Son::fondu`, `Son::pan` : réglages
//!   progressifs ; `Son::entree` : fondu d'entrée.

use crate::decodage::{self, Flux, Octets, Pcm};
use crate::melangeur::{Commande, Groupe, Lecture, Morceau, Source};
use stella_donnees::Vfs;
use stella_scene::{Scene, Son};
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

/// Au-delà de cette durée, un effet est décodé au fil de la lecture plutôt qu'en mémoire.
const LONG_EFFET_S: f64 = 20.0;
/// Taille du cache des effets décodés (octets de PCM flottant).
const CACHE_MAX: usize = 96 << 20;

fn identite(s: &Son) -> (&str, u64) {
    (s.fichier.as_str(), s.debut.to_bits())
}

/// Groupe d'une piste d'après son nom.
pub fn groupe(piste: &str) -> Groupe {
    if piste == "bgm" || piste.starts_with("bgm.") { Groupe::Musique } else { Groupe::Effet }
}

/// Canal d'effet d'une piste `se.<id>`.
pub fn canal(piste: &str) -> Option<String> {
    piste.strip_prefix("se.").map(str::to_string)
}

/// Fichier `X_b` qui suit `X_a` (même dossier, même extension), s'il existe.
pub fn suite_de(vfs: &Vfs, fichier: &str) -> Option<String> {
    let (tige, ext) = match fichier.rsplit_once('.') {
        Some((t, e)) if !t.ends_with('/') => (t, Some(e)),
        _ => (fichier, None),
    };
    let base = tige.strip_suffix("_a")?;
    let b = match ext {
        Some(e) => format!("{base}_b.{e}"),
        None => format!("{base}_b"),
    };
    vfs.existe(&b).then_some(b)
}

pub struct Suivi {
    connus: BTreeMap<String, Son>,
    cache: HashMap<String, Pcm>,
    taille_cache: usize,
    /// Fichiers illisibles ou absents (le jeu continue sans eux, comme Artemis).
    pub erreurs: Vec<String>,
    /// Trace des lectures commencées : (temps de scène, piste, fichier).
    pub trace: Vec<(f64, String, String)>,
}

impl Default for Suivi {
    fn default() -> Self {
        Suivi::nouveau()
    }
}

impl Suivi {
    pub fn nouveau() -> Suivi {
        Suivi { connus: BTreeMap::new(), cache: HashMap::new(), taille_cache: 0, erreurs: Vec::new(), trace: Vec::new() }
    }

    fn octets(vfs: &Vfs, f: &str) -> Result<Octets, String> {
        vfs.lire(f).map(Octets::from).map_err(|e| e.to_string())
    }

    fn morceau(&mut self, vfs: &Vfs, f: &str, flux: bool) -> Result<Morceau, String> {
        if let Some(p) = self.cache.get(f) {
            return Ok(Morceau::Memoire { pcm: p.clone(), pos: 0 });
        }
        let o = Self::octets(vfs, f)?;
        let long = match (decodage::granule_finale(&o), decodage::entete(&o)) {
            (Some(g), Ok((_, fr))) if fr > 0 => g as f64 / fr as f64 > LONG_EFFET_S,
            _ => false,
        };
        if flux || long {
            return Ok(Morceau::Flux(Box::new(Flux::ouvrir(o)?)));
        }
        let p = decodage::decoder_tout(o)?;
        // Les voix ne servent qu'une fois : seuls les effets sont gardés.
        let bas = f.to_lowercase();
        if !bas.contains("/vo/") {
            let t = p.echantillons.len() * 4;
            if self.taille_cache + t > CACHE_MAX {
                self.cache.clear();
                self.taille_cache = 0;
            }
            self.taille_cache += t;
            self.cache.insert(f.to_string(), p.clone());
        }
        Ok(Morceau::Memoire { pcm: p, pos: 0 })
    }

    /// Prépare la source d'un son (avec `X_b` après `X_a`), avancée au temps écoulé.
    pub fn source(&mut self, vfs: &Vfs, s: &Son, groupe: Groupe, ecoule_ms: f64) -> Result<Source, String> {
        let flux = groupe == Groupe::Musique;
        let intro = self.morceau(vfs, &s.fichier, flux)?;
        let suite = match suite_de(vfs, &s.fichier) {
            Some(b) => Some(self.morceau(vfs, &b, flux)?),
            None => None,
        };
        let f = intro.frequence();
        let mut src = Source::nouvelle(intro, suite, s.boucle)?;
        let saut = (ecoule_ms * f as f64 / 1000.0).round() as u64;
        if saut > 0 {
            src.sauter(saut)?;
        }
        Ok(src)
    }

    fn jouer(&mut self, vfs: &Vfs, piste: &str, s: &Son, temps: f64, cmds: &mut Vec<Commande>) {
        let g = groupe(piste);
        let ecoule = (temps - s.debut).max(0.0);
        let src = match self.source(vfs, s, g, ecoule) {
            Ok(x) => x,
            Err(e) => {
                self.erreurs.push(format!("{} : {e}", s.fichier));
                return;
            }
        };
        self.trace.push((s.debut, piste.to_string(), s.fichier.clone()));
        // Panoramique progressif : il part du centre, comme un `sepan time=…` après `seplay`.
        let pan_initial = match s.pan {
            Some((p, d, _)) if d <= 0.0 => p,
            _ => 0.0,
        };
        cmds.push(Commande::Jouer {
            piste: piste.to_string(),
            lecture: Box::new(Lecture {
                source: src,
                groupe: g,
                canal: canal(piste),
                gain: s.gain.map(|x| x as i32),
                pan: pan_initial as i32,
                entree_ms: s.entree,
                ecoule_ms: ecoule,
            }),
        });
        if let Some((p, d, t0)) = s.pan
            && d > 0.0
        {
            cmds.push(Commande::Pan { piste: piste.to_string(), pan: p as i32, duree_ms: (d - (temps - t0)).max(0.0) });
        }
        if let Some((d, t0)) = s.sortie {
            cmds.push(Commande::Arreter { piste: piste.to_string(), duree_ms: (d - (temps - t0)).max(0.0).max(1e-3) });
        }
    }

    /// Commandes qui amènent le mélangeur à l'état de `scene.sons`.
    pub fn synchroniser(&mut self, scene: &Scene, vfs: &Vfs) -> Vec<Commande> {
        let mut cmds = Vec::new();
        let temps = scene.temps;
        // 1. Renommages (fondu enchaîné) : une lecture connue qui réapparaît sous un autre nom.
        for (k, s) in &scene.sons {
            if self.connus.get(k).map(|c| identite(c) == identite(s)).unwrap_or(false) {
                continue;
            }
            let ancien = self
                .connus
                .iter()
                .find(|(k2, c)| *k2 != k && identite(c) == identite(s) && scene.sons.get(*k2).map(|x| identite(x) != identite(s)).unwrap_or(true))
                .map(|(k2, _)| k2.clone());
            if let Some(a) = ancien {
                if self.connus.remove(k).is_some() {
                    cmds.push(Commande::Arreter { piste: k.clone(), duree_ms: 0.0 });
                }
                cmds.push(Commande::Renommer { de: a.clone(), vers: k.clone() });
                if let Some(c) = self.connus.remove(&a) {
                    self.connus.insert(k.clone(), c);
                }
            }
        }
        // 2. Pistes disparues : arrêt net (fin naturelle, `sstop time=0`, ou fondu terminé).
        let parties: Vec<String> = self.connus.keys().filter(|k| !scene.sons.contains_key(*k)).cloned().collect();
        for k in parties {
            self.connus.remove(&k);
            cmds.push(Commande::Arreter { piste: k, duree_ms: 0.0 });
        }
        // 3. Nouvelles lectures et changements.
        for (k, s) in &scene.sons {
            match self.connus.get(k) {
                Some(c) if identite(c) == identite(s) => {
                    if s.fondu != c.fondu
                        && let Some((g, d, t0)) = s.fondu
                    {
                        cmds.push(Commande::Gain { piste: k.clone(), gain: g as i32, duree_ms: (d - (temps - t0)).max(0.0) });
                    } else if s.gain != c.gain
                        && let Some(g) = s.gain
                    {
                        cmds.push(Commande::Gain { piste: k.clone(), gain: g as i32, duree_ms: 0.0 });
                    }
                    if s.pan != c.pan
                        && let Some((p, d, t0)) = s.pan
                    {
                        cmds.push(Commande::Pan { piste: k.clone(), pan: p as i32, duree_ms: (d - (temps - t0)).max(0.0) });
                    }
                    if s.sortie != c.sortie
                        && let Some((d, t0)) = s.sortie
                    {
                        cmds.push(Commande::Arreter { piste: k.clone(), duree_ms: (d - (temps - t0)).max(0.0) });
                    }
                }
                autre => {
                    if autre.is_some() {
                        cmds.push(Commande::Arreter { piste: k.clone(), duree_ms: 0.0 });
                    }
                    self.jouer(vfs, k, s, temps, &mut cmds);
                }
            }
            self.connus.insert(k.clone(), s.clone());
        }
        cmds
    }

    /// Oublie tout (chargement d'une sauvegarde) : les sons de la scène repartiront.
    pub fn oublier(&mut self) -> Vec<Commande> {
        let v = self.connus.keys().map(|k| Commande::Arreter { piste: k.clone(), duree_ms: 0.0 }).collect();
        self.connus.clear();
        v
    }

    /// Canaux d'effet en cours (pour lire `s.segain.<canal>`).
    pub fn canaux(&self) -> Vec<String> {
        self.connus.keys().filter_map(|k| canal(k)).collect()
    }
}

/// PCM décodé d'un fichier et de sa suite, bout à bout (une lecture sans boucle), pour
/// les mesures.
pub fn pcm_complet(vfs: &Vfs, fichier: &str) -> Result<Pcm, String> {
    let o = vfs.lire(fichier).map_err(|e| e.to_string())?;
    let mut p = decodage::decoder_tout(Octets::from(o))?;
    if let Some(b) = suite_de(vfs, fichier) {
        let q = decodage::decoder_tout(Octets::from(vfs.lire(&b).map_err(|e| e.to_string())?))?;
        let mut v = (*p.echantillons).clone();
        if q.canaux == p.canaux {
            v.extend_from_slice(&q.echantillons);
        }
        p.echantillons = Arc::new(v);
    }
    Ok(p)
}

#[cfg(test)]
mod essais {
    use super::*;

    #[test]
    fn fondu_enchaine_de_la_scene() {
        // Fichiers absents : seules les commandes comptent ici.
        let dossier = std::env::temp_dir().join(format!("stella-son-suivi-{}", std::process::id()));
        std::fs::create_dir_all(&dossier).unwrap();
        let vfs = Vfs::ouvrir(&dossier).unwrap();
        let son = |f: &str, debut: f64| Son { fichier: f.into(), boucle: true, debut, ..Default::default() };
        let mut suivi = Suivi::nouveau();
        let mut scene = Scene::default();
        scene.sons.insert("bgm".into(), son("a.ogg", 0.0));
        suivi.synchroniser(&scene, &vfs);
        // sxfade time=2000 à 5000 ms.
        scene.temps = 5000.0;
        let mut ancienne = son("a.ogg", 0.0);
        ancienne.sortie = Some((2000.0, 5000.0));
        scene.sons.insert("bgm.ancienne".into(), ancienne);
        scene.sons.insert("bgm".into(), Son { entree: 2000.0, ..son("b.ogg", 5000.0) });
        let cmds = suivi.synchroniser(&scene, &vfs);
        let resume: Vec<String> = cmds
            .iter()
            .map(|c| match c {
                Commande::Renommer { de, vers } => format!("renommer {de} {vers}"),
                Commande::Arreter { piste, duree_ms } => format!("arrêter {piste} {duree_ms}"),
                Commande::Jouer { piste, .. } => format!("jouer {piste}"),
                Commande::Gain { piste, .. } => format!("gain {piste}"),
                Commande::Pan { piste, .. } => format!("pan {piste}"),
            })
            .collect();
        assert_eq!(resume, vec!["renommer bgm bgm.ancienne", "arrêter bgm.ancienne 2000"]);
        // b.ogg est absent : erreur notée, le jeu continue.
        assert_eq!(suivi.erreurs.len(), 2);
        let _ = std::fs::remove_dir_all(&dossier);
    }
}
