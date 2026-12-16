//! Ce qu'il faudra rejouer au chargement d'une partie, tenu à jour balise après balise,
//! comme le fait l'original : pour chaque couche, les balises qui l'ont faite (`lyc`, un
//! `lyprop` qui cumule les propriétés posées, `lyevent`, `anime`) ; pour chaque couche de
//! message, les balises de texte (`font`, `fontinit`, `indent`, `wordparts`, `prohibit`,
//! `print`, `rt`) ; la musique ; les sons en boucle ; les balises de gestionnaires.
//!
//! L'hôte appelle [`Enregistreur::noter`] pour chaque balise native exécutée, avant de
//! l'exécuter, avec la couche de message courante.

use stella_donnees::Balise;
use std::collections::BTreeMap;

/// Vrai si `id` est `ancetre` ou l'une de ses descendantes (`1.0` contient `1.0.bg`).
pub fn est_dans(id: &str, ancetre: &str) -> bool {
    id == ancetre || (id.len() > ancetre.len() && id.starts_with(ancetre) && id.as_bytes()[ancetre.len()] == b'.')
}

/// Balises de gestionnaires gardées dans un champ de la partie (champ → nom de balise).
pub const GESTIONNAIRES_BALISES: &[(u32, &str)] = &[(44, "setoncontrolskipin"), (45, "setoncontrolskipout")];

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Enregistreur {
    /// Couche → balises (champ 26).
    pub couches: BTreeMap<String, Vec<Balise>>,
    /// Couche de message → balises de texte (champ 24).
    pub textes: BTreeMap<String, Vec<Balise>>,
    /// Couches de message connues (champ 64, écrit trié comme l'original).
    pub couches_message: Vec<String>,
    /// Musique en cours (champs 28, 29).
    pub musique: Option<Balise>,
    /// Sons en boucle, par canal (champ 53).
    pub canaux: BTreeMap<String, Balise>,
    /// Boutons de fenêtre (champ 83).
    pub boutons_fenetre: BTreeMap<u32, Balise>,
    /// Autres balises de gestionnaires, par champ (voir [`GESTIONNAIRES_BALISES`]).
    pub gestionnaires: BTreeMap<u32, Balise>,
    /// Script d'appui droit (`[rclick file=…]`, champ 51).
    pub rclick: Option<String>,
}

fn sans(b: &Balise, cles: &[&str]) -> Vec<(String, String)> {
    b.params.iter().filter(|(k, _)| !cles.contains(&k.as_str())).cloned().collect()
}

impl Enregistreur {
    pub fn noter(&mut self, b: &Balise, message_courant: &str) {
        let id = b.param("id").unwrap_or("").to_string();
        match b.nom.as_str() {
            "lyc" if !id.is_empty() => {
                self.couches.insert(id, vec![b.clone()]);
            }
            "lyprop" if !id.is_empty() => {
                let l = self.couches.entry(id.clone()).or_default();
                match l.iter_mut().find(|x| x.nom == "lyprop") {
                    Some(p) => {
                        for (k, v) in &b.params {
                            match p.params.iter_mut().find(|(k2, _)| k2 == k) {
                                Some(x) => x.1 = v.clone(),
                                None => p.params.push((k.clone(), v.clone())),
                            }
                        }
                        p.params.sort();
                    }
                    None => l.push(b.clone()),
                }
            }
            "lyevent" if !id.is_empty() => {
                let ty = b.param("type").unwrap_or("click").to_string();
                match b.param("mode").unwrap_or("init") {
                    "init" => {
                        let l = self.couches.entry(id).or_default();
                        l.retain(|x| !(x.nom == "lyevent" && x.param("type").unwrap_or("click") == ty));
                        l.push(b.clone());
                    }
                    "delete" | "del" => {
                        if let Some(l) = self.couches.get_mut(&id) {
                            l.retain(|x| !(x.nom == "lyevent" && x.param("type").unwrap_or("click") == ty));
                        }
                    }
                    _ => {
                        // enable / disable : rejoués tels quels sur la couche visée.
                        self.couches.entry(id).or_default().push(b.clone());
                    }
                }
            }
            "anime" if !id.is_empty() => {
                let l = self.couches.entry(id).or_default();
                if b.param("mode") == Some("init") {
                    l.retain(|x| x.nom != "anime");
                }
                l.push(b.clone());
            }
            "lydel" if !id.is_empty() => {
                // Les couches de message supprimées restent connues, vides (comme l'original).
                self.couches.retain(|k, _| !est_dans(k, &id));
                for (k, l) in self.textes.iter_mut() {
                    if est_dans(k, &id) {
                        l.clear();
                    }
                }
            }
            "chgmsg" if !id.is_empty() => {
                if !self.couches_message.contains(&id) {
                    self.couches_message.push(id.clone());
                }
                self.textes.entry(id).or_default();
            }
            "font" | "/font" | "fontinit" | "indent" | "wordparts" | "prohibit" | "print" | "rt" => {
                let l = self.textes.entry(message_courant.to_string()).or_default();
                if b.nom == "fontinit" {
                    l.retain(|x| !matches!(x.nom.as_str(), "font" | "/font" | "fontinit"));
                }
                l.push(b.clone());
            }
            "rp" => {
                if let Some(l) = self.textes.get_mut(message_courant) {
                    l.retain(|x| !matches!(x.nom.as_str(), "print" | "rt"));
                }
            }
            "splay" | "sxfade" => {
                let mut m = b.clone();
                m.nom = "splay".into();
                self.musique = Some(m);
            }
            "sstop" => self.musique = None,
            "seplay" => {
                let c = b.param("id").unwrap_or("0").to_string();
                if b.param("loop").is_some_and(|v| v.trim() != "0" && !v.trim().is_empty()) {
                    self.canaux.insert(c, b.clone());
                } else {
                    self.canaux.remove(&c);
                }
            }
            "sestop" => {
                self.canaux.remove(b.param("id").unwrap_or("0"));
            }
            "setonwindowbutton" => {
                let k = b.param("button").and_then(|v| v.trim().parse::<f64>().ok()).unwrap_or(0.0) as u32;
                self.boutons_fenetre.insert(k, b.clone());
            }
            "delonwindowbutton" => {
                let k = b.param("button").and_then(|v| v.trim().parse::<f64>().ok()).unwrap_or(0.0) as u32;
                self.boutons_fenetre.remove(&k);
            }
            "rclick" => {
                if let Some(f) = b.param("file") {
                    self.rclick = Some(f.to_string());
                }
            }
            nom => {
                if let Some((c, _)) = GESTIONNAIRES_BALISES.iter().find(|(_, n)| *n == nom) {
                    self.gestionnaires.insert(*c, b.clone());
                } else if let Some(n) = nom.strip_prefix("delon")
                    && let Some((c, _)) = GESTIONNAIRES_BALISES.iter().find(|(_, x)| x.strip_prefix("seton") == Some(n))
                {
                    self.gestionnaires.remove(c);
                }
            }
        }
    }

    /// Une balise de texte écrite par la sauvegarde ne garde pas les propriétés internes.
    pub fn nettoyer(b: &Balise) -> Balise {
        Balise { nom: b.nom.clone(), params: sans(b, &["eq"]), ligne: b.ligne }
    }
}

#[cfg(test)]
mod essais {
    use super::*;

    fn b(nom: &str, p: &[(&str, &str)]) -> Balise {
        Balise { nom: nom.into(), params: p.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(), ligne: 0 }
    }

    #[test]
    fn couches_et_texte() {
        let mut e = Enregistreur::default();
        e.noter(&b("lyc", &[("id", "1.0"), ("file", "a")]), "");
        e.noter(&b("lyprop", &[("id", "1.0"), ("left", "3")]), "");
        e.noter(&b("lyprop", &[("id", "1.0"), ("left", "5"), ("top", "1")]), "");
        e.noter(&b("lyc", &[("id", "1.0.1"), ("file", "b")]), "");
        assert_eq!(e.couches["1.0"].len(), 2);
        assert_eq!(e.couches["1.0"][1].param("left"), Some("5"));
        e.noter(&b("lydel", &[("id", "1.0")]), "");
        assert!(e.couches.is_empty());
        e.noter(&b("chgmsg", &[("id", "1.0.m")]), "");
        e.noter(&b("print", &[("data", "x")]), "1.0.m");
        e.noter(&b("lydel", &[("id", "1.0")]), "");
        assert!(e.textes["1.0.m"].is_empty());
        e.noter(&b("chgmsg", &[("id", "m")]), "");
        e.noter(&b("print", &[("data", "x")]), "m");
        e.noter(&b("font", &[("size", "3")]), "m");
        e.noter(&b("rp", &[]), "m");
        assert_eq!(e.textes["m"].len(), 1);
        e.noter(&b("splay", &[("file", "x")]), "");
        assert!(e.musique.is_some());
        e.noter(&b("sstop", &[]), "");
        assert!(e.musique.is_none());
    }
}
