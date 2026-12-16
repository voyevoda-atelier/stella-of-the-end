//! Polices du jeu (fichiers OpenType de l'archive, désignés par leur chemin) : mesures
//! pour la mise en page des couches de texte et tracé des caractères en niveaux de gris.
//!
//! Le moteur d'origine dessine avec FreeType (2.4, lié à l'exécutable) ; ici `ab_glyph`
//! pour le tracé, et les mesures refaites avec l'arithmétique entière de FreeType
//! (module [`freetype`]) pour tomber sur les mêmes pixels. La géométrie des lignes
//! (module [`ligne`]) vient du code de l'exécutable.

use ab_glyph::{Font, FontArc, PxScale, ScaleFont};
use std::collections::HashMap;

/// Mesures verticales d'une police à une taille donnée (pixels).
#[derive(Clone, Copy, Debug)]
pub struct Mesures {
    pub montante: f32,
    pub descendante: f32,
    pub interligne: f32,
}

/// Image d'un caractère : couverture 0-255, décalage du coin haut-gauche par rapport au
/// point d'origine (sur la ligne de base).
pub struct Trace {
    pub largeur: u32,
    pub hauteur: u32,
    pub x: i32,
    pub y: i32,
    pub couverture: Vec<u8>,
}

#[derive(Default)]
pub struct Polices {
    polices: HashMap<String, Option<FontArc>>,
    pub manques: Vec<String>,
}

impl Polices {
    /// Police d'un chemin d'archive ; `lire` donne les octets du fichier.
    pub fn police(&mut self, face: &str, lire: &dyn Fn(&str) -> Option<Vec<u8>>) -> Option<FontArc> {
        if !self.polices.contains_key(face) {
            let f = lire(face).and_then(|o| FontArc::try_from_vec(o).ok());
            if f.is_none() {
                self.manques.push(face.to_string());
            }
            self.polices.insert(face.to_string(), f);
        }
        self.polices.get(face).cloned().flatten()
    }
}

/// Échelle : la taille `size` d'Artemis est la hauteur de la cellule (montante +
/// descendante de la table `hhea`), pas la taille em : l'exécutable demande à FreeType
/// une taille de type `FT_SIZE_REQUEST_TYPE_CELL` de hauteur `size` × 64 et de largeur
/// nulle, ce qui donne l'échelle de [`freetype::echelle`].
/// À `size=48` : em de 33,4 pixels (48 × 1000 / 1437), majuscules de 24 à 25 pixels
/// (constaté aussi sur les captures).
pub fn echelle(f: &FontArc, taille: f32) -> PxScale {
    // `PxScale` d'ab_glyph est la hauteur montante + descendante en pixels : on y met
    // exactement l'échelle 16.16 de FreeType.
    PxScale::from(freetype::echelle(f, taille) as f32 / 65536.0 / 64.0 * f.height_unscaled())
}

pub fn mesures(f: &FontArc, taille: f32) -> Mesures {
    let s = f.as_scaled(echelle(f, taille));
    Mesures { montante: s.ascent(), descendante: -s.descent(), interligne: s.line_gap() }
}

pub fn avance(f: &FontArc, taille: f32, c: char) -> f32 {
    let s = f.as_scaled(echelle(f, taille));
    s.h_advance(f.glyph_id(c))
}

pub fn crenage(f: &FontArc, taille: f32, a: char, b: char) -> f32 {
    let s = f.as_scaled(echelle(f, taille));
    s.kern(f.glyph_id(a), f.glyph_id(b))
}

pub fn existe(f: &FontArc, c: char) -> bool {
    f.glyph_id(c).0 != 0
}

/// Trace `c` ; `None` pour un caractère sans dessin (espace).
pub fn tracer(f: &FontArc, taille: f32, c: char) -> Option<Trace> {
    let g = f.glyph_id(c).with_scale_and_position(echelle(f, taille), ab_glyph::point(0.0, 0.0));
    let o = f.outline_glyph(g)?;
    let b = o.px_bounds();
    let (l, h) = (b.width() as u32, b.height() as u32);
    let mut couverture = vec![0u8; (l * h) as usize];
    o.draw(|x, y, v| {
        if x < l && y < h {
            couverture[(y * l + x) as usize] = (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        }
    });
    Some(Trace { largeur: l, hauteur: h, x: b.min.x as i32, y: b.min.y as i32, couverture })
}

/// Mesures de FreeType, refaites en entiers comme lui. Le caractère est chargé sans
/// optimisation de tracé (`FT_Load_Glyph` avec `FT_LOAD_NO_HINTING | FT_LOAD_RENDER`),
/// donc avance non arrondie par FreeType ; c'est l'exécutable qui prend
/// la partie entière.
pub mod freetype {
    use ab_glyph::{Font, FontArc};

    /// `FT_DivFix` (valeurs positives).
    fn div_fix(a: i64, b: i64) -> i64 {
        (a * 65536 + b / 2) / b
    }

    /// `FT_MulFix` (valeurs positives).
    fn mul_fix(a: i64, b: i64) -> i64 {
        (a * b + 0x8000) >> 16
    }

    /// Unités par em, montante et descendante de `hhea` (celles que FreeType prend pour une
    /// police OpenType).
    fn unites(f: &FontArc) -> (i64, i64, i64) {
        let upem = f.units_per_em().unwrap_or(1000.0).round() as i64;
        (upem, f.ascent_unscaled().round() as i64, f.descent_unscaled().round() as i64)
    }

    /// Échelle 16.16 de `FT_Request_Size` pour `FT_SIZE_REQUEST_TYPE_CELL`, hauteur `size`
    /// × 64 (la taille passe par un octet dans l'exécutable), largeur nulle :
    /// `FT_DivFix(size << 6, montante − descendante)`.
    pub fn echelle(f: &FontArc, taille: f32) -> i64 {
        let (_, a, d) = unites(f);
        let t = (taille.max(0.0).round() as i64) & 0xff;
        div_fix(t << 6, (a - d).max(1))
    }

    /// Pixels par em, arrondis comme `FT_Request_Metrics`.
    pub fn ppem(f: &FontArc, taille: f32) -> i64 {
        let (upem, ..) = unites(f);
        (mul_fix(upem, echelle(f, taille)) + 32) >> 6
    }

    /// Montante en pixels gardée par l'exécutable : `y_ppem × ascender / units_per_EM`,
    /// division entière. La ligne de base d'un caractère est à
    /// cette distance du haut de sa cellule (plus le contour).
    pub fn montante(f: &FontArc, taille: f32) -> i32 {
        let (upem, a, _) = unites(f);
        (ppem(f, taille) * a / upem.max(1)) as i32
    }

    /// Avance d'un caractère en pixels entiers : `advance.x >> 6`, avec
    /// `advance.x = FT_MulFix(avance en unités, échelle)` (sans arrondi au pixel).
    pub fn avance(f: &FontArc, taille: f32, c: char) -> i32 {
        let u = f.h_advance_unscaled(f.glyph_id(c)).round() as i64;
        (mul_fix(u, echelle(f, taille)) >> 6) as i32
    }
}

/// Géométrie d'une ligne de texte d'après l'exécutable (`CTextLayer::COneLine::COneBlock` ;
/// cellule d'un caractère, `CFontRenderer` ; largeur d'un caractère, `COneChar`). Les clés sont celles de la balise `font`.
pub mod ligne {
    use std::collections::BTreeMap;

    fn n(p: &BTreeMap<String, String>, k: &str, d: f32) -> f32 {
        p.get(k).and_then(|v| v.trim().parse().ok()).unwrap_or(d)
    }

    /// Hauteur de la bande des furigana et des espaces qui la précèdent et la suivent,
    /// c'est-à-dire l'ordonnée du haut des caractères dans la ligne :
    /// `rubysize + spacetop + rubyshadow + 2 × rubyoutline + spacemiddle`. Elle compte même
    /// sans furigana dans la ligne.
    pub fn haut_caracteres(p: &BTreeMap<String, String>) -> f32 {
        n(p, "rubysize", 0.0) + n(p, "spacetop", 0.0) + n(p, "rubyshadow", 0.0) + 2.0 * n(p, "rubyoutline", 0.0) + n(p, "spacemiddle", 0.0)
    }

    /// Pas entre deux lignes (hauteur d'un bloc) : la bande précédente, puis
    /// `size + shadow + 2 × outline + spacebottom`.
    pub fn pas(p: &BTreeMap<String, String>) -> f32 {
        haut_caracteres(p) + n(p, "size", 24.0) + n(p, "shadow", 0.0) + 2.0 * n(p, "outline", 0.0) + n(p, "spacebottom", 0.0)
    }

    /// Ordonnée, dans la couche, de la ligne de base de la ligne `l` ; `montante` =
    /// [`super::freetype::montante`]. Le caractère est tracé à `outline` pixel du coin de
    /// sa cellule, vers le bas comme vers la droite.
    pub fn base(p: &BTreeMap<String, String>, l: u32, montante: f32) -> f32 {
        n(p, "top", 0.0) + l as f32 * pas(p) + haut_caracteres(p) + montante + n(p, "outline", 0.0).max(0.0).round()
    }

    /// Largeur occupée par un caractère d'avance `avance` (pixels entiers de FreeType) :
    /// `avance + 2 × outline + shadow + kerning`. `kerning` s'ajoute à chaque caractère ;
    /// la largeur d'une ligne retire celui du dernier.
    pub fn largeur(p: &BTreeMap<String, String>, avance: f32) -> f32 {
        avance + 2.0 * n(p, "outline", 0.0).max(0.0).round() + n(p, "shadow", 0.0).max(0.0).round() + n(p, "kerning", 0.0)
    }

    pub fn kerning(p: &BTreeMap<String, String>) -> f32 {
        n(p, "kerning", 0.0)
    }
}
