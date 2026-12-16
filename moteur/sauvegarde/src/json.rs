//! Vue JSON des arbres (outil de contrôle et comparaison avec le prototype Python).
//! Les chaînes sont décodées en latin-1, comme dans le prototype.

use crate::archive::{Objet, Valeur};
use crate::pluto::Pluto;

pub fn chaine(b: &[u8]) -> String {
    let mut o = String::from("\"");
    for &c in b {
        match c {
            b'"' => o.push_str("\\\""),
            b'\\' => o.push_str("\\\\"),
            0x20..=0x7e => o.push(c as char),
            _ => o.push_str(&format!("\\u{:04x}", c)),
        }
    }
    o.push('"');
    o
}

fn nombre(n: f64) -> String {
    if n.is_finite() { format!("{n:?}") } else { "null".into() }
}

pub fn valeur(v: &Valeur) -> String {
    match v {
        Valeur::U8(x) => x.to_string(),
        Valeur::U32(x) => x.to_string(),
        Valeur::I32(x) => x.to_string(),
        Valeur::Chaine(b) => chaine(b),
        Valeur::Objet(o) => objet(o),
        Valeur::Liste(xs) | Valeur::Tuple(xs) => format!("[{}]", xs.iter().map(valeur).collect::<Vec<_>>().join(",")),
    }
}

pub fn objet(o: &Objet) -> String {
    let champs: Vec<String> = o.champs.iter().map(|(c, v)| format!("[{c},{}]", valeur(v))).collect();
    format!("{{\"type\":{},\"champs\":[{}]}}", chaine(o.genre.as_bytes()), champs.join(","))
}

/// Même forme que `pluto.py` : ["nil"], ["ref", n], ["def", n, [genre, v]], ["table", n, meta, paires].
pub fn pluto(v: &Pluto) -> String {
    match v {
        Pluto::Nil => "[\"nil\"]".into(),
        Pluto::Renvoi(r) => format!("[\"ref\",{r}]"),
        Pluto::Booleen(r, b) => format!("[\"def\",{r},[\"bool\",{b}]]"),
        Pluto::Nombre(r, n) => format!("[\"def\",{r},[\"num\",{}]]", nombre(*n)),
        Pluto::Chaine(r, s) => format!("[\"def\",{r},[\"str\",{}]]", chaine(s)),
        Pluto::Table { reference, meta, paires } => {
            let p: Vec<String> = paires.iter().map(|(k, x)| format!("[{},{}]", pluto(k), pluto(x))).collect();
            format!("[\"table\",{reference},{},[{}]]", pluto(meta), p.join(","))
        }
    }
}
