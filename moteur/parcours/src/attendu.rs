//! Répliques attendues, lues dans les scènes `.ast` du joueur (tables Lua chargées dans un
//! Lua à part, sans toucher à celui du jeu).
//!
//! Une réplique = un bloc dont la table `text` porte la langue voulue. L'ordre attendu est
//! celui des `linknext` depuis l'étiquette `top`, puis les blocs non chaînés par nom.

use mlua::{Lua, Table, Value};
use std::collections::{BTreeMap, HashSet};
use stella_donnees::Vfs;

#[derive(Debug, Clone)]
pub struct Replique {
    pub bloc: String,
    /// Texte de la langue, morceaux de chaîne mis bout à bout (gaiji compris).
    pub texte: String,
    pub masquee: bool,
    pub sans_clic: bool,
    pub voix: usize,
}

#[derive(Debug, Clone, Default)]
pub struct Scene {
    /// Nom tel que `scr.ip.file` le donne (sans dossier ni extension).
    pub nom: String,
    pub repliques: Vec<Replique>,
    /// Scènes appelées par `excall` (fichier), dans l'ordre.
    pub appels: Vec<String>,
}

fn texte_valeur(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(String::from_utf8_lossy(&s.as_bytes()).into_owned()),
        Value::Integer(i) => Some(i.to_string()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

fn champ(t: &Table, k: &str) -> Option<String> {
    t.get::<Value>(k).ok().as_ref().and_then(texte_valeur)
}

/// Texte d'une page : chaînes à la suite, avec le texte des `gaiji` ; les autres tables sont sautées.
fn texte_page(lang: &Table) -> String {
    let mut s = String::new();
    for page in lang.sequence_values::<Value>().flatten() {
        if let Value::Table(p) = page {
            for el in p.sequence_values::<Value>().flatten() {
                if let Some(x) = texte_valeur(&el) {
                    s.push_str(&x);
                } else if let Value::Table(t) = &el
                    && t.get::<Value>(1).ok().as_ref().and_then(texte_valeur).as_deref() == Some("gaiji")
                    && let Some(x) = champ(t, "text")
                {
                    // Caractère externe : imprimé dans sa police par msg/message.lua `gaiji`.
                    s.push_str(&x);
                }
            }
        }
    }
    s
}

pub fn lire_scene(vfs: &Vfs, fichier: &str, langue: &str) -> Result<Scene, String> {
    let d = vfs.lire(fichier).map_err(|e| format!("{fichier} : {e}"))?;
    let lua = Lua::new();
    lua.load(&d[..]).set_name(fichier).exec().map_err(|e| format!("{fichier} : {e}"))?;
    let ast: Table = lua.globals().get("ast").map_err(|e| format!("{fichier} : {e}"))?;
    let mut blocs: BTreeMap<String, Table> = BTreeMap::new();
    for paire in ast.pairs::<Value, Value>().flatten() {
        if let (Some(k), Value::Table(t)) = (texte_valeur(&paire.0), paire.1)
            && k != "label"
        {
            blocs.insert(k, t);
        }
    }
    // Ordre : linknext depuis le bloc de l'étiquette top.
    let mut ordre: Vec<String> = Vec::new();
    let mut vus = HashSet::new();
    let depart = ast
        .get::<Table>("label")
        .ok()
        .and_then(|l| l.get::<Table>("top").ok())
        .and_then(|t| champ(&t, "block"))
        .or_else(|| blocs.keys().next().cloned());
    let mut b = depart;
    while let Some(n) = b {
        if !vus.insert(n.clone()) {
            break;
        }
        let suite = blocs.get(&n).and_then(|t| champ(t, "linknext"));
        ordre.push(n);
        b = suite;
    }
    for k in blocs.keys() {
        if !vus.contains(k) {
            ordre.push(k.clone());
        }
    }
    let nom = fichier.rsplit('/').next().unwrap_or(fichier).trim_end_matches(".ast").to_string();
    let mut s = Scene { nom, ..Default::default() };
    for n in &ordre {
        let t = &blocs[n];
        for c in t.sequence_values::<Value>().flatten() {
            if let Value::Table(c) = c
                && c.get::<Value>(1).ok().as_ref().and_then(texte_valeur).as_deref() == Some("excall")
                && let Some(f) = champ(&c, "file")
            {
                s.appels.push(f);
            }
        }
        let Ok(tx) = t.get::<Table>("text") else { continue };
        let Ok(lang) = tx.get::<Table>(langue) else { continue };
        let vrai = |k: &str| matches!(tx.get::<Value>(k), Ok(Value::Boolean(true)) | Ok(Value::Integer(_)) | Ok(Value::Number(_)));
        let voix = tx.get::<Table>("vo").map(|v| v.raw_len()).unwrap_or(0);
        s.repliques.push(Replique { bloc: n.clone(), texte: texte_page(&lang), masquee: vrai("hide"), sans_clic: vrai("clickpass"), voix });
    }
    Ok(s)
}

/// Toutes les scènes du dossier `script/`, par nom.
pub fn lire_tout(vfs: &Vfs, langue: &str) -> Result<BTreeMap<String, Scene>, String> {
    let mut out = BTreeMap::new();
    let mut noms: Vec<String> = vfs
        .entrees()
        .map(|(a, e)| vfs.archives[a].entrees[e].nom.replace('\\', "/"))
        .filter(|n| n.to_lowercase().starts_with("script/") && n.to_lowercase().ends_with(".ast"))
        .collect();
    noms.sort();
    for n in noms {
        let s = lire_scene(vfs, &n, langue)?;
        out.insert(s.nom.clone(), s);
    }
    Ok(out)
}

/// Comparaison souple d'un texte affiché à un texte attendu : sans espaces ni sauts de ligne.
pub fn normaliser(s: &str) -> String {
    s.chars().filter(|c| !c.is_whitespace()).collect()
}
