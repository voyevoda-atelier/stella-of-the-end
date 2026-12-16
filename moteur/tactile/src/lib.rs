//! Écran tactile et cadrage, en logique pure (testable sur le Mac, sans Android ni SDL).
//!
//! - [`cadrage`] : place l'image du jeu (16:9) au centre de la fenêtre, sans déformation, et
//!   ramène un point de l'écran dans les coordonnées du jeu ;
//! - [`gestes`] : reconnaît les gestes (appui, appui long, deux et trois doigts, glissements)
//!   et les traduit en touches du moteur Artemis, image par image.
//!
//! Codes de touche : ceux de Windows (1 bouton gauche, 2 bouton droit, 13 Entrée, 27 Échap)
//! plus ceux qu'Artemis réserve au toucher et à la molette (136/137 molette haut/bas, 139
//! double tape, 140 trois doigts, 143 appui long, 151 à 154 glissés haut/droite/bas/gauche),
//! tels que la table `advkey` du jeu les attend (`system/table/list_windows.tbl`).

pub mod cadrage;
pub mod gestes;

pub use cadrage::Cadrage;
pub use gestes::{Correspondance, Gestes, Image, Phase, Seuils};
