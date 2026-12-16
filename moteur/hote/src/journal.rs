//! Journal de l'hôte. Deux usages :
//!
//! - les **manques** : chaque balise, méthode de `e`, variable système ou paramètre non
//!   pris en charge est consigné une fois (avec le nombre total d'occurrences à la fin),
//!   jamais ignoré en silence ;
//! - la **trace** : couches, textes, sons et vidéos demandés, pour le mode sans fenêtre.

use std::collections::BTreeMap;
use std::io::Write;

#[derive(Default)]
pub struct Journal {
    /// (catégorie, nom) → (première circonstance, nombre).
    pub manques: BTreeMap<(String, String), (String, u64)>,
    /// Lignes de trace, écrites au fil de l'eau si une sortie est donnée.
    pub trace: Vec<String>,
    pub sortie: Option<Box<dyn Write>>,
    /// Écrire aussi les manques sur la sortie d'erreur à leur première apparition.
    pub bavard: bool,
    /// Garder la trace en mémoire (essais).
    pub garder: bool,
}

impl Journal {
    pub fn manque(&mut self, categorie: &str, nom: &str, circonstance: impl FnOnce() -> String) {
        let cle = (categorie.to_string(), nom.to_string());
        if let Some(e) = self.manques.get_mut(&cle) {
            e.1 += 1;
            return;
        }
        let c = circonstance();
        if self.bavard {
            eprintln!("[manque] {categorie} {nom} : {c}");
        }
        self.tracer(format!("MANQUE {categorie} {nom} : {c}"));
        self.manques.insert(cle, (c, 1));
    }

    pub fn tracer(&mut self, ligne: String) {
        if let Some(s) = self.sortie.as_mut() {
            let _ = writeln!(s, "{ligne}");
        }
        if self.garder {
            self.trace.push(ligne);
        }
    }

    /// Bilan des manques, une ligne par élément.
    pub fn bilan(&self) -> String {
        let mut o = String::new();
        for ((c, n), (circ, k)) in &self.manques {
            o.push_str(&format!("{c}\t{n}\t{k}\t{circ}\n"));
        }
        o
    }
}
