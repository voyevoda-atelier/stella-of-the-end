//! Outil d'essai du son, sur le jeu du joueur (rien n'est joué sur les haut-parleurs).
//!
//! ```text
//! stella-son inventaire --jeu <dossier>     décode tous les .ogg des archives, compare les
//!                                           longueurs aux granules, mesure les jonctions _a/_b
//! ```
//!
//! Le prologue rendu par le moteur et la sortie SDL3 : crate `stella-son-essais`.

use stella_donnees::Vfs;
use stella_son::decodage::{self, Octets};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Instant;


fn arg(args: &[String], nom: &str) -> Option<String> {
    args.iter().position(|a| a == nom).and_then(|i| args.get(i + 1).cloned())
}

fn rms(v: &[f32]) -> f64 {
    if v.is_empty() {
        return 0.0;
    }
    (v.iter().map(|&x| (x as f64).powi(2)).sum::<f64>() / v.len() as f64).sqrt()
}

/// Saut à une jonction : écart entre la dernière trame d'un morceau et la première du
/// suivant, rapporté à l'écart moyen entre trames voisines autour (1 = jonction ordinaire).
fn saut(fin: &[f32], debut: &[f32], c: usize) -> f64 {
    let d = |a: &[f32], b: &[f32]| (0..c).map(|k| ((a[k] - b[k]) as f64).abs()).sum::<f64>() / c as f64;
    let n = 32.min(fin.len() / c).min(debut.len() / c);
    if n < 2 {
        return f64::NAN;
    }
    let mut moyen = 0.0;
    for i in 1..n {
        moyen += d(&fin[fin.len() - (i + 1) * c..], &fin[fin.len() - i * c..]);
        moyen += d(&debut[(i - 1) * c..], &debut[i * c..]);
    }
    moyen /= (2 * (n - 1)) as f64;
    let j = d(&fin[fin.len() - c..], &debut[..c]);
    if moyen == 0.0 { if j == 0.0 { 1.0 } else { f64::INFINITY } } else { j / moyen }
}

fn inventaire(jeu: PathBuf) -> Result<(), String> {
    let vfs = Vfs::ouvrir(&jeu).map_err(|e| e.to_string())?;
    let mut noms: Vec<String> = Vec::new();
    for (a, e) in vfs.entrees() {
        let n = vfs.archives[a].entrees[e].nom.to_lowercase();
        if n.ends_with(".ogg") {
            noms.push(n);
        }
    }
    noms.sort();
    let t0 = Instant::now();
    let mut par_dossier: BTreeMap<String, (usize, usize, f64)> = BTreeMap::new();
    let mut formats: BTreeMap<(String, usize, u32), usize> = BTreeMap::new();
    let mut erreurs = Vec::new();
    let mut ecarts_granule = 0;
    let mut ecarts_longueur = 0;
    let mut pcm_a: BTreeMap<String, decodage::Pcm> = BTreeMap::new();
    for n in &noms {
        let dossier = n.rsplit_once('/').map(|x| x.0.to_string()).unwrap_or_default();
        let ent = par_dossier.entry(dossier.clone()).or_default();
        ent.0 += 1;
        let o = match vfs.lire(n) {
            Ok(o) => o,
            Err(e) => {
                erreurs.push(format!("{n} : {e}"));
                continue;
            }
        };
        let g = decodage::granule_finale(&o);
        match decodage::decoder_tout(Octets::from(o.clone())) {
            Ok(p) => {
                ent.1 += 1;
                let t = p.trames();
                ent.2 += t as f64 / p.frequence as f64;
                *formats.entry((dossier.clone(), p.canaux, p.frequence)).or_default() += 1;
                let l = decodage::longueur(&o);
                if l.as_ref().ok() != Some(&t) {
                    ecarts_longueur += 1;
                    eprintln!("décodé ≠ longueur calculée : {n} décodé {t}, calculé {l:?}");
                }
                if g != Some(t) {
                    ecarts_granule += 1;
                    eprintln!("longueur ≠ granule finale : {n} : {t} au lieu de {g:?}");
                }
                if n.contains("/bgm/") {
                    pcm_a.insert(n.clone(), p);
                }
            }
            Err(e) => erreurs.push(format!("{n} : {e}")),
        }
    }
    println!("{} fichiers .ogg décodés en {:.1} s", noms.len(), t0.elapsed().as_secs_f64());
    for (d, (n, ok, s)) in &par_dossier {
        println!("  {d:<14} {n:>5} fichiers, {ok:>5} décodés sans erreur, {:.0} s de son", s);
    }
    println!("formats (dossier, canaux, fréquence) :");
    for ((d, c, f), n) in &formats {
        println!("  {d:<14} {c} canal(aux) {f} Hz : {n}");
    }
    println!("longueur décodée ≠ longueur calculée sans décoder : {ecarts_longueur} ; ≠ granule finale : {ecarts_granule}");
    println!("erreurs : {}", erreurs.len());
    for e in &erreurs {
        println!("  {e}");
    }
    // Jonctions des musiques en deux parties.
    println!("jonctions des musiques (saut relatif ; 1 = ordinaire) : fin_a→début_b, fin_b→début_b, fin_a→début_a");
    let mut pires = [0.0f64; 3];
    for (n, a) in &pcm_a {
        let Some(base) = n.strip_suffix("_a.ogg") else { continue };
        let Some(b) = pcm_a.get(&format!("{base}_b.ogg")) else {
            println!("  {n} : pas de _b");
            continue;
        };
        let c = a.canaux;
        let s = [
            saut(&a.echantillons, &b.echantillons, c),
            saut(&b.echantillons, &b.echantillons, c),
            saut(&a.echantillons, &a.echantillons, c),
        ];
        for k in 0..3 {
            pires[k] = pires[k].max(s[k]);
        }
        println!(
            "  {:<12} a {:>6.1} s, b {:>6.1} s : {:>6.2} {:>6.2} {:>8.2}   rms fin_a {:.3} début_b {:.3}",
            base.rsplit('/').next().unwrap_or(base),
            a.trames() as f64 / a.frequence as f64,
            b.trames() as f64 / b.frequence as f64,
            s[0],
            s[1],
            s[2],
            rms(&a.echantillons[a.echantillons.len() - 480 * c..]),
            rms(&b.echantillons[..480 * c]),
        );
    }
    println!("pires sauts : fin_a→début_b {:.2}, fin_b→début_b {:.2}, fin_a→début_a {:.2}", pires[0], pires[1], pires[2]);
    if erreurs.is_empty() { Ok(()) } else { Err(format!("{} fichiers en erreur", erreurs.len())) }
}

fn principal() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let jeu = arg(&args, "--jeu").map(PathBuf::from).ok_or("--jeu <dossier du jeu> manquant")?;
    match args.first().map(String::as_str) {
        Some("inventaire") => inventaire(jeu),
        _ => Err("usage : stella-son inventaire --jeu <dossier>".into()),
    }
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
