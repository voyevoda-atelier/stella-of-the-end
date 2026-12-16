//! Steam. Quand `script.ini` demande Steam (`steam = on`), le moteur exige :
//! - les fichiers d'origine de l'édition Steam du joueur, ceux que `script.ini` nomme
//!   avec leur CRC (le jeu fait le même contrôle) ;
//! - une preuve d'achat signée par Steam pour l'AppID de `script.ini` (voir `ticket.rs`).
//!
//! Le jeu appelle le module natif de Steam (`steam_dll_02`) par `callnative`. `initialize`
//! est son contrôle d'achat : le moteur ne répond « 0 » que si la preuve d'achat a été
//! acceptée, sinon « 15 » (« pas connecté ou jeu non acheté »), et le jeu se ferme. Le
//! moteur ne se connecte pas à Steam : il ne lit ni n'envoie de succès. Aucun fichier du
//! jeu n'est modifié.

use stella_donnees::{Vfs, ini::Ini};

/// `script.ini` du jeu, s'il demande Steam.
pub fn script_ini_steam(vfs: &Vfs) -> Option<Ini> {
    let d = vfs.lire("script.ini").ok()?;
    let ini = Ini::lire(&String::from_utf8_lossy(&d));
    (ini.valeur("", "steam") == Some("on")).then_some(ini)
}

/// Fichiers à contrôler : (nom, CRC attendu en minuscules).
pub fn fichiers_controles(script_ini: &Ini) -> Vec<(String, String)> {
    let v = |k: &str| script_ini.valeur("", k).map(|s| s.to_string());
    let mut f = Vec::new();
    for (nom, crc) in [("steam_exename", "steam_exe_crc"), ("steam_dll_01", "steam_crc_01"), ("steam_dll_02", "steam_crc_02")] {
        if let (Some(n), Some(c)) = (v(nom), v(crc)) {
            f.push((n, c.to_lowercase()));
        }
    }
    f
}

/// Vérifie les fichiers d'origine du joueur.
pub fn verifier_fichiers(vfs: &Vfs, script_ini: &Ini) -> Result<(), String> {
    for (nom, attendu) in fichiers_controles(script_ini) {
        match vfs.crc32(&nom) {
            Err(_) => {
                return Err(format!(
                    "Missing file: \"{nom}\". The engine needs the files of the Steam edition for Windows as Steam \
                     installed them: copy the whole game folder."
                ));
            }
            Ok(c) if format!("{c:08x}") != attendu => {
                return Err(format!(
                    "\"{nom}\" is not the file of the Steam edition for Windows. Copy it again from the game folder \
                     as Steam installed it."
                ));
            }
            Ok(_) => {}
        }
    }
    Ok(())
}

/// AppID que la preuve d'achat doit porter (`steam_appid`).
pub fn app_id(script_ini: &Ini) -> Option<u32> {
    script_ini.valeur("", "steam_appid")?.trim().parse().ok()
}

/// Module natif de Steam (`steam_dll_02`).
pub fn module(script_ini: &Ini) -> Option<String> {
    script_ini.valeur("", "steam_dll_02").map(|s| s.to_string())
}

/// Le module nommé par `callnative` est-il celui de Steam ? Comparaison exacte.
pub fn est_module_steam(module: &str, attendu: Option<&str>) -> bool {
    attendu.is_some_and(|a| a == module)
}

/// Réponse aux appels natifs du module de Steam. `achat` : preuve d'achat acceptée.
/// - `initialize` : « 0 » avec une preuve d'achat acceptée, sinon « 15 » ;
/// - `is_running_on_deck` : « 0 » (ce n'est pas un Steam Deck) ;
/// - `getstatint` : « err » (les succès ne sont pas lus : le jeu n'en enregistre aucun).
pub fn appel_natif(methode: &str, achat: bool) -> Option<&'static str> {
    match methode {
        "initialize" => Some(if achat { "0" } else { "15" }),
        "is_running_on_deck" => Some("0"),
        "getstatint" => Some("err"),
        _ => None,
    }
}
