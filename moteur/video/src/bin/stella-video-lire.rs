//! Lit une vidéo avec le décodeur de la plateforme (ffmpeg sur Mac, MediaCodec sur
//! Android) ou le décodeur Theora intégré, et mesure : taille, cadence, nombre d'images,
//! images par seconde, durée du son. Sert à essayer le décodage sur un appareil
//! (`adb push` puis `adb shell`) sans l'application.
//!
//!     stella-video-lire <fichier> [--images N] [--png <dossier> <n,n,…>]
//!
//! - `--images N` : s'arrêter après N images (défaut : tout le film) ;
//! - `--png dossier 0,300,1500` : écrire ces images en PNG (`image-<n>.png`, RGB, sans
//!   compression : aucune dépendance) dans le dossier.
//!
//! Dernière ligne, pour les scripts : `bilan images=… duree_images=… son_trames=…
//! duree_son=… frequence=… canaux=… im_s=…`.

use std::io::Write;
use std::time::Instant;
use stella_video::Flux;

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let Some(chemin) = a.first() else {
        eprintln!("usage : stella-video-lire <fichier> [--images N] [--png <dossier> <n,n,…>]");
        std::process::exit(2);
    };
    let mut max = i64::MAX;
    let mut png: Option<(std::path::PathBuf, Vec<i64>)> = None;
    let mut i = 1;
    while i < a.len() {
        match a[i].as_str() {
            "--images" => {
                max = a.get(i + 1).and_then(|s| s.parse().ok()).unwrap_or(max);
                i += 2;
            }
            "--png" => {
                let d = a.get(i + 1).map(std::path::PathBuf::from).unwrap_or_default();
                let l = a.get(i + 2).map(|s| s.split(',').filter_map(|x| x.trim().parse().ok()).collect()).unwrap_or_default();
                png = Some((d, l));
                i += 3;
            }
            x => {
                eprintln!("option inconnue {x}");
                std::process::exit(2);
            }
        }
    }
    if let Some((d, _)) = &png {
        std::fs::create_dir_all(d).expect("dossier des PNG");
    }
    #[cfg(target_os = "android")]
    demarrer_binder();
    let t0 = Instant::now();
    let mut f = match Flux::ouvrir(std::path::Path::new(chemin), false) {
        Ok(f) => f,
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    };
    println!("ouvert en {:.3} s : {}x{} à {:.3} im/s, total annoncé {:?}", t0.elapsed().as_secs_f64(), f.largeur, f.hauteur, f.cadence, f.total);
    let t1 = Instant::now();
    let mut n = 0;
    let mut son = 0usize;
    while n < max {
        match f.aller_a(n) {
            Ok(true) => {}
            Ok(false) => break,
            Err(e) => {
                eprintln!("image {n} : {e}");
                break;
            }
        }
        if let Some(p) = f.audio.as_mut() {
            son += p.prendre().len();
        }
        if let Some((d, l)) = &png
            && l.contains(&n)
        {
            let rgb: Vec<u8> = f.pixels.chunks_exact(4).flat_map(|p| [p[0], p[1], p[2]]).collect();
            let chemin = d.join(format!("image-{n}.png"));
            std::fs::write(&chemin, png_brut(f.largeur, f.hauteur, &rgb)).expect("écriture du PNG");
            println!("image {n} écrite : {}", chemin.display());
        }
        n += 1;
    }
    let d = t1.elapsed().as_secs_f64();
    let (mut frequence, mut canaux) = (0, 0);
    if let Some(p) = f.audio.as_mut() {
        // Le reste du son (le décodeur peut finir après la dernière image), au plus 5 s.
        let t = Instant::now();
        while max == i64::MAX && !p.finie() && t.elapsed().as_secs_f64() < 5.0 {
            let b = p.prendre();
            if b.is_empty() {
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            son += b.len();
        }
        son += p.prendre().len();
        frequence = p.frequence;
        canaux = p.canaux;
        println!("son : {} Hz, {} canaux, {} échantillons lus", p.frequence, p.canaux, son);
    }
    println!("{n} images en {d:.2} s, soit {:.1} im/s ; total connu {:?}", n as f64 / d, f.total);
    let trames = if canaux > 0 { son / canaux as usize } else { 0 };
    let duree_son = if frequence > 0 { trames as f64 / frequence as f64 } else { 0.0 };
    println!(
        "bilan images={n} duree_images={:.3} son_trames={trames} duree_son={duree_son:.3} frequence={frequence} canaux={canaux} im_s={:.1}",
        n as f64 / f.cadence.max(1e-9),
        n as f64 / d
    );
    let _ = std::io::stdout().flush();
}

/// Un exécutable lancé par `adb shell` n'a pas de fils binder (une application les a déjà) :
/// sans eux, MediaCodec (Codec2) attend des réponses qui n'arrivent jamais. Les fonctions
/// `ABinderProcess_*` ne sont pas dans les bibliothèques du NDK : elles sont cherchées dans la
/// `libbinder_ndk.so` de l'appareil.
#[cfg(target_os = "android")]
fn demarrer_binder() {
    use std::ffi::{c_char, c_int, c_void};
    unsafe extern "C" {
        fn dlopen(nom: *const c_char, mode: c_int) -> *mut c_void;
        fn dlsym(h: *mut c_void, nom: *const c_char) -> *mut c_void;
    }
    const RTLD_NOW: c_int = 2;
    unsafe {
        let h = dlopen(c"libbinder_ndk.so".as_ptr(), RTLD_NOW);
        if h.is_null() {
            eprintln!("libbinder_ndk.so introuvable : pas de fils binder");
            return;
        }
        let max = dlsym(h, c"ABinderProcess_setThreadPoolMaxThreadCount".as_ptr());
        let depart = dlsym(h, c"ABinderProcess_startThreadPool".as_ptr());
        if !max.is_null() {
            let f: extern "C" fn(u32) -> bool = std::mem::transmute(max);
            f(2);
        }
        if depart.is_null() {
            eprintln!("ABinderProcess_startThreadPool introuvable : pas de fils binder");
        } else {
            let f: extern "C" fn() = std::mem::transmute(depart);
            f();
            println!("fils binder démarrés");
        }
    }
}

/// PNG RGB 8 bits sans compression (blocs deflate « stockés »).
fn png_brut(l: u32, h: u32, rgb: &[u8]) -> Vec<u8> {
    let mut brut = Vec::with_capacity(rgb.len() + h as usize);
    for ligne in rgb.chunks_exact(l as usize * 3) {
        brut.push(0);
        brut.extend_from_slice(ligne);
    }
    let mut z = vec![0x78, 0x01];
    let mut blocs = brut.chunks(65535).peekable();
    while let Some(b) = blocs.next() {
        z.push(u8::from(blocs.peek().is_none()));
        z.extend_from_slice(&(b.len() as u16).to_le_bytes());
        z.extend_from_slice(&(!(b.len() as u16)).to_le_bytes());
        z.extend_from_slice(b);
    }
    let (mut s1, mut s2) = (1u32, 0u32);
    for &x in &brut {
        s1 = (s1 + x as u32) % 65521;
        s2 = (s2 + s1) % 65521;
    }
    z.extend_from_slice(&((s2 << 16) | s1).to_be_bytes());
    let mut o = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&l.to_be_bytes());
    ihdr.extend_from_slice(&h.to_be_bytes());
    ihdr.extend_from_slice(&[8, 2, 0, 0, 0]);
    for (t, d) in [(b"IHDR", &ihdr), (b"IDAT", &z), (b"IEND", &Vec::new())] {
        o.extend_from_slice(&(d.len() as u32).to_be_bytes());
        let mut c = t.to_vec();
        c.extend_from_slice(d);
        o.extend_from_slice(&c);
        o.extend_from_slice(&crc32(&c).to_be_bytes());
    }
    o
}

fn crc32(d: &[u8]) -> u32 {
    let mut c = !0u32;
    for &x in d {
        c ^= x as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
        }
    }
    !c
}
