//! Polices d'images `.rft` d'Artemis (`font/gaiji_32.rft`, `font/gaiji_48.rft`).
//!
//! Établi dans l'exécutable (lecture de l'en-tête et recherche d'un caractère ;
//! ouverture de `<face>_<taille>.rft` et lecture des réglages) et vérifié sur les deux
//! fichiers du jeu :
//!
//! ```text
//! 0   "rft0" | "rft1" | "rft2" | "rft3"
//! 4   table d'entrées de 8 octets : u32 position, u32 longueur (petit-boutiste)
//!     une entrée par caractère des plages ci-dessous, mises bout à bout
//! …   données : pour "rft3", l'entrée 0 (caractère 0) désigne un texte de réglages
//!     « [FONT] CLE = valeur » (CRLF) ; chaque autre entrée non vide, une image PNG
//! ```
//!
//! Plages de caractères (bornes incluses) :
//! - `rft3` avec `CHARSET = UTF-8` : U+0000, U+0021–007E, U+0080–D7FF, U+E000–FFFF
//!   (unités UTF-16 du plan de base ; l'entrée 0 = réglages) ;
//! - `rft3` avec un autre jeu : 0x0000, puis les plages Shift-JIS de `rft1` ;
//! - `rft1`, `rft2` : Shift-JIS 0x21–7E, 0xA1–DF, 0x8140–9FFC, 0xE040–EAA4, 0xF040–F9FC ;
//! - `rft0` : idem mais 0x8141 au lieu de 0x8140.
//!
//! Réglages lus par le moteur : `STRIKEOUT_SIZE`, `STRIKEOUT_POSITION`, `UNDERSCORE_SIZE`,
//! `UNDERSCORE_POSITION` (barré et souligné, pixels), `COLOR_32` (0 : images en niveaux de
//! gris = couverture, colorées comme le texte ; 1 : images en couleur dessinées telles
//! quelles), `CHARSET`.
//!
//! Dans Stella, les deux fichiers ne contiennent que les dix **chiffres pleine chasse**
//! U+FF10–FF19, dessinés à la main (PNG gris 8 bits, 22 × 32 et 33 × 48 pixels), et
//! `COLOR_32 = 0`. La balise Lua `gaiji` (`msg/message.lua`) les écrit avec
//! `[font face="font/gaiji" size=48]`, en japonais, en anglais et en chinois.

use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Version {
    Rft0,
    Rft1,
    Rft2,
    Rft3,
}

pub struct PoliceRft {
    octets: Vec<u8>,
    pub version: Version,
    pub reglages: HashMap<String, String>,
    plages: Vec<(u32, u32)>,
}

/// Image d'un caractère : couverture (ou luminance) 0-255, ligne par ligne.
#[derive(Clone, Debug)]
pub struct Glyphe {
    pub largeur: u32,
    pub hauteur: u32,
    /// Niveaux de gris (couverture) si `couleur` est faux, sinon RGBA.
    pub pixels: Vec<u8>,
    pub couleur: bool,
}

const SJIS_0: [(u32, u32); 5] = [(0x21, 0x7e), (0xa1, 0xdf), (0x8141, 0x9ffc), (0xe040, 0xeaa4), (0xf040, 0xf9fc)];
const SJIS_1: [(u32, u32); 5] = [(0x21, 0x7e), (0xa1, 0xdf), (0x8140, 0x9ffc), (0xe040, 0xeaa4), (0xf040, 0xf9fc)];
const UTF_16: [(u32, u32); 4] = [(0, 0), (0x21, 0x7e), (0x80, 0xd7ff), (0xe000, 0xffff)];

fn u32le(o: &[u8], p: usize) -> Option<u32> {
    Some(u32::from_le_bytes(o.get(p..p + 4)?.try_into().ok()?))
}

impl PoliceRft {
    pub fn lire(octets: Vec<u8>) -> Result<PoliceRft, String> {
        let version = match octets.get(..4) {
            Some(b"rft0") => Version::Rft0,
            Some(b"rft1") => Version::Rft1,
            Some(b"rft2") => Version::Rft2,
            Some(b"rft3") => Version::Rft3,
            _ => return Err("en-tête rft absent".into()),
        };
        let mut reglages = HashMap::new();
        let plages: Vec<(u32, u32)> = match version {
            Version::Rft0 => SJIS_0.to_vec(),
            Version::Rft1 | Version::Rft2 => SJIS_1.to_vec(),
            Version::Rft3 => {
                let (pos, long) = (u32le(&octets, 4).ok_or("table tronquée")?, u32le(&octets, 8).ok_or("table tronquée")?);
                let texte = octets.get(pos as usize..(pos + long) as usize).ok_or("réglages hors du fichier")?;
                for ligne in String::from_utf8_lossy(texte).lines() {
                    if let Some((c, v)) = ligne.split_once('=') {
                        reglages.insert(c.trim().to_string(), v.trim().to_string());
                    }
                }
                if reglages.get("CHARSET").map(String::as_str) == Some("UTF-8") {
                    UTF_16.to_vec()
                } else {
                    std::iter::once((0, 0)).chain(SJIS_1).collect()
                }
            }
        };
        Ok(PoliceRft { octets, version, reglages, plages })
    }

    /// Position de l'entrée du code `c` dans la table (calcul de l'original).
    fn entree(&self, c: u32) -> Option<usize> {
        let mut avant = 0usize;
        for &(bas, haut) in &self.plages {
            if bas <= c && c <= haut {
                return Some(4 + 8 * (avant + (c - bas) as usize));
            }
            avant += (haut - bas + 1) as usize;
        }
        None
    }

    /// Octets PNG du caractère (code UTF-16 pour `rft3` en UTF-8, sinon code Shift-JIS).
    pub fn png(&self, code: u32) -> Option<&[u8]> {
        if code == 0 && self.version == Version::Rft3 {
            return None;
        }
        let e = self.entree(code)?;
        let (pos, long) = (u32le(&self.octets, e)?, u32le(&self.octets, e + 4)?);
        if long == 0 {
            return None;
        }
        self.octets.get(pos as usize..pos as usize + long as usize)
    }

    /// Caractères présents (codes).
    pub fn codes(&self) -> Vec<u32> {
        let mut v = Vec::new();
        for &(bas, haut) in &self.plages {
            for c in bas..=haut {
                if self.png(c).is_some() {
                    v.push(c);
                }
            }
        }
        v
    }

    pub fn couleur_32(&self) -> bool {
        self.reglages.get("COLOR_32").and_then(|v| v.parse::<i32>().ok()).unwrap_or(0) != 0
    }

    /// Image décodée d'un caractère Unicode du plan de base (`rft3`, `CHARSET = UTF-8`).
    pub fn glyphe(&self, c: char) -> Option<Glyphe> {
        let code = c as u32;
        if code > 0xffff {
            return None;
        }
        decoder_png(self.png(code)?, self.couleur_32()).ok()
    }

    /// Le caractère au format de `stella_texte::tracer` : couverture 0-255, origine sur la
    /// ligne de base. L'image occupe toute la hauteur de la cellule (`size` d'Artemis =
    /// montante + descendante) ; `montante` = part au-dessus de la ligne de base pour la
    /// police courante à cette taille (`stella_texte::mesures(…).montante`). Avance =
    /// largeur de l'image (déduit : l'image n'a pas d'autre métrique).
    pub fn trace(&self, c: char, montante: f32) -> Option<stella_texte::Trace> {
        let g = self.glyphe(c)?;
        let couverture = if g.couleur { g.pixels.chunks_exact(4).map(|p| p[3]).collect() } else { g.pixels };
        Some(stella_texte::Trace { largeur: g.largeur, hauteur: g.hauteur, x: 0, y: -(montante.round() as i32), couverture })
    }
}

/// Décode un PNG en niveaux de gris (couverture) ou, si `couleur`, en RGBA.
pub fn decoder_png(octets: &[u8], couleur: bool) -> Result<Glyphe, String> {
    let mut d = png::Decoder::new(std::io::Cursor::new(octets));
    d.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut r = d.read_info().map_err(|e| e.to_string())?;
    let mut tampon = vec![0; r.output_buffer_size().ok_or("taille")?];
    let info = r.next_frame(&mut tampon).map_err(|e| e.to_string())?;
    let (l, h) = (info.width, info.height);
    let n = (l * h) as usize;
    let rgba: Vec<[u8; 4]> = match info.color_type {
        png::ColorType::Grayscale => tampon[..n].iter().map(|&v| [v, v, v, 255]).collect(),
        png::ColorType::GrayscaleAlpha => tampon[..2 * n].chunks_exact(2).map(|p| [p[0], p[0], p[0], p[1]]).collect(),
        png::ColorType::Rgb => tampon[..3 * n].chunks_exact(3).map(|p| [p[0], p[1], p[2], 255]).collect(),
        png::ColorType::Rgba => tampon[..4 * n].chunks_exact(4).map(|p| [p[0], p[1], p[2], p[3]]).collect(),
        png::ColorType::Indexed => return Err("palette non développée".into()),
    };
    let pixels = if couleur {
        rgba.iter().flatten().copied().collect()
    } else if matches!(info.color_type, png::ColorType::GrayscaleAlpha | png::ColorType::Rgba) {
        rgba.iter().map(|p| ((p[0] as u32 * p[3] as u32 + 127) / 255) as u8).collect()
    } else {
        rgba.iter().map(|p| p[0]).collect()
    };
    Ok(Glyphe { largeur: l, hauteur: h, pixels, couleur })
}

#[cfg(test)]
mod essais {
    use super::*;

    /// Fabrique un .rft3 synthétique (rien du jeu) : deux caractères, un PNG gris chacun.
    pub fn fabriquer(caracteres: &[(char, u32, u32)]) -> Vec<u8> {
        let nb: usize = UTF_16.iter().map(|(b, h)| (h - b + 1) as usize).sum();
        let mut table = vec![0u8; 8 * nb];
        let mut donnees = Vec::new();
        let base = 4 + table.len();
        let ini = b"[FONT]\r\nCOLOR_32 = 0\r\nCHARSET = UTF-8\r\nUNDERSCORE_SIZE = 1\r\n".to_vec();
        let pos_ini = base;
        donnees.extend_from_slice(&ini);
        table[0..4].copy_from_slice(&(pos_ini as u32).to_le_bytes());
        table[4..8].copy_from_slice(&(ini.len() as u32).to_le_bytes());
        let police = PoliceRft { octets: vec![], version: Version::Rft3, reglages: HashMap::new(), plages: UTF_16.to_vec() };
        for &(c, l, h) in caracteres {
            let mut png_octets = Vec::new();
            {
                let mut e = png::Encoder::new(&mut png_octets, l, h);
                e.set_color(png::ColorType::Grayscale);
                e.set_depth(png::BitDepth::Eight);
                let mut w = e.write_header().unwrap();
                let px: Vec<u8> = (0..l * h).map(|i| (i * 7 % 256) as u8).collect();
                w.write_image_data(&px).unwrap();
            }
            let e = police.entree(c as u32).unwrap() - 4;
            table[e..e + 4].copy_from_slice(&((base + donnees.len()) as u32).to_le_bytes());
            table[e + 4..e + 8].copy_from_slice(&(png_octets.len() as u32).to_le_bytes());
            donnees.extend_from_slice(&png_octets);
        }
        let mut f = b"rft3".to_vec();
        f.extend_from_slice(&table);
        f.extend_from_slice(&donnees);
        f
    }

    #[test]
    fn table_des_plages() {
        let p = PoliceRft { octets: vec![], version: Version::Rft3, reglages: HashMap::new(), plages: UTF_16.to_vec() };
        // Position relevée dans les fichiers du jeu pour U+FF10 (0x7b77c) ; fin de table = 0x7befc.
        assert_eq!(p.entree(0xff10), Some(0x7b77c));
        assert_eq!(p.entree(0xffff).unwrap() + 8, 0x7befc);
        assert_eq!(p.entree(0x20), None);
        assert_eq!(p.entree(0xd800), None);
    }

    #[test]
    fn fichier_synthetique() {
        let f = fabriquer(&[('０', 22, 32), ('９', 22, 32)]);
        let p = PoliceRft::lire(f).unwrap();
        assert_eq!(p.version, Version::Rft3);
        assert_eq!(p.reglages["CHARSET"], "UTF-8");
        assert!(!p.couleur_32());
        assert_eq!(p.codes(), vec![0xff10, 0xff19]);
        let g = p.glyphe('９').unwrap();
        assert_eq!((g.largeur, g.hauteur), (22, 32));
        assert_eq!(g.pixels[3], 21);
        let t = p.trace('０', 25.0).unwrap();
        assert_eq!((t.x, t.y, t.couverture.len()), (0, -25, 22 * 32));
        assert!(p.glyphe('１').is_none());
    }

    /// Lit les vrais fichiers si `STELLA_JEU` désigne le dossier `pfs` extrait.
    #[test]
    fn fichiers_du_joueur() {
        // STELLA_JEU : dossier du jeu (archives .pfs), lu par le Vfs comme dans les autres essais.
        let Ok(d) = std::env::var("STELLA_JEU") else { return };
        let vfs = stella_donnees::Vfs::ouvrir(std::path::Path::new(&d)).unwrap();
        for (n, l, h) in [("gaiji_32.rft", 22, 32), ("gaiji_48.rft", 33, 48)] {
            let p = PoliceRft::lire(vfs.lire(&format!("font/{n}")).unwrap()).unwrap();
            assert_eq!(p.codes(), (0xff10..=0xff19).collect::<Vec<_>>(), "{n}");
            assert!(!p.couleur_32());
            for c in '０'..='９' {
                let g = p.glyphe(c).unwrap();
                assert_eq!((g.largeur, g.hauteur), (l, h), "{n} {c}");
            }
        }
    }
}
