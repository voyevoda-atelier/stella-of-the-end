//! Cadrage de l'image du jeu dans la fenêtre : la plus grande image au format du jeu qui
//! tient dans la fenêtre, centrée, entourée de bandes noires (en haut et en bas sur un
//! écran en hauteur ; sur les côtés ou en haut et en bas sur un écran plus large).

/// Rectangle de l'image dans la fenêtre, en pixels entiers.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cadrage {
    /// Taille de la fenêtre (pixels).
    pub fenetre: [u32; 2],
    /// Taille logique du jeu (1920×1080 pour Stella).
    pub jeu: [u32; 2],
    /// Image dans la fenêtre : x, y, largeur, hauteur (pixels).
    pub rect: [u32; 4],
}

impl Cadrage {
    pub fn new(fenetre: [u32; 2], jeu: [u32; 2]) -> Cadrage {
        let (fl, fh) = (fenetre[0].max(1), fenetre[1].max(1));
        let (jl, jh) = (jeu[0].max(1), jeu[1].max(1));
        // Largeur pleine si la fenêtre est plus « haute » que le jeu, sinon hauteur pleine.
        // Calcul en entiers (u64) : pas d'arrondi qui déborde de la fenêtre.
        let (l, h) = if (fl as u64) * (jh as u64) <= (fh as u64) * (jl as u64) {
            (fl, (((fl as u64) * (jh as u64) + (jl as u64) / 2) / jl as u64).clamp(1, fh as u64) as u32)
        } else {
            ((((fh as u64) * (jl as u64) + (jh as u64) / 2) / jh as u64).clamp(1, fl as u64) as u32, fh)
        };
        Cadrage { fenetre: [fl, fh], jeu: [jl, jh], rect: [(fl - l) / 2, (fh - h) / 2, l, h] }
    }

    /// Pixels de la fenêtre par pixel du jeu.
    pub fn echelle(&self) -> f64 {
        self.rect[2] as f64 / self.jeu[0] as f64
    }

    /// Point de la fenêtre (pixels) dans les coordonnées du jeu. Hors de l'image, le point
    /// reste hors de `0..largeur × 0..hauteur` (négatif ou au-delà) : un appui dans les bandes
    /// noires ne touche aucun bouton du jeu mais compte comme un clic.
    pub fn vers_jeu(&self, x: f64, y: f64) -> (f64, f64) {
        let k = self.echelle();
        ((x - self.rect[0] as f64) / k, (y - self.rect[1] as f64) / k)
    }

    /// Point du jeu dans la fenêtre (pixels).
    pub fn vers_fenetre(&self, x: f64, y: f64) -> (f64, f64) {
        let k = self.echelle();
        (x * k + self.rect[0] as f64, y * k + self.rect[1] as f64)
    }

    /// Vrai si le point de la fenêtre tombe dans l'image.
    pub fn dans_image(&self, x: f64, y: f64) -> bool {
        let [rx, ry, rl, rh] = self.rect.map(|v| v as f64);
        x >= rx && x < rx + rl && y >= ry && y < ry + rh
    }
}

#[cfg(test)]
mod essais {
    use super::*;

    #[test]
    fn ecran_presque_carre() {
        // 2400×1800 (4:3) : pleine largeur, bandes en haut et en bas.
        let c = Cadrage::new([2400, 1800], [1920, 1080]);
        assert_eq!(c.rect, [0, 225, 2400, 1350]);
        let (x, y) = c.vers_jeu(1200.0, 900.0);
        assert!((x - 960.0).abs() < 1e-9 && (y - 540.0).abs() < 0.5);
    }

    #[test]
    fn ecran_en_hauteur_et_tourne() {
        let c = Cadrage::new([1200, 2000], [1920, 1080]);
        assert_eq!(c.rect, [0, 662, 1200, 675]);
        assert!(!c.dans_image(600.0, 100.0));
        let (_, y) = c.vers_jeu(600.0, 100.0);
        assert!(y < 0.0);
        // Le même écran tourné (2000×1200, moins large que 16:9) : pleine largeur, bandes en haut et en bas.
        let c = Cadrage::new([2000, 1200], [1920, 1080]);
        assert_eq!(c.rect[3], 1125);
        assert_eq!(c.rect[1], 37);
    }

    #[test]
    fn fenetre_large_et_aller_retour() {
        let c = Cadrage::new([2560, 1080], [1920, 1080]);
        assert_eq!(c.rect, [320, 0, 1920, 1080]);
        let (x, y) = c.vers_fenetre(100.0, 200.0);
        assert_eq!(c.vers_jeu(x, y), (100.0, 200.0));
        // Fenêtre minuscule : jamais de rectangle vide ni débordant.
        let c = Cadrage::new([1, 1], [1920, 1080]);
        assert_eq!(c.rect, [0, 0, 1, 1]);
    }
}
