//! Fichiers WAV : écriture en flottants 32 bits ou en entiers 16 bits, relecture des
//! flottants (essais).

use std::io::{self, Write};
use std::path::Path;

/// Écrit du PCM entrelacé en WAV flottant 32 bits (format 3).
pub fn ecrire_flottant(chemin: &Path, frequence: u32, canaux: u16, v: &[f32]) -> io::Result<()> {
    let mut f = io::BufWriter::new(std::fs::File::create(chemin)?);
    let donnees = (v.len() * 4) as u32;
    entete(&mut f, 3, frequence, canaux, 32, donnees)?;
    for x in v {
        f.write_all(&x.to_le_bytes())?;
    }
    f.flush()
}

/// Écrit du PCM entrelacé en WAV 16 bits (écrêté).
pub fn ecrire_16(chemin: &Path, frequence: u32, canaux: u16, v: &[f32]) -> io::Result<()> {
    let mut f = io::BufWriter::new(std::fs::File::create(chemin)?);
    let donnees = (v.len() * 2) as u32;
    entete(&mut f, 1, frequence, canaux, 16, donnees)?;
    for x in v {
        let e = (x.clamp(-1.0, 1.0) * 32767.0).round() as i16;
        f.write_all(&e.to_le_bytes())?;
    }
    f.flush()
}

fn entete(f: &mut impl Write, format: u16, frequence: u32, canaux: u16, bits: u16, donnees: u32) -> io::Result<()> {
    let bloc = canaux * bits / 8;
    f.write_all(b"RIFF")?;
    f.write_all(&(36 + donnees).to_le_bytes())?;
    f.write_all(b"WAVEfmt ")?;
    f.write_all(&16u32.to_le_bytes())?;
    f.write_all(&format.to_le_bytes())?;
    f.write_all(&canaux.to_le_bytes())?;
    f.write_all(&frequence.to_le_bytes())?;
    f.write_all(&(frequence * bloc as u32).to_le_bytes())?;
    f.write_all(&bloc.to_le_bytes())?;
    f.write_all(&bits.to_le_bytes())?;
    f.write_all(b"data")?;
    f.write_all(&donnees.to_le_bytes())
}

/// Relit un WAV flottant 32 bits écrit par [`ecrire_flottant`] : (fréquence, canaux, PCM).
pub fn lire_flottant(d: &[u8]) -> Option<(u32, u16, Vec<f32>)> {
    if d.len() < 44 || &d[..4] != b"RIFF" || &d[8..16] != b"WAVEfmt " {
        return None;
    }
    let format = u16::from_le_bytes([d[20], d[21]]);
    let canaux = u16::from_le_bytes([d[22], d[23]]);
    let frequence = u32::from_le_bytes(d[24..28].try_into().ok()?);
    if format != 3 || &d[36..40] != b"data" {
        return None;
    }
    let n = u32::from_le_bytes(d[40..44].try_into().ok()?) as usize;
    let v = d.get(44..44 + n)?.as_chunks::<4>().0.iter().map(|c| f32::from_le_bytes(*c)).collect();
    Some((frequence, canaux, v))
}

#[cfg(test)]
mod essais {
    #[test]
    fn aller_retour() {
        let p = std::env::temp_dir().join(format!("stella-son-essai-{}.wav", std::process::id()));
        let v = vec![0.0, 0.25, -0.5, 1.0];
        super::ecrire_flottant(&p, 48000, 2, &v).unwrap();
        let d = std::fs::read(&p).unwrap();
        std::fs::remove_file(&p).ok();
        assert_eq!(super::lire_flottant(&d), Some((48000, 2, v)));
    }
}
