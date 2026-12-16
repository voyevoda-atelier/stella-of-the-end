//! Source Theora : `theora_nrp` lit le `.ogv` dans les octets du Vfs ; la conversion des
//! couleurs est celle de l'original (`couleur`).

use crate::Source;
use crate::couleur::{self, Plan};
use std::io::Cursor;
use std::sync::Arc;
use theora_nrp::{ImgPlane, OgvReader};

type Lecteur = OgvReader<Cursor<Arc<[u8]>>>;

pub(crate) struct SourceTheora {
    octets: Arc<[u8]>,
    lecteur: Lecteur,
    gris: bool,
    largeur: u32,
    hauteur: u32,
    cadence: f64,
    /// Sous-échantillonnage de la chroma (décalages) en largeur et en hauteur.
    dh: u32,
    dv: u32,
}

fn ouvrir_lecteur(octets: &Arc<[u8]>) -> Result<Lecteur, String> {
    // Garde-fou contre un en-tête aberrant : 4096 × 4096 au plus.
    OgvReader::open_with_max_pixels(Cursor::new(octets.clone()), 4096 * 4096).map_err(|e| format!("Theora : {e}"))
}

fn plan<'a>(p: &ImgPlane<'a>) -> Plan<'a> {
    Plan { donnees: p.data, pas: p.stride.max(0) as usize, largeur: p.width.max(0) as usize, hauteur: p.height.max(0) as usize }
}

impl SourceTheora {
    pub(crate) fn ouvrir(octets: Arc<[u8]>, gris: bool, _nom: &str) -> Result<SourceTheora, String> {
        let lecteur = ouvrir_lecteur(&octets)?;
        let info = lecteur.info();
        let (largeur, hauteur) = lecteur.picture_dimensions();
        let cadence = if info.fps_denominator > 0 { info.fps_numerator as f64 / info.fps_denominator as f64 } else { 30.0 };
        // Formats Theora : 0 = 4:2:0, 2 = 4:2:2, 3 = 4:4:4.
        let pf = info.pixel_fmt as u32;
        let (dh, dv) = ((pf & 1 == 0) as u32, (pf & 2 == 0) as u32);
        Ok(SourceTheora { octets, lecteur, gris, largeur, hauteur, cadence, dh, dv })
    }
}

impl Source for SourceTheora {
    fn largeur(&self) -> u32 {
        self.largeur
    }
    fn hauteur(&self) -> u32 {
        self.hauteur
    }
    fn cadence(&self) -> f64 {
        self.cadence
    }
    fn total(&mut self) -> Option<i64> {
        self.lecteur.total_frames().ok().flatten().map(|t| t as i64)
    }

    fn suivante(&mut self, sortie: &mut [u8]) -> Result<Option<i64>, String> {
        let Some(image) = self.lecteur.next_video_frame().map_err(|e| format!("Theora : {e}"))? else {
            return Ok(None);
        };
        let [y, cb, cr] = image.picture_ycbcr();
        if self.gris {
            couleur::luma(plan(&y), sortie);
        } else {
            couleur::ycbcr_vers_rgba(plan(&y), plan(&cb), plan(&cr), self.dh, self.dv, None, sortie);
        }
        Ok(Some(image.frame))
    }

    fn aller(&mut self, n: i64) -> Result<(), String> {
        if n <= 0 {
            // Retour au début : on rouvre (plus simple et sûr qu'une recherche).
            self.lecteur = ouvrir_lecteur(&self.octets)?;
            return Ok(());
        }
        self.lecteur.seek_to_frame(n as u64).map_err(|e| format!("Theora : recherche de l'image {n} : {e}"))?;
        Ok(())
    }
}
