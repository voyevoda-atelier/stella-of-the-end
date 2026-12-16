//! Transformations des couches : position relative au parent, ancre, échelle (pour cent),
//! rotation (degrés, sens horaire), miroirs ; composées du parent aux enfants.

use stella_scene::Couche;

/// Transformation affine du plan : (x, y) → (a·x + c·y + e, b·x + d·y + f).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Affine {
    pub a: f32,
    pub b: f32,
    pub c: f32,
    pub d: f32,
    pub e: f32,
    pub f: f32,
}

impl Affine {
    pub const IDENTITE: Affine = Affine { a: 1.0, b: 0.0, c: 0.0, d: 1.0, e: 0.0, f: 0.0 };

    pub fn translation(x: f32, y: f32) -> Affine {
        Affine { e: x, f: y, ..Self::IDENTITE }
    }
    pub fn echelle(x: f32, y: f32) -> Affine {
        Affine { a: x, d: y, ..Self::IDENTITE }
    }
    /// Rotation de `deg` degrés dans le sens horaire (axe y vers le bas).
    pub fn rotation(deg: f32) -> Affine {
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
    pub fn appliquer(&self, x: f32, y: f32) -> (f32, f32) {
        (self.a * x + self.c * y + self.e, self.b * x + self.d * y + self.f)
    }
}

/// Transformation propre d'une couche (dans le repère de son parent).
pub fn locale(c: &Couche) -> Affine {
    let n = |k: &str| c.nombre_ou(k, Couche::defaut(k)) as f32;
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

/// Rectangle `clip="x,y,w,h"`.
pub fn decoupe(c: &Couche) -> Option<[f32; 4]> {
    let v: Vec<f32> = c.proprietes.get("clip")?.split(',').filter_map(|x| x.trim().parse().ok()).collect();
    (v.len() == 4).then(|| [v[0], v[1], v[2], v[3]])
}

/// Couleur `0xAARRGGBB` ou `0xRRGGBB` (alors opaque), en RGBA 0-1.
pub fn couleur(t: &str) -> Option<[f32; 4]> {
    let h = t.trim().trim_start_matches("0x").trim_start_matches("0X").trim_start_matches('#');
    let v = u32::from_str_radix(h, 16).ok()?;
    let a = if h.len() > 6 { (v >> 24) & 255 } else { 255 };
    Some([((v >> 16) & 255) as f32 / 255.0, ((v >> 8) & 255) as f32 / 255.0, (v & 255) as f32 / 255.0, a as f32 / 255.0])
}

#[cfg(test)]
mod essais {
    use super::*;

    #[test]
    fn composition() {
        let mut c = Couche::default();
        c.proprietes.insert("left".into(), "100".into());
        c.proprietes.insert("top".into(), "50".into());
        c.proprietes.insert("xscale".into(), "200".into());
        c.proprietes.insert("anchorx".into(), "10".into());
        let m = locale(&c);
        // Le point d'ancre reste en place : (10,0) → (110,50).
        assert_eq!(m.appliquer(10.0, 0.0), (110.0, 50.0));
        assert_eq!(m.appliquer(20.0, 0.0), (130.0, 50.0));
        let r = Affine::rotation(90.0).appliquer(1.0, 0.0);
        assert!((r.0).abs() < 1e-6 && (r.1 - 1.0).abs() < 1e-6, "horaire, y vers le bas");
        assert_eq!(couleur("0x80ff0000"), Some([1.0, 0.0, 0.0, 128.0 / 255.0]));
        assert_eq!(couleur("0x00ff00").map(|c| c[3]), Some(1.0));
    }
}
