//! Vérifie le décodeur Theora intégré contre l'outil `ffmpeg`, sur les vidéos du joueur.
//!
//!     stella-video-verif yuv     <fichiers .ogv…>   plans Y'CbCr image par image (attendu : identiques)
//!     stella-video-verif rgba    <fichiers .ogv…>   RGBA du Flux contre ffmpeg (BT.601 pleine et réduite)
//!     stella-video-verif vitesse <fichiers .ogv…>   images par seconde : décodage seul, puis Flux complet
//!     stella-video-verif saut    <fichiers .ogv…>   accès dans le désordre = lecture d'affilée
//!
//! Une ligne TSV par fichier sur la sortie. Aucune donnée du jeu n'est écrite.

use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::Instant;
use stella_video::Flux;
use theora_nrp::OgvReader;

fn ffmpeg(chemin: &Path, filtre: &[&str], format: &str) -> std::process::Child {
    Command::new("ffmpeg")
        .args(["-v", "error", "-nostdin", "-threads", "1", "-i"])
        .arg(chemin)
        .args(filtre)
        .args(["-f", "rawvideo", "-pix_fmt", format, "-"])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("ffmpeg")
}

#[derive(Default)]
struct Ecart {
    max: u8,
    somme: u64,
    n: u64,
    differents: u64,
}

impl Ecart {
    fn ajouter(&mut self, a: &[u8], b: &[u8]) {
        for (x, y) in a.iter().zip(b) {
            let d = x.abs_diff(*y);
            self.max = self.max.max(d);
            self.somme += d as u64;
            self.differents += (d != 0) as u64;
        }
        self.n += a.len() as u64;
    }
    fn moyen(&self) -> f64 {
        if self.n == 0 { 0.0 } else { self.somme as f64 / self.n as f64 }
    }
}

/// Horodatages (en images) des images que ffmpeg rend, sans les paquets vides.
fn horodatages(chemin: &Path) -> Vec<i64> {
    String::from_utf8_lossy(
        &Command::new("ffprobe")
            .args(["-v", "error", "-select_streams", "v:0", "-show_entries", "frame=pts", "-of", "csv=p=0"])
            .arg(chemin)
            .output()
            .unwrap()
            .stdout,
    )
    .lines()
    .filter_map(|l| l.trim().trim_end_matches(',').parse().ok())
    .collect()
}

fn yuv(chemin: &Path) -> String {
    let octets: Arc<[u8]> = std::fs::read(chemin).unwrap().into();
    let mut lecteur = OgvReader::open(std::io::Cursor::new(octets.clone())).unwrap();
    let total_entete = lecteur.total_frames().ok().flatten().map(|t| t as i64).unwrap_or(-1);
    let (l, h) = lecteur.picture_dimensions();
    let (l, h) = (l as usize, h as usize);
    let (lc, hc) = (l.div_ceil(2), h.div_ceil(2));
    // ffmpeg saute les paquets vides (images répétées) : on aligne sur ses horodatages.
    let pts = horodatages(chemin);
    let mut c = ffmpeg(chemin, &["-fps_mode", "passthrough"], "yuv420p");
    let mut tube = c.stdout.take().unwrap();
    let mut ref_ = vec![0u8; l * h + 2 * lc * hc];
    let (mut nous, mut doublons, mut eux, mut desaccords) = (0i64, 0i64, 0usize, 0);
    let mut e = Ecart::default();
    let mut a_nous = vec![0u8; ref_.len()];
    let mut precedente = vec![0u8; ref_.len()];
    let mut doublon_change = 0;
    while let Some(image) = lecteur.next_video_frame().unwrap() {
        let i = nous;
        nous += 1;
        let [py, pb, pr] = image.picture_ycbcr();
        let mut o = 0;
        for p in [py, pb, pr] {
            for ligne in p.rows() {
                a_nous[o..o + ligne.len()].copy_from_slice(ligne);
                o += ligne.len();
            }
        }
        if image.duplicate {
            doublons += 1;
            doublon_change += (a_nous != precedente) as i32;
        } else if eux < pts.len() && tube.read_exact(&mut ref_).is_ok() {
            if pts[eux] != i {
                desaccords += 1;
            }
            eux += 1;
            if std::env::var_os("STELLA_DETAIL").is_some() {
                let d = |a: usize, b: usize| a_nous[a..b].iter().zip(&ref_[a..b]).filter(|(x, y)| x != y).count();
                let (ty, tc) = (l * h, lc * hc);
                eprintln!("image {i} : Y {} Cb {} Cr {}", d(0, ty), d(ty, ty + tc), d(ty + tc, ty + 2 * tc));
            }
            e.ajouter(&a_nous, &ref_);
        }
        precedente.copy_from_slice(&a_nous);
    }
    while tube.read_exact(&mut ref_).is_ok() {
        eux += 1;
    }
    let _ = c.wait();
    format!(
        "{}\t{l}x{h}\timages={nous} (doublons {doublons}, entete {total_entete})\tffmpeg={eux} (horodatages desaccord {desaccords})\tecart_max={}\tecart_moyen={:.6}\toctets_differents={}\tdoublons_modifies={doublon_change}",
        chemin.file_name().unwrap().to_string_lossy(),
        e.max,
        e.moyen(),
        e.differents
    )
}

fn rgba(chemin: &Path) -> String {
    let nom = chemin.file_name().unwrap().to_string_lossy().into_owned();
    let gris = nom.ends_with("_m.ogv");
    let octets: Arc<[u8]> = std::fs::read(chemin).unwrap().into();
    let mut f = Flux::theora(octets, gris, &nom).unwrap();
    let px = if gris { 1 } else { 4 };
    let taille = f.largeur as usize * f.hauteur as usize * px;
    let fmt = if gris { "gray" } else { "rgba" };
    // Pleine échelle (comme l'original) et échelle réduite (lecture par défaut de ffmpeg,
    // celle du décodage provisoire).
    let pts = horodatages(chemin);
    let mut plein = ffmpeg(chemin, &["-fps_mode", "passthrough", "-vf", "scale=in_range=pc:out_range=pc:in_color_matrix=bt601:flags=neighbor+accurate_rnd+full_chroma_inp"], fmt);
    let mut reduit = ffmpeg(chemin, &["-fps_mode", "passthrough"], fmt);
    let (mut tp, mut tr) = (plein.stdout.take().unwrap(), reduit.stdout.take().unwrap());
    let (mut bp, mut br) = (vec![0u8; taille], vec![0u8; taille]);
    let (mut ep, mut er) = (Ecart::default(), Ecart::default());
    let mut n = 0;
    for &i in &pts {
        if tp.read_exact(&mut bp).is_err() || tr.read_exact(&mut br).is_err() {
            break;
        }
        f.aller_a(i).unwrap();
        if f.courante() != i {
            break;
        }
        ep.ajouter(&f.pixels, &bp);
        er.ajouter(&f.pixels, &br);
        n += 1;
    }
    let _ = plein.kill();
    let _ = reduit.kill();
    format!(
        "{nom}\t{fmt}\timages={n}\tpleine: max={} moyen={:.4}\treduite: max={} moyen={:.4}",
        ep.max,
        ep.moyen(),
        er.max,
        er.moyen()
    )
}

fn vitesse(chemin: &Path) -> String {
    let nom = chemin.file_name().unwrap().to_string_lossy().into_owned();
    let gris = nom.ends_with("_m.ogv");
    let octets: Arc<[u8]> = std::fs::read(chemin).unwrap().into();
    let t0 = Instant::now();
    let mut lecteur = OgvReader::open(std::io::Cursor::new(octets.clone())).unwrap();
    let mut n = 0;
    while lecteur.next_video_frame().unwrap().is_some() {
        n += 1;
    }
    let d1 = t0.elapsed().as_secs_f64();
    let t1 = Instant::now();
    let mut f = Flux::theora(octets, gris, &nom).unwrap();
    let mut k = 0;
    while f.aller_a(k).unwrap() {
        k += 1;
    }
    let d2 = t1.elapsed().as_secs_f64();
    format!("{nom}\t{}x{}\timages={n}\tdecodage={:.0} im/s\tflux={:.0} im/s ({})", f.largeur, f.hauteur, n as f64 / d1, k as f64 / d2, if gris { "gris" } else { "rgba" })
}

fn saut(chemin: &Path) -> String {
    let nom = chemin.file_name().unwrap().to_string_lossy().into_owned();
    let octets: Arc<[u8]> = std::fs::read(chemin).unwrap().into();
    // Empreintes de toutes les images lues d'affilée.
    let mut f = Flux::theora(octets.clone(), false, &nom).unwrap();
    let mut empreintes = Vec::new();
    let mut k = 0;
    while f.aller_a(k).unwrap() {
        empreintes.push(empreinte(&f.pixels));
        k += 1;
    }
    let total = empreintes.len() as i64;
    // Puis, sur un Flux neuf : demandes pseudo-aléatoires (reproductibles), sauts en avant,
    // retours, boucle (n % total) et demandes au-delà de la fin (dernière image tenue).
    let mut g = Flux::theora(octets, false, &nom).unwrap();
    let mut x: u64 = 0x9e37_79b9_7f4a_7c15;
    let mut demandes: Vec<i64> = Vec::new();
    for _ in 0..40 {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        demandes.push((x % total as u64) as i64);
    }
    demandes.extend([total + 5, total * 2, total - 1, 0]);
    demandes.extend((total * 2 - 3..total * 2 + 4).map(|t| t % total));
    demandes.extend((0..6).map(|k| (total - 1 - k * 7).max(0)));
    let mut faux = 0;
    let essais = demandes.len();
    for &n in &demandes {
        g.aller_a(n).unwrap();
        let attendue = n.clamp(0, total - 1);
        if g.courante() != attendue || empreinte(&g.pixels) != empreintes[attendue as usize] {
            faux += 1;
        }
    }
    format!("{nom}\timages={total}\tacces={essais}\tfaux={faux}")
}

fn empreinte(d: &[u8]) -> u64 {
    // FNV-1a 64 bits.
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in d {
        h = (h ^ b as u64).wrapping_mul(0x100_0000_01b3);
    }
    h
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let Some((mode, fichiers)) = a.split_first() else {
        eprintln!("usage : stella-video-verif yuv|rgba|vitesse|saut <fichiers .ogv…>");
        std::process::exit(2);
    };
    for f in fichiers {
        let p = Path::new(f);
        let l = match mode.as_str() {
            "yuv" => yuv(p),
            "rgba" => rgba(p),
            "vitesse" => vitesse(p),
            "saut" => saut(p),
            _ => {
                eprintln!("mode inconnu : {mode}");
                std::process::exit(2);
            }
        };
        println!("{l}");
    }
}
