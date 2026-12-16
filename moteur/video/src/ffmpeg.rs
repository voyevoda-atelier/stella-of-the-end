//! Vidéos plein écran hors Android : l'outil `ffmpeg` déjà installé sur le Mac (processus
//! fils, images brutes sur un tube). Sert aux MP4 H.264 ; le Theora passe par le décodeur
//! intégré.
//!
//! La conversion des couleurs est faite ici, sur l'Y'CbCr brut rendu par ffmpeg, avec la
//! même fonction que sur Android (`couleur::ycbcr_video_vers_rgba`), pour que les deux
//! plateformes donnent les mêmes pixels.

use crate::Source;
use crate::couleur::{self, Plan};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdout, Command, Stdio};

pub(crate) struct SourceFfmpeg {
    chemin: PathBuf,
    gris: bool,
    largeur: u32,
    hauteur: u32,
    cadence: f64,
    bt709: bool,
    pleine: bool,
    enfant: Option<(Child, ChildStdout)>,
    yuv: Vec<u8>,
    /// Numéro de la prochaine image lue sur le tube.
    pos: i64,
    /// Nombre d'images d'après la durée annoncée par le conteneur (indicatif).
    annonce: Option<i64>,
}

impl Drop for SourceFfmpeg {
    fn drop(&mut self) {
        if let Some((mut c, _)) = self.enfant.take() {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
}

/// Durée (s) de la première piste vidéo annoncée par le conteneur.
fn duree(chemin: &Path) -> Option<f64> {
    let o = Command::new("ffprobe").args(["-v", "error", "-select_streams", "v:0", "-show_entries", "stream=duration", "-of", "csv=p=0"]).arg(chemin).output().ok()?;
    String::from_utf8_lossy(&o.stdout).trim().parse().ok()
}

/// (largeur, hauteur, cadence, BT.709, pleine échelle) de la première piste vidéo.
fn sonder(chemin: &Path) -> Result<(u32, u32, f64, bool, bool), String> {
    let o = Command::new("ffprobe")
        .args(["-v", "error", "-select_streams", "v:0", "-show_entries", "stream=width,height,r_frame_rate,color_space,color_range", "-of", "csv=p=0"])
        .arg(chemin)
        .output()
        .map_err(|e| format!("ffprobe : {e}"))?;
    let t = String::from_utf8_lossy(&o.stdout);
    let v: Vec<&str> = t.trim().split(',').collect();
    if v.len() < 3 {
        return Err(format!("ffprobe : réponse inattendue pour {}", chemin.display()));
    }
    let (n, d) = v[2].split_once('/').unwrap_or((v[2], "1"));
    let cadence = n.parse::<f64>().unwrap_or(30.0) / d.parse::<f64>().unwrap_or(1.0).max(1.0);
    let largeur: u32 = v[0].parse().map_err(|_| "largeur")?;
    let hauteur: u32 = v[1].parse().map_err(|_| "hauteur")?;
    // Matrice : toujours BT.601, quelle que soit l'étiquette (voir `crate::FILMS_BT709`).
    let bt709 = crate::FILMS_BT709;
    let pleine = matches!(v.get(4).copied(), Some("pc" | "jpeg"));
    Ok((largeur, hauteur, cadence, bt709, pleine))
}

impl SourceFfmpeg {
    pub(crate) fn ouvrir(chemin: &Path, gris: bool) -> Result<SourceFfmpeg, String> {
        let (largeur, hauteur, cadence, bt709, pleine) = sonder(chemin)?;
        let annonce = duree(chemin).map(|d| (d * cadence).round() as i64).filter(|&n| n > 0);
        let mut s = SourceFfmpeg { chemin: chemin.to_path_buf(), gris, largeur, hauteur, cadence, bt709, pleine, enfant: None, yuv: Vec::new(), pos: 0, annonce };
        s.lancer(0)?;
        Ok(s)
    }

    fn lancer(&mut self, n: i64) -> Result<(), String> {
        if let Some((mut c, _)) = self.enfant.take() {
            let _ = c.kill();
            let _ = c.wait();
        }
        let mut cmd = Command::new("ffmpeg");
        cmd.args(["-v", "error", "-nostdin"]);
        if n > 0 {
            // Recherche exacte (ffmpeg décode depuis l'image clé et jette le reste).
            cmd.args(["-ss", &format!("{:.6}", n as f64 / self.cadence)]);
        }
        let mut c = cmd
            .arg("-i")
            .arg(&self.chemin)
            .args(["-map", "0:v:0", "-f", "rawvideo", "-pix_fmt", "yuv420p", "-"])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("ffmpeg : {e}"))?;
        let s = c.stdout.take().ok_or("ffmpeg : pas de sortie")?;
        self.enfant = Some((c, s));
        self.pos = n;
        Ok(())
    }
}

impl Source for SourceFfmpeg {
    fn largeur(&self) -> u32 {
        self.largeur
    }
    fn hauteur(&self) -> u32 {
        self.hauteur
    }
    fn cadence(&self) -> f64 {
        self.cadence
    }
    fn total(&mut self) -> Option<i64> {
        // Indicatif seulement : le Flux corrige à la fin réelle du flux.
        self.annonce
    }

    fn suivante(&mut self, sortie: &mut [u8]) -> Result<Option<i64>, String> {
        let (l, h) = (self.largeur as usize, self.hauteur as usize);
        let (lc, hc) = (l.div_ceil(2), h.div_ceil(2));
        self.yuv.resize(l * h + 2 * lc * hc, 0);
        let Some((_, s)) = self.enfant.as_mut() else { return Ok(None) };
        if s.read_exact(&mut self.yuv).is_err() {
            if let Some((mut c, _)) = self.enfant.take() {
                let _ = c.wait();
            }
            return Ok(None);
        }
        let (y, reste) = self.yuv.split_at(l * h);
        let (cb, cr) = reste.split_at(lc * hc);
        let py = Plan { donnees: y, pas: l, largeur: l, hauteur: h };
        if self.gris {
            couleur::luma(py, sortie);
        } else {
            let pc = |d| Plan { donnees: d, pas: lc, largeur: lc, hauteur: hc };
            couleur::ycbcr_video_vers_rgba(py, pc(cb), pc(cr), 1, self.bt709, self.pleine, sortie);
        }
        self.pos += 1;
        Ok(Some(self.pos - 1))
    }

    fn aller(&mut self, n: i64) -> Result<(), String> {
        self.lancer(n.max(0))
    }
}

/// Piste son rendue en PCM 16 bits stéréo 48 kHz par un second ffmpeg.
pub(crate) fn audio(chemin: &Path) -> Option<crate::PisteAudio> {
    let o = Command::new("ffprobe")
        .args(["-v", "error", "-select_streams", "a:0", "-show_entries", "stream=sample_rate,channels", "-of", "csv=p=0"])
        .arg(chemin)
        .output()
        .ok()?;
    let t = String::from_utf8_lossy(&o.stdout);
    let mut v = t.trim().split(',');
    let frequence: u32 = v.next()?.parse().ok()?;
    let canaux: u16 = v.next()?.parse().ok()?;
    let mut c = Command::new("ffmpeg")
        .args(["-v", "error", "-nostdin", "-i"])
        .arg(chemin)
        .args(["-map", "0:a:0", "-f", "s16le", "-acodec", "pcm_s16le", "-"])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut s = c.stdout.take()?;
    let (piste, tx) = crate::PisteAudio::nouvelle(frequence, canaux);
    let bloc = (frequence as usize / 50) * canaux as usize; // ~20 ms
    std::thread::Builder::new()
        .name("son video".into())
        .spawn(move || {
            let mut o = vec![0u8; bloc * 2];
            loop {
                let mut lus = 0;
                while lus < o.len() {
                    match s.read(&mut o[lus..]) {
                        Ok(0) | Err(_) => break,
                        Ok(k) => lus += k,
                    }
                }
                if lus < 2 {
                    break;
                }
                let e: Vec<i16> = o[..lus & !1].chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]])).collect();
                if tx.send(e).is_err() {
                    break;
                }
            }
            let _ = c.kill();
            let _ = c.wait();
        })
        .ok()?;
    Some(piste)
}
