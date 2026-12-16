//! Implémentation de référence sur processeur, écrite d'après les shaders HLSL de
//! `system/shader/pc/dx11/` (formules recopiées une à une, en f64), pour vérifier le WGSL.
//! Échantillonnage comme Direct3D 11 : bilinéaire, centres des texels en (i + 0,5) / taille,
//! bords collés.

use crate::catalogue::{Constantes, Effet};

/// Image RGBA en flottants (0-1).
#[derive(Clone)]
pub struct ImageF {
    pub largeur: usize,
    pub hauteur: usize,
    pub px: Vec<[f64; 4]>,
}

impl ImageF {
    pub fn depuis_rgba8(largeur: usize, hauteur: usize, octets: &[u8]) -> ImageF {
        let px = octets.chunks_exact(4).map(|c| [c[0] as f64 / 255.0, c[1] as f64 / 255.0, c[2] as f64 / 255.0, c[3] as f64 / 255.0]).collect();
        ImageF { largeur, hauteur, px }
    }

    fn texel(&self, x: i64, y: i64) -> [f64; 4] {
        let x = x.clamp(0, self.largeur as i64 - 1) as usize;
        let y = y.clamp(0, self.hauteur as i64 - 1) as usize;
        self.px[y * self.largeur + x]
    }

    /// `Sample` bilinéaire, bords collés.
    pub fn echantillon(&self, u: f64, v: f64) -> [f64; 4] {
        let x = u * self.largeur as f64 - 0.5;
        let y = v * self.hauteur as f64 - 0.5;
        let (x0, y0) = (x.floor(), y.floor());
        let (fx, fy) = (x - x0, y - y0);
        let (x0, y0) = (x0 as i64, y0 as i64);
        let a = self.texel(x0, y0);
        let b = self.texel(x0 + 1, y0);
        let c = self.texel(x0, y0 + 1);
        let d = self.texel(x0 + 1, y0 + 1);
        let mut r = [0.0; 4];
        for i in 0..4 {
            r[i] = (a[i] * (1.0 - fx) + b[i] * fx) * (1.0 - fy) + (c[i] * (1.0 - fx) + d[i] * fx) * fy;
        }
        r
    }
}

const GRIS: [f64; 3] = [0.298912, 0.586611, 0.114478];

fn dot(c: [f64; 4]) -> f64 {
    c[0] * GRIS[0] + c[1] * GRIS[1] + c[2] * GRIS[2]
}

fn droite(c: [f64; 4], premul: bool) -> [f64; 4] {
    if !premul {
        c
    } else if c[3] > 0.0 {
        [c[0] / c[3], c[1] / c[3], c[2] / c[3], c[3]]
    } else {
        [0.0; 4]
    }
}

fn ajoute(a: [f64; 4], b: [f64; 4], k: f64) -> [f64; 4] {
    [a[0] + b[0] * k, a[1] + b[1] * k, a[2] + b[2] * k, a[3] + b[3] * k]
}

fn fois(a: [f64; 4], k: f64) -> [f64; 4] {
    [a[0] * k, a[1] * k, a[2] * k, a[3] * k]
}

/// Paramètres d'un calcul.
pub struct Entrees<'a> {
    pub effet: Effet,
    pub fore: &'a ImageF,
    pub premul: bool,
    pub user: &'a ImageF,
    pub premul_user: bool,
    pub alpha: f64,
    pub k: Constantes,
}

/// Couleur rendue par le shader de l'original en (u, v), **non prémultipliée et non bornée**.
pub fn shader(e: &Entrees, u: f64, v: f64) -> [f64; 4] {
    let k = |i: usize| e.k[i] as f64;
    let fore = |u: f64, v: f64| droite(e.fore.echantillon(u, v), e.premul);
    let user = |u: f64, v: f64| droite(e.user.echantillon(u, v), e.premul_user);
    let alpha = e.alpha;
    // `float fore_a = fore.a * (1.0 - user.a) + user.a;` puis moyenne ; 0/0 → 0 (NaN écrit en 0).
    let moyenne = |f: [f64; 4], us: [f64; 4], c: [f64; 3], i: usize| {
        let fa = f[3] * (1.0 - us[3]) + us[3];
        if fa > 0.0 { (f[i] * f[3] * (1.0 - us[3]) + c[i] * us[3]) / fa } else { 0.0 }
    };
    match e.effet {
        Effet::Reset => {
            let mut f = fore(u, v);
            f[3] *= alpha;
            f
        }
        Effet::Gray => {
            let f = fore(u, v);
            let g = dot(f);
            [g, g, g, f[3] * alpha]
        }
        Effet::Nega => {
            let f = fore(u, v);
            [1.0 - f[0], 1.0 - f[1], 1.0 - f[2], f[3] * alpha]
        }
        Effet::Blend => {
            let f = fore(u, v);
            let a = (f[0] + f[1] + f[2]) / 3.0;
            [f[0], f[1], f[2], alpha * a]
        }
        Effet::Blend2 => {
            let f = fore(u, v);
            let x = f[0];
            let a = if x > 0.78 { 1.0 - x } else { 1.0 };
            [f[0], f[1], f[2], alpha * a]
        }
        Effet::Cadd => {
            let f = fore(u, v);
            [f[0] + k(0), f[1] + k(1), f[2] + k(2), f[3] * alpha]
        }
        Effet::Cmul => {
            let f = fore(u, v);
            [f[0] * k(0), f[1] * k(1), f[2] * k(2), f[3] * alpha]
        }
        Effet::Rgb => {
            let f = fore(u, v);
            let c = |x: f64, d: f64| if d < 0.0 { 0.0 } else { x + d };
            [c(f[0], k(0)), c(f[1], k(1)), c(f[2], k(2)), f[3] * alpha]
        }
        Effet::Sepia => {
            let f = fore(u, v);
            let g = dot(f);
            [g * k(0), g * k(1), g * k(2), f[3] * alpha]
        }
        Effet::Sepia2 => {
            let f = fore(u, v);
            let g = dot(f);
            [g + k(0), g * k(1), g * k(2), f[3] * alpha]
        }
        Effet::BlurH | Effet::BlurV => {
            let (dx, dy) = if e.effet == Effet::BlurH { (k(8), 0.0) } else { (0.0, k(8)) };
            let mut f = fois(fore(u, v), k(0));
            for i in 1..8 {
                let w = k(i);
                f = ajoute(f, fore(u + dx * i as f64, v + dy * i as f64), w);
                f = ajoute(f, fore(u - dx * i as f64, v - dy * i as f64), w);
            }
            f[3] *= alpha;
            f
        }
        Effet::Mosaic => {
            let w = k(0) * k(1);
            let h = k(0);
            let mut f = fore((u * w).floor() / w, (v * h).floor() / h);
            f[3] *= alpha;
            f
        }
        Effet::Raster => {
            let x = u + ((v * k(1) - k(0)).to_radians()).sin() * k(2);
            let mut f = fore(x, v);
            f[3] *= alpha;
            f
        }
        Effet::Radial => {
            let (cx, cy) = (k(0), k(1));
            let (px, py) = (u - cx, v - cy);
            let dist = (px * px + py * py).sqrt();
            let factor = k(2) / 8.0 * dist;
            let ave = 1.0 / 8.0;
            let mut fadd = [0.0; 4];
            for i in 1..8 {
                let s = 1.0 - factor * i as f64;
                fadd = ajoute(fadd, fore(px * s + cx, py * s + cy), ave);
            }
            let mut f = fois(fore(u, v), ave + (1.0 - ave) * (1.0 - k(3)));
            f = ajoute(f, fadd, k(3));
            f[3] *= alpha;
            f
        }
        Effet::Uzumaki => {
            let (sw, sh) = (k(0), k(1));
            let (cx, cy) = (sw / 2.0, sh / 2.0);
            let (px, py) = (u * sw - cx, v * sh - cy);
            let len = (px * px + py * py).sqrt();
            let (mut uu, mut vv) = (u, v);
            if len < k(3) {
                let uzu = (1.0 - len / k(3)).clamp(0.0, 1.0) * k(2);
                let x = px * uzu.cos() - py * uzu.sin();
                let y = px * uzu.sin() + py * uzu.cos();
                uu = (x + cx) / sw;
                vv = (y + cy) / sh;
            }
            let mut f = fore(uu, vv);
            f[3] *= alpha;
            f
        }
        Effet::Add => {
            let f = fore(u, v);
            let us = user(u, v);
            let m = us[3] * k(0);
            [f[0] + us[0] * m, f[1] + us[1] * m, f[2] + us[2] * m, f[3] * alpha]
        }
        Effet::Screen => {
            let f = fore(u, v);
            let us = user(u, v);
            let c = |i: usize| 1.0 - (1.0 - f[i]) * (1.0 - us[i] * us[3]);
            [c(0), c(1), c(2), f[3] * alpha]
        }
        Effet::Mul => {
            let f = fore(u, v);
            let us = user(u, v);
            let c3 = [us[0], us[1], us[2]];
            let c = |i: usize| f[i] * (moyenne(f, us, c3, i) + (1.0 - k(0)));
            [c(0), c(1), c(2), f[3] * alpha]
        }
        Effet::Compbr | Effet::Compbrc | Effet::Compdk | Effet::Compdkc => {
            let f = fore(u, v);
            let us = user(u, v);
            let clair = matches!(e.effet, Effet::Compbr | Effet::Compbrc);
            let m = |i: usize| if clair { f[i].max(us[i]) } else { f[i].min(us[i]) };
            let c3 = [m(0), m(1), m(2)];
            let c = |i: usize| moyenne(f, us, c3, i) * k(0);
            [c(0), c(1), c(2), f[3] * alpha]
        }
    }
}

/// Sortie attendue du WGSL au centre du pixel (x, y) d'une cible l × h : bornée puis
/// prémultipliée.
pub fn pixel(e: &Entrees, x: usize, y: usize, l: usize, h: usize) -> [f64; 4] {
    let f = shader(e, (x as f64 + 0.5) / l as f64, (y as f64 + 0.5) / h as f64);
    let a = f[3].clamp(0.0, 1.0);
    [f[0].clamp(0.0, 1.0) * a, f[1].clamp(0.0, 1.0) * a, f[2].clamp(0.0, 1.0) * a, a]
}
