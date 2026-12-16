//! Son du moteur Artemis réécrit : joue ce que l'état de scène demande (`Scene::sons`).
//!
//! - [`decodage`] : Ogg Vorbis (lewton), en flux ou en mémoire, à la longueur exacte ;
//! - [`melangeur`] : voix, gains, fondus, panoramique, boucles (`X_a` puis `X_b` en
//!   boucle), rééchantillonnage ; rend du PCM stéréo flottant ;
//! - [`courbe`] : courbes de volume et de panoramique d'Artemis (un seul endroit) ;
//! - [`suivi`] : traduit les changements de `scene.sons` en commandes du mélangeur ;
//! - [`horsligne`] : rendu WAV piloté par l'horloge de scène (essais reproductibles) ;
//! - `sortie_sdl` (option `sdl`) : sortie SDL3 en temps réel.
//!
//! Branchement dans l'application : [`Audio`].
//!
//! ```text
//! let mut audio = Audio::sdl()?;                    // Android, Mac ; Audio::sdl_factice() en essai
//! // à chaque image, après m.image(dt) :
//! {
//!     let e = m.etat.borrow();
//!     let r = Reglages::depuis(|n| e.vars.lire(n).map(String::from), audio.suivi.canaux());
//!     audio.image(&e.scene, r, &e.vfs);
//! }
//! // passage en arrière-plan / retour : audio.pause() / audio.reprendre()
//! // chargement d'une sauvegarde : audio.oublier() (les sons de la scène chargée repartent)
//! ```
//!
//! Les balises de son sont traduites en état de scène par l'hôte (`hote/src/sons.rs`) ;
//! la fin d'un son sans boucle est signalée par la scène (`Son::duree`, longueur exacte
//! `X_a` + `X_b`), pas par ce module.

pub mod courbe;
pub mod decodage;
pub mod entree;
pub mod horsligne;
pub mod melangeur;
#[cfg(feature = "sdl")]
pub mod sortie_sdl;
pub mod suivi;
pub mod wav;

pub use entree::EntreeAudio;
pub use horsligne::HorsLigne;
pub use melangeur::{Commande, Groupe, Melangeur, Reglages, FREQUENCE};
pub use suivi::Suivi;

use stella_donnees::Vfs;
use stella_scene::Scene;
use std::sync::{Arc, Mutex};

/// Piste du son des vidéos dans le mélangeur.
pub const PISTE_VIDEO: &str = "video";

/// Son en temps réel : suivi de la scène dans le fil principal, mélangeur partagé avec le
/// fil audio.
pub struct Audio {
    pub suivi: Suivi,
    melangeur: Arc<Mutex<Melangeur>>,
    #[cfg(feature = "sdl")]
    sortie: Option<sortie_sdl::SortieSdl>,
    /// Sortie ouverte par le pilote factice (une réouverture le garde).
    #[cfg(feature = "sdl")]
    factice: bool,
    en_pause: bool,
}

impl Audio {
    /// Mélangeur sans périphérique (essais ; le PCM se tire par [`Audio::melangeur`]).
    pub fn sans_sortie(frequence: u32) -> Audio {
        Audio {
            suivi: Suivi::nouveau(),
            melangeur: Arc::new(Mutex::new(Melangeur::nouveau(frequence))),
            #[cfg(feature = "sdl")]
            sortie: None,
            #[cfg(feature = "sdl")]
            factice: false,
            en_pause: false,
        }
    }

    /// Sortie SDL3 par défaut.
    #[cfg(feature = "sdl")]
    pub fn sdl() -> Result<Audio, String> {
        let mut a = Audio::sans_sortie(FREQUENCE);
        a.sortie = Some(sortie_sdl::SortieSdl::ouvrir(a.melangeur.clone())?);
        Ok(a)
    }

    /// Sortie SDL3 par le pilote factice (rien n'est joué).
    #[cfg(feature = "sdl")]
    pub fn sdl_factice() -> Result<Audio, String> {
        let mut a = Audio::sans_sortie(FREQUENCE);
        a.sortie = Some(sortie_sdl::SortieSdl::ouvrir_factice(a.melangeur.clone())?);
        a.factice = true;
        Ok(a)
    }

    /// Périphérique logique de la sortie SDL (0 : aucun).
    #[cfg(feature = "sdl")]
    pub fn peripherique(&self) -> u32 {
        self.sortie.as_ref().map(|s| s.peripherique()).unwrap_or(0)
    }

    /// Un périphérique a disparu (`SDL_EVENT_AUDIO_DEVICE_REMOVED`, casque débranché…). Si
    /// c'est le nôtre, la sortie est rouverte sur le périphérique par défaut ; si rien ne
    /// s'ouvre, le jeu continue sans son. Vrai si la sortie a été rouverte.
    #[cfg(feature = "sdl")]
    pub fn peripherique_retire(&mut self, id: u32) -> bool {
        let lie = self.peripherique();
        if self.sortie.is_none() || (lie != 0 && lie != id) {
            return false;
        }
        self.sortie = None;
        let r = if self.factice {
            sortie_sdl::SortieSdl::ouvrir_factice(self.melangeur.clone())
        } else {
            sortie_sdl::SortieSdl::ouvrir(self.melangeur.clone())
        };
        match r {
            Ok(s) => {
                if self.en_pause {
                    s.pause();
                }
                self.sortie = Some(s);
                true
            }
            Err(_) => false,
        }
    }

    pub fn melangeur(&self) -> Arc<Mutex<Melangeur>> {
        self.melangeur.clone()
    }

    /// À appeler après chaque image du moteur. Les fichiers sont lus et décodés ici, hors
    /// du verrou ; le fil audio n'est bloqué que le temps d'appliquer les commandes.
    pub fn image(&mut self, scene: &Scene, reglages: Reglages, vfs: &Vfs) {
        let cmds = self.suivi.synchroniser(scene, vfs);
        if let Ok(mut m) = self.melangeur.lock() {
            for c in cmds {
                m.appliquer(c);
            }
            if m.reglages != reglages {
                m.regler(reglages);
            }
        }
    }

    /// Application en arrière-plan : plus rien n'avance (ni le périphérique, ni le mélangeur).
    pub fn pause(&mut self) {
        self.en_pause = true;
        #[cfg(feature = "sdl")]
        if let Some(s) = &self.sortie {
            s.pause();
        }
        if let Ok(mut m) = self.melangeur.lock() {
            m.pause(true);
        }
    }

    pub fn reprendre(&mut self) {
        self.en_pause = false;
        if let Ok(mut m) = self.melangeur.lock() {
            m.pause(false);
        }
        #[cfg(feature = "sdl")]
        if let Some(s) = &self.sortie {
            s.reprendre();
        }
    }

    /// Son d'une vidéo : le décodeur pousse le PCM dans l'entrée rendue, joué au volume
    /// `s.videovol` sur la piste `video` (une seule à la fois ; la précédente est coupée).
    pub fn video(&mut self, canaux: usize, frequence: u32) -> EntreeAudio {
        let e = EntreeAudio::nouvelle(canaux, frequence);
        if let Ok(mut m) = self.melangeur.lock() {
            m.jouer_entree(PISTE_VIDEO, e.clone());
        }
        e
    }

    /// Fin ou arrêt d'une vidéo : sa piste est coupée net.
    pub fn arreter_video(&mut self) {
        if let Ok(mut m) = self.melangeur.lock() {
            m.appliquer(Commande::Arreter { piste: PISTE_VIDEO.into(), duree_ms: 0.0 });
        }
    }

    /// Chargement d'une sauvegarde : tout s'arrête, les sons de la scène chargée repartiront
    /// à l'image suivante.
    pub fn oublier(&mut self) {
        let cmds = self.suivi.oublier();
        if let Ok(mut m) = self.melangeur.lock() {
            for c in cmds {
                m.appliquer(c);
            }
        }
    }
}
