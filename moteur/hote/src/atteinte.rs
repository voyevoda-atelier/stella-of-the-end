//! Test d'atteinte d'une couche par le pointeur, comme l'exécutable d'origine
//! (méthode virtuelle des couches) :
//!
//! 1. une couche sans image n'est jamais atteinte ;
//! 2. le point (x + 0,5, y + 0,5) de l'écran est ramené dans le repère de la couche par
//!    l'inverse de sa transformation complète (position, ancre, échelle, rotation, miroirs,
//!    de la racine à la couche) ;
//! 3. il doit tomber dans la couche : 0 ≤ x < largeur, 0 ≤ y < hauteur (taille de la
//!    découpe `clip` s'il y en a une, sinon de l'image) ;
//! 4. on y ajoute l'origine de la découpe, on tronque en entier, et le pixel doit être
//!    dans l'image ;
//! 5. `clickablethreshold` (`lyprop`/`lyc`) : 0 = le rectangle suffit ;
//!    sinon il faut alpha du pixel ≥ seuil (`seuil <= argb >> 24`). Aucune écriture du
//!    champ hors `lyprop` et copie de couche : défaut 0 (déduit ; `ui/favo.lua:159` le
//!    remet d'ailleurs à 0 pour revenir au rectangle).
//!
//! Les alphas des images sont décodés une fois et gardés dans un cache borné.

use crate::moteur::Etat;
use stella_scene::Couche;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

/// Transformation affine : (x, y) → (a·x + c·y + e, b·x + d·y + f). Même modèle que
/// `stella-rendu::geometrie` (non dépendu ici pour ne pas tirer le rendu dans l'hôte).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Affine {
    pub a: f64,
    pub b: f64,
    pub c: f64,
    pub d: f64,
    pub e: f64,
    pub f: f64,
}

impl Affine {
    pub const IDENTITE: Affine = Affine { a: 1.0, b: 0.0, c: 0.0, d: 1.0, e: 0.0, f: 0.0 };

    fn translation(x: f64, y: f64) -> Affine {
        Affine { e: x, f: y, ..Self::IDENTITE }
    }
    fn echelle(x: f64, y: f64) -> Affine {
        Affine { a: x, d: y, ..Self::IDENTITE }
    }
    /// Rotation horaire de `deg` degrés (axe y vers le bas).
    fn rotation(deg: f64) -> Affine {
        let (s, c) = deg.to_radians().sin_cos();
        Affine { a: c, b: s, c: -s, d: c, e: 0.0, f: 0.0 }
    }
    /// `self ∘ o` : applique `o` puis `self`.
    pub fn puis(&self, o: &Affine) -> Affine {
        Affine {
            a: self.a * o.a + self.c * o.b,
            b: self.b * o.a + self.d * o.b,
            c: self.a * o.c + self.c * o.d,
            d: self.b * o.c + self.d * o.d,
            e: self.a * o.e + self.c * o.f + self.e,
            f: self.b * o.e + self.d * o.f + self.f,
        }
    }
    pub fn appliquer(&self, x: f64, y: f64) -> (f64, f64) {
        (self.a * x + self.c * y + self.e, self.b * x + self.d * y + self.f)
    }
    pub fn inverse(&self) -> Option<Affine> {
        let det = self.a * self.d - self.b * self.c;
        if det.abs() < 1e-12 {
            return None;
        }
        let (a, b, c, d) = (self.d / det, -self.b / det, -self.c / det, self.a / det);
        Some(Affine { a, b, c, d, e: -(a * self.e + c * self.f), f: -(b * self.e + d * self.f) })
    }
}

/// Transformation propre d'une couche dans le repère de son parent.
pub fn locale(c: &Couche) -> Affine {
    let n = |k: &str| c.nombre_ou(k, Couche::defaut(k));
    let (ax, ay) = (n("anchorx"), n("anchory"));
    let mut sx = n("xscale") / 100.0;
    let mut sy = n("yscale") / 100.0;
    if n("reversex") != 0.0 {
        sx = -sx;
    }
    if n("reversey") != 0.0 {
        sy = -sy;
    }
    Affine::translation(n("left") + ax, n("top") + ay)
        .puis(&Affine::rotation(n("rotate")))
        .puis(&Affine::echelle(sx, sy))
        .puis(&Affine::translation(-ax, -ay))
}

/// Transformation de la racine à la couche `id` ; `None` si un maillon est invisible.
pub fn absolue(e: &Etat, id: &str) -> Option<Affine> {
    let mut m = Affine::IDENTITE;
    let mut chemin = String::new();
    for morceau in id.split('.') {
        if !chemin.is_empty() {
            chemin.push('.');
        }
        chemin.push_str(morceau);
        if let Some(c) = e.scene.couches.get(&chemin) {
            if !c.visible() {
                return None;
            }
            m = m.puis(&locale(c));
        }
    }
    Some(m)
}

/// Alphas d'une image (une valeur par pixel, ligne par ligne).
pub struct Alphas {
    pub largeur: u32,
    pub hauteur: u32,
    pub a: Vec<u8>,
}

/// Cache borné des alphas décodés : au plus `MAX_OCTETS`, les plus anciens sortent d'abord.
const MAX_OCTETS: usize = 64 * 1024 * 1024;

#[derive(Default)]
struct Cache {
    images: HashMap<String, (Option<Rc<Alphas>>, u64)>,
    octets: usize,
    horloge: u64,
}

thread_local! {
    static CACHE: RefCell<Cache> = RefCell::new(Cache::default());
}

/// Alphas de `fichier` (décodés au premier besoin). `None` : pas une image PNG lisible.
pub fn alphas(e: &Etat, fichier: &str) -> Option<Rc<Alphas>> {
    CACHE.with(|c| {
        let mut c = c.borrow_mut();
        c.horloge += 1;
        let h = c.horloge;
        if let Some((v, t)) = c.images.get_mut(fichier) {
            *t = h;
            return v.clone();
        }
        let v = e.vfs.lire(fichier).ok().and_then(|d| decoder(&d)).map(Rc::new);
        let taille = v.as_ref().map(|a| a.a.len()).unwrap_or(0);
        while c.octets + taille > MAX_OCTETS && !c.images.is_empty() {
            let plus_vieux = c.images.iter().min_by_key(|(_, (_, t))| *t).map(|(k, _)| k.clone());
            if let Some(k) = plus_vieux
                && let Some((Some(a), _)) = c.images.remove(&k)
            {
                c.octets -= a.a.len();
            }
        }
        c.octets += taille;
        c.images.insert(fichier.to_string(), (v.clone(), h));
        v
    })
}

/// Décode un PNG et n'en garde que l'alpha (255 partout s'il n'a pas de canal alpha ni de
/// transparence).
pub fn decoder(d: &[u8]) -> Option<Alphas> {
    let mut dec = png::Decoder::new(std::io::Cursor::new(d));
    dec.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut r = dec.read_info().ok()?;
    let mut buf = vec![0; r.output_buffer_size()?];
    let info = r.next_frame(&mut buf).ok()?;
    let (w, h) = (info.width, info.height);
    let n = (w * h) as usize;
    let a = match info.color_type {
        png::ColorType::Rgba => buf.chunks_exact(4).take(n).map(|p| p[3]).collect(),
        png::ColorType::GrayscaleAlpha => buf.chunks_exact(2).take(n).map(|p| p[1]).collect(),
        _ => vec![255; n],
    };
    Some(Alphas { largeur: w, hauteur: h, a })
}

/// La couche `id` est-elle atteinte au point d'écran (`x`, `y`) ?
pub fn atteinte(e: &Etat, id: &str, x: f64, y: f64) -> bool {
    let Some(c) = e.scene.couches.get(id) else { return false };
    // 1. Sans image, jamais atteinte.
    let Some(fichier) = c.fichier.as_deref() else { return false };
    // 2. Repère de la couche.
    let Some(inv) = absolue(e, id).and_then(|m| m.inverse()) else { return false };
    let (lx, ly) = inv.appliquer(x + 0.5, y + 0.5);
    // 3. Dans la couche.
    let (w, h) = crate::medias::taille_couche(&e.vfs, c);
    if !(lx >= 0.0 && ly >= 0.0 && lx < w && ly < h) {
        return false;
    }
    let seuil = c.nombre_ou("clickablethreshold", 0.0) as i64;
    let image = fichier.to_ascii_lowercase().ends_with(".png").then(|| alphas(e, fichier)).flatten();
    // Vidéo ou image illisible : on garde le rectangle (pas de pixels à lire).
    let Some(im) = image else { return true };
    // 4. Pixel de l'image (origine de la découpe ajoutée, troncature).
    let (cx, cy) = match crate::medias::decoupe(c) {
        Some([dx, dy, _, _]) => (dx, dy),
        None => (0.0, 0.0),
    };
    let (px, py) = ((cx + lx) as i64, (cy + ly) as i64);
    if px < 0 || py < 0 || px >= im.largeur as i64 || py >= im.hauteur as i64 {
        return false;
    }
    // 5. Seuil d'alpha.
    if seuil <= 0 {
        return true;
    }
    let a = im.a[(py as usize) * im.largeur as usize + px as usize] as i64;
    seuil <= a
}

#[cfg(test)]
mod essais {
    use super::*;

    #[test]
    fn inverse_et_composition() {
        let mut c = Couche::default();
        c.proprietes.insert("left".into(), "100".into());
        c.proprietes.insert("top".into(), "50".into());
        c.proprietes.insert("xscale".into(), "200".into());
        c.proprietes.insert("rotate".into(), "90".into());
        let m = locale(&c);
        let i = m.inverse().unwrap();
        let (x, y) = m.appliquer(7.0, 3.0);
        let (a, b) = i.appliquer(x, y);
        assert!((a - 7.0).abs() < 1e-9 && (b - 3.0).abs() < 1e-9);
    }

    fn png(w: u32, h: u32, alpha: impl Fn(u32, u32) -> u8) -> Vec<u8> {
        let mut d = Vec::new();
        let mut px = Vec::new();
        for y in 0..h {
            for x in 0..w {
                px.extend([200, 200, 200, alpha(x, y)]);
            }
        }
        {
            let mut enc = png::Encoder::new(&mut d, w, h);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            enc.write_header().unwrap().write_image_data(&px).unwrap();
        }
        d
    }

    fn etat_avec(images: &[(&str, Vec<u8>)]) -> Etat {
        let dossier = std::env::temp_dir().join(format!("stella-atteinte-{}", std::process::id()));
        std::fs::create_dir_all(dossier.join("image")).unwrap();
        for (n, d) in images {
            std::fs::write(dossier.join(n), d).unwrap();
        }
        let config = crate::moteur::Config {
            achat: crate::ticket::Achat::pour(&dossier),
            dossier_jeu: dossier.clone(),
            dossier_sauvegarde: dossier.join("sav"),
            plateforme: "windows".into(),
            section_ini: "windows".into(),
        };
        let vfs = Rc::new(stella_donnees::Vfs::ouvrir(&dossier).unwrap());
        Etat::nouveau(vfs, config, 1920, 1080)
    }

    fn couche(fichier: Option<&str>, props: &[(&str, &str)]) -> Couche {
        let mut c = Couche { fichier: fichier.map(str::to_string), ..Couche::default() };
        for (k, v) in props {
            c.proprietes.insert(k.to_string(), v.to_string());
        }
        c
    }

    /// Deux pétales qui se chevauchent par leur rectangle (menu en roue) : avec un seuil,
    /// seule la partie opaque compte ; sans seuil, le rectangle suffit.
    #[test]
    fn seuil_echelle_rotation_decoupe() {
        // Disque de rayon 50 dans 100×100, transparent ailleurs.
        let disque = png(100, 100, |x, y| {
            let (dx, dy) = (x as f64 - 49.5, y as f64 - 49.5);
            if dx * dx + dy * dy <= 2500.0 { 255 } else { 0 }
        });
        // Planche 200×100 : moitié gauche transparente, moitié droite opaque.
        let planche = png(200, 100, |x, _| if x >= 100 { 255 } else { 0 });
        let mut e = etat_avec(&[("image/disque.png", disque), ("image/planche.png", planche)]);
        let co = &mut e.scene.couches;
        co.insert("5".into(), couche(None, &[("left", "100"), ("top", "100")]));
        co.insert("5.a".into(), couche(Some("image/disque.png"), &[("clickablethreshold", "1")]));
        // Coin du rectangle (5, 5) : transparent.
        assert!(!atteinte(&e, "5.a", 105.0, 105.0));
        assert!(atteinte(&e, "5.a", 150.0, 150.0));
        // Sans seuil : le rectangle suffit.
        e.scene.couches.get_mut("5.a").unwrap().proprietes.remove("clickablethreshold");
        assert!(atteinte(&e, "5.a", 105.0, 105.0));
        // Seuil 255 : alpha 255 atteint.
        e.scene.couches.get_mut("5.a").unwrap().proprietes.insert("clickablethreshold".into(), "255".into());
        assert!(atteinte(&e, "5.a", 150.0, 150.0));
        // Échelle 200 % : le disque couvre (100..300) ; (290, 200) est dedans, (300, 300) dehors.
        e.scene.couches.get_mut("5.a").unwrap().proprietes.insert("xscale".into(), "200".into());
        e.scene.couches.get_mut("5.a").unwrap().proprietes.insert("yscale".into(), "200".into());
        assert!(atteinte(&e, "5.a", 290.0, 200.0));
        assert!(!atteinte(&e, "5.a", 105.0, 105.0));
        // Rotation de 90° autour de l'ancre (0,0) : le carré va de x=0..100 à x=-100..0.
        let p = &mut e.scene.couches.get_mut("5.a").unwrap().proprietes;
        p.insert("xscale".into(), "100".into());
        p.insert("yscale".into(), "100".into());
        p.insert("rotate".into(), "90".into());
        assert!(atteinte(&e, "5.a", 50.0, 150.0));
        assert!(!atteinte(&e, "5.a", 150.0, 150.0));
        // Découpe : la moitié droite de la planche (opaque) affichée en 100×100.
        e.scene.couches.insert("6".into(), couche(Some("image/planche.png"), &[("clip", "100,0,100,100"), ("clickablethreshold", "1"), ("left", "500")]));
        assert!(atteinte(&e, "6", 510.0, 10.0));
        assert!(!atteinte(&e, "6", 610.0, 10.0), "hors de la découpe");
        // Sans découpe, la moitié gauche est transparente.
        e.scene.couches.get_mut("6").unwrap().proprietes.remove("clip");
        assert!(!atteinte(&e, "6", 510.0, 10.0));
        // Couche sans image : jamais atteinte, même avec une taille.
        e.scene.couches.insert("7".into(), couche(None, &[("width", "100"), ("height", "100")]));
        assert!(!atteinte(&e, "7", 10.0, 10.0));
        // Parent invisible : non atteinte.
        e.scene.couches.get_mut("5").unwrap().proprietes.insert("visible".into(), "0".into());
        assert!(!atteinte(&e, "5.a", 50.0, 150.0));
    }

    #[test]
    fn png_alpha() {
        // PNG 2×1 RGBA : pixel opaque puis transparent.
        let mut d = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut d, 2, 1);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            let mut w = enc.write_header().unwrap();
            w.write_image_data(&[255, 0, 0, 255, 0, 0, 0, 0]).unwrap();
        }
        let a = decoder(&d).unwrap();
        assert_eq!((a.largeur, a.hauteur, a.a.clone()), (2, 1, vec![255, 0]));
    }
}
