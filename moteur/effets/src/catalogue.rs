//! Catalogue des shaders `[lyshader]` du jeu : nom, numéro dans `effets.wgsl`, constantes
//! (ordre du second `cbuffer` des fichiers `pc/dx11/*.hlsl`) et texture utilisateur.
//!
//! Le jeu les charge tous au démarrage (`image/shader.lua`, `shader_init`) sous le nom du
//! fichier ; `[lyprop shader=<nom>]` les pose sur une couche, `shader=""` les retire.

/// Un effet connu. Le numéro est celui du `switch` de `effets.wgsl`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Effet {
    Reset,
    Gray,
    Nega,
    Blend,
    Blend2,
    Cadd,
    Cmul,
    Rgb,
    Sepia,
    Sepia2,
    BlurH,
    BlurV,
    Mosaic,
    Raster,
    Radial,
    Uzumaki,
    Add,
    Screen,
    Mul,
    Compbr,
    Compbrc,
    Compdk,
    Compdkc,
}

/// Tous les effets, dans l'ordre des numéros.
pub const TOUS: [Effet; 23] = [
    Effet::Reset,
    Effet::Gray,
    Effet::Nega,
    Effet::Blend,
    Effet::Blend2,
    Effet::Cadd,
    Effet::Cmul,
    Effet::Rgb,
    Effet::Sepia,
    Effet::Sepia2,
    Effet::BlurH,
    Effet::BlurV,
    Effet::Mosaic,
    Effet::Raster,
    Effet::Radial,
    Effet::Uzumaki,
    Effet::Add,
    Effet::Screen,
    Effet::Mul,
    Effet::Compbr,
    Effet::Compbrc,
    Effet::Compdk,
    Effet::Compdkc,
];

impl Effet {
    /// Effet d'après le nom donné à `[lyshader id=…]` (le nom du fichier sans extension).
    pub fn depuis_nom(nom: &str) -> Option<Effet> {
        TOUS.iter().copied().find(|e| e.nom() == nom)
    }

    /// Effet d'après le chemin donné à `[lyshader file=…]` (`system/shader/pc/dx11/gray.hlsl`,
    /// `…/mb/gray.glsl`…) : seul le nom du fichier compte.
    pub fn depuis_fichier(chemin: &str) -> Option<Effet> {
        let base = chemin.rsplit(['/', '\\']).next()?;
        let nom = base.split('.').next()?;
        Self::depuis_nom(&nom.to_ascii_lowercase())
    }

    pub fn nom(self) -> &'static str {
        match self {
            Effet::Reset => "reset",
            Effet::Gray => "gray",
            Effet::Nega => "nega",
            Effet::Blend => "blend",
            Effet::Blend2 => "blend2",
            Effet::Cadd => "cadd",
            Effet::Cmul => "cmul",
            Effet::Rgb => "rgb",
            Effet::Sepia => "sepia",
            Effet::Sepia2 => "sepia2",
            Effet::BlurH => "blur_h",
            Effet::BlurV => "blur_v",
            Effet::Mosaic => "mosaic",
            Effet::Raster => "raster",
            Effet::Radial => "radial",
            Effet::Uzumaki => "uzumaki",
            Effet::Add => "add",
            Effet::Screen => "screen",
            Effet::Mul => "mul",
            Effet::Compbr => "compbr",
            Effet::Compbrc => "compbrc",
            Effet::Compdk => "compdk",
            Effet::Compdkc => "compdkc",
        }
    }

    pub fn numero(self) -> u32 {
        TOUS.iter().position(|e| *e == self).unwrap() as u32
    }

    /// Constantes de l'effet et leur place (indice de flottant) dans `Effet.p`.
    /// `weights` occupe 8 places.
    pub fn constantes(self) -> &'static [(&'static str, usize)] {
        match self {
            Effet::Cadd | Effet::Cmul | Effet::Rgb | Effet::Sepia | Effet::Sepia2 => &[("red", 0), ("green", 1), ("blue", 2)],
            Effet::BlurH => &[("weights", 0), ("width", 8)],
            Effet::BlurV => &[("weights", 0), ("height", 8)],
            Effet::Mosaic => &[("size", 0), ("ratio", 1)],
            Effet::Raster => &[("angle", 0), ("inter", 1), ("size", 2)],
            Effet::Radial => &[("ax", 0), ("ay", 1), ("size", 2), ("fade", 3)],
            Effet::Uzumaki => &[("width", 0), ("height", 1), ("size", 2), ("radius", 3)],
            Effet::Add | Effet::Screen | Effet::Mul | Effet::Compbr | Effet::Compbrc | Effet::Compdk | Effet::Compdkc => &[("param", 0)],
            Effet::Reset | Effet::Gray | Effet::Nega | Effet::Blend | Effet::Blend2 => &[],
        }
    }

    /// L'effet lit `textureUser` (image liée par `[lyprop shadertexture="textureUser" textureUser=<couche>]`).
    pub fn texture_utilisateur(self) -> bool {
        matches!(self, Effet::Add | Effet::Screen | Effet::Mul | Effet::Compbr | Effet::Compbrc | Effet::Compdk | Effet::Compdkc)
    }

    /// Absent des versions `pc/` et `mb/` : n'existe qu'avec le profil Direct3D 11.
    pub fn dx11_seulement(self) -> bool {
        self == Effet::Uzumaki
    }
}

/// Constantes d'un effet, rangées comme `Effet.p` du WGSL (16 flottants).
pub type Constantes = [f32; 16];

/// Lit les constantes posées par `[lyprop shaderconstant="a,b,…" a=… b=…]`.
///
/// `liste` est la valeur de `shaderconstant` ; `valeur(nom)` rend l'attribut du même nom.
/// Correspondance **par nom** avec les variables du shader (déduit : `shader.lua` passe
/// pour `radial` tantôt `ax,ay,size,counts`, tantôt `ax,ay,size,fade`, ce qui n'a de sens
/// que par nom ; non vérifié dans l'exécutable). Un nom inconnu du shader est ignoré ; une
/// constante jamais posée vaut 0 (cbuffer à zéro, déduit).
pub fn constantes(effet: Effet, liste: &str, valeur: &dyn Fn(&str) -> Option<String>) -> Constantes {
    let mut c = [0.0; 16];
    for nom in liste.split(',').map(str::trim).filter(|n| !n.is_empty()) {
        let Some(&(_, place)) = effet.constantes().iter().find(|(n, _)| *n == nom) else { continue };
        let Some(v) = valeur(nom) else { continue };
        if nom == "weights" {
            for (i, x) in v.split(',').take(8).enumerate() {
                c[place + i] = x.trim().parse().unwrap_or(0.0);
            }
        } else {
            c[place] = v.trim().parse().unwrap_or(0.0);
        }
    }
    c
}

/// Poids du flou gaussien tels que les calcule `shader_getgauss` (`image/shader.lua`) :
/// 8 valeurs, rayon `n` (au plus 8 points, au-delà l'écart grandit).
/// Le jeu les passe en texte ; utile pour les essais et pour un appelant qui
/// voudrait les recalculer.
pub fn poids_gauss(n: f64) -> [f32; 8] {
    let (mut sz, mut pr) = (n, 2.0f64);
    if sz > 8.0 {
        sz = 8.0;
        pr = n - 6.0;
    }
    let mut w = Vec::new();
    let mut mx = 0.0;
    let mut ct = 0.0f64;
    let mut i = 1.0;
    while i <= sz {
        let wg = (-(ct * ct) / (2.0 * pr * pr)).exp();
        mx += wg;
        ct += 1.0;
        w.push(wg);
        i += 1.0;
    }
    mx = mx * 2.0 - 1.0;
    let mut r = [0.0f32; 8];
    for (i, x) in w.iter().enumerate().take(8) {
        r[i] = (x / mx) as f32;
    }
    r
}

#[cfg(test)]
mod essais {
    use super::*;

    #[test]
    fn noms_et_numeros() {
        for (i, e) in TOUS.iter().enumerate() {
            assert_eq!(e.numero() as usize, i);
            assert_eq!(Effet::depuis_nom(e.nom()), Some(*e));
        }
        assert_eq!(Effet::depuis_fichier("system/shader/pc/dx11/blur_h.hlsl"), Some(Effet::BlurH));
        assert_eq!(Effet::depuis_fichier("system/shader/mb/sepia2.glsl"), Some(Effet::Sepia2));
        assert_eq!(Effet::depuis_fichier("system/shader/pc/fglass.hlsl"), None);
    }

    #[test]
    fn lecture_des_constantes() {
        let attr = |n: &str| match n {
            "ax" => Some("0.5".to_string()),
            "ay" => Some("0.5".to_string()),
            "size" => Some("0.3".to_string()),
            "fade" => Some("1.0".to_string()),
            "counts" => Some("8.0".to_string()),
            _ => None,
        };
        let c = constantes(Effet::Radial, "ax,ay,size,counts", &attr);
        assert_eq!(&c[..4], &[0.5, 0.5, 0.3, 0.0]);
        let c = constantes(Effet::Radial, "ax,ay,size,fade", &attr);
        assert_eq!(&c[..4], &[0.5, 0.5, 0.3, 1.0]);
        let w = |n: &str| (n == "weights").then(|| "0.1,0.2,0.3,0.0,0.0,0.0,0.0,0.0".to_string()).or((n == "width").then(|| "0.0005".to_string()));
        let c = constantes(Effet::BlurH, "weights,width", &w);
        assert_eq!(&c[..3], &[0.1, 0.2, 0.3]);
        assert_eq!(c[8], 0.0005);
    }

    #[test]
    fn gauss_comme_le_lua() {
        // Somme : w0 + 2 Σ wi = 1 (normalisation de shader_getgauss).
        for n in [1.0, 3.0, 8.0, 12.0] {
            let w = poids_gauss(n);
            let s: f32 = w[0] + 2.0 * w[1..].iter().sum::<f32>();
            assert!((s - 1.0).abs() < 1e-5, "{n} : {s}");
        }
        assert_eq!(poids_gauss(2.0)[2], 0.0);
    }
}

#[cfg(test)]
mod validation {
    #[test]
    fn wgsl_valide_par_naga() {
        crate::gpu::valider().unwrap();
    }
}
