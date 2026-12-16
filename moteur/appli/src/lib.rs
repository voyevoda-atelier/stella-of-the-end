//! Le moteur assemblé : scripts du jeu (stella-hote), rendu (stella-rendu) et, avec la
//! fonction `fenetre`, la boucle de fenêtre unique de stella-plateforme (Mac et Android).

#[cfg(feature = "fenetre")]
pub use stella_plateforme as fenetre;

use stella_hote::Moteur;
use stella_rendu::Rendu;

/// Vignettes demandées par `[savess]` depuis la dernière image : l'écran est rendu, réduit
/// et écrit à côté de la partie. Sans rendu, elles sont abandonnées. Une erreur va au
/// journal ; le jeu continue.
pub fn vignettes(m: &Moteur, rendu: Option<&mut Rendu>) {
    let demandes: Vec<_> = m.etat.borrow_mut().sauvegarde.vignettes.drain(..).collect();
    let Some(r) = rendu else { return };
    for (chemin, l, h) in demandes {
        let res = (|| -> Result<(), String> {
            let e = m.etat.borrow();
            // L'écran gardé par `[takess]`, sinon l'écran du moment.
            let im = r.rendre_image(&e.vfs, e.instantane.as_deref().unwrap_or(&e.scene))?;
            let v = stella_sauvegarde::vignette::png(&im.pixels, im.largeur, im.hauteur, l, h)?;
            stella_sauvegarde::fichiers::ecrire_atomique(&chemin, &v).map_err(|x| x.to_string())
        })();
        if let Err(x) = res {
            m.etat.borrow_mut().manque("savess", &chemin.display().to_string(), || format!("vignette non écrite, l'ancienne reste : {x}"));
        }
    }
}
