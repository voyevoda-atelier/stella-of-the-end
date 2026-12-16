//! Renseignements sur les médias sans les décoder : durée d'un Ogg (Vorbis, Theora),
//! d'un MP4, taille d'une image PNG. Ils servent aux attentes (`wait se=…`, fin de
//! vidéo) et à `get_layer_info` tant que le rendu n'existe pas.

use std::io::{Read, Seek, SeekFrom};
use stella_donnees::Vfs;
use stella_scene::Couche;

fn u32le(d: &[u8], p: usize) -> Option<u32> {
    Some(u32::from_le_bytes(d.get(p..p + 4)?.try_into().ok()?))
}
fn u32be(d: &[u8], p: usize) -> Option<u32> {
    Some(u32::from_be_bytes(d.get(p..p + 4)?.try_into().ok()?))
}

/// Flux d'un Ogg : (numéro de série, durée d'une unité de granule en ms, décalage Theora).
fn entetes_ogg(d: &[u8]) -> Vec<(u32, f64, u32)> {
    let mut v = Vec::new();
    let mut p = 0;
    while p + 27 <= d.len() && &d[p..p + 4] == b"OggS" {
        let drapeaux = d[p + 5];
        let serie = u32le(d, p + 14).unwrap_or(0);
        let nseg = d[p + 26] as usize;
        let segs = &d[p + 27..(p + 27 + nseg).min(d.len())];
        let corps = p + 27 + nseg;
        let taille: usize = segs.iter().map(|&s| s as usize).sum();
        if drapeaux & 2 == 0 {
            break; // fin des pages de début de flux
        }
        let paquet = &d[corps.min(d.len())..(corps + taille).min(d.len())];
        if paquet.len() >= 16 && &paquet[..7] == b"\x01vorbis" {
            if let Some(f) = u32le(paquet, 12)
                && f > 0
            {
                v.push((serie, 1000.0 / f as f64, 0));
            }
        } else if paquet.len() >= 42 && &paquet[..7] == b"\x80theora" {
            let frn = u32be(paquet, 22).unwrap_or(0);
            let frd = u32be(paquet, 26).unwrap_or(1);
            let kfg = (((paquet[40] as u32) & 0x03) << 3) | ((paquet[41] as u32) >> 5);
            if frn > 0 {
                v.push((serie, 1000.0 * frd as f64 / frn as f64, kfg));
            }
        }
        p = corps + taille;
    }
    v
}

/// Durée d'un fichier Ogg en millisecondes (la plus longue de ses flux).
pub fn duree_ogg(d: &[u8]) -> Option<f64> {
    let flux = entetes_ogg(d);
    let mut meilleure: Option<f64> = None;
    for (serie, unite, kfg) in flux {
        // Dernière page de ce flux.
        let mut i = d.len().saturating_sub(27);
        loop {
            if &d[i..i + 4] == b"OggS" && u32le(d, i + 14) == Some(serie) {
                let g = i64::from_le_bytes(d[i + 6..i + 14].try_into().ok()?);
                if g >= 0 {
                    let g = g as u64;
                    let images = if kfg > 0 { (g >> kfg) + (g & ((1u64 << kfg) - 1)) } else { g };
                    let ms = images as f64 * unite;
                    meilleure = Some(meilleure.map_or(ms, |m: f64| m.max(ms)));
                    break;
                }
            }
            if i == 0 {
                break;
            }
            i -= 1;
        }
    }
    meilleure
}

/// Durée d'un MP4 (boîte `mvhd`) lue par sauts dans le fichier.
pub fn duree_mp4<R: Read + Seek>(f: &mut R) -> Option<f64> {
    let fin = f.seek(SeekFrom::End(0)).ok()?;
    let lire_boites = |f: &mut R, debut: u64, fin: u64, cherche: &[u8; 4]| -> Option<(u64, u64)> {
        let mut p = debut;
        while p + 8 <= fin {
            f.seek(SeekFrom::Start(p)).ok()?;
            let mut t = [0u8; 16];
            f.read_exact(&mut t[..8]).ok()?;
            let mut taille = u32::from_be_bytes(t[..4].try_into().ok()?) as u64;
            let mut entete = 8;
            if taille == 1 {
                f.read_exact(&mut t[8..16]).ok()?;
                taille = u64::from_be_bytes(t[8..16].try_into().ok()?);
                entete = 16;
            } else if taille == 0 {
                taille = fin - p;
            }
            if &t[4..8] == cherche {
                return Some((p + entete, p + taille));
            }
            if taille < 8 {
                return None;
            }
            p += taille;
        }
        None
    };
    let (md, mf) = lire_boites(f, 0, fin, b"moov")?;
    let (hd, _) = lire_boites(f, md, mf, b"mvhd")?;
    f.seek(SeekFrom::Start(hd)).ok()?;
    let mut b = [0u8; 32];
    f.read_exact(&mut b).ok()?;
    let (echelle, duree) = if b[0] == 1 {
        (u32::from_be_bytes(b[20..24].try_into().ok()?) as f64, u64::from_be_bytes(b[24..32].try_into().ok()?) as f64)
    } else {
        (u32::from_be_bytes(b[12..16].try_into().ok()?) as f64, u32::from_be_bytes(b[16..20].try_into().ok()?) as f64)
    };
    (echelle > 0.0).then(|| duree / echelle * 1000.0)
}

/// Durée d'une vidéo du jeu (Ogg Theora dans les archives, MP4 en fichier libre).
pub fn duree_video(vfs: &Vfs, chemin: &str) -> Option<f64> {
    let bas = chemin.to_lowercase();
    if bas.ends_with(".mp4") {
        // Chemin absolu : film converti hors du dossier du jeu (`STELLA_FILMS_HD`).
        let absolu = std::path::Path::new(chemin);
        let p = if absolu.is_absolute() { absolu.to_path_buf() } else { vfs.chemin_libre(chemin)? };
        let mut f = std::fs::File::open(p).ok()?;
        return duree_mp4(&mut f);
    }
    if bas.ends_with(".ogv") || bas.ends_with(".ogg") {
        return duree_ogg(&vfs.lire(chemin).ok()?);
    }
    None
}

/// Blocs `tEXt` d'un PNG : (mot-clé, texte en octets).
pub fn textes_png(d: &[u8]) -> Vec<(String, Vec<u8>)> {
    let mut v = Vec::new();
    let mut i = 8;
    while i + 8 <= d.len() {
        let Some(n) = u32be(d, i) else { break };
        let n = n as usize;
        let ty = &d[i + 4..i + 8];
        let Some(c) = d.get(i + 8..i + 8 + n) else { break };
        if ty == b"tEXt"
            && let Some(z) = c.iter().position(|&b| b == 0)
        {
            v.push((String::from_utf8_lossy(&c[..z]).into_owned(), c[z + 1..].to_vec()));
        }
        if ty == b"IEND" {
            break;
        }
        i += 12 + n;
    }
    v
}

/// Largeur et hauteur d'une image PNG (en-tête IHDR).
pub fn taille_png(d: &[u8]) -> Option<(u32, u32)> {
    if d.len() < 24 || &d[1..4] != b"PNG" {
        return None;
    }
    Some((u32be(d, 16)?, u32be(d, 20)?))
}

/// Découpe `clip="x,y,largeur,hauteur"` d'une couche.
pub fn decoupe(c: &Couche) -> Option<[f64; 4]> {
    let v: Vec<f64> = c.proprietes.get("clip")?.split(',').filter_map(|s| s.trim().parse().ok()).collect();
    (v.len() == 4).then(|| [v[0], v[1], v[2], v[3]])
}

/// Taille d'une couche : `width`/`height`, sinon découpe `clip`, sinon l'image.
pub fn taille_couche(vfs: &Vfs, c: &Couche) -> (f64, f64) {
    if let (Some(w), Some(h)) = (c.nombre("width"), c.nombre("height")) {
        return (w, h);
    }
    if let Some(clip) = c.proprietes.get("clip") {
        let v: Vec<f64> = clip.split(',').filter_map(|s| s.trim().parse().ok()).collect();
        if v.len() == 4 {
            return (v[2], v[3]);
        }
    }
    if let Some(f) = &c.fichier
        && let Ok(mut fi) = vfs.lire(f)
    {
        fi.truncate(64);
        if let Some((w, h)) = taille_png(&fi) {
            return (w as f64, h as f64);
        }
    }
    (0.0, 0.0)
}

#[cfg(test)]
mod essais {
    use super::*;

    #[test]
    fn mp4_minimal() {
        // ftyp + moov(mvhd v0 : échelle 1000, durée 2500)
        let mut d = Vec::new();
        d.extend(16u32.to_be_bytes());
        d.extend(b"ftypisom\0\0\0\0");
        let mut mvhd = vec![0u8; 4 + 4 + 4];
        mvhd.extend(1000u32.to_be_bytes());
        mvhd.extend(2500u32.to_be_bytes());
        mvhd.extend([0u8; 80]);
        let taille_mvhd = 8 + mvhd.len() as u32;
        d.extend((8 + taille_mvhd).to_be_bytes());
        d.extend(b"moov");
        d.extend(taille_mvhd.to_be_bytes());
        d.extend(b"mvhd");
        d.extend(mvhd);
        assert_eq!(duree_mp4(&mut std::io::Cursor::new(d)), Some(2500.0));
    }
}
