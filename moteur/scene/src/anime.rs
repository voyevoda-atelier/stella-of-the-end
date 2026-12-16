//! `[anime]` : animation image par image d'une couche (classe `artemis::CAnimationLayer`
//! de l'exécutable), indépendante du rendu.
//!
//! Établi dans l'exécutable (constructeur et méthodes
//! d'ajout, de boucle et d'avance) :
//! - les images sont rangées dans une table **triée par instant** (ms depuis le début) ;
//!   `mode="add" time=t` y range l'image à `t` ; `mode="end" time=t` y range un **marqueur
//!   de fin** à `t`, qui **remplace** une image posée au même instant ;
//! - l'horloge part au **premier pas** (première image dessinée), pas à la balise ;
//! - à chaque pas, on avance tant que `maintenant − début ≥ instant de l'entrée suivante` :
//!   une image devient l'image courante ; le marqueur de fin relance au début si la boucle
//!   le permet (`début += instant de fin`, sans dérive), sinon l'animation s'arrête sur sa
//!   dernière image ;
//! - `loop` vaut −1 par défaut (sans fin) ; `loop=n` (n > 0) = n tours **en plus** ;
//!   `loop=0` = un seul passage.
//!
//! Déduit, non lu : l'image de `mode="init"` est à l'instant 0 ; un ajout ou une fin à
//! `time=0` est sans effet.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Une image : fichier (s'il change) et découpe `x,y,l,h` telle que la balise la donne.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Cadre {
    pub fichier: Option<String>,
    pub clip: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Anime {
    /// Instant (ms) → image, ou `None` pour le marqueur de fin.
    pub entrees: BTreeMap<u32, Option<Cadre>>,
    /// Tours restants : −1 sans fin.
    pub boucle: i64,
    /// Heure (ms de scène) du début du tour en cours ; `None` avant le premier pas.
    pub debut: Option<f64>,
    /// Instant, dans la table, de l'image affichée.
    pub courante: u32,
}

impl Anime {
    /// `[anime mode="init" file clip loop]`.
    pub fn init(cadre: Cadre, boucle: Option<i64>) -> Anime {
        let mut entrees = BTreeMap::new();
        entrees.insert(0, Some(cadre));
        Anime { entrees, boucle: boucle.unwrap_or(-1), debut: None, courante: 0 }
    }

    /// `[anime mode="add" file clip time]`.
    pub fn ajouter(&mut self, cadre: Cadre, temps: u32) {
        if temps != 0 {
            self.entrees.insert(temps, Some(cadre));
        }
    }

    /// `[anime mode="end" time]`.
    pub fn fin(&mut self, temps: u32) {
        if temps != 0 {
            self.entrees.insert(temps, None);
        }
    }

    /// Image affichée.
    pub fn image(&self) -> Option<&Cadre> {
        self.entrees.get(&self.courante).and_then(|c| c.as_ref())
    }

    /// Avance l'animation à l'heure `maintenant` (ms). Rend `true` si l'image a changé.
    pub fn avancer(&mut self, maintenant: f64) -> bool {
        let debut = *self.debut.get_or_insert(maintenant);
        let mut debut = debut;
        let mut change = false;
        // Borne de sécurité : une table sans image après 0 avec une fin à 1 ms rattraperait
        // un long arrêt en autant de tours ; on saute alors directement à la bonne phase.
        if let Some((&fin, None)) = self.entrees.iter().next_back()
            && self.boucle < 0
            && maintenant - debut > 2.0 * fin as f64
        {
            let tours = ((maintenant - debut) / fin as f64).floor() - 1.0;
            debut += tours * fin as f64;
            self.debut = Some(debut);
        }
        loop {
            let suivante = self.entrees.range(self.courante + 1..).next().map(|(t, c)| (*t, c.is_none()));
            let Some((t, est_fin)) = suivante else { return change };
            if maintenant - debut < t as f64 {
                return change;
            }
            if est_fin {
                if self.boucle == 0 {
                    return change;
                }
                if self.boucle > 0 {
                    self.boucle -= 1;
                }
                debut += t as f64;
                self.debut = Some(debut);
                change |= self.courante != 0;
                self.courante = 0;
            } else {
                self.courante = t;
                change = true;
            }
        }
    }
}

#[cfg(test)]
mod essais {
    use super::*;

    /// Icône d'attente telle que le jeu la déclare : `init` (découpe 0), 46 `add`
    /// (découpe i à i × 50 ms), `end` à 2300 ms ; planche de 1200 px, images de 26 px.
    fn icone(boucle: Option<i64>) -> Anime {
        let cadre = |i: u32| Cadre { fichier: None, clip: format!("{},0,26,24", i * 26) };
        let mut a = Anime::init(cadre(0), boucle);
        for i in 1..=46 {
            a.ajouter(cadre(i), i * 50);
        }
        a.fin(46 * 50);
        a
    }

    fn numero(a: &Anime) -> u32 {
        a.image().unwrap().clip.split(',').next().unwrap().parse::<u32>().unwrap() / 26
    }

    #[test]
    fn icone_d_attente() {
        let mut a = icone(None);
        let t0 = 10_000.0;
        a.avancer(t0);
        assert_eq!(numero(&a), 0);
        a.avancer(t0 + 49.0);
        assert_eq!(numero(&a), 0);
        assert!(a.avancer(t0 + 50.0));
        assert_eq!(numero(&a), 1);
        a.avancer(t0 + 2299.0);
        assert_eq!(numero(&a), 45);
        // L'image 46 (x = 1196, hors de la planche de 1200 px) est remplacée par la fin :
        // jamais affichée ; le cycle dure 2300 ms et reprend sur l'image 0.
        a.avancer(t0 + 2300.0);
        assert_eq!(numero(&a), 0);
        a.avancer(t0 + 2350.0);
        assert_eq!(numero(&a), 1);
        // Un long arrêt : rattrapage sans dérive (10 cycles plus tard, même phase).
        a.avancer(t0 + 2350.0 + 23_000.0);
        assert_eq!(numero(&a), 1);
        a.avancer(t0 + 2300.0 * 12.0 + 125.0);
        assert_eq!(numero(&a), 2);
        // Très long arrêt (une heure) : saut direct, même phase.
        a.avancer(t0 + 2300.0 * 1600.0 + 1010.0);
        assert_eq!(numero(&a), 20);
    }

    #[test]
    fn nombre_de_tours() {
        // loop=0 : un passage, arrêt sur la dernière image.
        let mut a = icone(Some(0));
        a.avancer(0.0);
        a.avancer(5000.0);
        assert_eq!(numero(&a), 45);
        // loop=1 : un tour en plus.
        let mut a = icone(Some(1));
        a.avancer(0.0);
        a.avancer(2300.0 + 100.0);
        assert_eq!(numero(&a), 2);
        a.avancer(2.0 * 2300.0 + 100.0);
        assert_eq!(numero(&a), 45);
        assert_eq!(a.boucle, 0);
    }

    #[test]
    fn horloge_au_premier_pas() {
        let mut a = icone(None);
        a.avancer(1_000_000.0);
        a.avancer(1_000_060.0);
        assert_eq!(numero(&a), 1);
    }

    #[test]
    fn sans_fin_declaree() {
        // Sans `end`, l'animation s'arrête sur sa dernière image.
        let mut a = Anime::init(Cadre { fichier: None, clip: "0,0,1,1".into() }, None);
        a.ajouter(Cadre { fichier: Some("b".into()), clip: "1,0,1,1".into() }, 100);
        a.avancer(0.0);
        a.avancer(10_000.0);
        assert_eq!(a.image().unwrap().fichier.as_deref(), Some("b"));
    }

    #[test]
    fn serialisation() {
        let mut a = icone(None);
        a.avancer(5.0);
        a.avancer(120.0);
        let j = serde_json::to_string(&a).unwrap();
        let b: Anime = serde_json::from_str(&j).unwrap();
        assert_eq!(a, b);
    }
}
