//! Convertit les films plein écran 1080p du jeu Windows (`movie/<nom>.dat`, WMV3 + WMA) en
//! MP4 H.264 + AAC que MediaCodec sait lire, pour remplacer les MP4 720p du profil mobile
//! (`movie/mb/`). Le moteur prend `<nom>.mp4` dans `movie/hd/` (ou dans le dossier
//! `STELLA_FILMS_HD`) s'il existe, sinon `movie/mb/<nom>.mp4`.
//!
//!     stella-films-1080p <dossier du jeu> <dossier de sortie> [options] [nom…]
//!
//! Options :
//! - `--crf N` (défaut 22), `--preset P` (défaut medium), `--fils N` (défaut 3) ;
//! - `--remplacer` : réécrire un MP4 déjà présent dans la sortie ;
//! - `--psnr` : après chaque film, mesurer le PSNR contre la source (long).
//!
//! L'outil lit seulement les fichiers du jeu. Il refuse d'écrire dans `movie/` lui-même ou à
//! la racine du jeu ; un sous-dossier neuf (par exemple `movie/hd/`) est accepté. Chaque film
//! est d'abord écrit sous un nom provisoire, puis renommé une fois contrôlé.
//!
//! Choix d'encodage (voir le rapport du chantier vidéo) :
//! - images et valeurs Y'CbCr reprises telles quelles : aucune mise à l'échelle ni conversion
//!   de couleur ; le jeu Windows affiche ces films en BT.601 échelle réduite, et c'est ce que
//!   les MP4 annoncent (`smpte170m`, `tv`) ;
//! - 30 images/s constantes (les horodatages ASF sont arrondis à la milliseconde : l'image n
//!   est replacée à n/30 s, sans en ajouter ni en retirer) ;
//! - H.264 High 4.1, 4:2:0, une image clé toutes les 2 s exactement, `faststart` ;
//! - son AAC LC 48 kHz stéréo 192 kbit/s, à la même place dans le temps que dans la source :
//!   le décodeur WMA écarte ses premiers échantillons et place le premier son gardé à 0,09 s
//!   environ ; ce début est comblé de silence pour que la piste parte de 0 comme l'image.
//!
//! Il faut `ffmpeg` et `ffprobe` (avec libx264) dans le PATH.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Instant;

struct Options {
    jeu: PathBuf,
    sortie: PathBuf,
    crf: String,
    preset: String,
    fils: String,
    remplacer: bool,
    psnr: bool,
    noms: Vec<String>,
}

fn options() -> Result<Options, String> {
    let mut a = std::env::args().skip(1);
    let mut libres = Vec::new();
    let mut o = Options {
        jeu: PathBuf::new(),
        sortie: PathBuf::new(),
        crf: "22".into(),
        preset: "medium".into(),
        fils: "3".into(),
        remplacer: false,
        psnr: false,
        noms: Vec::new(),
    };
    while let Some(x) = a.next() {
        match x.as_str() {
            "--crf" => o.crf = a.next().ok_or("--crf N")?,
            "--preset" => o.preset = a.next().ok_or("--preset P")?,
            "--fils" => o.fils = a.next().ok_or("--fils N")?,
            "--remplacer" => o.remplacer = true,
            "--psnr" => o.psnr = true,
            _ if x.starts_with("--") => return Err(format!("option inconnue {x}")),
            _ => libres.push(x),
        }
    }
    if libres.len() < 2 {
        return Err("usage : stella-films-1080p <dossier du jeu> <dossier de sortie> [--crf N] [--preset P] [--fils N] [--remplacer] [--psnr] [nom…]".into());
    }
    o.jeu = PathBuf::from(&libres[0]);
    o.sortie = PathBuf::from(&libres[1]);
    o.noms = libres[2..].to_vec();
    Ok(o)
}

/// Entrée d'un dossier dont le nom est `nom` sans tenir compte de la casse.
fn entree(dossier: &Path, nom: &str) -> Option<PathBuf> {
    std::fs::read_dir(dossier).ok()?.flatten().map(|e| e.path()).find(|p| p.file_name().is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case(nom)))
}

/// Réponse de ffprobe pour une piste : valeurs `clé=valeur` de la première ligne.
fn sonder(fichier: &Path, piste: &str, entrees: &str, compter: bool) -> Result<Vec<(String, String)>, String> {
    let mut c = Command::new("ffprobe");
    c.args(["-v", "error", "-select_streams", piste]);
    if compter {
        c.arg("-count_packets");
    }
    let o = c.args(["-show_entries", entrees, "-of", "default=nw=1"]).arg(fichier).output().map_err(|e| format!("ffprobe : {e}"))?;
    if !o.status.success() {
        return Err(format!("ffprobe a échoué sur {}", fichier.display()));
    }
    Ok(String::from_utf8_lossy(&o.stdout).lines().filter_map(|l| l.split_once('=')).map(|(k, v)| (k.to_string(), v.to_string())).collect())
}

fn valeur(v: &[(String, String)], cle: &str) -> Option<f64> {
    v.iter().find(|(k, _)| k == cle).and_then(|(_, x)| x.parse().ok())
}

/// Ce que le contrôle compare entre la source et le MP4.
struct Mesure {
    /// Images de la piste vidéo.
    images: f64,
    /// Début de la piste vidéo (s).
    debut_image: f64,
    /// Premier et dernier instant de son décodé (s), début écarté par le décodeur compris.
    son: (f64, f64),
    frequence: f64,
}

/// Début de la piste son (s, d'après le conteneur) et fin du son décodé (s) : le décodage
/// part de l'instant 0 (le début écarté par le décodeur est comblé de silence), de sorte que la
/// fin tient compte de la place du premier échantillon.
fn bornes_son(f: &Path) -> Result<(f64, f64, f64), String> {
    let a = sonder(f, "a:0", "stream=sample_rate,start_time", false)?;
    let frequence = valeur(&a, "sample_rate").ok_or("fréquence du son inconnue")?;
    let debut = valeur(&a, "start_time").unwrap_or(0.0);
    let o = Command::new("ffmpeg")
        .args(["-nostdin", "-v", "error", "-i"])
        .arg(f)
        .args(["-map", "0:a:0", "-af", "aresample=async=1:first_pts=0", "-ac", "1", "-f", "s16le", "-"])
        .output()
        .map_err(|e| format!("ffmpeg : {e}"))?;
    let n = o.stdout.len() as f64 / 2.0;
    Ok((debut, n / frequence, frequence))
}

fn mesurer(f: &Path) -> Result<Mesure, String> {
    let v = sonder(f, "v:0", "stream=nb_read_packets,start_time", true)?;
    let (d, fin, frequence) = bornes_son(f)?;
    Ok(Mesure {
        images: valeur(&v, "nb_read_packets").ok_or("nombre d'images inconnu")?,
        debut_image: valeur(&v, "start_time").unwrap_or(0.0),
        son: (d, fin),
        frequence,
    })
}

fn convertir(o: &Options, source: &Path, but: &Path) -> Result<(), String> {
    let s = Command::new("ffmpeg")
        .args(["-nostdin", "-hide_banner", "-v", "error", "-stats", "-y", "-threads", &o.fils])
        .arg("-i")
        .arg(source)
        .args(["-map", "0:v:0", "-map", "0:a:0", "-map_metadata", "-1"])
        // Images : n/30 s, aucune conversion de format ni de couleur.
        .args(["-vf", "setpts=N/(30*TB)", "-fps_mode", "cfr", "-r", "30"])
        .args(["-c:v", "libx264", "-preset", &o.preset, "-crf", &o.crf, "-profile:v", "high", "-level:v", "4.1", "-pix_fmt", "yuv420p"])
        .args(["-g", "60", "-keyint_min", "60", "-sc_threshold", "0"])
        .args(["-colorspace", "smpte170m", "-color_primaries", "smpte170m", "-color_trc", "smpte170m", "-color_range", "tv"])
        .args(["-threads", &o.fils])
        .args(["-af", "aresample=48000:async=1:first_pts=0"])
        .args(["-c:a", "aac", "-b:a", "192k", "-ar", "48000", "-ac", "2"])
        .args(["-movflags", "+faststart", "-f", "mp4"])
        .arg(but)
        .stdin(Stdio::null())
        .status()
        .map_err(|e| format!("ffmpeg : {e}"))?;
    if !s.success() {
        return Err(format!("ffmpeg a échoué ({s})"));
    }
    Ok(())
}

/// PSNR moyen (Y, puis global) de `but` contre `source`, image par image.
fn psnr(o: &Options, source: &Path, but: &Path) -> Result<String, String> {
    let r = Command::new("ffmpeg")
        .args(["-nostdin", "-hide_banner", "-threads", &o.fils])
        .arg("-i")
        .arg(but)
        .args(["-threads", &o.fils])
        .arg("-i")
        .arg(source)
        .args(["-lavfi", "[1:v]setpts=N/(30*TB)[s];[0:v]setpts=N/(30*TB)[c];[c][s]psnr", "-f", "null", "-"])
        .output()
        .map_err(|e| format!("ffmpeg : {e}"))?;
    let t = String::from_utf8_lossy(&r.stderr);
    t.lines().rev().find(|l| l.contains("PSNR y:")).map(|l| l[l.find("PSNR").unwrap_or(0)..].to_string()).ok_or_else(|| "PSNR introuvable".into())
}

fn main() {
    if let Err(e) = principal() {
        eprintln!("erreur : {e}");
        std::process::exit(1);
    }
}

fn principal() -> Result<(), String> {
    let o = options()?;
    let movie = entree(&o.jeu, "movie").ok_or_else(|| format!("pas de dossier movie/ dans {}", o.jeu.display()))?;
    let movie_c = movie.canonicalize().map_err(|e| e.to_string())?;
    let jeu_c = o.jeu.canonicalize().map_err(|e| e.to_string())?;
    std::fs::create_dir_all(&o.sortie).map_err(|e| format!("{} : {e}", o.sortie.display()))?;
    let sortie_c = o.sortie.canonicalize().map_err(|e| e.to_string())?;
    if sortie_c == movie_c || sortie_c == jeu_c {
        return Err("la sortie doit être un dossier à part, pas movie/ ni la racine du jeu".into());
    }
    let mut films: Vec<PathBuf> = std::fs::read_dir(&movie)
        .map_err(|e| e.to_string())?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("dat")))
        .filter(|p| o.noms.is_empty() || o.noms.iter().any(|n| p.file_stem().is_some_and(|s| s.to_string_lossy().eq_ignore_ascii_case(n))))
        .collect();
    films.sort();
    if films.is_empty() {
        return Err("aucun film movie/*.dat à convertir".into());
    }
    let mut bilan = Vec::new();
    for source in &films {
        let nom = source.file_stem().unwrap().to_string_lossy().to_lowercase();
        let but = sortie_c.join(format!("{nom}.mp4"));
        if but.exists() && !o.remplacer {
            println!("{nom} : {} existe déjà (--remplacer pour le refaire)", but.display());
            continue;
        }
        let provisoire = sortie_c.join(format!("{nom}.mp4.partiel"));
        let ms = mesurer(source)?;
        println!("{nom} : {} images, son {} Hz de {:.3} à {:.3} s", ms.images, ms.frequence, ms.son.0, ms.son.1);
        let t = Instant::now();
        convertir(&o, source, &provisoire)?;
        let mb = mesurer(&provisoire)?;
        let taille = std::fs::metadata(&provisoire).map(|m| m.len()).unwrap_or(0);
        // Contrôles : même nombre d'images, durée à une image près, image et son à l'instant 0.
        let mut defauts = Vec::new();
        if mb.images != ms.images {
            defauts.push(format!("{} images au lieu de {}", mb.images, ms.images));
        }
        // Le son converti part de 0 (début comblé de silence) et doit finir au même instant
        // que celui de la source, à un bloc AAC près (1024 échantillons).
        if (mb.son.1 - ms.son.1).abs() > 1024.0 / 48000.0 + 0.001 {
            defauts.push(format!("son fini à {:.3} s au lieu de {:.3}", mb.son.1, ms.son.1));
        }
        if mb.debut_image.abs() > 0.0005 || mb.son.0.abs() > 0.0005 {
            defauts.push(format!("début image {:.4} s, son {:.4} s", mb.debut_image, mb.son.0));
        }
        if !defauts.is_empty() {
            return Err(format!("{nom} : {} (fichier laissé en {})", defauts.join(" ; "), provisoire.display()));
        }
        std::fs::rename(&provisoire, &but).map_err(|e| e.to_string())?;
        let mut ligne = format!(
            "{nom} : {} images ({:.3} s), son jusqu'à {:.3} s, {:.1} Mo, converti en {:.0} s",
            mb.images,
            mb.images / 30.0,
            mb.son.1,
            taille as f64 / 1e6,
            t.elapsed().as_secs_f64()
        );
        if o.psnr {
            ligne += &format!(" ; {}", psnr(&o, source, &but)?);
        }
        println!("{ligne}");
        bilan.push(ligne);
    }
    println!("--- bilan ---");
    for l in bilan {
        println!("{l}");
    }
    Ok(())
}
