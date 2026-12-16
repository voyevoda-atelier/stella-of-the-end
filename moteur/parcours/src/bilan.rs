//! Bilan d'une visite de scène : répliques lues comparées aux répliques attendues, manques
//! apparus pendant la visite, fichiers absents, blocages, mémoire.

use crate::attendu;
use crate::pilote::{EvTexte, Pilote};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap};

pub type Manques = BTreeMap<(String, String), (u64, String)>;

#[derive(Debug, Clone)]
pub struct Visite {
    pub scene: String,
    pub debut_image: u64,
    pub fin_image: u64,
    pub debut_temps: f64,
    pub fin_temps: f64,
    /// Indices dans `Pilote::textes`.
    pub debut_texte: usize,
    pub fin_texte: usize,
    pub manques_avant: Manques,
    pub manques_apres: Manques,
    pub absents_avant: usize,
    pub absents_apres: usize,
    pub mesures_debut: Value,
    pub mesures_fin: Value,
    pub blocages: Vec<String>,
    pub fin: String,
}

impl Visite {
    pub fn ouvrir(p: &Pilote, scene: &str) -> Visite {
        Visite {
            scene: scene.to_string(),
            debut_image: p.image,
            fin_image: p.image,
            debut_temps: p.temps(),
            fin_temps: p.temps(),
            debut_texte: p.textes.len(),
            fin_texte: p.textes.len(),
            manques_avant: p.manques(),
            manques_apres: Manques::new(),
            absents_avant: p.fichiers_absents.len(),
            absents_apres: p.fichiers_absents.len(),
            mesures_debut: p.mesures(),
            mesures_fin: Value::Null,
            blocages: Vec::new(),
            fin: String::new(),
        }
    }

    pub fn fermer(&mut self, p: &Pilote, fin: &str) {
        self.fin_image = p.image;
        self.fin_temps = p.temps();
        self.fin_texte = p.textes.len();
        self.manques_apres = p.manques();
        self.absents_apres = p.fichiers_absents.len();
        self.mesures_fin = p.mesures();
        self.fin = fin.to_string();
    }
}

/// Comparaison des blocs joués aux répliques attendues d'une scène.
#[derive(Debug, Default, Clone)]
pub struct Comparaison {
    pub attendues: usize,
    pub lues: usize,
    pub perdues: Vec<String>,
    pub doubles: Vec<String>,
    pub desordre: Vec<String>,
    pub hors_liste: usize,
    pub sautees_exskip: usize,
    /// Blocs dont le texte imprimé ne contient pas le texte attendu.
    pub texte_different: Vec<String>,
    pub sans_impression: Vec<String>,
}

pub fn comparer(textes: &[EvTexte], att: &attendu::Scene) -> Comparaison {
    let mut c = Comparaison { attendues: att.repliques.len(), ..Default::default() };
    let rang: HashMap<&str, usize> = att.repliques.iter().enumerate().map(|(i, r)| (r.bloc.as_str(), i)).collect();
    let mut vus: HashMap<&str, usize> = HashMap::new();
    let mut dernier: Option<usize> = None;
    for t in textes.iter().filter(|t| t.fichier == att.nom) {
        let Some(&i) = rang.get(t.bloc.as_str()) else {
            c.hors_liste += 1;
            continue;
        };
        if t.exskip {
            c.sautees_exskip += 1;
        }
        let n = vus.entry(att.repliques[i].bloc.as_str()).or_insert(0);
        *n += 1;
        if *n == 2 {
            c.doubles.push(t.bloc.clone());
        }
        if *n > 1 {
            continue;
        }
        if let Some(d) = dernier
            && i < d
        {
            c.desordre.push(t.bloc.clone());
        }
        dernier = Some(i);
        let r = &att.repliques[i];
        let imp = attendu::normaliser(&t.imprime);
        let at = attendu::normaliser(&r.texte);
        if r.masquee || t.exskip {
            continue;
        }
        if imp.is_empty() {
            c.sans_impression.push(t.bloc.clone());
        } else if !imp.contains(&at) {
            c.texte_different.push(t.bloc.clone());
        }
    }
    c.lues = vus.len();
    for r in &att.repliques {
        if !vus.contains_key(r.bloc.as_str()) {
            c.perdues.push(r.bloc.clone());
        }
    }
    c
}

/// Différence de manques entre deux instantanés : (catégorie, nom) -> (occurrences, circonstance).
pub fn nouveaux_manques(avant: &Manques, apres: &Manques) -> Vec<(String, String, u64, String)> {
    let mut v = Vec::new();
    for ((c, n), (k, circ)) in apres {
        let k0 = avant.get(&(c.clone(), n.clone())).map(|x| x.0).unwrap_or(0);
        if *k > k0 {
            v.push((c.clone(), n.clone(), k - k0, circ.clone()));
        }
    }
    v
}

fn quelques(v: &[String]) -> Value {
    json!({ "nombre": v.len(), "exemples": v.iter().take(8).collect::<Vec<_>>() })
}

pub fn json_visite(v: &Visite, p: &Pilote, att: Option<&attendu::Scene>) -> Value {
    let textes = &p.textes[v.debut_texte..v.fin_texte];
    let cmp = att.map(|a| comparer(textes, a));
    let nouveaux = nouveaux_manques(&v.manques_avant, &v.manques_apres);
    let cat = |pref: &str| -> Vec<Value> {
        nouveaux
            .iter()
            .filter(|(c, ..)| c.starts_with(pref))
            .map(|(c, n, k, circ)| json!({"categorie": c, "nom": n, "nombre": k, "premiere": circ}))
            .collect()
    };
    let absents: Vec<Value> =
        p.fichiers_absents[v.absents_avant..v.absents_apres].iter().map(|(f, i, s)| json!({"fichier": f, "image": i, "scene": s})).collect();
    json!({
        "scene": v.scene,
        "fin": v.fin,
        "images": v.fin_image - v.debut_image,
        "secondes_de_jeu": ((v.fin_temps - v.debut_temps) / 1000.0).round(),
        "blocs_joues": textes.iter().filter(|t| t.fichier == v.scene).count(),
        "repliques": cmp.as_ref().map(|c| json!({
            "attendues": c.attendues,
            "lues": c.lues,
            "perdues": quelques(&c.perdues),
            "doubles": quelques(&c.doubles),
            "desordre": quelques(&c.desordre),
            "hors_liste": c.hors_liste,
            "sautees_exskip": c.sautees_exskip,
            "texte_different": quelques(&c.texte_different),
            "sans_impression": quelques(&c.sans_impression),
        })),
        "erreurs_lua": cat("erreur-lua"),
        "balises_inconnues": cat("balise"),
        "fichiers": cat("image").into_iter().chain(cat("son")).chain(cat("vidéo")).chain(cat("include"))
            .filter(|m| m["nom"].as_str().is_some_and(|n| n.contains('/') || n.contains('.') || n.is_empty())).collect::<Vec<_>>(),
        "fichiers_absents_etat": absents,
        "autres_manques": nouveaux.iter().filter(|(c, n, ..)| !["erreur-lua", "balise", "image", "son", "vidéo", "include"].contains(&c.as_str())
            || (["son", "vidéo"].contains(&c.as_str()) && !(n.contains('/') || n.contains('.'))))
            .map(|(c, n, k, circ)| json!({"categorie": c, "nom": n, "nombre": k, "premiere": circ})).collect::<Vec<_>>(),
        "blocages": v.blocages,
        "memoire_debut": v.mesures_debut,
        "memoire_fin": v.mesures_fin,
    })
}

/// Une visite est « passée » si elle a fini normalement, sans réplique perdue, double ou
/// désordonnée, sans erreur Lua ni blocage.
pub fn passee(j: &Value) -> bool {
    let r = &j["repliques"];
    let zero = |k: &str| r[k]["nombre"].as_u64().unwrap_or(0) == 0;
    j["fin"].as_str().is_some_and(|f| f.starts_with("fin")) && (r.is_null() || (zero("perdues") && zero("doubles") && zero("desordre")))
        && j["erreurs_lua"].as_array().is_none_or(|a| a.is_empty())
        && j["blocages"].as_array().is_none_or(|a| a.is_empty())
}
