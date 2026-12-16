//! Vidéos des couches et plein écran : décodage par la crate `stella-video` (Theora intégré
//! lu dans les octets du Vfs, MP4 par la plateforme), image par image, dans un fil qui
//! décode d'avance ; l'image `n` demandée est toujours exactement celle-là (mode sans
//! fenêtre reproductible).

use stella_donnees::Vfs;
pub use stella_video::{Avance, Flux, PisteAudio, nom_masque};

/// Ouvre une vidéo du jeu : fichier libre (films plein écran) ou entrée d'archive (Theora
/// des couches, lu en mémoire sans copie temporaire).
pub fn ouvrir(vfs: &Vfs, chemin: &str, gris: bool) -> Result<Flux, String> {
    // Chemin absolu : film converti hors du dossier du jeu (`STELLA_FILMS_HD`).
    let absolu = std::path::Path::new(chemin);
    if absolu.is_absolute() {
        return Flux::ouvrir(absolu, gris);
    }
    match vfs.chemin_libre(chemin) {
        Some(p) => Flux::ouvrir(&p, gris),
        None => Flux::theora(vfs.lire(chemin).map_err(|e| format!("{chemin}: {e}"))?.into(), gris, chemin),
    }
}

/// Version de secours d'un film plein écran converti (`movie/hd/<nom>.mp4` ou chemin absolu
/// de `STELLA_FILMS_HD`) : le MP4 720p du profil mobile `movie/mb/<nom>.mp4`, s'il existe.
pub fn film_de_secours(vfs: &Vfs, chemin: &str) -> Option<String> {
    let p = std::path::Path::new(chemin);
    if !chemin.to_lowercase().ends_with(".mp4") || !(p.is_absolute() || chemin.starts_with("movie/hd/")) {
        return None;
    }
    let mb = format!("movie/mb/{}", p.file_name()?.to_string_lossy());
    (mb != chemin && vfs.existe(&mb)).then_some(mb)
}

/// Ouvre une vidéo et décode sa première image : une erreur ici veut dire qu'elle n'a rien
/// montré (fichier illisible ou vide).
pub fn ouvrir_premiere_image(vfs: &Vfs, chemin: &str) -> Result<Flux, String> {
    let mut f = ouvrir(vfs, chemin, false)?;
    match f.aller_a(0) {
        Ok(true) => Ok(f),
        Ok(false) => Err(format!("{chemin} : aucune image")),
        Err(e) => Err(e),
    }
}

/// Comme [`ouvrir`], sans jamais attendre le décodeur (films plein écran dans la fenêtre) :
/// à lire par `Flux::avancer`.
pub fn ouvrir_sans_attente(vfs: &Vfs, chemin: &str) -> Result<Flux, String> {
    let absolu = std::path::Path::new(chemin);
    if absolu.is_absolute() {
        return Flux::ouvrir_sans_attente(absolu, false);
    }
    match vfs.chemin_libre(chemin) {
        Some(p) => Flux::ouvrir_sans_attente(&p, false),
        None => ouvrir(vfs, chemin, false),
    }
}
