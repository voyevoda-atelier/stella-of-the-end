//! Couches : identifiants hiérarchiques à points (`1.80.mw.bt` est l'enfant de `1.80.mw`),
//! propriétés gardées telles que les balises les donnent.

use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::collections::BTreeMap;

/// Compare deux composants d'identifiant : les nombres entre eux par valeur, avant les
/// noms, eux comparés comme du texte.
pub fn comparer_composant(a: &str, b: &str) -> Ordering {
    match (a.parse::<f64>(), b.parse::<f64>()) {
        (Ok(x), Ok(y)) => x.partial_cmp(&y).unwrap_or(Ordering::Equal).then_with(|| a.cmp(b)),
        (Ok(_), Err(_)) => Ordering::Less,
        (Err(_), Ok(_)) => Ordering::Greater,
        (Err(_), Err(_)) => a.cmp(b),
    }
}

/// Ordre d'affichage de deux identifiants complets (parcours en profondeur : un parent
/// avant ses enfants, les frères dans l'ordre de leurs composants).
pub fn comparer_ids(a: &str, b: &str) -> Ordering {
    let mut ia = a.split('.');
    let mut ib = b.split('.');
    loop {
        match (ia.next(), ib.next()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(x), Some(y)) => match comparer_composant(x, y) {
                Ordering::Equal => continue,
                o => return o,
            },
        }
    }
}

/// Parent d'un identifiant (`None` pour une couche de premier niveau).
pub fn parent(id: &str) -> Option<&str> {
    id.rfind('.').map(|i| &id[..i])
}

/// `id` est-il `ancetre` ou l'un de ses descendants ?
pub fn est_dans(id: &str, ancetre: &str) -> bool {
    id == ancetre || (id.len() > ancetre.len() && id.starts_with(ancetre) && id.as_bytes()[ancetre.len()] == b'.')
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Couche {
    /// Image (chemin après résolution des chemins magiques), s'il y en a une.
    pub fichier: Option<String>,
    /// Propriétés données par `lyc` et `lyprop` (`left`, `top`, `alpha`, `visible`…).
    pub proprietes: BTreeMap<String, String>,
    /// Créée seulement parce qu'un descendant l'exigeait.
    pub implicite: bool,
}

impl Couche {
    pub fn nombre(&self, cle: &str) -> Option<f64> {
        self.proprietes.get(cle).and_then(|v| v.trim().parse::<f64>().ok())
    }
    pub fn nombre_ou(&self, cle: &str, defaut: f64) -> f64 {
        self.nombre(cle).unwrap_or(defaut)
    }
    pub fn visible(&self) -> bool {
        self.proprietes.get("visible").map(|v| v.trim() != "0").unwrap_or(true)
    }
    /// Valeurs par défaut des propriétés numériques connues.
    pub fn defaut(cle: &str) -> f64 {
        match cle {
            "alpha" => 255.0,
            "xscale" | "yscale" => 100.0,
            "visible" => 1.0,
            _ => 0.0,
        }
    }
}

#[cfg(test)]
mod essais {
    use super::*;

    #[test]
    fn ordre() {
        let mut v = vec!["2", "1.80.mw", "-273", "1", "1.80", "1.9", "zzzz.dw", "1.80.mw.bt", "10"];
        v.sort_by(|a, b| comparer_ids(a, b));
        assert_eq!(v, vec!["-273", "1", "1.9", "1.80", "1.80.mw", "1.80.mw.bt", "2", "10", "zzzz.dw"]);
        assert_eq!(parent("1.80.mw"), Some("1.80"));
        assert!(est_dans("1.80.mw", "1.80") && !est_dans("1.800", "1.80") && est_dans("1", "1"));
    }
}
