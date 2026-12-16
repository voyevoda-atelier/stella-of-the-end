//! Rendu wgpu du moteur Artemis réécrit : dessine un état de scène (`stella_scene::Scene`)
//! à partir des images de l'archive du joueur.

pub mod geometrie;
pub mod gpu;
pub mod chargeur;
pub mod image;
pub mod video;

pub use gpu::Rendu;
