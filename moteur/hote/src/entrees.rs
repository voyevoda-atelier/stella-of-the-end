//! État des touches et du pointeur, vu par `e:isDown`, `e:isDownEdge`, `e:isUpEdge`,
//! `e:overrideKey` et `e:getMousePoint`.
//!
//! Codes de touche : ceux de Windows (1 bouton gauche, 2 bouton droit, 13 Entrée, 27
//! Échap…), plus ceux qu'Artemis ajoute pour le toucher (139 double tape, 143 appui long,
//! 151 à 154 glissés, 136 molette). `overrideKey{key, status}` remplace l'état d'une
//! touche pour l'image en cours : 0 la relâche, 32 la marque comme tout juste appuyée
//! (lecture des scripts, à confirmer) ; sans `key`, il vaut pour toutes les touches.

use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Default, Clone)]
pub struct Entrees {
    /// Touches tenues à cette image et à la précédente.
    pub tenues: BTreeSet<i64>,
    pub tenues_avant: BTreeSet<i64>,
    /// Remplacements posés par `overrideKey` pour l'image en cours.
    pub remplacements: BTreeMap<i64, i64>,
    pub tout_remplace: Option<i64>,
    pub souris: (f64, f64),
    /// Appuis simulés en attente : (touche, images avant l'appui, images à tenir).
    pub simules: Vec<(i64, u32, u32)>,
    /// Touches tenues sur le vrai clavier ou la vraie souris (fenêtre).
    pub physiques: BTreeSet<i64>,
}

impl Entrees {
    /// Début d'une image : avance les appuis simulés, oublie les remplacements.
    pub fn nouvelle_image(&mut self) {
        self.tenues_avant = std::mem::take(&mut self.tenues);
        self.remplacements.clear();
        self.tout_remplace = None;
        let mut reste = Vec::new();
        for (k, d, n) in self.simules.drain(..) {
            if d > 0 {
                reste.push((k, d - 1, n));
            } else if n > 0 {
                self.tenues.insert(k);
                if n > 1 {
                    reste.push((k, 0, n - 1));
                }
            }
        }
        self.simules = reste;
        self.tenues.extend(self.physiques.iter().copied());
    }

    /// Touche réelle enfoncée : tenue dès l'image suivante, et au moins une image même si
    /// elle est relâchée avant.
    pub fn enfoncer(&mut self, touche: i64) {
        if self.physiques.insert(touche) {
            self.appuyer(touche);
        }
    }

    /// Touche réelle relâchée.
    pub fn relacher(&mut self, touche: i64) {
        self.physiques.remove(&touche);
    }

    /// Simule un appui d'une image (clic : touche 1).
    pub fn appuyer(&mut self, touche: i64) {
        self.simules.push((touche, 0, 1));
    }

    /// Appui d'une image après `delai` images (le pointeur a le temps de survoler).
    pub fn appuyer_apres(&mut self, touche: i64, delai: u32) {
        self.simules.push((touche, delai, 1));
    }

    fn statut(&self, k: i64) -> Option<i64> {
        self.remplacements.get(&k).copied().or(self.tout_remplace)
    }

    pub fn tenue(&self, k: i64) -> bool {
        match self.statut(k) {
            Some(s) => s != 0,
            None => self.tenues.contains(&k),
        }
    }

    pub fn appui(&self, k: i64) -> bool {
        match self.statut(k) {
            Some(s) => s & 32 != 0,
            None => self.tenues.contains(&k) && !self.tenues_avant.contains(&k),
        }
    }

    pub fn relache(&self, k: i64) -> bool {
        match self.statut(k) {
            Some(_) => false,
            None => !self.tenues.contains(&k) && self.tenues_avant.contains(&k),
        }
    }

    pub fn remplacer(&mut self, touche: Option<i64>, statut: i64) {
        match touche {
            Some(k) => {
                self.remplacements.insert(k, statut);
            }
            None => {
                self.remplacements.clear();
                self.tout_remplace = Some(statut);
            }
        }
    }

    /// Touches tout juste appuyées, remplacements compris.
    pub fn appuis(&self) -> Vec<i64> {
        let mut v: BTreeSet<i64> = self.tenues.iter().copied().filter(|&k| self.appui(k)).collect();
        for (&k, &s) in &self.remplacements {
            if s & 32 != 0 {
                v.insert(k);
            }
        }
        v.into_iter().collect()
    }
}

#[cfg(test)]
mod essais {
    use super::*;

    #[test]
    fn appui_et_remplacement() {
        let mut e = Entrees::default();
        e.appuyer(1);
        e.nouvelle_image();
        assert!(e.appui(1) && e.tenue(1));
        e.remplacer(None, 0);
        assert!(!e.appui(1));
        e.remplacer(Some(124), 32);
        assert_eq!(e.appuis(), vec![124]);
        e.nouvelle_image();
        assert!(e.relache(1) && !e.appui(124));
    }
}
