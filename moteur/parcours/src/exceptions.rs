//! Exceptions justifiées du contrôle de non-régression : écarts connus, expliqués, qui ne
//! viennent pas d'une régression du moteur. Chacune est étroite : elle ne couvre que la
//! forme exacte de l'écart, pour qu'un défaut nouveau au même endroit reste un échec.

use serde_json::Value;

/// Erreur Lua des scripts du jeu lui-même, reproduite par l'exécutable d'origine.
struct ErreurDuJeu {
    scene: &'static str,
    motif: &'static str,
    raison: &'static str,
}

const ERREURS_DU_JEU: &[ErreurDuJeu] = &[ErreurDuJeu {
    scene: "01_stella_06_5",
    motif: "system/media/se.lua:553: attempt to concatenate local 'file' (a nil value)",
    raison: "erreur des scripts du jeu : la scène fait `se id=1 cont=1` sans `file` juste après avoir lancé un son sur ce canal ; \
             `sesys_se` trouve le son dans `scr.sesys.buff` (rempli par `sesys_play`, vidé seulement par le rappel de fin) et \
             concatène `file` = nil. L'état du son n'y est pour rien (recherche Lua pure), et l'exécutable d'origine \
             journalise l'erreur d'un `calllua` puis continue, comme notre hôte.",
}];

/// La visite `j` de la scène `scene`, en échec, ne l'est-elle que par une erreur du jeu
/// connue ? Rend la justification.
pub fn scene(scene: &str, j: &Value) -> Option<&'static str> {
    let e = ERREURS_DU_JEU.iter().find(|e| e.scene == scene)?;
    let erreurs = j["erreurs_lua"].as_array()?;
    if erreurs.is_empty() || !erreurs.iter().all(|x| x["nom"].as_str().is_some_and(|n| n.contains(e.motif))) {
        return None;
    }
    let mut sans = j.clone();
    sans["erreurs_lua"] = Value::Array(Vec::new());
    crate::bilan::passee(&sans).then_some(e.raison)
}

/// Étape de menu en échec couverte par une exception (aucune aujourd'hui : le mode
/// automatique, longtemps absent de l'hôte, est en place).
pub fn etape(_e: &Value) -> Option<&'static str> {
    None
}
