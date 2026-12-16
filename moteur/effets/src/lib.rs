//! Effets d'Artemis absents du rendu de base, pour Stella of The End :
//! - `catalogue`, `gpu`, `effets.wgsl` : les shaders posés par `[lyshader]` / `[lyprop shader=…]` ;
//! - `reference` : les mêmes calculs sur processeur, d'après les HLSL du jeu (vérification) ;
//! - (l'animation `[anime]` est dans `stella_scene::anime`) ;
//! - `rft` : polices d'images `.rft` (caractères `gaiji`).
//!
//! Aucune donnée du jeu ici : tout se lit dans les fichiers du joueur.

pub mod catalogue;
#[cfg(feature = "gpu")]
pub mod gpu;
pub mod reference;
pub mod rft;

pub use catalogue::Effet;
