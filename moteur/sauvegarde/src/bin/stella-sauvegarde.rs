//! Contrôle des fichiers de sauvegarde d'Artemis (ceux du joueur, lus en place, jamais
//! modifiés).
//!
//! ```text
//! stella-sauvegarde json <fichier.dat>          arbre complet (forme du prototype bow.py)
//! stella-sauvegarde pluto <fichier.dat>         variables Pluto du fichier (forme de pluto.py)
//! stella-sauvegarde verifier <fichier.dat>...   relecture complète et réécriture identique
//! stella-sauvegarde brut <fichier.dat> <sortie> contenu décompressé réécrit par notre code
//! stella-sauvegarde partie <fichier.dat>        résumé du modèle de partie
//! ```

use std::process::ExitCode;
use stella_sauvegarde::archive::{self, Genre, Objet, Valeur};
use stella_sauvegarde::{json, partie::Partie, pluto};

/// Variables (nom, valeur) d'un fichier, toutes racines confondues.
fn variables(g: Genre, r: &Objet) -> Vec<(String, Vec<u8>)> {
    let liste = match g {
        Genre::Partie => r.champ(30).and_then(Valeur::objet).and_then(|o| o.champ(2)),
        Genre::Global => r.champ(2),
        Genre::Systeme => r.champ(1),
    };
    liste
        .and_then(Valeur::liste)
        .unwrap_or(&[])
        .iter()
        .filter_map(|p| {
            let t = p.liste()?;
            Some((String::from_utf8_lossy(t.first()?.octets()?).into_owned(), t.get(1)?.octets()?.to_vec()))
        })
        .collect()
}

fn principal() -> Result<(), String> {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let lire = |f: &str| std::fs::read(f).map_err(|e| format!("{f} : {e}"));
    match a.first().map(String::as_str) {
        Some("json") if a.len() == 2 => {
            let (g, v, r) = archive::lire(&lire(&a[1])?)?;
            println!("{{\"genre\":\"{}\",\"version\":{v},\"racine\":{}}}", g.racine(), json::objet(&r));
        }
        Some("pluto") if a.len() == 2 => {
            let (g, _, r) = archive::lire(&lire(&a[1])?)?;
            let mut o = Vec::new();
            for (k, v) in variables(g, &r) {
                if pluto::est_pluto(&v) {
                    o.push(format!("{}:{}", json::chaine(k.as_bytes()), json::pluto(&pluto::lire(&v)?)));
                }
            }
            println!("{{{}}}", o.join(","));
        }
        Some("verifier") if a.len() >= 2 => {
            let mut echec = false;
            for f in &a[1..] {
                let octets = lire(f)?;
                let (g, _, brut) = archive::lire_conteneur(&octets)?;
                let r = archive::lire_brut(g, &brut)?;
                let reecrit = archive::ecrire_brut(&r)?;
                let mut n_pluto = 0;
                let mut pluto_ok = true;
                for (_, v) in variables(g, &r) {
                    if pluto::est_pluto(&v) {
                        n_pluto += 1;
                        pluto_ok &= pluto::ecrire(&pluto::lire(&v)?) == v;
                    }
                }
                // Le fichier recompressé par nous se relit à l'identique.
                let refait = archive::ecrire(g, &r)?;
                let relu = archive::lire(&refait)?.2 == r;
                let modele = match g {
                    Genre::Partie => {
                        let p = Partie::depuis_objet(&r)?;
                        Some(archive::ecrire_brut(&p.vers_objet())? == brut)
                    }
                    _ => None,
                };
                let ok = reecrit == brut && pluto_ok && relu && modele != Some(false);
                echec |= !ok;
                println!(
                    "{f} : {} ; {} octets décompressés ; réécriture identique : {} ; Pluto {n_pluto} tables identiques : {pluto_ok} ; relecture après recompression : {relu}{}",
                    g.racine(),
                    brut.len(),
                    reecrit == brut,
                    modele.map(|m| format!(" ; passage par le modèle de partie identique : {m}")).unwrap_or_default()
                );
            }
            if echec {
                return Err("écart".into());
            }
        }
        Some("brut") if a.len() == 3 => {
            let (_, _, r) = archive::lire(&lire(&a[1])?)?;
            std::fs::write(&a[2], archive::ecrire_brut(&r)?).map_err(|e| e.to_string())?;
        }
        Some("partie") if a.len() == 2 => {
            let p = Partie::lire(&lire(&a[1])?)?;
            for (i, n) in p.pile.iter().enumerate() {
                println!(
                    "niveau {i} : {} rang {} ; en cours {:?} ; file {} ; états {}/{}",
                    n.fichier,
                    n.index,
                    n.courante.as_ref().map(|b| &b.nom),
                    n.file.len(),
                    n.etat,
                    n.etat_precedent
                );
            }
            let en = &p.enregistreur;
            println!("couches {} ; couches de message {} ; message courant {:?}", en.couches.len(), en.textes.len(), p.message_courant);
            println!("musique {:?}", en.musique.as_ref().map(|b| &b.params));
            println!("touches {} ; rôles {} ; gestionnaires {:?}", p.sur_appui.len(), p.roles.len(), p.gestionnaires);
            println!(
                "variables {:?}",
                p.variables.iter().map(|(k, v)| format!("{k} ({} o{})", v.len(), if pluto::est_pluto(v) { ", Pluto" } else { "" })).collect::<Vec<_>>()
            );
            println!("balises à rejouer : {}", p.balises_a_rejouer().len());
        }
        _ => return Err("usage : stella-sauvegarde json|pluto|verifier|brut|partie <fichier.dat> …".into()),
    }
    Ok(())
}

fn main() -> ExitCode {
    match principal() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}
