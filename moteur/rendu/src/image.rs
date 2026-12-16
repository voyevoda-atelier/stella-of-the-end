//! Images RGBA 8 bits : lecture et écriture PNG.

pub struct Image {
    pub largeur: u32,
    pub hauteur: u32,
    /// RGBA, ligne par ligne, alpha non prémultiplié.
    pub pixels: Vec<u8>,
}

/// Décode un PNG (toute profondeur, palette comprise) en RGBA 8 bits.
pub fn lire_png(octets: &[u8]) -> Result<Image, String> {
    let mut d = png::Decoder::new(std::io::Cursor::new(octets));
    d.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut r = d.read_info().map_err(|e| e.to_string())?;
    let mut buf = vec![0; r.output_buffer_size().ok_or("taille PNG")?];
    let info = r.next_frame(&mut buf).map_err(|e| e.to_string())?;
    let n = info.color_type.samples();
    let mut pixels = Vec::with_capacity((info.width * info.height * 4) as usize);
    for p in buf[..info.buffer_size()].chunks_exact(n) {
        match n {
            1 => pixels.extend_from_slice(&[p[0], p[0], p[0], 255]),
            2 => pixels.extend_from_slice(&[p[0], p[0], p[0], p[1]]),
            3 => pixels.extend_from_slice(&[p[0], p[1], p[2], 255]),
            _ => pixels.extend_from_slice(&p[..4]),
        }
    }
    Ok(Image { largeur: info.width, hauteur: info.height, pixels })
}

pub fn ecrire_png(chemin: &std::path::Path, im: &Image) -> Result<(), String> {
    let mut out = Vec::new();
    {
        let mut e = png::Encoder::new(&mut out, im.largeur, im.hauteur);
        e.set_color(png::ColorType::Rgba);
        e.set_depth(png::BitDepth::Eight);
        let mut w = e.write_header().map_err(|e| e.to_string())?;
        w.write_image_data(&im.pixels).map_err(|e| e.to_string())?;
    }
    std::fs::write(chemin, out).map_err(|e| format!("{}: {e}", chemin.display()))
}
