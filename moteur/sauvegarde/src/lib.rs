//! Sauvegardes du moteur Artemis réécrit.
//!
//! - [`archive`] : fichiers `BOWS` / `BOWG` / `BOWX` de l'original (conteneur zlib, objets
//!   à répertoire, schémas) ;
//! - [`pluto`] : tables Lua persistées par les scripts (format Pluto de l'original) ;
//! - [`partie`] : modèle d'une partie (pile de lecture, balises à rejouer, touches,
//!   gestionnaires, variables), lu et écrit dans le format de l'original ;
//! - [`enregistreur`] : tient à jour, balise après balise, ce qu'il faudra rejouer ;
//! - [`fichiers`] : `saveg.dat`, `system.dat`, écriture atomique ;
//! - [`vignette`] : vignettes des emplacements.
//!
//! Aucune donnée du jeu n'est contenue ici : tout est lu dans les fichiers du joueur.

pub mod archive;
pub mod enregistreur;
pub mod fichiers;
pub mod json;
pub mod partie;
pub mod pluto;
pub mod vignette;

pub use archive::{Genre, Objet, Valeur};
pub use enregistreur::Enregistreur;
pub use partie::{Niveau, Partie};
