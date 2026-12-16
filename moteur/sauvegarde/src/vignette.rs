//! Vignettes des emplacements (`[savess file=… width=… height=…]`) : image de l'écran
//! réduite (moyenne des pixels couverts) et écrite en PNG.

/// Réduit une image RGBA `l`×`h` en `l2`×`h2` par moyenne de surface.
pub fn reduire(px: &[u8], l: u32, h: u32, l2: u32, h2: u32) -> Vec<u8> {
    let (l, h, l2, h2) = (l as usize, h as usize, l2.max(1) as usize, h2.max(1) as usize);
    let mut o = vec![0u8; l2 * h2 * 4];
    for y in 0..h2 {
        let (y0, y1) = (y * h / h2, ((y + 1) * h / h2).max(y * h / h2 + 1).min(h));
        for x in 0..l2 {
            let (x0, x1) = (x * l / l2, ((x + 1) * l / l2).max(x * l / l2 + 1).min(l));
            let mut s = [0u64; 4];
            let mut n = 0u64;
            for yy in y0..y1 {
                for xx in x0..x1 {
                    let i = (yy * l + xx) * 4;
                    for c in 0..4 {
                        s[c] += px.get(i + c).copied().unwrap_or(0) as u64;
                    }
                    n += 1;
                }
            }
            let j = (y * l2 + x) * 4;
            for c in 0..4 {
                o[j + c] = (s[c] / n.max(1)) as u8;
            }
        }
    }
    o
}

/// Vignette PNG (RGB opaque, comme une capture d'écran) d'une image RGBA.
pub fn png(px: &[u8], l: u32, h: u32, l2: u32, h2: u32) -> Result<Vec<u8>, String> {
    if px.len() < (l * h * 4) as usize {
        return Err("image trop courte".into());
    }
    let r = reduire(px, l, h, l2, h2);
    let rgb: Vec<u8> = r.chunks_exact(4).flat_map(|p| [p[0], p[1], p[2]]).collect();
    let mut out = Vec::new();
    {
        let mut e = png::Encoder::new(&mut out, l2, h2);
        e.set_color(png::ColorType::Rgb);
        e.set_depth(png::BitDepth::Eight);
        let mut w = e.write_header().map_err(|e| e.to_string())?;
        w.write_image_data(&rgb).map_err(|e| e.to_string())?;
    }
    Ok(out)
}

#[cfg(test)]
mod essais {
    #[test]
    fn reduction() {
        let px: Vec<u8> = (0..16).flat_map(|i| [i * 10, 0, 0, 255]).collect();
        let r = super::reduire(&px, 4, 4, 2, 2);
        assert_eq!(r.len(), 16);
        assert_eq!(r[0], (0 + 10 + 40 + 50) / 4);
        assert!(super::png(&px, 4, 4, 2, 2).unwrap().starts_with(b"\x89PNG"));
    }
}
