//! Données d'un jeu Artemis, lues dans le dossier du joueur sans le modifier :
//! archives pf8, fichiers libres, `system.ini`, scripts `.iet` et `.asb`.
//!
//! Aucune donnée de jeu n'est contenue dans cette bibliothèque ; les essais qui en ont
//! besoin lisent le dossier désigné par la variable `STELLA_JEU` et se passent d'elles
//! quand elle manque.

pub mod ini;
pub mod pf8;
pub mod script;
pub mod vfs;

pub use script::{Balise, Instruction, Script};
pub use vfs::Vfs;

/// Dossier du jeu pour les essais, s'il est fourni et présent.
pub fn dossier_essai() -> Option<std::path::PathBuf> {
    let p = std::path::PathBuf::from(std::env::var_os("STELLA_JEU")?);
    p.is_dir().then_some(p)
}
