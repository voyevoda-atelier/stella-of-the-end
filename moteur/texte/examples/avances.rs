//! Avances et crénages non mis à l'échelle (unités de la police), une ligne de texte par
//! ligne d'entrée : `cargo run -p stella-texte --example avances -- <fichier.otf> < lignes.txt`.
//! Sortie : pour chaque ligne, `avance:crénage_avec_le_suivant:approche_gauche` séparés par des espaces.
use ab_glyph::Font;
use std::io::BufRead;
fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let f = ab_glyph::FontArc::try_from_vec(std::fs::read(&a[0]).unwrap()).unwrap();
    println!("upem {} hauteur {}", f.units_per_em().unwrap(), f.height_unscaled());
    for l in std::io::stdin().lock().lines() {
        let l = l.unwrap();
        let c: Vec<char> = l.chars().collect();
        let v: Vec<String> = (0..c.len())
            .map(|i| {
                let g = f.glyph_id(c[i]);
                let k = c.get(i + 1).map(|&n| f.kern_unscaled(g, f.glyph_id(n))).unwrap_or(0.0);
                if std::env::var_os("STELLA_GLYPHES").is_some() { format!("{}", g.0) } else { format!("{}:{}:{}", f.h_advance_unscaled(g), k, f.h_side_bearing_unscaled(g)) }
            })
            .collect();
        println!("{}", v.join(" "));
    }
}
