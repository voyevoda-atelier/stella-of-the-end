//! Écart entre deux images PNG de même taille (rendu du moteur réécrit contre capture du
//! jeu d'origine) : écart moyen absolu par canal (0-255), part des pixels qui diffèrent
//! de plus de 24, et image des écarts (amplifiés ×4) si demandée.
//!
//! ```text
//! stella-ecart <a.png> <b.png> [--zone x0,y0,x1,y1] [--diff sortie.png]
//! ```

use std::process::ExitCode;
use stella_rendu::image::{Image, ecrire_png, lire_png};

fn principal() -> Result<(), String> {
    let a: Vec<String> = std::env::args().skip(1).collect();
    if a.len() < 2 {
        return Err("usage : stella-ecart a.png b.png [--zone x0,y0,x1,y1] [--diff d.png]".into());
    }
    let lire = |p: &str| std::fs::read(p).map_err(|e| format!("{p}: {e}")).and_then(|o| lire_png(&o));
    let (ia, ib) = (lire(&a[0])?, lire(&a[1])?);
    let (l, h) = (ia.largeur.min(ib.largeur), ia.hauteur.min(ib.hauteur));
    let mut zone = [0, 0, l, h];
    let mut diff = None;
    let mut i = 2;
    while i < a.len() {
        match a[i].as_str() {
            "--zone" => {
                let v: Vec<u32> = a.get(i + 1).ok_or("--zone")?.split(',').filter_map(|x| x.parse().ok()).collect();
                if v.len() != 4 {
                    return Err("--zone x0,y0,x1,y1".into());
                }
                zone = [v[0], v[1], v[2].min(l), v[3].min(h)];
            }
            "--diff" => diff = Some(a.get(i + 1).ok_or("--diff")?.clone()),
            x => return Err(format!("option inconnue {x}")),
        }
        i += 2;
    }
    let (mut somme, mut n, mut forts) = (0u64, 0u64, 0u64);
    let mut p = vec![0u8; (l * h * 4) as usize];
    for y in zone[1]..zone[3] {
        for x in zone[0]..zone[2] {
            let pa = ((y * ia.largeur + x) * 4) as usize;
            let pb = ((y * ib.largeur + x) * 4) as usize;
            let mut m = 0;
            for c in 0..3 {
                let d = (ia.pixels[pa + c] as i32 - ib.pixels[pb + c] as i32).unsigned_abs();
                somme += d as u64;
                m = m.max(d);
                p[((y * l + x) * 4) as usize + c] = (d * 4).min(255) as u8;
            }
            p[((y * l + x) * 4) as usize + 3] = 255;
            n += 1;
            if m > 24 {
                forts += 1;
            }
        }
    }
    println!(
        "écart moyen {:.2} / 255 ; pixels différents (> 24) {:.2} % ; zone {:?}",
        somme as f64 / (3 * n.max(1)) as f64,
        100.0 * forts as f64 / n.max(1) as f64,
        zone
    );
    if let Some(d) = diff {
        ecrire_png(std::path::Path::new(&d), &Image { largeur: l, hauteur: h, pixels: p })?;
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
