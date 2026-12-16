//! Mise en page des couches de message : `print`, `rt`, `rp`, `font`, `/font`, `fontinit`,
//! retour à la ligne automatique (mots de `wordparts` non coupés), instants d'apparition
//! des caractères (`scetween type=in`), icône d'attente qui suit le texte (`glyph`).
//!
//! Géométrie tirée de l'exécutable (détail dans `stella_texte::ligne` et
//! `stella_texte::freetype`) :
//! - largeur d'un caractère : partie entière de l'avance FreeType, plus `2 × outline +
//!   shadow + kerning` ; la largeur d'une ligne retire le `kerning` du dernier caractère ;
//! - pas entre lignes : `rubysize + spacetop + rubyshadow + 2 × rubyoutline + spacemiddle +
//!   size + shadow + 2 × outline + spacebottom` ;
//! - ligne de base : `top`, plus la bande des furigana (les cinq premiers termes du pas),
//!   plus la montante entière de FreeType, plus `outline`.
//!
//! Vérifié sur les captures de l'original : fenêtre de texte (pas de 61, base à 188,
//! « f » de 14 px), historique (base à `top + 35`), dialogue (base à `top + 36`, lettres
//! aux colonnes mesurées).

use crate::moteur::Etat;
use std::collections::BTreeMap;
use stella_scene::{EffetTexte, Glyphe, Message};

pub fn nombre(p: &BTreeMap<String, String>, k: &str, defaut: f32) -> f32 {
    p.get(k).and_then(|v| v.trim().parse().ok()).unwrap_or(defaut)
}

/// Pas vertical entre deux lignes d'un style.
pub fn pas(p: &BTreeMap<String, String>) -> f32 {
    stella_texte::ligne::pas(p)
}

/// Largeur d'une ligne : fin du dernier caractère, moins son `kerning` (`COneBlock`).
pub fn largeur_ligne(m: &Message, n: u32) -> f32 {
    m.glyphes
        .iter()
        .filter(|g| g.ligne == n)
        .map(|g| g.x + g.avance - m.styles.get(g.style).map(stella_texte::ligne::kerning).unwrap_or(0.0))
        .fold(0.0, f32::max)
}

/// Décalage horizontal d'une ligne selon `align`.
pub fn decalage(m: &Message, p: &BTreeMap<String, String>, n: u32) -> f32 {
    let w = nombre(p, "width", 0.0);
    match p.get("align").map(String::as_str) {
        Some("center") => ((w - largeur_ligne(m, n)) / 2.0).max(0.0),
        Some("right") => (w - largeur_ligne(m, n)).max(0.0),
        _ => 0.0,
    }
}

pub fn courant(e: &mut Etat) -> String {
    let id = e.scene.message_courant.clone().unwrap_or_default();
    if !id.is_empty() && !e.scene.existe(&id) {
        // `chgmsg` crée la couche de texte si elle manque, avec les propriétés qu'elle avait
        // avant un `lydel`.
        let p: Vec<(String, String)> = e.scene.messages.get(&id).map(|m| m.proprietes_couche.clone().into_iter().collect()).unwrap_or_default();
        e.scene.creer_couche(&id, None, &p);
    }
    id
}

pub fn imprimer(e: &mut Etat, texte: &str) {
    let id = courant(e);
    let temps = e.scene.temps;
    let vfs = e.vfs.clone();
    let style = e.scene.messages.entry(id.clone()).or_default().police.clone();
    let face = style.get("face").cloned().unwrap_or_default();
    let police = e.polices.police(&face, &|p| vfs.lire(p).ok());
    let taille = nombre(&style, "size", 24.0);
    // Sans fichier de police : police d'images `<face>_<taille>.rft` (balise `gaiji`).
    let rft = if police.is_none() && !face.is_empty() { police_rft(e, &face, taille) } else { None };
    if police.is_none() && rft.is_none() && !face.is_empty() {
        e.manque("police", &face, || "fichier de police illisible".into());
    }
    let largeur = nombre(&style, "width", f32::MAX);
    let m = e.scene.messages.get_mut(&id).unwrap();
    m.texte.push_str(texte);
    if m.styles.last() != Some(&style) {
        m.styles.push(style.clone());
    }
    let si = m.styles.len() - 1;
    let delai = m.effets.get("in").and_then(|v| v.first()).map(|x| x.delai).unwrap_or(0.0);
    let mots: Vec<char> = if m.mots.is_empty() { Vec::new() } else { m.mots.chars().collect() };
    let du_mot = |c: char| mots.contains(&c);
    for c in texte.chars() {
        if c == '\n' {
            m.ligne += 1;
            m.x = 0.0;
            m.retrait = 0.0;
            continue;
        }
        let a = match (&police, &rft) {
            (Some(f), _) => stella_texte::ligne::largeur(&style, stella_texte::freetype::avance(f, taille, c) as f32),
            // Avance d'un caractère d'image : largeur de son image (seule métrique du .rft).
            (None, Some(r)) => r.glyphe(c).map(|g| g.largeur as f32).unwrap_or(taille / 2.0),
            (None, None) => taille / 2.0,
        };
        if m.x > 0.0 && m.x + a > largeur && c != ' ' {
            let debut_ligne = m.glyphes.iter().position(|g| g.ligne == m.ligne).unwrap_or(m.glyphes.len());
            let mut k = m.glyphes.len();
            if du_mot(c) {
                while k > debut_ligne && du_mot(m.glyphes[k - 1].c) {
                    k -= 1;
                }
            }
            m.ligne += 1;
            if du_mot(c) && k > debut_ligne && k < m.glyphes.len() {
                // Le mot entier passe à la ligne suivante.
                let x0 = m.glyphes[k].x;
                for g in &mut m.glyphes[k..] {
                    g.x -= x0;
                    g.ligne = m.ligne;
                }
                let r = m.retrait;
                for g in &mut m.glyphes[k..] {
                    g.x += r;
                }
                m.x = m.glyphes.last().map(|g| g.x + g.avance).unwrap_or(r);
            } else {
                m.x = m.retrait;
            }
        }
        if c == ' ' && m.x == 0.0 && m.ligne > 0 && m.glyphes.last().is_some_and(|g| g.ligne + 1 == m.ligne || g.c == ' ') {
            // Pas d'espace en début de ligne après un retour automatique.
            continue;
        }
        let debut = m.prochain.max(temps);
        m.prochain = debut + delai;
        // `indent` : un caractère ouvrant en tête de ligne fixe le retrait des lignes coupées
        // qui suivent, jusqu'au caractère fermant de la même paire (`nest="0"` : pas
        // d'imbrication). Règle des balises, pas encore vue sur une capture.
        let paires: Vec<char> = m.retrait_paires.chars().collect();
        if let Some(i) = paires.iter().position(|&p| p == c) {
            if i % 2 == 0 && m.x == 0.0 && m.retrait == 0.0 {
                m.retrait = a;
            } else if i % 2 == 1 {
                m.retrait = 0.0;
            }
        }
        m.glyphes.push(Glyphe { c, x: m.x, avance: a, ligne: m.ligne, style: si, debut });
        m.x += a;
    }
    suivre_icone(e, &id);
}

/// Place l'icône d'attente (`glyph homing`) après le dernier caractère.
pub fn suivre_icone(e: &mut Etat, id: &str) {
    let Some(m) = e.scene.messages.get(id) else { return };
    let Some((couche, ox, oy)) = m.icone.clone() else { return };
    let style = m.styles.last().cloned().unwrap_or_else(|| m.police.clone());
    let x = nombre(&style, "left", 0.0) + decalage(m, &style, m.ligne) + m.x + ox;
    // Haut de la ligne ; même position qu'avant la règle de l'exécutable pour les styles
    // du jeu (non comparée à l'original).
    let y = nombre(&style, "top", 0.0) + nombre(&style, "spacetop", 0.0) + m.ligne as f32 * pas(&style) + oy;
    let p = vec![("left".to_string(), format!("{}", x.round())), ("top".to_string(), format!("{}", y.round()))];
    e.scene.modifier(&couche, &p);
}

pub fn effacer(e: &mut Etat) {
    let id = courant(e);
    let temps = e.scene.temps;
    let m = e.scene.messages.entry(id.clone()).or_default();
    m.glyphes.clear();
    m.styles.clear();
    m.texte.clear();
    m.x = 0.0;
    m.retrait = 0.0;
    m.ligne = 0;
    m.prochain = temps;
    suivre_icone(e, &id);
}

pub fn police(e: &mut Etat, nom: &str, params: &[(String, String)]) {
    let id = courant(e);
    let m = e.scene.messages.entry(id).or_default();
    match nom {
        "fontinit" => {
            m.police.clear();
            m.pile.clear();
        }
        "/font" => {
            if let Some(p) = m.pile.pop() {
                m.police = p;
            }
        }
        _ => {
            if params.iter().any(|(k, v)| k == "stack" && v == "0") {
            } else {
                m.pile.push(m.police.clone());
            }
            for (k, v) in params {
                if k != "stack" {
                    m.police.insert(k.clone(), v.clone());
                }
            }
        }
    }
}

/// Police d'images `<face>_<taille>.rft` (lue une fois, gardée par chemin).
pub fn police_rft(e: &mut Etat, face: &str, taille: f32) -> Option<std::rc::Rc<stella_effets::rft::PoliceRft>> {
    let chemin = format!("{face}_{}.rft", taille.round() as i64);
    if !e.polices_rft.contains_key(&chemin) {
        let r = e.vfs.lire(&chemin).ok().and_then(|o| stella_effets::rft::PoliceRft::lire(o).ok()).map(std::rc::Rc::new);
        e.polices_rft.insert(chemin.clone(), r);
    }
    e.polices_rft[&chemin].clone()
}

/// `scetween mode=init|add type=…`.
pub fn effet(e: &mut Etat, params: &[(String, String)]) {
    let id = courant(e);
    let g = |k: &str| params.iter().find(|(a, _)| a == k).map(|(_, v)| v.clone());
    let n = |k: &str| g(k).and_then(|v| v.trim().parse::<f64>().ok()).unwrap_or(0.0);
    let ty = g("type").unwrap_or_default();
    let m = e.scene.messages.entry(id).or_default();
    match g("mode").as_deref() {
        Some("init") => {
            m.effets.insert(ty, Vec::new());
        }
        Some("add") => m.effets.entry(ty).or_default().push(EffetTexte {
            param: g("param").unwrap_or_default(),
            diff: n("diff"),
            duree: n("time"),
            delai: n("delay"),
            courbe: g("ease").unwrap_or_else(|| "none".into()),
        }),
        _ => {}
    }
}

/// Taille occupée par le texte de la couche courante.
pub fn taille(e: &Etat) -> (f32, f32) {
    let id = e.scene.message_courant.clone().unwrap_or_default();
    let Some(m) = e.scene.messages.get(&id) else { return (0.0, 0.0) };
    if m.glyphes.is_empty() {
        return (0.0, 0.0);
    }
    let style = m.styles.last().cloned().unwrap_or_default();
    let l = (0..=m.ligne).map(|n| largeur_ligne(m, n)).fold(0.0, f32::max);
    let h = (m.ligne + 1) as f32 * pas(&style);
    (l, h)
}
