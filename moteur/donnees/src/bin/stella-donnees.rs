//! Outil de contrôle des données : liste, extraction, empreintes, scripts.
//!
//! ```text
//! stella-donnees liste      <dossier du jeu>
//! stella-donnees empreintes <dossier du jeu>          (archive, nom, taille, SHA-256)
//! stella-donnees extraire   <dossier du jeu> <sortie>
//! stella-donnees script     <dossier du jeu> <chemin> (une ligne JSON par instruction)
//! ```

use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use stella_donnees::{Script, Vfs, script};

fn principal() -> Result<(), String> {
    let a: Vec<String> = std::env::args().collect();
    let usage = "usage : stella-donnees liste|empreintes|extraire|script <dossier du jeu> [...]";
    let (cmd, dossier) = match (a.get(1), a.get(2)) {
        (Some(c), Some(d)) => (c.as_str(), PathBuf::from(d)),
        _ => return Err(usage.into()),
    };
    let vfs = Vfs::ouvrir(&dossier).map_err(|e| e.to_string())?;
    match cmd {
        "liste" => {
            for (ia, ie) in vfs.entrees() {
                let e = &vfs.archives[ia].entrees[ie];
                println!("{}\t{}\t{}", e.nom, e.position, e.taille);
            }
        }
        "empreintes" => {
            // Même ordre que l'index de chaque archive, archive par archive.
            for ar in &vfs.archives {
                let nom_ar = ar.chemin.file_name().unwrap().to_string_lossy().to_string();
                for (i, e) in ar.entrees.iter().enumerate() {
                    let d = ar.lire(i).map_err(|e| e.to_string())?;
                    println!("{}\t{}\t{}\t{:x}", nom_ar, e.nom, e.taille, Sha256::digest(&d));
                }
            }
        }
        "extraire" => {
            let sortie = Path::new(a.get(3).ok_or(usage)?);
            let mut n = 0;
            for ar in &vfs.archives {
                for (i, e) in ar.entrees.iter().enumerate() {
                    if e.nom.split('/').any(|m| m == ".." || m.is_empty()) {
                        return Err(format!("nom refusé : {}", e.nom));
                    }
                    let c = sortie.join(&e.nom);
                    std::fs::create_dir_all(c.parent().unwrap()).map_err(|e| e.to_string())?;
                    std::fs::write(&c, ar.lire(i).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
                    n += 1;
                }
            }
            println!("{n} fichiers");
        }
        "script" => {
            let chemin = a.get(3).ok_or(usage)?;
            let d = vfs.lire(chemin).map_err(|e| e.to_string())?;
            let s = Script::lire(chemin, &d).map_err(|e| e.to_string())?;
            print!("{}", script::vers_json(&s));
        }
        _ => return Err(usage.into()),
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
