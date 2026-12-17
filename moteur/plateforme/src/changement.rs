//! Faut-il redessiner ? Rien n'est rendu quand la scène n'a pas bougé depuis la dernière
//! image (attente d'un clic, texte entièrement écrit) : le GPU et l'écran restent au repos.

use std::collections::BTreeMap;
use stella_scene::{Couche, Message, Scene};

#[derive(Default)]
pub struct Suivi {
    couches: Option<BTreeMap<String, Couche>>,
    messages: Option<BTreeMap<String, Message>>,
    version: u64,
}

/// La scène s'anime toute seule : transition, tweens, vidéos, animations, texte qui
/// s'écrit.
pub fn animee(s: &Scene) -> bool {
    s.transition.is_some()
        || !s.tweens.is_empty()
        || s.video.is_some()
        || !s.videos.is_empty()
        || !s.sortantes.videos.is_empty()
        || !s.animes.is_empty()
        || s.messages.values().any(|m| !m.glyphes.is_empty() && m.fin() > s.temps)
}

impl Suivi {
    /// Vrai si l'image de `s` diffère de la dernière image rendue (et la retient).
    pub fn a_change(&mut self, s: &Scene) -> bool {
        let mut change = animee(s) || self.version != s.version;
        if self.couches.as_ref() != Some(&s.couches) {
            self.couches = Some(s.couches.clone());
            change = true;
        }
        if self.messages.as_ref() != Some(&s.messages) {
            self.messages = Some(s.messages.clone());
            change = true;
        }
        self.version = s.version;
        change
    }

    /// Oublie la dernière image (surface refaite, retour au premier plan).
    pub fn oublier(&mut self) {
        self.couches = None;
        self.messages = None;
    }
}
