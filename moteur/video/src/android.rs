//! Vidéos plein écran sur Android : MediaExtractor + MediaCodec du NDK (`libmediandk`).
//!
//! - Image : le décodeur H.264 rend ses images dans un `AImageReader` (format
//!   `YUV_420_888`) ; on lit les trois plans avec leurs pas (ligne et pixel), ce qui marche
//!   quel que soit l'agencement choisi par le décodeur du téléphone (planaire ou Cb/Cr
//!   entrelacés), puis `couleur::ycbcr_video_vers_rgba` (même conversion que sur Mac).
//! - Son : un second extracteur et un décodeur AAC rendent du PCM 16 bits entrelacé
//!   dans un fil, vers une [`PisteAudio`](crate::PisteAudio).
//!
//! Les clés de format `color-range` et `color-standard` demandent l'API 28 ; l'app
//! demande Android 11 (API 30).

use crate::Source;
use crate::couleur::{self, Plan};
use ndk_sys as n;
use std::ffi::{CStr, CString};
use std::os::fd::AsRawFd;
use std::path::Path;
use std::ptr;

/// Attente d'un tampon du décodeur, en microsecondes.
const ATTENTE_US: i64 = 10_000;

fn ok(s: n::media_status_t, quoi: &str) -> Result<(), String> {
    if s == n::media_status_t::AMEDIA_OK { Ok(()) } else { Err(format!("MediaCodec : {quoi} ({})", s.0)) }
}

fn entier(f: *mut n::AMediaFormat, cle: *const std::os::raw::c_char) -> Option<i32> {
    let mut v = 0;
    unsafe { n::AMediaFormat_getInt32(f, cle, &mut v) }.then_some(v)
}

/// Extracteur ouvert sur un fichier, piste choisie par le début de son type MIME.
struct Extracteur {
    _fichier: std::fs::File,
    ext: *mut n::AMediaExtractor,
    piste: usize,
    format: *mut n::AMediaFormat,
    mime: CString,
}

impl Drop for Extracteur {
    fn drop(&mut self) {
        unsafe {
            if !self.format.is_null() {
                n::AMediaFormat_delete(self.format);
            }
            n::AMediaExtractor_delete(self.ext);
        }
    }
}

impl Extracteur {
    fn ouvrir(chemin: &Path, prefixe: &str) -> Result<Extracteur, String> {
        let fichier = std::fs::File::open(chemin).map_err(|e| format!("{}: {e}", chemin.display()))?;
        let longueur = fichier.metadata().map_err(|e| e.to_string())?.len() as i64;
        let ext = unsafe { n::AMediaExtractor_new() };
        if ext.is_null() {
            return Err("MediaExtractor indisponible".into());
        }
        let mut e = Extracteur { _fichier: fichier, ext, piste: 0, format: ptr::null_mut(), mime: CString::default() };
        ok(unsafe { n::AMediaExtractor_setDataSourceFd(ext, e._fichier.as_raw_fd(), 0, longueur) }, "ouverture")?;
        let pistes = unsafe { n::AMediaExtractor_getTrackCount(ext) };
        for i in 0..pistes {
            let f = unsafe { n::AMediaExtractor_getTrackFormat(ext, i) };
            let mut m: *const std::os::raw::c_char = ptr::null();
            let trouve = unsafe { n::AMediaFormat_getString(f, n::AMEDIAFORMAT_KEY_MIME, &mut m) } && !m.is_null();
            let mime = if trouve { unsafe { CStr::from_ptr(m) }.to_owned() } else { CString::default() };
            if mime.to_string_lossy().starts_with(prefixe) {
                e.piste = i;
                e.format = f;
                e.mime = mime;
                ok(unsafe { n::AMediaExtractor_selectTrack(ext, i) }, "choix de la piste")?;
                return Ok(e);
            }
            unsafe { n::AMediaFormat_delete(f) };
        }
        Err(format!("{} : pas de piste {prefixe}", chemin.display()))
    }

    /// Donne au décodeur le prochain échantillon s'il a un tampon libre ; vrai à la fin.
    fn nourrir(&mut self, codec: *mut n::AMediaCodec) -> bool {
        let idx = unsafe { n::AMediaCodec_dequeueInputBuffer(codec, 0) };
        if idx < 0 {
            return false;
        }
        let mut cap = 0usize;
        let tampon = unsafe { n::AMediaCodec_getInputBuffer(codec, idx as usize, &mut cap) };
        let taille = unsafe { n::AMediaExtractor_readSampleData(self.ext, tampon, cap) };
        if taille < 0 {
            unsafe { n::AMediaCodec_queueInputBuffer(codec, idx as usize, 0, 0, 0, n::AMEDIACODEC_BUFFER_FLAG_END_OF_STREAM as u32) };
            return true;
        }
        let t = unsafe { n::AMediaExtractor_getSampleTime(self.ext) }.max(0);
        unsafe {
            n::AMediaCodec_queueInputBuffer(codec, idx as usize, 0, taille as usize, t as u64, 0);
            n::AMediaExtractor_advance(self.ext);
        }
        false
    }
}

fn decodeur(e: &Extracteur, fenetre: *mut n::ANativeWindow) -> Result<*mut n::AMediaCodec, String> {
    let c = unsafe { n::AMediaCodec_createDecoderByType(e.mime.as_ptr()) };
    if c.is_null() {
        return Err(format!("pas de décodeur pour {}", e.mime.to_string_lossy()));
    }
    if let Err(x) = ok(unsafe { n::AMediaCodec_configure(c, e.format, fenetre, ptr::null_mut(), 0) }, "configuration")
        .and_then(|_| ok(unsafe { n::AMediaCodec_start(c) }, "démarrage"))
    {
        unsafe { n::AMediaCodec_delete(c) };
        return Err(x);
    }
    Ok(c)
}

pub(crate) struct SourceMediaCodec {
    ext: Extracteur,
    codec: *mut n::AMediaCodec,
    lecteur: *mut n::AImageReader,
    gris: bool,
    largeur: u32,
    hauteur: u32,
    cadence: f64,
    bt709: bool,
    pleine: bool,
    fin_entree: bool,
    /// Après une recherche : les images avant cet instant (µs) sont jetées.
    cible_us: i64,
}

impl Drop for SourceMediaCodec {
    fn drop(&mut self) {
        unsafe {
            n::AMediaCodec_stop(self.codec);
            n::AMediaCodec_delete(self.codec);
            n::AImageReader_delete(self.lecteur);
        }
    }
}

impl SourceMediaCodec {
    pub(crate) fn ouvrir(chemin: &Path, gris: bool) -> Result<SourceMediaCodec, String> {
        let ext = Extracteur::ouvrir(chemin, "video/")?;
        let (largeur, hauteur) = unsafe {
            (entier(ext.format, n::AMEDIAFORMAT_KEY_WIDTH).unwrap_or(0), entier(ext.format, n::AMEDIAFORMAT_KEY_HEIGHT).unwrap_or(0))
        };
        if largeur <= 0 || hauteur <= 0 {
            return Err(format!("{} : taille inconnue", chemin.display()));
        }
        let cadence = unsafe { entier(ext.format, n::AMEDIAFORMAT_KEY_FRAME_RATE) }.filter(|&c| c > 0).map_or(30.0, |c| c as f64);
        let mut lecteur = ptr::null_mut();
        ok(
            unsafe { n::AImageReader_new(largeur, hauteur, n::AIMAGE_FORMATS::AIMAGE_FORMAT_YUV_420_888.0 as i32, 4, &mut lecteur) },
            "AImageReader",
        )?;
        let mut fenetre = ptr::null_mut();
        if let Err(e) = ok(unsafe { n::AImageReader_getWindow(lecteur, &mut fenetre) }, "fenêtre de l'AImageReader") {
            unsafe { n::AImageReader_delete(lecteur) };
            return Err(e);
        }
        let codec = match decodeur(&ext, fenetre) {
            Ok(c) => c,
            Err(e) => {
                unsafe { n::AImageReader_delete(lecteur) };
                return Err(e);
            }
        };
        Ok(SourceMediaCodec {
            ext,
            codec,
            lecteur,
            gris,
            largeur: largeur as u32,
            hauteur: hauteur as u32,
            cadence,
            bt709: crate::FILMS_BT709,
            pleine: false,
            fin_entree: false,
            cible_us: 0,
        })
    }

    /// Lit la couleur annoncée par le décodeur (change de format en cours de route).
    fn lire_format(&mut self) {
        let f = unsafe { n::AMediaCodec_getOutputFormat(self.codec) };
        if f.is_null() {
            return;
        }
        unsafe {
            // KEY_COLOR_RANGE : 1 pleine, 2 réduite ; KEY_COLOR_STANDARD : 1 BT.709, 2 et 4 BT.601.
            if let Some(r) = entier(f, n::AMEDIAFORMAT_KEY_COLOR_RANGE) {
                self.pleine = r == 1;
            }
            // KEY_COLOR_STANDARD est ignoré : voir `crate::FILMS_BT709`.
            n::AMediaFormat_delete(f);
        }
    }

    /// Prend l'image rendue dans l'AImageReader et la convertit.
    fn convertir(&self, sortie: &mut [u8]) -> Result<bool, String> {
        let mut image = ptr::null_mut();
        // L'image arrive dans le lecteur peu après `releaseOutputBuffer(…, true)`.
        for _ in 0..200 {
            let s = unsafe { n::AImageReader_acquireNextImage(self.lecteur, &mut image) };
            if s == n::media_status_t::AMEDIA_OK {
                break;
            }
            if s != n::media_status_t::AMEDIA_IMGREADER_NO_BUFFER_AVAILABLE {
                return Err(format!("AImageReader : {}", s.0));
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        if image.is_null() {
            return Ok(false);
        }
        let plan = |i: i32| -> (*mut u8, usize, usize, usize) {
            let (mut d, mut lg, mut pas, mut pp) = (ptr::null_mut(), 0, 0, 0);
            unsafe {
                n::AImage_getPlaneData(image, i, &mut d, &mut lg);
                n::AImage_getPlaneRowStride(image, i, &mut pas);
                n::AImage_getPlanePixelStride(image, i, &mut pp);
            }
            (d, lg.max(0) as usize, pas.max(0) as usize, pp.max(1) as usize)
        };
        let mut rect = n::AImageCropRect { left: 0, top: 0, right: self.largeur as i32, bottom: self.hauteur as i32 };
        unsafe { n::AImage_getCropRect(image, &mut rect) };
        let (l, h) = (self.largeur as usize, self.hauteur as usize);
        let (x0, y0) = (rect.left.max(0) as usize, rect.top.max(0) as usize);
        let (py, pb, pr) = (plan(0), plan(1), plan(2));
        let mut fait = false;
        if !py.0.is_null() && !pb.0.is_null() && !pr.0.is_null() && py.2 > 0 {
            let tranche = |p: (*mut u8, usize, usize, usize)| unsafe { std::slice::from_raw_parts(p.0 as *const u8, p.1) };
            let (dy, db, dr) = (tranche(py), tranche(pb), tranche(pr));
            // Recadrage : on commence au coin du rectangle utile.
            let y = Plan { donnees: &dy[(y0 * py.2 + x0).min(dy.len())..], pas: py.2, largeur: l, hauteur: h };
            let (lc, hc) = (l.div_ceil(2), h.div_ceil(2));
            let decal = |p: (*mut u8, usize, usize, usize)| (y0 / 2) * p.2 + (x0 / 2) * p.3;
            let cb = Plan { donnees: &db[decal(pb).min(db.len())..], pas: pb.2, largeur: (lc - 1) * pb.3 + 1, hauteur: hc };
            let cr = Plan { donnees: &dr[decal(pr).min(dr.len())..], pas: pr.2, largeur: (lc - 1) * pr.3 + 1, hauteur: hc };
            let assez = |p: &Plan| p.donnees.len() >= (p.hauteur - 1) * p.pas + p.largeur;
            if assez(&y) && assez(&cb) && assez(&cr) {
                if self.gris {
                    couleur::luma(y, sortie);
                } else {
                    couleur::ycbcr_video_vers_rgba(y, cb, cr, pb.3, self.bt709, self.pleine, sortie);
                }
                fait = true;
            }
        }
        unsafe { n::AImage_delete(image) };
        if fait { Ok(true) } else { Err("image du décodeur illisible".into()) }
    }
}

impl Source for SourceMediaCodec {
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
        let mut d = 0i64;
        let ok = unsafe { n::AMediaFormat_getInt64(self.ext.format, n::AMEDIAFORMAT_KEY_DURATION, &mut d) };
        // Indicatif seulement : le Flux corrige à la fin réelle du flux.
        (ok && d > 0).then(|| (d as f64 * self.cadence / 1e6).round() as i64)
    }

    fn suivante(&mut self, sortie: &mut [u8]) -> Result<Option<i64>, String> {
        let mut info = n::AMediaCodecBufferInfo { offset: 0, size: 0, presentationTimeUs: 0, flags: 0 };
        loop {
            if !self.fin_entree {
                self.fin_entree = self.ext.nourrir(self.codec);
            }
            let idx = unsafe { n::AMediaCodec_dequeueOutputBuffer(self.codec, &mut info, ATTENTE_US) };
            if idx >= 0 {
                let fin = info.flags & n::AMEDIACODEC_BUFFER_FLAG_END_OF_STREAM as u32 != 0;
                let t = info.presentationTimeUs;
                let jeter = info.size <= 0 || t + 500_000 / self.cadence as i64 <= self.cible_us;
                unsafe { n::AMediaCodec_releaseOutputBuffer(self.codec, idx as usize, !jeter) };
                if !jeter && self.convertir(sortie)? {
                    return Ok(Some((t as f64 * self.cadence / 1e6).round() as i64));
                }
                if fin {
                    return Ok(None);
                }
            } else if idx as i32 == n::AMEDIACODEC_INFO_OUTPUT_FORMAT_CHANGED {
                self.lire_format();
            }
            // AMEDIACODEC_INFO_TRY_AGAIN_LATER et OUTPUT_BUFFERS_CHANGED : on recommence.
        }
    }

    fn aller(&mut self, numero: i64) -> Result<(), String> {
        let t = (numero.max(0) as f64 * 1e6 / self.cadence) as i64;
        unsafe {
            ok(n::AMediaExtractor_seekTo(self.ext.ext, t, n::SeekMode::AMEDIAEXTRACTOR_SEEK_PREVIOUS_SYNC), "recherche")?;
            ok(n::AMediaCodec_flush(self.codec), "vidage")?;
        }
        self.fin_entree = false;
        self.cible_us = t;
        Ok(())
    }
}

/// Piste son : décodage AAC → PCM 16 bits dans un fil.
pub(crate) fn audio(chemin: &Path) -> Option<crate::PisteAudio> {
    let c = chemin.to_path_buf();
    let e = Extracteur::ouvrir(&c, "audio/").ok()?;
    let frequence = entier(e.format, unsafe { n::AMEDIAFORMAT_KEY_SAMPLE_RATE })? as u32;
    let canaux = entier(e.format, unsafe { n::AMEDIAFORMAT_KEY_CHANNEL_COUNT })? as u16;
    // Échantillons d'amorce de l'encodeur AAC (liste d'édition du MP4) : MediaCodec les rend,
    // un lecteur les écarte. Sans cela le son serait en retard de 1024 échantillons (21 ms).
    let amorce = entier(e.format, unsafe { n::AMEDIAFORMAT_KEY_ENCODER_DELAY }).unwrap_or(0).max(0) as usize * canaux as usize;
    drop(e);
    let (piste, tx) = crate::PisteAudio::nouvelle(frequence, canaux);
    std::thread::Builder::new()
        .name("son video".into())
        .spawn(move || {
            let Ok(mut e) = Extracteur::ouvrir(&c, "audio/") else { return };
            let Ok(codec) = decodeur(&e, ptr::null_mut()) else { return };
            let mut info = n::AMediaCodecBufferInfo { offset: 0, size: 0, presentationTimeUs: 0, flags: 0 };
            let mut fin_entree = false;
            let mut a_ecarter = amorce;
            loop {
                if !fin_entree {
                    fin_entree = e.nourrir(codec);
                }
                let idx = unsafe { n::AMediaCodec_dequeueOutputBuffer(codec, &mut info, ATTENTE_US) };
                if idx < 0 {
                    continue;
                }
                let mut taille = 0usize;
                let p = unsafe { n::AMediaCodec_getOutputBuffer(codec, idx as usize, &mut taille) };
                let mut bloc = Vec::new();
                if !p.is_null() && info.size > 0 && (info.offset as usize + info.size as usize) <= taille {
                    // Sortie PCM 16 bits (encodage par défaut des décodeurs audio d'Android).
                    let o = unsafe { std::slice::from_raw_parts(p.add(info.offset as usize), info.size as usize) };
                    bloc = o.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]])).collect();
                    let k = a_ecarter.min(bloc.len());
                    bloc.drain(..k);
                    a_ecarter -= k;
                }
                unsafe { n::AMediaCodec_releaseOutputBuffer(codec, idx as usize, false) };
                if !bloc.is_empty() && tx.send(bloc).is_err() {
                    break;
                }
                if info.flags & n::AMEDIACODEC_BUFFER_FLAG_END_OF_STREAM as u32 != 0 {
                    break;
                }
            }
            unsafe {
                n::AMediaCodec_stop(codec);
                n::AMediaCodec_delete(codec);
            }
        })
        .ok()?;
    Some(piste)
}
