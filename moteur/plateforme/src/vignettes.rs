//! Vignettes des sauvegardes : `[savess]` les demande à l'hôte, la boucle les rend hors
//! écran après l'image du moteur, les réduit et les écrit à côté de la partie. Même travail
//! que `stella_appli::vignettes` pour le mode sans fenêtre (stella-appli dépend de cette
//! crate, pas l'inverse) : garder les deux pareils. Une erreur va au journal ; le jeu
//! continue.

use stella_hote::Moteur;
use stella_rendu::Rendu;

pub fn ecrire(m: &Moteur, r: &mut Rendu) {
    let demandes: Vec<_> = m.etat.borrow_mut().sauvegarde.vignettes.drain(..).collect();
    for (chemin, l, h) in demandes {
        let res = (|| -> Result<(), String> {
            let e = m.etat.borrow();
            // L'écran gardé par `[takess]`, sinon l'écran du moment.
            let im = r.rendre_image(&e.vfs, e.instantane.as_deref().unwrap_or(&e.scene))?;
            let v = stella_sauvegarde::vignette::png(&im.pixels, im.largeur, im.hauteur, l, h)?;
            stella_sauvegarde::fichiers::ecrire_atomique(&chemin, &v).map_err(|x| x.to_string())
        })();
        match res {
            Ok(()) => eprintln!("vignette : {}", chemin.display()),
            Err(x) => m.etat.borrow_mut().manque("savess", &chemin.display().to_string(), || format!("vignette non écrite, l'ancienne reste : {x}")),
        }
    }
}
