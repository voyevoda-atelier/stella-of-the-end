//! Fichiers `.ini` d'Artemis : `system.ini` (une section par plateforme : taille de
//! l'écran, jeu de caractères, script de départ) et `script.ini` (clés sans section).
//!
//! Syntaxe : `[SECTION]`, `CLE = valeur`, commentaires après « ; ». Les clés sont
//! comparées sans tenir compte de la casse.

use std::collections::BTreeMap;

#[derive(Debug, Default, Clone)]
pub struct Ini {
    /// Section → (clé en majuscules → valeur). Les clés hors section vont dans "".
    pub sections: BTreeMap<String, BTreeMap<String, String>>,
}

impl Ini {
    pub fn lire(texte: &str) -> Ini {
        let mut ini = Ini::default();
        let mut section = String::new();
        let texte = texte.strip_prefix('\u{feff}').unwrap_or(texte);
        for ligne in texte.lines() {
            let ligne = match ligne.find(';') {
                Some(i) => &ligne[..i],
                None => ligne,
            }
            .trim();
            if ligne.is_empty() {
                continue;
            }
            if let Some(s) = ligne.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
                section = s.trim().to_uppercase();
                continue;
            }
            if let Some((k, v)) = ligne.split_once('=') {
                ini.sections
                    .entry(section.clone())
                    .or_default()
                    .insert(k.trim().to_uppercase(), v.trim().to_string());
            }
        }
        ini
    }

    pub fn valeur(&self, section: &str, cle: &str) -> Option<&str> {
        self.sections.get(&section.to_uppercase())?.get(&cle.to_uppercase()).map(|s| s.as_str())
    }
}

/// Réglages d'une plateforme lus dans `system.ini`.
#[derive(Debug, Clone)]
pub struct Systeme {
    pub largeur: u32,
    pub hauteur: u32,
    pub jeu_caracteres: String,
    pub script_depart: String,
    pub dossier_sauvegarde: String,
}

impl Systeme {
    pub fn depuis(ini: &Ini, plateforme: &str) -> Option<Systeme> {
        let v = |k: &str| ini.valeur(plateforme, k);
        Some(Systeme {
            largeur: v("WIDTH")?.parse().ok()?,
            hauteur: v("HEIGHT")?.parse().ok()?,
            jeu_caracteres: v("CHARSET").unwrap_or("UTF-8").to_string(),
            script_depart: v("BOOT")?.to_string(),
            dossier_sauvegarde: v("SAVEPATH").unwrap_or("savedata").to_string(),
        })
    }
}

#[cfg(test)]
mod essais {
    use super::*;

    #[test]
    fn lecture() {
        let t = "; commentaire\n[WINDOWS]\nWIDTH = 1920 ; largeur\nHEIGHT=1080\nBOOT = system/first.iet\n\n[ANDROID]\nWIDTH = 1280\n";
        let ini = Ini::lire(t);
        let s = Systeme::depuis(&ini, "windows").unwrap();
        assert_eq!((s.largeur, s.hauteur), (1920, 1080));
        assert_eq!(s.script_depart, "system/first.iet");
        assert_eq!(s.dossier_sauvegarde, "savedata");
        assert_eq!(ini.valeur("android", "width"), Some("1280"));
    }
}
