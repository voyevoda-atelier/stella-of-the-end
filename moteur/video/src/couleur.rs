//! Conversion Y'CbCr → RGBA, à l'identique du moteur d'origine.
//!
//! L'exécutable Windows (Artemis, classe `CTheora`) convertit les images Theora sur le
//! processeur avec les tables de libjpeg (`build_ycc_rgb_table`) : BT.601 **pleine
//! échelle** (Y n'est pas étiré de 16–235 vers 0–255) et chroma **au plus proche** (le
//! pixel `x` de la ligne `y` prend la chroma `(x >> 1, y >> 1)`, sans interpolation). Les
//! constantes ci-dessous sont celles qu'il range dans ses tables au premier chargement
//! (constructeur de `CTheora` dans l'exécutable). L'alpha vaut 255, ou la luma
//! brute du masque `_m` quand il y en a un.
//!
//! Les MP4 plein écran (H.264 BT.709, échelle réduite) ont leur propre conversion
//! ([`ycbcr_video_vers_rgba`]).

use std::sync::OnceLock;

struct Tables {
    /// Cr → R : `1,402 × (Cr − 128)`, arrondi.
    cr_r: [i32; 256],
    /// Cb → B : `1,772 × (Cb − 128)`, arrondi.
    cb_b: [i32; 256],
    /// Cr → G, en virgule fixe 16.16 : `−0,71414 × (Cr − 128)`.
    cr_g: [i32; 256],
    /// Cb → G, en virgule fixe 16.16 avec le demi d'arrondi : `−0,34414 × (Cb − 128) + ½`.
    cb_g: [i32; 256],
}

fn tables() -> &'static Tables {
    static T: OnceLock<Tables> = OnceLock::new();
    T.get_or_init(|| {
        let mut t = Tables { cr_r: [0; 256], cb_b: [0; 256], cr_g: [0; 256], cb_g: [0; 256] };
        // Valeurs de départ et pas relevés dans l'exécutable (mêmes que libjpeg).
        let (mut r, mut b, mut g1, mut g2) = (0xff4d_0b80u32 as i32, 0xff1d_af00u32 as i32, 0x005b_6900i32, 0x002c_8c80i32);
        for i in 0..256 {
            t.cr_r[i] = r >> 16;
            t.cb_b[i] = b >> 16;
            t.cr_g[i] = g1;
            t.cb_g[i] = g2;
            r = r.wrapping_add(0x166e9);
            b = b.wrapping_add(0x1c5a2);
            g1 -= 0xb6d2;
            g2 -= 0x5819;
        }
        t
    })
}

#[inline]
fn borne(v: i32) -> u8 {
    v.clamp(0, 255) as u8
}

/// Un plan d'image : pixels depuis le coin haut gauche, `pas` octets d'une ligne à l'autre.
#[derive(Clone, Copy)]
pub struct Plan<'a> {
    pub donnees: &'a [u8],
    pub pas: usize,
    pub largeur: usize,
    pub hauteur: usize,
}

impl<'a> Plan<'a> {
    #[inline]
    fn ligne(&self, y: usize) -> &'a [u8] {
        &self.donnees[y * self.pas..y * self.pas + self.largeur]
    }
}

/// Table de bornage de l'original : index `v + 512` → `clamp(v, 0, 255)`.
fn bornes() -> &'static [u8; 1280] {
    static B: OnceLock<[u8; 1280]> = OnceLock::new();
    B.get_or_init(|| {
        let mut b = [0u8; 1280];
        for (i, x) in b.iter_mut().enumerate() {
            *x = (i as i32 - 512).clamp(0, 255) as u8;
        }
        b
    })
}

/// Convertit une image Y'CbCr (chroma sous-échantillonnée de `1 << dh` en largeur et
/// `1 << dv` en hauteur) en RGBA comme le moteur d'origine. `alpha` : luma du masque
/// (même taille que l'image), sinon 255.
pub fn ycbcr_vers_rgba(y: Plan, cb: Plan, cr: Plan, dh: u32, dv: u32, alpha: Option<Plan>, sortie: &mut [u8]) {
    let t = tables();
    let b = bornes();
    let (l, h) = (y.largeur, y.hauteur);
    let pas_c = 1usize << dh;
    for j in 0..h {
        let ly = y.ligne(j);
        let lb = cb.ligne((j >> dv).min(cb.hauteur - 1));
        let lr = cr.ligne((j >> dv).min(cr.hauteur - 1));
        let la = alpha.filter(|a| j < a.hauteur && a.largeur >= l).map(|a| a.ligne(j));
        let s = &mut sortie[j * l * 4..(j + 1) * l * 4];
        // Par groupe de pixels qui partagent la même chroma.
        for (k, (gy, gs)) in ly.chunks(pas_c).zip(s.chunks_mut(4 * pas_c)).enumerate() {
            let (vb, vr) = (lb[k] as usize, lr[k] as usize);
            let (dr, dg, db) = (t.cr_r[vr] + 512, ((t.cb_g[vb] + t.cr_g[vr]) >> 16) + 512, t.cb_b[vb] + 512);
            for (m, (&vy, p)) in gy.iter().zip(gs.chunks_exact_mut(4)).enumerate() {
                let vy = vy as i32;
                p[0] = b[(vy + dr) as usize];
                p[1] = b[(vy + dg) as usize];
                p[2] = b[(vy + db) as usize];
                p[3] = match la {
                    Some(a) => a[k * pas_c + m],
                    None => 255,
                };
            }
        }
    }
}

/// Recopie la luma (masques `_m` : niveaux de gris bruts, sans changement d'échelle).
pub fn luma(y: Plan, sortie: &mut [u8]) {
    for j in 0..y.hauteur {
        sortie[j * y.largeur..(j + 1) * y.largeur].copy_from_slice(y.ligne(j));
    }
}

/// Pose la luma d'un masque comme alpha d'une image RGBA déjà convertie.
pub fn appliquer_masque(rgba: &mut [u8], masque: &[u8]) {
    for (p, a) in rgba.chunks_exact_mut(4).zip(masque) {
        p[3] = *a;
    }
}

/// Conversion des vidéos plein écran (H.264) : chroma au plus proche, coefficients BT.709
/// ou BT.601, échelle réduite (« tv », Y de 16 à 235) ou pleine. `pas_chroma` : octets
/// d'un échantillon de chroma au suivant dans une ligne (1 en planaire, 2 quand Cb et Cr
/// sont entrelacés, comme le rendent souvent les décodeurs d'Android). Virgule fixe 16.16.
pub fn ycbcr_video_vers_rgba(y: Plan, cb: Plan, cr: Plan, pas_chroma: usize, bt709: bool, pleine: bool, sortie: &mut [u8]) {
    // Coefficients × 65536 : (Y, Cr→R, Cb→G, Cr→G, Cb→B).
    let (krr, kbg, krg, kbb): (f64, f64, f64, f64) = if bt709 { (1.5748, 0.187324, 0.468124, 1.8556) } else { (1.402, 0.344136, 0.714136, 1.772) };
    // Échelle réduite : Y × 255/219, chroma × 255/224.
    let (ky, kc, y0) = if pleine { (1.0, 1.0, 0) } else { (255.0 / 219.0, 255.0 / 224.0, 16) };
    let f = |x: f64| (x * 65536.0).round() as i64;
    let (ky, krr, kbg, krg, kbb) = (f(ky), f(krr * kc), f(kbg * kc), f(krg * kc), f(kbb * kc));
    let (l, h) = (y.largeur, y.hauteur);
    for j in 0..h {
        let ly = y.ligne(j);
        let lb = cb.ligne((j >> 1).min(cb.hauteur - 1));
        let lr = cr.ligne((j >> 1).min(cr.hauteur - 1));
        let s = &mut sortie[j * l * 4..(j + 1) * l * 4];
        for i in 0..l {
            let vy = (ly[i] as i64 - y0) * ky + 32768;
            let c = (i >> 1) * pas_chroma;
            let (vb, vr) = (lb[c] as i64 - 128, lr[c] as i64 - 128);
            let p = &mut s[i * 4..i * 4 + 4];
            p[0] = borne(((vy + krr * vr) >> 16) as i32);
            p[1] = borne(((vy - kbg * vb - krg * vr) >> 16) as i32);
            p[2] = borne(((vy + kbb * vb) >> 16) as i32);
            p[3] = 255;
        }
    }
}

#[cfg(test)]
mod essais {
    use super::*;

    #[test]
    fn tables_comme_libjpeg() {
        let t = tables();
        // Valeurs de libjpeg (jdcolor.c) pour x = i − 128.
        for i in 0..256i64 {
            let x = i - 128;
            assert_eq!(t.cr_r[i as usize] as i64, (91881 * x + 32768) >> 16);
            assert_eq!(t.cb_b[i as usize] as i64, (116130 * x + 32768) >> 16);
            assert_eq!(t.cr_g[i as usize] as i64, -46802 * x);
            assert_eq!(t.cb_g[i as usize] as i64, -22553 * x + 32768);
        }
    }

    #[test]
    fn video_tv_noir_et_blanc() {
        // Y = 16 → noir, Y = 235 → blanc, chroma neutre, en BT.709 réduite.
        let y: &'static [u8] = &[16, 235, 126, 0];
        let c: &'static [u8] = &[128, 128];
        let p = |d: &'static [u8], l| Plan { donnees: d, pas: l, largeur: l, hauteur: 1 };
        let mut s = [0u8; 16];
        ycbcr_video_vers_rgba(p(y, 4), p(c, 2), p(c, 2), 1, true, false, &mut s);
        assert_eq!(&s[0..4], &[0, 0, 0, 255]);
        assert_eq!(&s[4..8], &[255, 255, 255, 255]);
        assert_eq!(&s[12..16], &[0, 0, 0, 255]);
    }

    #[test]
    fn gris_neutre_inchange() {
        // Chroma neutre : R = G = B = Y, pleine échelle (pas d'étirement).
        let y = [0u8, 16, 128, 235, 255, 7];
        let c = [128u8; 3];
        let mut s = [0u8; 24];
        let p = |d: &'static [u8], l| Plan { donnees: d, pas: l, largeur: l, hauteur: 1 };
        let y: &'static [u8] = Box::leak(Box::new(y));
        let c: &'static [u8] = Box::leak(Box::new(c));
        ycbcr_vers_rgba(p(y, 6), p(c, 3), p(c, 3), 1, 1, None, &mut s);
        for i in 0..6 {
            assert_eq!(&s[i * 4..i * 4 + 4], &[y[i], y[i], y[i], 255]);
        }
    }
}
