//! Preuve d'achat au démarrage, sur la copie du joueur (`STELLA_JEU`) et, si elle est
//! donnée, sur sa vraie preuve d'achat (`STELLA_TICKET`). Sautés sans `STELLA_JEU`. Rien du
//! ticket n'est affiché.

use std::path::{Path, PathBuf};
use stella_hote::ticket::{Achat, NOM_TICKET};
use stella_hote::{Config, Moteur};

fn dossier(nom: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("stella-achat-{nom}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn config(jeu: &Path, ticket: PathBuf, prive: PathBuf, sav: PathBuf) -> Config {
    Config {
        dossier_jeu: jeu.to_path_buf(),
        dossier_sauvegarde: sav,
        plateforme: "windows".into(),
        section_ini: "WINDOWS".into(),
        achat: Achat { ticket, dossier_prive: prive },
    }
}

fn demarrer(jeu: &Path, ticket: PathBuf, nom: &str) -> Result<Moteur, String> {
    let d = dossier(nom);
    let r = Moteur::nouveau(config(jeu, ticket, d.join("prive"), d.join("sav")));
    let _ = std::fs::remove_dir_all(&d);
    r
}

#[test]
fn sans_preuve_d_achat_le_jeu_ne_demarre_pas() {
    let Some(jeu) = std::env::var_os("STELLA_JEU").map(PathBuf::from) else {
        eprintln!("STELLA_JEU absent : essai sauté");
        return;
    };
    let d = dossier("apporte");
    let e = demarrer(&jeu, d.join(NOM_TICKET), "sans").err().expect("démarré sans preuve d'achat");
    assert!(e.contains("No proof of purchase"), "{e}");
    // Un fichier qui n'est pas un ticket.
    std::fs::write(d.join(NOM_TICKET), b"not a ticket").unwrap();
    let e = demarrer(&jeu, d.join(NOM_TICKET), "faux").err().expect("démarré avec un faux ticket");
    assert!(e.contains("steam-ticket.bin"), "{e}");
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn vraie_preuve_d_achat() {
    let (Some(jeu), Some(ticket)) =
        (std::env::var_os("STELLA_JEU").map(PathBuf::from), std::env::var_os("STELLA_TICKET").map(PathBuf::from))
    else {
        eprintln!("STELLA_JEU ou STELLA_TICKET absent : essai sauté");
        return;
    };
    // Modifiée : refusée.
    let d = dossier("apporte-modifie");
    let mut t = std::fs::read(&ticket).expect("STELLA_TICKET illisible");
    let i = t.len() - 140;
    t[i] ^= 1;
    std::fs::write(d.join(NOM_TICKET), &t).unwrap();
    let e = demarrer(&jeu, d.join(NOM_TICKET), "modifie2").err().expect("ticket modifié accepté");
    assert!(e.contains("changed or was not signed"), "{e}");
    let _ = std::fs::remove_dir_all(&d);

    // Telle quelle : acceptée, et `initialize` répond « 0 » au jeu.
    let d = dossier("vrai");
    let m = Moteur::nouveau(config(&jeu, ticket, d.join("prive"), d.join("sav"))).expect("vraie preuve d'achat refusée");
    assert!(m.etat.borrow().achat.is_some());
    assert!(d.join("prive").join(NOM_TICKET).exists(), "copie non gardée");
    let mut reponse = None;
    for _ in 0..1800 {
        m.image(1000.0 / 60.0).unwrap();
        if let Some(v) = m.etat.borrow().vars.lire("t.steam") {
            reponse = Some(v.to_string());
        }
        if reponse.is_some() || m.sortie().is_some() {
            break;
        }
    }
    assert_eq!(reponse.as_deref(), Some("0"), "réponse de initialize");
    assert!(m.sortie().is_none(), "le jeu s'est arrêté : {:?}", m.sortie());
    drop(m);
    let _ = std::fs::remove_dir_all(&d);
}
