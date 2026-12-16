//! Courbes de volume et de panoramique, à un seul endroit.
//!
//! Établi dans l'exécutable (Rev.3137, profil Windows) :
//!
//! - **Volume d'un son** : `v = floor(maître × Π(facteur / 1000) + 0,5)`, en
//!   flottants simple précision. Le maître est `s.bgmvol` pour la musique et `s.sevol` pour
//!   les effets et les voix (relus à chaque image). Les facteurs d'un son sont
//!   tenus dans une table par clé : 0 = `gain` de la balise, 1 = `s.segain.<canal>` (effets
//!   seulement), -1 = fondu d'entrée ou de sortie (0 → 1000 ou → 0). Un facteur jamais posé
//!   ne compte pas (il vaut 1000).
//! - **Passage à DirectSound** (`IDirectSoundBuffer::SetVolume`) :
//!   `v ≥ 1000` → 0 ; `v < 1` → -10000 ; sinon `floor(20 × log10(v / 1000) × 100 + 0,5)`
//!   centièmes de décibel. DirectSound applique `10^(dB/20)` : **l'amplitude est donc
//!   linéaire, v / 1000**, à 0,01 dB près ; un gain au-dessus de 1000 n'amplifie pas.
//! - **Panoramique** (`SetPan`) : `pan ≥ 1000` → +10000 ; `pan < -999` →
//!   -10000 ; à gauche (`pan < 0`) la voie droite est atténuée de
//!   `20 × log10((pan + 1000) / 1000)` dB, à droite la gauche de `20 × log10((1000 - pan) / 1000)`
//!   dB. Balance linéaire, sans perte au centre.
//!
//! Les fondus (`TTween<int>`) vont linéairement d'une valeur entière à l'autre.

/// Centièmes de décibel (échelle DirectSound) pour un volume 0..1000.
pub fn centiemes_db(v: i32) -> i32 {
    if v >= 1000 {
        0
    } else if v < 1 {
        -10000
    } else {
        ((v as f64 / 1000.0).log10() * 20.0 * 100.0 + 0.5).floor() as i32
    }
}

/// Facteur d'amplitude d'une atténuation DirectSound. -10000 (-100 dB, le minimum de
/// DirectSound) est rendu par un silence exact.
pub fn amplitude_db(c: i32) -> f32 {
    if c <= -10000 { 0.0 } else { 10f64.powf(c as f64 / 2000.0) as f32 }
}

/// Amplitude d'un volume 0..1000.
pub fn amplitude(v: i32) -> f32 {
    amplitude_db(centiemes_db(v))
}

/// Volume entier d'un son : maître et facteurs (chacun sur 1000).
pub fn volume(maitre: i32, facteurs: &[i32]) -> i32 {
    let mut f = maitre as f32;
    for &x in facteurs {
        f = (x as f32 * f) / 1000.0;
    }
    (f + 0.5).floor() as i32
}

/// Valeur DirectSound du panoramique -1000..1000.
pub fn centiemes_pan(p: i32) -> i32 {
    if p >= 1000 {
        10000
    } else if p < -999 {
        -10000
    } else if p < 0 {
        ((((p + 1000) as f64 / 1000.0).log10() * 20.0 * 100.0) + 0.5).floor() as i32
    } else if p == 0 {
        0
    } else {
        ((0.0 - (((1000 - p) as f64 / 1000.0).log10() * 20.0 * 100.0)) + 0.5).floor() as i32
    }
}

/// Amplitudes (gauche, droite) d'un panoramique -1000..1000.
pub fn balance(p: i32) -> (f32, f32) {
    let c = centiemes_pan(p);
    if c < 0 { (1.0, amplitude_db(c)) } else { (amplitude_db(-c), 1.0) }
}

#[cfg(test)]
mod essais {
    use super::*;

    #[test]
    fn volume_lineaire_en_amplitude() {
        assert_eq!(centiemes_db(1000), 0);
        assert_eq!(centiemes_db(1500), 0);
        assert_eq!(centiemes_db(0), -10000);
        assert_eq!(centiemes_db(500), -602);
        assert_eq!(amplitude(0), 0.0);
        assert_eq!(amplitude(1000), 1.0);
        for v in [1, 10, 100, 250, 500, 950, 999] {
            let a = amplitude(v);
            let ideal = v as f32 / 1000.0;
            // 0,01 dB d'arrondi au plus : 0,06 % d'écart relatif.
            assert!((a / ideal - 1.0).abs() < 6e-4, "{v} : {a}");
        }
    }

    #[test]
    fn facteurs() {
        assert_eq!(volume(1000, &[]), 1000);
        assert_eq!(volume(1000, &[950]), 950);
        assert_eq!(volume(800, &[500, 950]), 380);
        assert_eq!(volume(1000, &[333, 333]), 111);
    }

    #[test]
    fn panoramique() {
        assert_eq!(balance(0), (1.0, 1.0));
        assert_eq!(balance(-1000), (1.0, 0.0));
        assert_eq!(balance(1000), (0.0, 1.0));
        let (g, d) = balance(-500);
        assert_eq!(g, 1.0);
        assert!((d - 0.5).abs() < 1e-3);
        let (g, d) = balance(250);
        assert!((g - 0.75).abs() < 1e-3);
        assert_eq!(d, 1.0);
    }
}
