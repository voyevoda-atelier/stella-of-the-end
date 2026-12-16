//! Décodage Ogg Vorbis (lewton) paquet par paquet, à la longueur exacte du flux.
//!
//! Longueur d'un flux : celle que fixe la granule de sa dernière page. Le dernier paquet est
//! raccourci pour s'y arrêter (règle de la spécification Vorbis, appliquée par libvorbis, que
//! l'exécutable d'Artemis embarque, et par FFmpeg). Le début n'est jamais raccourci : les
//! fichiers du jeu commencent tous à 0.
//!
//! Piège (vérifié sur les 4 846 sons du jeu) : lewton ne répartit pas les
//! trames entre paquets comme libvorbis. Un bloc long suivi d'un bloc court rend chez lui
//! 448 trames de plus (1472 au lieu de 1024), que le bloc court rend en moins (128 au lieu
//! de 576). Les granules des pages, calculées à la manière de libvorbis, paraissent donc
//! « en retard » de 448 trames sur le compte de lewton à la fin de 66 pages, sans que le
//! fichier soit fautif. Appliquer les règles de rognage de libvorbis aux comptes de lewton
//! coupe à tort 448 trames au milieu de la première page ou laisse une fin trop longue
//! (mesuré : sauts audibles aux jonctions `_a`→`_b` de 4 musiques). Seule la granule finale
//! est donc utilisée, sur le total.
//!
//! Deux usages :
//! - [`Flux`] : décodage au fil de la lecture (musiques, longs effets), depuis les octets
//!   compressés gardés en mémoire ;
//! - [`decoder_tout`] : tout le fichier en PCM (effets courts, voix).

use lewton::audio::{PreviousWindowRight, get_decoded_sample_count, read_audio_packet_generic};
use lewton::header::{IdentHeader, SetupHeader, read_header_comment, read_header_ident, read_header_setup};
use lewton::samples::InterleavedSamples;
use ogg::PacketReader;
use std::collections::VecDeque;
use std::io::Cursor;
use std::sync::Arc;

/// Octets d'un fichier, partagés entre les lectures (une boucle relit le même fichier).
pub type Octets = Arc<[u8]>;

/// PCM flottant entrelacé, en mémoire.
#[derive(Debug, Clone)]
pub struct Pcm {
    pub canaux: usize,
    pub frequence: u32,
    /// Échantillons entrelacés, `trames × canaux`.
    pub echantillons: Arc<Vec<f32>>,
}

impl Pcm {
    pub fn trames(&self) -> u64 {
        (self.echantillons.len() / self.canaux.max(1)) as u64
    }
}

/// Position de granule de la dernière page du fichier (= nombre de trames d'un flux qui
/// commence à 0), sans rien décoder.
pub fn granule_finale(d: &[u8]) -> Option<u64> {
    let mut i = d.len().checked_sub(27)?;
    loop {
        if &d[i..i + 4] == b"OggS" {
            let g = i64::from_le_bytes(d[i + 6..i + 14].try_into().ok()?);
            if g >= 0 {
                return Some(g as u64);
            }
        }
        if i == 0 {
            return None;
        }
        i -= 1;
    }
}

/// Canaux et fréquence lus dans l'en-tête d'identification.
pub fn entete(d: &[u8]) -> Result<(usize, u32), String> {
    let mut r = PacketReader::new(Cursor::new(d));
    let p = r.read_packet_expected().map_err(|e| format!("Ogg : {e:?}"))?;
    let id = read_header_ident(&p.data).map_err(|e| format!("Vorbis : {e:?}"))?;
    Ok((id.audio_channels as usize, id.audio_sample_rate))
}

/// Longueur rendue, paquet par paquet : la fin du flux s'arrête à la granule finale.
#[derive(Debug, Clone, Default)]
pub struct Comptable {
    /// Trames rendues jusqu'ici.
    cumul: u64,
}

impl Comptable {
    /// Un paquet qui rend `n` trames : renvoie les trames à retirer à sa fin.
    pub fn paquet(&mut self, n: u64, granule: u64, fin_de_flux: bool) -> u64 {
        let fin = if fin_de_flux { (self.cumul + n).saturating_sub(granule).min(n) } else { 0 };
        self.cumul += n - fin;
        fin
    }
}

/// Longueur exacte (trames) d'un Ogg Vorbis, sans décoder (en-têtes de paquets seulement).
pub fn longueur(d: &[u8]) -> Result<u64, String> {
    let mut r = PacketReader::new(Cursor::new(d));
    let p = r.read_packet_expected().map_err(erreur)?;
    let serie = p.stream_serial();
    let ident = read_header_ident(&p.data).map_err(erreur)?;
    r.read_packet_expected().map_err(erreur)?;
    let p = r.read_packet_expected().map_err(erreur)?;
    let setup = read_header_setup(&p.data, ident.audio_channels, (ident.blocksize_0, ident.blocksize_1)).map_err(erreur)?;
    let mut c = Comptable::default();
    let mut premier = true;
    let mut total = 0u64;
    while let Some(p) = r.read_packet().map_err(erreur)? {
        if p.stream_serial() != serie {
            continue;
        }
        let n = if premier { 0 } else { get_decoded_sample_count(&ident, &setup, &p.data).map_err(erreur)? as u64 };
        premier = false;
        total += n - c.paquet(n, p.absgp_page(), p.last_in_stream());
        if p.last_in_stream() {
            break;
        }
    }
    Ok(total)
}

/// Durée exacte en millisecondes et fréquence d'un Ogg Vorbis.
pub fn duree_ms(d: &[u8]) -> Result<f64, String> {
    let (_, f) = entete(d)?;
    Ok(longueur(d)? as f64 * 1000.0 / f.max(1) as f64)
}

/// Décodeur au fil de la lecture.
pub struct Flux {
    octets: Octets,
    lecteur: PacketReader<Cursor<Octets>>,
    ident: IdentHeader,
    setup: SetupHeader,
    fenetre: PreviousWindowRight,
    serie: u32,
    pub canaux: usize,
    pub frequence: u32,
    /// Trames décodées pas encore rendues (entrelacées).
    tampon: VecDeque<f32>,
    comptable: Comptable,
    fini: bool,
    /// Trames rendues depuis le début du fichier.
    pub trames_lues: u64,
}

fn erreur<E: std::fmt::Debug>(e: E) -> String {
    format!("Vorbis : {e:?}")
}

impl Flux {
    pub fn ouvrir(octets: Octets) -> Result<Flux, String> {
        let mut lecteur = PacketReader::new(Cursor::new(octets.clone()));
        let p = lecteur.read_packet_expected().map_err(erreur)?;
        let serie = p.stream_serial();
        let ident = read_header_ident(&p.data).map_err(erreur)?;
        let p = lecteur.read_packet_expected().map_err(erreur)?;
        read_header_comment(&p.data).map_err(erreur)?;
        let p = lecteur.read_packet_expected().map_err(erreur)?;
        let setup = read_header_setup(&p.data, ident.audio_channels, (ident.blocksize_0, ident.blocksize_1)).map_err(erreur)?;
        let canaux = ident.audio_channels as usize;
        if canaux == 0 {
            return Err("Vorbis : aucun canal".into());
        }
        Ok(Flux {
            octets,
            lecteur,
            frequence: ident.audio_sample_rate,
            ident,
            setup,
            fenetre: PreviousWindowRight::new(),
            serie,
            canaux,
            tampon: VecDeque::new(),
            comptable: Comptable::default(),
            fini: false,
            trames_lues: 0,
        })
    }

    /// Longueur exacte du fichier en trames (sans décoder).
    pub fn longueur(&self) -> Result<u64, String> {
        longueur(&self.octets)
    }

    /// Repart du début du fichier (boucle).
    pub fn rembobiner(&mut self) -> Result<(), String> {
        *self = Flux::ouvrir(self.octets.clone())?;
        Ok(())
    }

    /// Décode le paquet suivant dans le tampon. Faux à la fin du flux.
    fn paquet(&mut self) -> Result<bool, String> {
        if self.fini {
            return Ok(false);
        }
        let p = loop {
            match self.lecteur.read_packet().map_err(erreur)? {
                Some(p) if p.stream_serial() == self.serie => break p,
                Some(_) => continue,
                None => {
                    self.fini = true;
                    return Ok(false);
                }
            }
        };
        let s: InterleavedSamples<f32> = read_audio_packet_generic(&self.ident, &self.setup, &p.data, &mut self.fenetre).map_err(erreur)?;
        let mut v = s.samples;
        let n = (v.len() / self.canaux) as u64;
        let fin = self.comptable.paquet(n, p.absgp_page(), p.last_in_stream());
        v.truncate(((n - fin) as usize) * self.canaux);
        self.tampon.extend(v);
        if p.last_in_stream() {
            self.fini = true;
        }
        Ok(true)
    }

    /// Ajoute au plus `trames` trames à `sortie`. Renvoie le nombre de trames ajoutées
    /// (moins que demandé seulement à la fin du flux).
    pub fn lire(&mut self, sortie: &mut Vec<f32>, trames: usize) -> Result<usize, String> {
        let voulu = trames * self.canaux;
        let mut fait = 0;
        while fait < voulu {
            if self.tampon.is_empty() && !self.paquet()? && self.tampon.is_empty() {
                break;
            }
            let k = (voulu - fait).min(self.tampon.len());
            sortie.extend(self.tampon.drain(..k));
            fait += k;
        }
        let t = fait / self.canaux;
        self.trames_lues += t as u64;
        Ok(t)
    }

    /// Avance de `trames` trames sans les garder (reprise à une position).
    pub fn sauter(&mut self, mut trames: u64) -> Result<u64, String> {
        let mut jete = Vec::new();
        let mut fait = 0;
        while trames > 0 {
            jete.clear();
            let k = self.lire(&mut jete, trames.min(1 << 16) as usize)? as u64;
            if k == 0 {
                break;
            }
            trames -= k;
            fait += k;
        }
        Ok(fait)
    }
}

/// Décode tout un fichier en mémoire.
pub fn decoder_tout(octets: Octets) -> Result<Pcm, String> {
    let mut f = Flux::ouvrir(octets)?;
    let mut v = Vec::new();
    while f.lire(&mut v, 1 << 16)? > 0 {}
    Ok(Pcm { canaux: f.canaux, frequence: f.frequence, echantillons: Arc::new(v) })
}

#[cfg(test)]
mod essais {
    use super::*;

    #[test]
    fn granule_sur_page_fabriquee() {
        // Deux pages minimales : la seconde porte la granule 4800.
        let mut d = Vec::new();
        for g in [0i64, 4800] {
            d.extend(b"OggS\0\0");
            d.extend(g.to_le_bytes());
            d.extend([0u8; 13]);
        }
        assert_eq!(granule_finale(&d), Some(4800));
        assert_eq!(granule_finale(b"rien"), None);
    }

    #[test]
    fn fin_a_la_granule() {
        let mut c = Comptable::default();
        assert_eq!(c.paquet(0, 0, false), 0);
        assert_eq!(c.paquet(9216, 8768, false), 0);
        assert_eq!(c.paquet(18368, 27579, true), 5);
        // Une seule page.
        let mut c = Comptable::default();
        assert_eq!(c.paquet(512, 300, true), 212);
    }
}
