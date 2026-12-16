//! Mesures d'une police : `cargo run -p stella-texte --example mesurer -- <fichier.otf> <taille> <texte>`
fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let o = std::fs::read(&a[0]).unwrap();
    let f = ab_glyph::FontArc::try_from_vec(o).unwrap();
    let t: f32 = a[1].parse().unwrap();
    let m = stella_texte::mesures(&f, t);
    println!("{m:?}");
    let mut x = 0.0;
    for c in a[2].chars() {
        let tr = stella_texte::tracer(&f, t, c);
        println!("{c} x={x:.1} avance={:.1} trace={:?}", stella_texte::avance(&f, t, c), tr.map(|t| (t.x, t.y, t.largeur, t.hauteur)));
        x += stella_texte::avance(&f, t, c);
    }
    println!("largeur {x:.1}");
}
