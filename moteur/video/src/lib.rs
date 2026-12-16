//! Décodage des vidéos du moteur Artemis réécrit, image par image.
//!
//! - **Theora des couches** (`image/anime/*.ogv` dans l'archive, et leurs masques `_m`) :
//!   décodeur intégré en Rust pur ([`theora_nrp`], portage BSD de libtheora), lu
//!   directement dans les octets du Vfs ; conversion des couleurs à l'identique de
//!   l'original (voir [`couleur`]). Marche partout, Android compris.
//! - **Vidéos plein écran** (`movie/mb/*.mp4`, H.264 + AAC, fichiers libres) : sur Android,
//!   MediaCodec du NDK (module `android`) ; ailleurs, l'outil `ffmpeg` (module `ffmpeg`).
//!   La piste son est rendue en PCM 16 bits ([`PisteAudio`]).
//!
//! Chaque [`Flux`] décode **en avance dans un fil** (quelques images d'avance), mais
//! [`Flux::aller_a`] rend toujours exactement l'image demandée en l'attendant au besoin :
//! le mode sans fenêtre reste reproductible.

pub mod couleur;
mod theora;
#[cfg(not(target_os = "android"))]
mod ffmpeg;
#[cfg(target_os = "android")]
mod android;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, TryRecvError, sync_channel};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

/// Nombre d'images décodées d'avance par le fil.
const AVANCE: usize = 2;
/// Au-delà de cet écart vers l'avant, on repositionne la source au lieu de décoder
/// toutes les images intermédiaires.
const SAUT: i64 = 90;

/// Matrice des films plein écran. Le jeu Windows affiche ses films WMV (sans étiquette) en
/// BT.601 échelle réduite : comparé aux captures de l'original, BT.601 donne 1,08/255 d'écart
/// moyen sur 60 images de l'ouverture, BT.709 2,00, la pleine échelle plus de 11. Les MP4
/// fournis pour mobile (`movie/mb/`) gardent les mêmes valeurs Y'CbCr mais sont étiquetés
/// BT.709 à tort (BT.601 : 1,52 ; BT.709 : 2,31, d'où une teinte plus orangée) : l'étiquette
/// est donc ignorée et la matrice est toujours BT.601. L'échelle (réduite ou pleine) suit
/// l'étiquette.
pub(crate) const FILMS_BT709: bool = false;

/// Délai maximal avant la première image d'un lancement du décodeur (ouverture du codec, saut
/// compris). Large : un téléphone lent peut mettre plusieurs secondes à ouvrir un codec.
pub const DELAI_PREMIERE_IMAGE: std::time::Duration = std::time::Duration::from_secs(10);
/// Délai maximal entre deux images ensuite.
pub const DELAI_IMAGE: std::time::Duration = std::time::Duration::from_secs(4);
/// Fichier MP4 (ISO BMFF) tronqué : un atome de premier niveau (en général `mdat`) annonce
/// plus d'octets que le fichier n'en contient (copie interrompue). Repéré à l'ouverture, avant
/// la première image, pour que le film passe à sa version de secours dès le départ, son et
/// image ensemble. Un fichier qui ne commence pas par `ftyp` n'est pas examiné.
pub fn verifier_atomes(chemin: &std::path::Path) -> Result<(), String> {
    use std::io::{Read, Seek, SeekFrom};
    let nom = || chemin.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let mut f = std::fs::File::open(chemin).map_err(|e| format!("{}: {e}", chemin.display()))?;
    let longueur = f.metadata().map_err(|e| format!("{}: {e}", chemin.display()))?.len();
    let mut pos = 0u64;
    let mut premier = true;
    while pos < longueur {
        let mut t = [0u8; 16];
        if longueur - pos < 8 {
            return Err(format!("{} : fichier MP4 tronqué ({longueur} octets, en-tête d'atome coupé)", nom()));
        }
        f.seek(SeekFrom::Start(pos)).and_then(|_| f.read_exact(&mut t[..8])).map_err(|e| format!("{}: {e}", nom()))?;
        if premier && &t[4..8] != b"ftyp" {
            return Ok(());
        }
        premier = false;
        let taille = match u32::from_be_bytes([t[0], t[1], t[2], t[3]]) {
            0 => longueur - pos,
            1 => {
                f.read_exact(&mut t[8..16]).map_err(|e| format!("{}: {e}", nom()))?;
                u64::from_be_bytes(t[8..16].try_into().unwrap())
            }
            n => n as u64,
        };
        if taille < 8 {
            return Err(format!("{} : atome MP4 invalide à l'octet {pos}", nom()));
        }
        let fin = pos.saturating_add(taille);
        if fin > longueur {
            return Err(format!("{} : fichier MP4 tronqué ({longueur} octets sur {fin} annoncés)", nom()));
        }
        pos = fin;
    }
    Ok(())
}

/// Écart (en images) entre la fin réelle et la durée annoncée au-delà duquel le flux est
/// tenu pour coupé.
const FIN_PREMATUREE: i64 = 30;

/// Ce que le fil de décodage sait faire. Une source est créée dans le fil.
pub(crate) trait Source {
    fn largeur(&self) -> u32;
    fn hauteur(&self) -> u32;
    /// Images par seconde.
    fn cadence(&self) -> f64;
    /// Nombre d'images, s'il se lit sans tout décoder.
    fn total(&mut self) -> Option<i64>;
    /// Décode l'image suivante dans `sortie` (`largeur × hauteur × 4`, ou `× 1` en gris) ;
    /// renvoie son numéro, `None` à la fin.
    fn suivante(&mut self, sortie: &mut [u8]) -> Result<Option<i64>, String>;
    /// Place la source pour que `suivante` rende l'image `n`.
    fn aller(&mut self, n: i64) -> Result<(), String>;
}

type Fabrique = Arc<dyn Fn() -> Result<Box<dyn Source>, String> + Send + Sync>;

enum Message {
    Entete { largeur: u32, hauteur: u32, cadence: f64, total: Option<i64> },
    Image(i64, Vec<u8>),
    /// Fin du flux, avec le nombre d'images. Le fil repart ensuite de l'image 0 (boucles).
    Fin,
    Erreur(String),
}

struct Fil {
    rx: Receiver<Message>,
    recyclage: SyncSender<Vec<u8>>,
    arret: Arc<AtomicBool>,
    poignee: Option<JoinHandle<()>>,
}

impl Fil {
    /// Demande l'arrêt sans attendre la fin du fil (décodeur bloqué).
    fn abandonner(&mut self) {
        self.arret.store(true, Ordering::Relaxed);
        self.poignee = None;
    }
}

impl Drop for Fil {
    fn drop(&mut self) {
        self.arret.store(true, Ordering::Relaxed);
        // Débloque un envoi en attente en vidant le canal.
        while self.rx.try_recv().is_ok() {}
        if let Some(p) = self.poignee.take() {
            // Le fil peut être au milieu d'un décodage : on vide le canal jusqu'à sa fin.
            while !p.is_finished() {
                match self.rx.recv_timeout(std::time::Duration::from_millis(5)) {
                    Ok(_) | Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                    Err(_) => break,
                }
            }
            let _ = p.join();
        }
    }
}

fn lancer(fabrique: Fabrique, depart: i64, gris: bool, nom: &str) -> Fil {
    let (tx, rx) = sync_channel::<Message>(AVANCE);
    let (recyclage, recus) = sync_channel::<Vec<u8>>(AVANCE + 2);
    let arret = Arc::new(AtomicBool::new(false));
    let a = arret.clone();
    let poignee = std::thread::Builder::new()
        .name(format!("video {nom}"))
        .spawn(move || {
            let mut src = match fabrique() {
                Ok(s) => s,
                Err(e) => {
                    let _ = tx.send(Message::Erreur(e));
                    return;
                }
            };
            let total = src.total();
            if tx.send(Message::Entete { largeur: src.largeur(), hauteur: src.hauteur(), cadence: src.cadence(), total }).is_err() {
                return;
            }
            let taille = src.largeur() as usize * src.hauteur() as usize * if gris { 1 } else { 4 };
            if depart > 0
                && let Err(e) = src.aller(depart)
            {
                let _ = tx.send(Message::Erreur(e));
                return;
            }
            let mut vides = 0;
            while !a.load(Ordering::Relaxed) {
                let mut tampon = recus.try_recv().unwrap_or_else(|_| vec![0; taille]);
                tampon.resize(taille, 0);
                let m = match src.suivante(&mut tampon) {
                    Ok(Some(n)) => {
                        vides = 0;
                        Message::Image(n, tampon)
                    }
                    Ok(None) => {
                        vides += 1;
                        if vides > 1 {
                            // Flux sans aucune image : rien à boucler.
                            break;
                        }
                        let fin = Message::Fin;
                        if let Err(e) = src.aller(0) {
                            let _ = tx.send(fin);
                            let _ = tx.send(Message::Erreur(e));
                            return;
                        }
                        fin
                    }
                    Err(e) => {
                        let _ = tx.send(Message::Erreur(e));
                        return;
                    }
                };
                if tx.send(m).is_err() {
                    return;
                }
            }
        })
        .expect("fil de décodage vidéo");
    Fil { rx, recyclage, arret, poignee: Some(poignee) }
}

/// Une vidéo ouverte, lue image par image.
pub struct Flux {
    pub largeur: u32,
    pub hauteur: u32,
    /// Images par seconde.
    pub cadence: f64,
    /// Image courante : RGBA, ou un octet par pixel pour un flux ouvert en gris.
    pub pixels: Vec<u8>,
    /// Nombre d'images : lu à l'ouverture pour Theora, sinon connu une fois la fin atteinte.
    pub total: Option<i64>,
    /// Piste son (vidéos plein écran), à brancher sur le mélangeur.
    pub audio: Option<PisteAudio>,
    gris: bool,
    nom: String,
    fabrique: Fabrique,
    fil: Option<Fil>,
    /// Message lu d'avance (on regarde le numéro de l'image suivante avant de la prendre).
    attente: Option<Message>,
    /// Numéro de l'image dans `pixels` (-1 : aucune).
    courante: i64,
    /// Numéro de la prochaine image que le fil va rendre.
    prochaine: i64,
    /// Délais d'attente du décodeur : avant la première image d'un lancement, puis entre deux.
    delais: (std::time::Duration, std::time::Duration),
    /// Une image est arrivée depuis le dernier lancement du fil.
    image_recue: bool,
    /// Faux : le décodeur n'est jamais attendu (fenêtre) ; [`Flux::avancer`] répond
    /// [`Avance::PasPrete`] tant que rien n'est arrivé, et les délais courent d'un appel à
    /// l'autre. Vrai : attente bloquante bornée par les délais (rendu sans fenêtre).
    bloquant: bool,
    /// Début de l'attente en cours (mode non bloquant).
    attente_depuis: Option<std::time::Instant>,
    /// Piste son en cours d'ouverture (dans un fil, sous le même délai) ; elle passe dans
    /// `audio` à la première image.
    audio_attente: Option<(Receiver<Option<PisteAudio>>, std::time::Instant)>,
    /// Nombre d'images annoncé par le conteneur (en-tête du fil), pour reconnaître un flux
    /// coupé (fichier tronqué) : il finit bien avant.
    annonce: Option<i64>,
}

/// Réponse de [`Flux::avancer`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Avance {
    /// Le décodeur n'a encore rien rendu pour cette demande (mode non bloquant).
    PasPrete,
    /// `pixels` n'a pas changé.
    Inchangee,
    /// `pixels` contient l'image demandée (ou la dernière, après la fin).
    Changee,
}

impl Flux {
    fn nouveau(fabrique: Fabrique, gris: bool, nom: &str, bloquant: bool) -> Result<Flux, String> {
        Flux::nouveau_avec(fabrique, gris, nom, (DELAI_PREMIERE_IMAGE, DELAI_IMAGE), bloquant)
    }

    fn nouveau_avec(fabrique: Fabrique, gris: bool, nom: &str, delais: (std::time::Duration, std::time::Duration), bloquant: bool) -> Result<Flux, String> {
        let mut f = Flux {
            largeur: 0,
            hauteur: 0,
            cadence: 30.0,
            pixels: Vec::new(),
            total: None,
            audio: None,
            gris,
            nom: nom.to_string(),
            fabrique,
            fil: None,
            attente: None,
            courante: -1,
            prochaine: 0,
            delais,
            image_recue: false,
            bloquant,
            attente_depuis: None,
            audio_attente: None,
            annonce: None,
        };
        f.relancer(0)?;
        Ok(f)
    }

    /// Vidéo Theora (`.ogv`) dont on a les octets (lus dans le Vfs). `gris` : seule la
    /// luma est gardée (masques `_m`).
    pub fn theora(octets: Arc<[u8]>, gris: bool, nom: &str) -> Result<Flux, String> {
        let nom2 = nom.to_string();
        Flux::nouveau(Arc::new(move || theora::SourceTheora::ouvrir(octets.clone(), gris, &nom2).map(|s| Box::new(s) as Box<dyn Source>)), gris, nom, true)
    }

    /// Vidéo d'un fichier libre : Theora si le fichier commence par `OggS`, sinon vidéo
    /// plein écran (MP4) décodée par la plateforme. Attente bloquante (bornée par les délais).
    pub fn ouvrir(chemin: &std::path::Path, gris: bool) -> Result<Flux, String> {
        Flux::ouvrir_mode(chemin, gris, true)
    }

    /// Comme [`Flux::ouvrir`], sans jamais attendre le décodeur : à lire par
    /// [`Flux::avancer`] (films plein écran dans la fenêtre).
    pub fn ouvrir_sans_attente(chemin: &std::path::Path, gris: bool) -> Result<Flux, String> {
        Flux::ouvrir_mode(chemin, gris, false)
    }

    fn ouvrir_mode(chemin: &std::path::Path, gris: bool, bloquant: bool) -> Result<Flux, String> {
        let mut tete = [0u8; 4];
        {
            use std::io::Read;
            let mut f = std::fs::File::open(chemin).map_err(|e| format!("{}: {e}", chemin.display()))?;
            let _ = f.read(&mut tete);
        }
        let nom = chemin.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        if &tete == b"OggS" {
            let o = std::fs::read(chemin).map_err(|e| format!("{}: {e}", chemin.display()))?;
            let nom2 = nom.clone();
            let o: Arc<[u8]> = o.into();
            return Flux::nouveau(Arc::new(move || theora::SourceTheora::ouvrir(o.clone(), gris, &nom2).map(|s| Box::new(s) as Box<dyn Source>)), gris, &nom, bloquant);
        }
        verifier_atomes(chemin)?;
        let mut f = Flux::plateforme(chemin, gris, &nom, bloquant)?;
        // Piste son ouverte dans un fil, sous le délai de la première image.
        let (tx, rx) = sync_channel(1);
        let c = chemin.to_path_buf();
        let _ = std::thread::Builder::new().name("ouverture son".into()).spawn(move || {
            let _ = tx.send(PisteAudio::ouvrir(&c));
        });
        if bloquant {
            f.audio = rx.recv_timeout(f.delais.0).ok().flatten();
        } else {
            f.audio_attente = Some((rx, std::time::Instant::now()));
        }
        Ok(f)
    }

    #[cfg(not(target_os = "android"))]
    fn plateforme(chemin: &std::path::Path, gris: bool, nom: &str, bloquant: bool) -> Result<Flux, String> {
        let c = chemin.to_path_buf();
        Flux::nouveau(Arc::new(move || ffmpeg::SourceFfmpeg::ouvrir(&c, gris).map(|s| Box::new(s) as Box<dyn Source>)), gris, nom, bloquant)
    }

    #[cfg(target_os = "android")]
    fn plateforme(chemin: &std::path::Path, gris: bool, nom: &str, bloquant: bool) -> Result<Flux, String> {
        let c = chemin.to_path_buf();
        Flux::nouveau(Arc::new(move || android::SourceMediaCodec::ouvrir(&c, gris).map(|s| Box::new(s) as Box<dyn Source>)), gris, nom, bloquant)
    }

    fn entete(&mut self, largeur: u32, hauteur: u32, cadence: f64, total: Option<i64>) {
        if self.annonce.is_none() {
            self.annonce = total;
        }
        self.largeur = largeur;
        self.hauteur = hauteur;
        self.cadence = cadence;
        if self.total.is_none() {
            self.total = total;
        }
        let t = largeur as usize * hauteur as usize * if self.gris { 1 } else { 4 };
        if self.pixels.len() != t {
            self.pixels = vec![0; t];
        }
    }

    /// (Re)lance le fil pour que la prochaine image rendue soit `n`. En mode bloquant,
    /// attend son en-tête (sous le délai de la première image) ; sinon l'en-tête est lu avec
    /// les images.
    fn relancer(&mut self, n: i64) -> Result<(), String> {
        self.attente = None;
        self.fil = None; // arrête l'ancien fil
        self.image_recue = false;
        self.attente_depuis = None;
        let mut fil = lancer(self.fabrique.clone(), n, self.gris, &self.nom);
        if self.bloquant {
            match fil.rx.recv_timeout(self.delais.0) {
                Ok(Message::Entete { largeur, hauteur, cadence, total }) => self.entete(largeur, hauteur, cadence, total),
                Ok(Message::Erreur(e)) => return Err(format!("{} : {e}", self.nom)),
                Err(RecvTimeoutError::Timeout) => {
                    fil.abandonner();
                    self.total = Some(self.courante + 1);
                    return Err(format!("{} : le décodeur ne répond pas ({} s)", self.nom, self.delais.0.as_secs_f64()));
                }
                _ => return Err(format!("{} : fil de décodage arrêté", self.nom)),
            }
        }
        self.fil = Some(fil);
        self.prochaine = n;
        Ok(())
    }

    /// Décodeur muet au-delà du délai : le fil est laissé à lui-même (il peut être bloqué
    /// dans le codec) et la vidéo s'arrête sur sa dernière image.
    fn abandon(&mut self, delai: std::time::Duration) -> String {
        if let Some(mut f) = self.fil.take() {
            f.abandonner();
        }
        self.total = Some(self.courante + 1);
        self.attente_depuis = None;
        self.audio_attente = None;
        let quand = if self.image_recue { "en cours de lecture" } else { "avant la première image" };
        format!("{} : aucune image du décodeur en {} s ({quand})", self.nom, delai.as_secs_f64())
    }

    /// Message suivant du fil ; `None` : rien encore (mode non bloquant).
    fn lire(&mut self) -> Result<Option<Message>, String> {
        if let Some(m) = self.attente.take() {
            return Ok(Some(m));
        }
        let delai = if self.image_recue { self.delais.1 } else { self.delais.0 };
        let fil = self.fil.as_mut().ok_or("vidéo arrêtée")?;
        if self.bloquant {
            return match fil.rx.recv_timeout(delai) {
                Ok(m) => Ok(Some(m)),
                Err(RecvTimeoutError::Timeout) => Err(self.abandon(delai)),
                Err(RecvTimeoutError::Disconnected) => Err(format!("{} : fil de décodage arrêté", self.nom)),
            };
        }
        match fil.rx.try_recv() {
            Ok(m) => {
                self.attente_depuis = None;
                Ok(Some(m))
            }
            Err(TryRecvError::Empty) => {
                let depuis = *self.attente_depuis.get_or_insert_with(std::time::Instant::now);
                if depuis.elapsed() > delai { Err(self.abandon(delai)) } else { Ok(None) }
            }
            Err(TryRecvError::Disconnected) => Err(format!("{} : fil de décodage arrêté", self.nom)),
        }
    }

    /// Piste son encore en cours d'ouverture (mode non bloquant) : elle arrivera dans
    /// `audio` à une image suivante, ou jamais si elle échoue ou dépasse le délai.
    pub fn son_attendu(&self) -> bool {
        self.audio_attente.is_some()
    }

    /// Piste son arrivée entre-temps (mode non bloquant) : elle passe dans `audio` à partir
    /// de la première image, pour que le son parte avec l'image.
    fn recevoir_audio(&mut self) {
        if !self.image_recue {
            return;
        }
        let Some((rx, depuis)) = &self.audio_attente else { return };
        match rx.try_recv() {
            Ok(p) => {
                self.audio = p;
                self.audio_attente = None;
            }
            Err(TryRecvError::Empty) if depuis.elapsed() <= self.delais.0 => {}
            _ => self.audio_attente = None,
        }
    }

    /// Amène `pixels` à l'image `n` (ou à la dernière si la vidéo est plus courte) ;
    /// attend le fil au besoin (mode bloquant). Renvoie faux si rien n'a changé.
    pub fn aller_a(&mut self, n: i64) -> Result<bool, String> {
        Ok(self.avancer(n)? == Avance::Changee)
    }

    /// Comme [`Flux::aller_a`], avec en plus [`Avance::PasPrete`] en mode non bloquant.
    pub fn avancer(&mut self, n: i64) -> Result<Avance, String> {
        let r = self.avancer_sans_son(n);
        self.recevoir_audio();
        r
    }

    fn avancer_sans_son(&mut self, n: i64) -> Result<Avance, String> {
        let mut n = match self.total {
            Some(t) if n >= t => t - 1,
            _ => n.max(0),
        };
        if n == self.courante || n < 0 {
            return Ok(Avance::Inchangee);
        }
        if self.fil.is_some() && n < self.prochaine && self.total == Some(self.prochaine) {
            // Dernière image rendue : le fil a déjà repris au début (boucle).
            match self.lire()? {
                None => return Ok(Avance::PasPrete),
                Some(Message::Fin) => self.prochaine = 0,
                Some(m) => self.attente = Some(m),
            }
        }
        if self.fil.is_none() || n < self.prochaine || n - self.prochaine > SAUT {
            // En arrière (hors boucle déjà en cours dans le fil) ou loin devant.
            self.relancer(n)?;
        }
        let avant = self.courante;
        loop {
            let Some(m) = self.lire()? else {
                return Ok(if self.courante != avant { Avance::Changee } else { Avance::PasPrete });
            };
            match m {
                Message::Image(i, tampon) => {
                    if i > n {
                        // Le fil rend une image plus loin que voulu : on repart de `n`.
                        self.relancer(n)?;
                        continue;
                    }
                    let ancien = std::mem::replace(&mut self.pixels, tampon);
                    if let Some(f) = &self.fil {
                        let _ = f.recyclage.try_send(ancien);
                    }
                    self.courante = i;
                    self.prochaine = i + 1;
                    self.image_recue = true;
                    if i == n {
                        return Ok(Avance::Changee);
                    }
                }
                Message::Fin => {
                    let t = self.prochaine;
                    // Fin bien avant la durée annoncée (fichier tronqué) : comme une erreur de
                    // décodage, pour passer à la suite (ou à la version mobile) au lieu de
                    // tenir une image figée jusqu'à la durée nominale.
                    if let Some(a) = self.annonce
                        && t < a - FIN_PREMATUREE
                    {
                        self.fil = None;
                        self.total = Some(self.courante + 1);
                        return Err(format!("{} : flux coupé après {t} images sur {a} annoncées", self.nom));
                    }
                    self.total = Some(t);
                    self.prochaine = 0;
                    if n >= t {
                        n = t - 1;
                    }
                    if self.courante == n || t == 0 {
                        return Ok(if self.courante != avant { Avance::Changee } else { Avance::Inchangee });
                    }
                }
                Message::Erreur(e) => {
                    // On garde la dernière image ; plus de décodage au-delà.
                    self.fil = None;
                    self.total = Some(self.courante + 1);
                    return Err(format!("{} : {e}", self.nom));
                }
                Message::Entete { largeur, hauteur, cadence, total } => self.entete(largeur, hauteur, cadence, total),
            }
        }
    }

    /// Numéro de l'image dans `pixels` (-1 avant la première).
    pub fn courante(&self) -> i64 {
        self.courante
    }
}

/// Numéro d'image qu'afficherait le moteur d'origine, `ecoule` millisecondes après le
/// premier rendu de la vidéo, pour un rendu toutes les `periode` millisecondes.
///
/// Règle relevée dans l'exécutable (méthode de rendu de `CTheora`) : l'instant
/// de départ est pris au **premier rendu** de la vidéo (`timeGetTime`), pas à la balise.
/// À chaque rendu, l'image affichée est celle demandée au rendu précédent ; puis la
/// demande avance d'**une** image si `floor(écoulé / durée d'une image) ≥ demande`
/// (durée d'une image = `1000 / cadence`, en flottant). L'image 0 s'affiche au premier
/// rendu. À cadence de rendu régulière, cela donne `floor((écoulé − période) / durée) + 1`,
/// au plus une image de plus par rendu (un saut plus grand n'a lieu que si le retard
/// dépasse `delaymargin`, réglage de la balise `video`). Simulé pas à pas quand la vidéo
/// a plus d'images par seconde que le rendu.
pub fn image_a(ecoule: f64, periode: f64, cadence: f64) -> i64 {
    if ecoule < periode || cadence <= 0.0 || periode <= 0.0 {
        return 0;
    }
    let duree = (1000.0 / cadence) as f32;
    let rendus = (ecoule / periode + 1e-6).floor() as i64;
    // `demande` après chaque rendu k = 0..rendus-1 ; l'image affichée au rendu `rendus`.
    if duree as f64 >= periode {
        // La limite d'une image par rendu ne joue pas : forme directe.
        let t = ((rendus - 1) as f64 * periode) as f32;
        return (t / duree).floor() as i64 + 1;
    }
    let mut demande = 0i64;
    for k in 0..rendus {
        let t = (k as f64 * periode) as f32;
        if (t / duree).floor() as i64 >= demande {
            demande += 1;
        }
    }
    demande
}

/// Nom du masque de transparence associé à une vidéo de couche : règle de l'exécutable
/// d'origine (`CTheora`) : `<chemin sans extension>_m.<extension>`,
/// essayé pour toute vidéo Theora, sans que les scripts le nomment.
pub fn nom_masque(chemin: &str) -> Option<String> {
    let point = chemin.rfind('.')?;
    if chemin[point..].contains('/') {
        return None;
    }
    Some(format!("{}_m{}", &chemin[..point], &chemin[point..]))
}

/// Piste son d'une vidéo plein écran, rendue en PCM 16 bits entrelacé par un fil.
pub struct PisteAudio {
    pub frequence: u32,
    pub canaux: u16,
    rx: Receiver<Vec<i16>>,
    fini: Arc<Mutex<bool>>,
}

impl PisteAudio {
    /// Ouvre la piste son d'un fichier (aucune si le fichier n'en a pas ou si la plateforme
    /// ne sait pas la lire).
    pub fn ouvrir(chemin: &std::path::Path) -> Option<PisteAudio> {
        #[cfg(target_os = "android")]
        {
            android::audio(chemin)
        }
        #[cfg(not(target_os = "android"))]
        {
            ffmpeg::audio(chemin)
        }
    }

    /// Échantillons décodés disponibles maintenant (entrelacés, `canaux` par trame), sans
    /// attendre. Vide quand rien n'est prêt ou à la fin.
    pub fn prendre(&mut self) -> Vec<i16> {
        let mut v = Vec::new();
        loop {
            match self.rx.try_recv() {
                Ok(mut b) => v.append(&mut b),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    *self.fini.lock().unwrap() = true;
                    break;
                }
            }
        }
        v
    }

    /// Vrai quand toute la piste a été rendue et prise.
    pub fn finie(&self) -> bool {
        *self.fini.lock().unwrap()
    }

    #[allow(dead_code)]
    pub(crate) fn nouvelle(frequence: u32, canaux: u16) -> (PisteAudio, SyncSender<Vec<i16>>) {
        // Environ deux secondes d'avance en blocs de ~20 ms.
        let (tx, rx) = sync_channel(100);
        (PisteAudio { frequence, canaux, rx, fini: Arc::new(Mutex::new(false)) }, tx)
    }
}

#[cfg(test)]
mod essais {
    use super::*;

    /// Source synthétique : l'image `i` est remplie de l'octet `i`.
    struct Fausse {
        total: i64,
        pos: i64,
        /// Nombre d'images annoncé par le « conteneur » (None : inconnu).
        annonce: Option<i64>,
    }
    impl Source for Fausse {
        fn largeur(&self) -> u32 {
            4
        }
        fn hauteur(&self) -> u32 {
            2
        }
        fn cadence(&self) -> f64 {
            30.0
        }
        fn total(&mut self) -> Option<i64> {
            self.annonce
        }
        fn suivante(&mut self, sortie: &mut [u8]) -> Result<Option<i64>, String> {
            if self.pos >= self.total {
                return Ok(None);
            }
            sortie.fill(self.pos as u8);
            self.pos += 1;
            Ok(Some(self.pos - 1))
        }
        fn aller(&mut self, n: i64) -> Result<(), String> {
            self.pos = n;
            Ok(())
        }
    }

    /// Faux décodeur muet : rend `avant` images puis ne répond plus jamais (comme un codec
    /// bloqué). `avant` négatif : bloqué dès l'ouverture.
    struct Muette {
        avant: i64,
        pos: i64,
    }
    fn bloquer() -> ! {
        loop {
            std::thread::sleep(std::time::Duration::from_secs(3600));
        }
    }
    impl Source for Muette {
        fn largeur(&self) -> u32 {
            4
        }
        fn hauteur(&self) -> u32 {
            2
        }
        fn cadence(&self) -> f64 {
            30.0
        }
        fn total(&mut self) -> Option<i64> {
            None
        }
        fn suivante(&mut self, sortie: &mut [u8]) -> Result<Option<i64>, String> {
            if self.pos >= self.avant {
                bloquer();
            }
            sortie.fill(self.pos as u8);
            self.pos += 1;
            Ok(Some(self.pos - 1))
        }
        fn aller(&mut self, n: i64) -> Result<(), String> {
            self.pos = n;
            Ok(())
        }
    }

    fn muette(avant: i64) -> Result<Flux, String> {
        muette_mode(avant, true)
    }

    fn muette_mode(avant: i64, bloquant: bool) -> Result<Flux, String> {
        let delais = (std::time::Duration::from_millis(300), std::time::Duration::from_millis(100));
        Flux::nouveau_avec(
            Arc::new(move || {
                if avant < 0 {
                    bloquer();
                }
                Ok(Box::new(Muette { avant, pos: 0 }) as Box<dyn Source>)
            }),
            false,
            "muette",
            delais,
            bloquant,
        )
    }

    /// Mode non bloquant (fenêtre) : jamais d'attente ; « pas prête » tant que rien n'arrive,
    /// puis l'erreur une fois le délai passé.
    #[test]
    fn decodeur_muet_sans_attente() {
        let t = std::time::Instant::now();
        let mut f = muette_mode(-1, false).expect("ouverture sans attente");
        let mut appels = 0;
        let e = loop {
            let t1 = std::time::Instant::now();
            let r = f.avancer(0);
            assert!(t1.elapsed().as_millis() < 20, "un appel a attendu");
            appels += 1;
            match r {
                Ok(Avance::PasPrete) => std::thread::sleep(std::time::Duration::from_millis(10)),
                Ok(x) => panic!("{x:?}"),
                Err(e) => break e,
            }
        };
        assert!(appels > 5);
        assert!(e.contains("avant la première image"), "{e}");
        assert!((300..1000).contains(&t.elapsed().as_millis()));
        assert_eq!(f.avancer(3), Ok(Avance::Inchangee));
        // En cours de lecture.
        let mut f = muette_mode(3, false).unwrap();
        let mut n = 0;
        let e = loop {
            match f.avancer(n) {
                Ok(Avance::Changee) => n += 1,
                Ok(Avance::PasPrete) => std::thread::sleep(std::time::Duration::from_millis(5)),
                Ok(Avance::Inchangee) => panic!("inchangée"),
                Err(e) => break e,
            }
        };
        assert_eq!(n, 3);
        assert!(e.contains("en cours de lecture"), "{e}");
        assert_eq!(f.courante(), 2);
    }

    /// Mode non bloquant avec un décodeur lent mais sain : les mêmes images qu'en bloquant.
    #[test]
    fn sans_attente_memes_images() {
        let mut f = Flux::nouveau(
            Arc::new(|| {
                std::thread::sleep(std::time::Duration::from_millis(50));
                Ok(Box::new(Fausse { total: 40, pos: 0, annonce: None }) as Box<dyn Source>)
            }),
            false,
            "lente",
            false,
        )
        .unwrap();
        for &n in &[0i64, 1, 2, 7, 3, 39, 5, 0] {
            loop {
                match f.avancer(n).unwrap() {
                    Avance::PasPrete => std::thread::sleep(std::time::Duration::from_millis(2)),
                    _ if f.courante() == n => break,
                    _ => {}
                }
            }
            assert!(f.pixels.iter().all(|&p| p == n as u8), "image {n}");
        }
    }

    #[test]
    fn decodeur_muet_a_l_ouverture() {
        let t = std::time::Instant::now();
        let e = muette(-1).err().expect("erreur attendue");
        assert!(e.contains("ne répond pas"), "{e}");
        assert!(t.elapsed().as_millis() < 1000);
    }

    #[test]
    fn decodeur_muet_avant_la_premiere_image() {
        let mut f = muette(0).unwrap();
        let t = std::time::Instant::now();
        let e = f.aller_a(0).unwrap_err();
        assert!(e.contains("avant la première image"), "{e}");
        assert!(t.elapsed().as_millis() < 1000);
        // Ensuite : plus d'attente ni de relance, la vidéo est arrêtée.
        let t = std::time::Instant::now();
        assert_eq!(f.aller_a(10), Ok(false));
        assert_eq!(f.aller_a(0), Ok(false));
        assert!(t.elapsed().as_millis() < 50);
    }

    #[test]
    fn decodeur_muet_en_cours_de_lecture() {
        let mut f = muette(5).unwrap();
        for n in 0..5 {
            assert_eq!(f.aller_a(n), Ok(true));
        }
        let t = std::time::Instant::now();
        let e = f.aller_a(5).unwrap_err();
        assert!(e.contains("en cours de lecture"), "{e}");
        assert!(t.elapsed().as_millis() < 1000);
        // La dernière image reste affichée, sans nouvelle attente.
        let t = std::time::Instant::now();
        assert_eq!(f.aller_a(30), Ok(false));
        assert_eq!(f.courante(), 4);
        assert!(f.pixels.iter().all(|&p| p == 4));
        assert!(t.elapsed().as_millis() < 50);
    }

    fn fausse(total: i64) -> Flux {
        annoncee(total, None, true)
    }

    fn annoncee(total: i64, annonce: Option<i64>, bloquant: bool) -> Flux {
        Flux::nouveau(Arc::new(move || Ok(Box::new(Fausse { total, pos: 0, annonce }) as Box<dyn Source>)), false, "fausse", bloquant).unwrap()
    }

    #[test]
    fn flux_coupe_avant_la_duree_annoncee() {
        // Fichier tronqué : 100 images annoncées, 3 seulement dans le flux.
        for bloquant in [true, false] {
            let mut f = annoncee(3, Some(100), bloquant);
            let t = std::time::Instant::now();
            let mut n = 0;
            let e = loop {
                match f.avancer(n) {
                    Ok(_) => {}
                    Err(e) => break e,
                }
                assert!(t.elapsed().as_secs() < 5, "pas d'erreur");
                n = (n + 1).min(10);
                std::thread::sleep(std::time::Duration::from_millis(2));
            };
            assert!(e.contains("flux coupé après 3 images sur 100"), "{e}");
            assert_eq!(f.courante(), 2);
            assert_eq!(f.total, Some(3));
            // Ensuite la dernière image reste, sans nouvelle erreur.
            assert!(f.avancer(50).is_ok());
            assert_eq!(f.courante(), 2);
        }
    }

    #[test]
    fn mp4_tronque_repere_a_l_ouverture() {
        let d = std::env::temp_dir().join(format!("stella-atomes-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let atome = |nom: &[u8; 4], corps: usize| {
            let mut a = ((8 + corps) as u32).to_be_bytes().to_vec();
            a.extend_from_slice(nom);
            a.resize(8 + corps, 0);
            a
        };
        let mut entier = atome(b"ftyp", 16);
        entier.extend(atome(b"moov", 100));
        entier.extend(atome(b"mdat", 1000));
        let p = d.join("entier.mp4");
        std::fs::write(&p, &entier).unwrap();
        assert_eq!(verifier_atomes(&p), Ok(()));
        let p = d.join("coupe.mp4");
        std::fs::write(&p, &entier[..500]).unwrap();
        let e = verifier_atomes(&p).unwrap_err();
        assert!(e.contains("tronqué (500 octets sur 1140 annoncés)"), "{e}");
        let e = Flux::ouvrir(&p, false).err().unwrap();
        assert!(e.contains("tronqué"), "{e}");
        // Pas un MP4 : non examiné.
        let p = d.join("autre.bin");
        std::fs::write(&p, b"0123456789abcdef").unwrap();
        assert_eq!(verifier_atomes(&p), Ok(()));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn fin_proche_de_la_duree_annoncee() {
        // Une durée annoncée un peu fausse (arrondi, dernière image) n'est pas une coupure.
        let mut f = annoncee(95, Some(100), true);
        for n in 0..95 {
            f.aller_a(n).unwrap();
        }
        assert_eq!(f.aller_a(120), Ok(false));
        assert_eq!(f.total, Some(95));
        assert_eq!(f.courante(), 94);
    }

    #[test]
    fn ordre_quelconque_toujours_exact() {
        let mut f = fausse(200);
        for &n in &[0i64, 1, 2, 5, 5, 4, 0, 150, 151, 20, 199, 199, 3, 120] {
            f.aller_a(n).unwrap();
            assert_eq!(f.courante(), n);
            assert!(f.pixels.iter().all(|&p| p == n as u8), "image {n}");
        }
    }

    #[test]
    fn fin_puis_boucle() {
        let mut f = fausse(10);
        assert!(f.aller_a(25).unwrap());
        assert_eq!((f.courante(), f.total), (9, Some(10)));
        assert!(!f.aller_a(30).unwrap());
        // Boucle : l'appelant prend n % total ; le fil a déjà repris à 0.
        for n in 0..25 {
            f.aller_a(n % 10).unwrap();
            assert_eq!(f.pixels[0], (n % 10) as u8);
        }
    }

    /// Image attendue pour une demande `n` : la dernière est tenue au-delà de la fin.
    fn attendue(n: i64, total: i64) -> u8 {
        n.clamp(0, total - 1) as u8
    }

    #[test]
    fn meme_image_quel_que_soit_l_historique() {
        // Mêmes demandes, dans deux ordres : chaque demande rend la même image.
        let total = 150;
        let demandes: Vec<i64> = vec![0, 1, 2, 3, 40, 41, 160, 149, 148, 7, 120, 5, 0, 99, 300, 98, 149, 0, 75, 74, 76, 145];
        let mut a = fausse(total);
        let mut b = fausse(total);
        let mut images_a = std::collections::BTreeMap::new();
        for &n in &demandes {
            a.aller_a(n).unwrap();
            images_a.insert(n, a.pixels.clone());
        }
        // Ordre inverse, après une lecture d'affilée jusqu'au bout (autre historique).
        for n in 0..total + 10 {
            b.aller_a(n).unwrap();
        }
        for &n in demandes.iter().rev() {
            b.aller_a(n).unwrap();
            assert_eq!(b.pixels, images_a[&n], "demande {n}");
            assert!(b.pixels.iter().all(|&p| p == attendue(n, total)), "demande {n}");
        }
    }

    #[test]
    fn boucle_comme_une_lecture_neuve() {
        // L'appelant boucle par n % total : après plusieurs tours, chaque image est celle
        // d'un Flux neuf qui la demande directement.
        let total = 37;
        let mut f = fausse(total);
        for t in 0..total * 3 + 5 {
            let n = t % total;
            f.aller_a(n).unwrap();
            let mut neuf = fausse(total);
            neuf.aller_a(n).unwrap();
            assert_eq!(f.pixels, neuf.pixels, "instant {t}");
        }
    }

    #[test]
    fn instant_vers_image_comme_l_original() {
        let p = 1000.0 / 60.0;
        // Vidéo à 30 im/s, rendu à 60 Hz : 0, 1, 1, 2, 2, 3…
        let v: Vec<i64> = (0..7).map(|k| image_a(k as f64 * p, p, 30.0)).collect();
        assert_eq!(v, [0, 1, 1, 2, 2, 3, 3]);
        // Vidéo à 60 im/s (run.ogv) : une image par rendu.
        let v: Vec<i64> = (0..5).map(|k| image_a(k as f64 * p, p, 60.0)).collect();
        assert_eq!(v, [0, 1, 2, 3, 4]);
        // Rendu à 30 Hz d'une vidéo à 60 im/s : une image par rendu au plus.
        let v: Vec<i64> = (0..4).map(|k| image_a(k as f64 * 2.0 * p, 2.0 * p, 60.0)).collect();
        assert_eq!(v, [0, 1, 2, 3]);
        // Forme directe et simulation d'accord sur une longue durée (29,97 im/s).
        for k in 0..3000 {
            let t = k as f64 * p;
            let mut d = 0i64;
            let f = (1000.0 / (30000.0 / 1001.0)) as f32;
            for j in 0..k {
                if (((j as f64 * p) as f32) / f).floor() as i64 >= d {
                    d += 1;
                }
            }
            assert_eq!(image_a(t, p, 30000.0 / 1001.0), d, "rendu {k}");
        }
    }

    #[test]
    fn masque_nomme_comme_l_original() {
        assert_eq!(nom_masque("image/anime/ef_dust01.ogv").as_deref(), Some("image/anime/ef_dust01_m.ogv"));
        assert_eq!(nom_masque("a.b/c"), None);
    }

    /// Synchronisation image / son d'un MP4 synthétique (fabriqué par ffmpeg : un flash blanc
    /// à l'image 45 et un bip qui commence au même instant, 1,5 s) : le premier échantillon
    /// du bip et l'image du flash doivent tomber au même instant. Sauté sans ffmpeg.
    #[cfg(not(target_os = "android"))]
    #[test]
    fn synchro_image_son_film_synthetique() {
        let d = std::env::temp_dir().join(format!("stella-video-synchro-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let f = d.join("essai.mp4");
        let ok = std::process::Command::new("ffmpeg")
            .args(["-v", "error", "-y", "-f", "lavfi", "-i", "color=c=black:s=320x240:r=30:d=4", "-f", "lavfi", "-i", "aevalsrc=if(gte(t\\,1.5)\\,0.5*sin(2*PI*1000*t)\\,0):s=44100:d=4"])
            .args(["-vf", "drawbox=x=0:y=0:w=iw:h=ih:color=white:t=fill:enable='eq(n,45)'"])
            .args(["-c:v", "libx264", "-pix_fmt", "yuv420p", "-c:a", "aac", "-ar", "48000"])
            .arg(&f)
            .status()
            .is_ok_and(|s| s.success());
        if !ok {
            eprintln!("ffmpeg absent : essai sauté");
            return;
        }
        let mut flux = Flux::ouvrir(&f, false).unwrap();
        let mut flash = None;
        let mut n = 0;
        while flux.aller_a(n).unwrap() {
            let moy = flux.pixels.iter().step_by(4).map(|&x| x as u64).sum::<u64>() / (flux.pixels.len() as u64 / 4);
            if moy > 128 && flash.is_none() {
                flash = Some(n);
            }
            n += 1;
        }
        let p = flux.audio.as_mut().expect("piste son");
        let mut son = Vec::new();
        let t = std::time::Instant::now();
        while !p.finie() && t.elapsed().as_secs() < 10 {
            son.extend(p.prendre());
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        let c = p.canaux as usize;
        let bip = son.iter().position(|x| x.unsigned_abs() > 2000).expect("bip") / c;
        let t_bip = bip as f64 / p.frequence as f64;
        let t_flash = flash.expect("flash") as f64 / flux.cadence;
        let _ = std::fs::remove_dir_all(&d);
        eprintln!("flash image {flash:?} = {t_flash:.4} s ; bip trame {bip} = {t_bip:.4} s ; écart {:.2} ms", (t_bip - t_flash) * 1000.0);
        assert!((t_bip - t_flash).abs() < 0.002, "image et son décalés de {:.2} ms", (t_bip - t_flash) * 1000.0);
    }
}
