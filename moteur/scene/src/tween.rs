//! Animations de propriétés (`lytween`), regroupables en suites (`tweenset`).

use serde::{Deserialize, Serialize};

/// Courbe d'accélération ; les noms suivent ceux des scripts (`easeout_quad`, `none`…).
pub fn courbe(nom: &str, t: f64) -> Option<f64> {
    let t = t.clamp(0.0, 1.0);
    if nom.is_empty() || nom == "none" || nom == "linear" {
        return Some(t);
    }
    let (sens, forme) = nom.strip_prefix("ease")?.split_once('_')?;
    let f_in = |t: f64| -> Option<f64> {
        Some(match forme {
            "quad" => t * t,
            "cubic" => t * t * t,
            "quart" => t.powi(4),
            "quint" => t.powi(5),
            "sine" => 1.0 - (t * std::f64::consts::FRAC_PI_2).cos(),
            "expo" => {
                if t == 0.0 {
                    0.0
                } else {
                    2f64.powf(10.0 * (t - 1.0))
                }
            }
            "circ" => 1.0 - (1.0 - t * t).max(0.0).sqrt(),
            "back" => {
                let s = 1.70158;
                t * t * ((s + 1.0) * t - s)
            }
            _ => return None,
        })
    };
    match sens {
        "in" => f_in(t),
        "out" => Some(1.0 - f_in(1.0 - t)?),
        "inout" => {
            if t < 0.5 {
                Some(f_in(2.0 * t)? / 2.0)
            } else {
                Some(1.0 - f_in(2.0 * (1.0 - t))? / 2.0)
            }
        }
        _ => None,
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Tween {
    pub couche: String,
    pub propriete: String,
    pub de: f64,
    pub vers: f64,
    /// Durée en millisecondes.
    pub duree: f64,
    pub delai: f64,
    pub courbe: String,
    /// Passages en plus du premier (`loop`/`repeat`, ou `yoyo` s'ils manquent) : `n`
    /// donne `n + 1` passages ; -1 pour toujours. Relu dans l'exécutable (Rev.3137).
    pub boucle: i64,
    /// Aller-retour : un passage sur deux va de `vers` à `de` (`yoyo=n`, n trajets en plus).
    pub yoyo: bool,
    /// Supprimer la couche à la fin (`delete="1"`).
    pub supprimer: bool,
    /// Balise à exécuter à la fin (`handler="calllua" function=…`), paramètres bruts.
    pub fin: Option<Vec<(String, String)>>,
    /// Temps écoulé depuis le départ.
    pub ecoule: f64,
    /// Suite (`tweenset`) dont il fait partie et rang dans la suite.
    pub suite: Option<(u64, usize)>,
    /// `loopdelay` (ms) : attente entre deux trajets ; pendant ce temps la propriété vaut le
    /// départ du trajet suivant.
    #[serde(default)]
    pub pause: f64,
}

impl Tween {
    /// Valeur au temps écoulé : `de` pendant le délai (et au départ).
    pub fn valeur(&self) -> Option<f64> {
        let t = self.ecoule - self.delai;
        if t < 0.0 {
            return Some(self.de);
        }
        Some(self.valeur_a(t))
    }

    fn valeur_a(&self, t: f64) -> f64 {
        let periode = self.duree + self.pause;
        let (passe, mut u) = if periode <= 0.0 {
            (self.boucle.max(0), 1.0)
        } else {
            let p = (t / periode).floor() as i64;
            let dans = t - p as f64 * periode;
            if self.boucle >= 0 && p > self.boucle {
                (self.boucle, 1.0)
            } else if dans >= self.duree {
                // Entre deux trajets : départ du suivant (fin du dernier s'il n'y en a plus).
                if self.boucle >= 0 && p >= self.boucle { (p, 1.0) } else { (p + 1, 0.0) }
            } else {
                (p, dans / self.duree)
            }
        };
        if self.yoyo && passe % 2 == 1 {
            u = 1.0 - u;
        }
        let k = courbe(&self.courbe, u).unwrap_or(u);
        self.de + (self.vers - self.de) * k
    }

    pub fn valeur_finale(&self) -> f64 {
        if self.yoyo && self.boucle > 0 && self.boucle % 2 == 1 { self.de } else { self.vers }
    }

    pub fn fini(&self) -> bool {
        if self.boucle < 0 {
            return false;
        }
        self.ecoule - self.delai >= self.duree * (self.boucle + 1) as f64 + self.pause * self.boucle as f64
    }
}

#[cfg(test)]
mod essais {
    use super::*;

    #[test]
    fn courbes() {
        for n in ["none", "easein_quad", "easeout_quad", "easeinout_cubic", "easeout_sine", "easeinout_back"] {
            assert!((courbe(n, 0.0).unwrap()).abs() < 1e-9, "{n}");
            assert!((courbe(n, 1.0).unwrap() - 1.0).abs() < 1e-9, "{n}");
        }
        assert!(courbe("easeout_quad", 0.5).unwrap() > 0.5);
        assert!(courbe("bizarre", 0.5).is_none());
    }

    #[test]
    fn tween_simple() {
        let mut t = Tween {
            couche: "1".into(),
            propriete: "alpha".into(),
            de: 0.0,
            vers: 255.0,
            duree: 100.0,
            delai: 50.0,
            courbe: "none".into(),
            boucle: 0,
            yoyo: false,
            supprimer: false,
            fin: None,
            ecoule: 0.0,
            suite: None,
            pause: 0.0,
        };
        assert_eq!(t.valeur(), Some(0.0), "`from` pendant le délai");
        t.ecoule = 100.0;
        assert_eq!(t.valeur(), Some(127.5));
        t.ecoule = 200.0;
        assert_eq!(t.valeur(), Some(255.0));
        assert!(t.fini());
    }

    /// Point 7 de la relecture : `loop=n` et `yoyo=n` = n passages en plus.
    #[test]
    fn passages_en_plus() {
        let base = Tween {
            couche: "1".into(),
            propriete: "left".into(),
            de: 0.0,
            vers: 100.0,
            duree: 100.0,
            delai: 0.0,
            courbe: "none".into(),
            boucle: 1,
            yoyo: false,
            supprimer: false,
            fin: None,
            ecoule: 0.0,
            suite: None,
            pause: 0.0,
        };
        let mut t = base.clone();
        t.ecoule = 150.0;
        assert_eq!(t.valeur(), Some(50.0), "deuxième passage");
        assert!(!t.fini());
        t.ecoule = 200.0;
        assert!(t.fini(), "loop=1 : deux passages");
        assert_eq!(t.valeur(), Some(100.0));
        let mut y = Tween { yoyo: true, ..base.clone() };
        y.ecoule = 150.0;
        assert_eq!(y.valeur(), Some(50.0));
        y.ecoule = 200.0;
        assert!(y.fini());
        assert_eq!(y.valeur(), Some(0.0), "yoyo=1 : aller puis retour, fin sur from");
        assert_eq!(y.valeur_finale(), 0.0);
        let y2 = Tween { yoyo: true, boucle: 2, ..base.clone() };
        assert_eq!(y2.valeur_finale(), 100.0, "yoyo=2 : fin sur to");
        let inf = Tween { boucle: -1, ecoule: 1e9, ..base };
        assert!(!inf.fini());
    }

    #[test]
    fn pause_entre_trajets() {
        let base = Tween {
            couche: "1".into(),
            propriete: "alpha".into(),
            de: 0.0,
            vers: 10.0,
            duree: 100.0,
            delai: 0.0,
            courbe: "none".into(),
            boucle: 1,
            yoyo: false,
            supprimer: false,
            fin: None,
            ecoule: 0.0,
            suite: None,
            pause: 50.0,
        };
        let a = |t: f64| Tween { ecoule: t, ..base.clone() };
        assert_eq!(a(50.0).valeur(), Some(5.0));
        assert_eq!(a(120.0).valeur(), Some(0.0), "entre deux trajets : départ du suivant");
        assert_eq!(a(200.0).valeur(), Some(5.0));
        assert!(!a(249.0).fini() && a(250.0).fini());
        let y = |t: f64| Tween { ecoule: t, yoyo: true, ..base.clone() };
        assert_eq!(y(120.0).valeur(), Some(10.0), "yoyo : le retour part de l'arrivée");
        assert_eq!(y(200.0).valeur(), Some(5.0));
    }
}
