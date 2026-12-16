//! Entrée PCM extérieure : le son d'une vidéo (ou de toute source décodée ailleurs) poussé
//! au fil de l'eau dans le mélangeur.
//!
//! Le décodeur (chantier vidéo) pousse des échantillons flottants entrelacés par
//! [`EntreeAudio::pousser`] ; le mélangeur les tire à son rythme, les rééchantillonne et
//! leur applique le volume des vidéos (`s.videovol`, groupe [`crate::Groupe::Video`]). S'il
//! manque des échantillons, il rend du silence sans s'arrêter (la piste reste en place) ;
//! après [`EntreeAudio::fermer`], la piste finit quand le tampon est vide.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

#[derive(Default)]
struct Tampon {
    echantillons: VecDeque<f32>,
    ferme: bool,
    /// Trames manquantes rendues en silence (diagnostic).
    manques: u64,
    /// Trames du flux tirées par le mélangeur (silence de manque non compté) : horloge
    /// du son de la vidéo, pour caler les images.
    tirees: u64,
    /// Retenue ([`EntreeAudio::retenir`]) : le mélangeur rend du silence sans rien
    /// consommer ni compter de manque, jusqu'à [`EntreeAudio::demarrer`].
    retenue: bool,
}

/// Côté producteur et côté mélangeur d'une même entrée (clonable, partagée entre fils).
#[derive(Clone)]
pub struct EntreeAudio {
    pub canaux: usize,
    pub frequence: u32,
    tampon: Arc<Mutex<Tampon>>,
}

impl EntreeAudio {
    pub fn nouvelle(canaux: usize, frequence: u32) -> EntreeAudio {
        EntreeAudio { canaux: canaux.max(1), frequence: frequence.max(1), tampon: Arc::default() }
    }

    /// Ajoute des échantillons entrelacés (`canaux` par trame).
    pub fn pousser(&self, v: &[f32]) {
        if let Ok(mut t) = self.tampon.lock() {
            t.echantillons.extend(v);
        }
    }

    /// Comme [`EntreeAudio::pousser`], pour du PCM 16 bits (converti en flottants).
    pub fn pousser_i16(&self, v: &[i16]) {
        if let Ok(mut t) = self.tampon.lock() {
            t.echantillons.extend(v.iter().map(|&x| x as f32 / 32768.0));
        }
    }

    /// Retient la lecture : ce qui est poussé s'accumule (avance du décodeur), le mélangeur
    /// rend du silence en attendant [`EntreeAudio::demarrer`] (départ du film).
    pub fn retenir(&self) {
        if let Ok(mut t) = self.tampon.lock() {
            t.retenue = true;
        }
    }

    /// Fin de la retenue : la première trame poussée sort au prochain passage du mélangeur.
    pub fn demarrer(&self) {
        if let Ok(mut t) = self.tampon.lock() {
            t.retenue = false;
        }
    }

    /// Plus rien ne viendra : la piste finira quand le tampon sera vide.
    pub fn fermer(&self) {
        if let Ok(mut t) = self.tampon.lock() {
            t.ferme = true;
        }
    }

    /// Trames en attente dans le tampon (pour régler l'avance du décodeur).
    pub fn en_attente(&self) -> usize {
        self.tampon.lock().map(|t| t.echantillons.len() / self.canaux).unwrap_or(0)
    }

    /// Trames rendues en silence faute d'échantillons.
    pub fn manques(&self) -> u64 {
        self.tampon.lock().map(|t| t.manques).unwrap_or(0)
    }

    /// Trames du flux déjà tirées par le mélangeur (instant 0 = premier échantillon
    /// poussé). Divisé par `frequence` : position du son de la vidéo, en secondes, au
    /// dernier passage du mélangeur (latence du périphérique en plus en sortie SDL).
    pub fn tirees(&self) -> u64 {
        self.tampon.lock().map(|t| t.tirees).unwrap_or(0)
    }

    /// Tire jusqu'à `n` trames : ce qui est là, complété de silence tant que l'entrée n'est
    /// pas fermée. 0 : fermée et vide.
    pub(crate) fn tirer(&self, sortie: &mut Vec<f32>, n: usize) -> usize {
        let Ok(mut t) = self.tampon.lock() else { return 0 };
        let c = self.canaux;
        if t.retenue {
            sortie.extend(std::iter::repeat_n(0.0, n * c));
            return n;
        }
        let dispo = (t.echantillons.len() / c).min(n);
        sortie.extend(t.echantillons.drain(..dispo * c));
        t.tirees += dispo as u64;
        if dispo == n || t.ferme {
            return dispo;
        }
        t.manques += (n - dispo) as u64;
        sortie.extend(std::iter::repeat_n(0.0, (n - dispo) * c));
        n
    }
}

#[cfg(test)]
mod essais {
    use super::*;

    #[test]
    fn i16_et_trames_tirees() {
        let e = EntreeAudio::nouvelle(2, 48_000);
        e.pousser_i16(&[16384, -32768, 0, 0]);
        let mut v = Vec::new();
        assert_eq!(e.tirer(&mut v, 3), 3);
        assert_eq!(&v[..4], &[0.5, -1.0, 0.0, 0.0]);
        assert_eq!(e.tirees(), 2);
        assert_eq!(e.manques(), 1);
    }

    #[test]
    fn retenue_sans_consommer_ni_manquer() {
        let e = EntreeAudio::nouvelle(1, 48_000);
        e.retenir();
        e.pousser(&[0.25, 0.5]);
        let mut v = Vec::new();
        assert_eq!(e.tirer(&mut v, 4), 4);
        assert_eq!(v, [0.0; 4]);
        assert_eq!((e.en_attente(), e.tirees(), e.manques()), (2, 0, 0));
        e.demarrer();
        v.clear();
        assert_eq!(e.tirer(&mut v, 2), 2);
        assert_eq!(v, [0.25, 0.5]);
    }
}
