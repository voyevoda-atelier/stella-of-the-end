//! Rendu hors ligne piloté par l'horloge de scène : à chaque image, le son est rendu sur
//! la durée dont le temps de scène a avancé, puis les changements de l'image sont
//! appliqués. Le résultat ne dépend que de la suite des états de scène : deux rendus du
//! même essai donnent les mêmes échantillons.
//!
//! Le temps de scène n'est pas continu : il repart de 0 quand le moteur se réinitialise
//! (retour au titre) et avance d'un milliard de ms par image pendant un saut (`hote`,
//! `Moteur::image`). Un recul ou un bond de plus d'une minute ne rend rien.

use crate::melangeur::{Melangeur, Reglages};
use crate::suivi::Suivi;
use stella_donnees::Vfs;
use stella_scene::Scene;

pub struct HorsLigne {
    pub melangeur: Melangeur,
    pub suivi: Suivi,
    /// PCM stéréo entrelacé rendu depuis la première image.
    pub pcm: Vec<f32>,
    /// Temps de scène de la dernière image, et durée rendue (ms) depuis la première.
    dernier: Option<f64>,
    horloge: f64,
}

/// Plus grand pas de temps rendu tel quel (au-delà : saut ou réinitialisation).
const PAS_MAX_MS: f64 = 60_000.0;

impl HorsLigne {
    pub fn nouveau(frequence: u32) -> HorsLigne {
        HorsLigne { melangeur: Melangeur::nouveau(frequence), suivi: Suivi::nouveau(), pcm: Vec::new(), dernier: None, horloge: 0.0 }
    }

    /// Rend encore `ms` millisecondes (fin d'un essai).
    pub fn prolonger(&mut self, ms: f64) {
        self.horloge += ms.max(0.0);
        self.rendre_jusqua(self.horloge);
    }

    /// Trames rendues jusqu'ici.
    pub fn trames(&self) -> u64 {
        (self.pcm.len() / 2) as u64
    }

    /// Rend jusqu'au temps `temps_ms` de l'horloge du rendu (0 = première image).
    pub fn rendre_jusqua(&mut self, temps_ms: f64) {
        let cible = (temps_ms.max(0.0) * self.melangeur.frequence as f64 / 1000.0).floor() as u64;
        let deja = self.trames();
        if cible > deja {
            let debut = self.pcm.len();
            self.pcm.resize(debut + 2 * (cible - deja) as usize, 0.0);
            self.melangeur.produire(&mut self.pcm[debut..]);
        }
    }

    /// Son d'une vidéo, comme [`crate::Audio::video`] : à pousser avant l'image suivante.
    pub fn video(&mut self, canaux: usize, frequence: u32) -> crate::EntreeAudio {
        let e = crate::EntreeAudio::nouvelle(canaux, frequence);
        self.melangeur.jouer_entree(crate::PISTE_VIDEO, e.clone());
        e
    }

    /// Partie chargée : tout s'arrête, les sons de l'état chargé repartent à l'image suivante.
    pub fn oublier(&mut self) {
        for c in self.suivi.oublier() {
            self.melangeur.appliquer(c);
        }
    }

    /// À appeler après chaque image du moteur (scripts exécutés).
    pub fn image(&mut self, scene: &Scene, reglages: Reglages, vfs: &Vfs) {
        let pas = self.dernier.map(|d| scene.temps - d).unwrap_or(0.0);
        if (0.0..=PAS_MAX_MS).contains(&pas) {
            self.horloge += pas;
        }
        self.dernier = Some(scene.temps);
        self.rendre_jusqua(self.horloge);
        for c in self.suivi.synchroniser(scene, vfs) {
            self.melangeur.appliquer(c);
        }
        self.melangeur.regler(reglages);
    }
}

#[cfg(test)]
mod essais {
    use super::*;

    #[test]
    fn horloge_sans_recul_ni_bond() {
        let dossier = std::env::temp_dir().join(format!("stella-son-vide-{}", std::process::id()));
        std::fs::create_dir_all(&dossier).unwrap();
        let vfs = Vfs::ouvrir(&dossier).unwrap();
        let mut h = HorsLigne::nouveau(48_000);
        let mut scene = Scene::default();
        let mut image = |t: f64, h: &mut HorsLigne| {
            scene.temps = t;
            h.image(&scene, Reglages::default(), &vfs);
            h.trames()
        };
        assert_eq!(image(500.0, &mut h), 0);
        assert_eq!(image(1000.0, &mut h), 24_000);
        // Réinitialisation du moteur : le temps repart de 0, rien n'est rendu.
        assert_eq!(image(0.0, &mut h), 24_000);
        assert_eq!(image(250.0, &mut h), 36_000);
        // Saut : un milliard de ms par image, rien n'est rendu.
        assert_eq!(image(1e9 + 250.0, &mut h), 36_000);
        assert_eq!(image(1e9 + 500.0, &mut h), 48_000);
        let _ = std::fs::remove_dir_all(&dossier);
    }
}
