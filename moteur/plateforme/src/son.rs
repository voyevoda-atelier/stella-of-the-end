//! Son de la fenêtre : la crate `stella-son` (mélangeur, sortie SDL3 tirée par le fil audio
//! de SDL) branchée sur la boucle.
//!
//! - une seule ouverture de l'audio de SDL, après `SDL_Init` (vidéo) ; si elle échoue, le
//!   jeu continue sans son ;
//! - après chaque image du moteur, les pistes de `scene.sons` et les volumes du jeu
//!   (`s.bgmvol`, `s.sevol`, `s.segain.<canal>`) passent au mélangeur ;
//! - arrière-plan : le périphérique s'arrête et le mélangeur n'avance plus ; retour : reprise ;
//! - périphérique perdu (casque débranché, sortie USB retirée) : réouverture sur le
//!   périphérique par défaut ;
//! - chargement d'une partie (`[load]`, compteur `sauvegarde.chargements` de l'hôte) ou
//!   réinitialisation du moteur (le temps de scène recule) : `oublier()`, tout s'arrête et
//!   les sons de l'état chargé repartent.
//!
//! - son des vidéos : après chaque rendu, la boucle passe à [`Son::films`] les pistes que
//!   le rendu vient d'ouvrir (`Rendu::sortir_audio`, une fois par film) ; à chaque image,
//!   le PCM décodé passe dans l'entrée de stella-son (piste `video`, volume `s.videovol`),
//!   fermée quand le décodeur a fini ; le film retiré de la scène (passé, arrêté, partie
//!   chargée), sa piste est coupée net.
//!
//! `STELLA_SON=factice` ouvre le pilote factice de SDL (essais : rien n'est joué) ;
//! `STELLA_SON=aucun` n'ouvre aucune sortie.

use stella_hote::moteur::Etat;
use stella_rendu::video::PisteAudio;
use stella_son::{Audio, EntreeAudio, Reglages};

/// Source du PCM d'un film : la piste du décodeur ([`PisteAudio`]), ou une piste d'essai.
pub trait SourcePcm {
    /// Échantillons prêts maintenant (entrelacés), sans attendre ; vide si rien n'est prêt.
    fn prendre(&mut self) -> Vec<i16>;
    /// Tout a été rendu et pris.
    fn finie(&self) -> bool;
    fn frequence(&self) -> u32;
    fn canaux(&self) -> usize;
}

impl SourcePcm for PisteAudio {
    fn prendre(&mut self) -> Vec<i16> {
        PisteAudio::prendre(self)
    }
    fn finie(&self) -> bool {
        PisteAudio::finie(self)
    }
    fn frequence(&self) -> u32 {
        self.frequence
    }
    fn canaux(&self) -> usize {
        self.canaux as usize
    }
}

/// Avance de son demandée avant le départ d'un film plein écran (ms).
pub const AVANCE_DEPART_MS: u64 = 100;
/// Au-delà de cette avance (ms) dans l'entrée du mélangeur, le décodeur n'est plus vidé :
/// sa propre file (environ 2 s) le fait attendre. Sans cette borne, tout le PCM du film
/// finirait en mémoire (un générique de 5 min : plus de 100 Mo).
pub const AVANCE_MAX_MS: u64 = 1000;

/// Film dont le son est en cours : couche (`""` : plein écran), fichier, piste du décodeur,
/// entrée du mélangeur.
struct Film {
    couche: String,
    fichier: String,
    piste: Box<dyn SourcePcm>,
    entree: EntreeAudio,
    /// Parti avec l'image (entrée plus retenue).
    parti: bool,
}

impl Film {
    fn trames_ms(&self, ms: u64) -> usize {
        (self.entree.frequence as u64 * ms / 1000) as usize
    }

    /// Passe au mélangeur ce que le décodeur a prêt, dans la limite de [`AVANCE_MAX_MS`]
    /// d'avance ; faux quand tout est passé (entrée fermée : la piste finit quand le
    /// mélangeur a tout tiré).
    fn pomper(&mut self) -> bool {
        if self.entree.en_attente() >= self.trames_ms(AVANCE_MAX_MS) {
            return true;
        }
        let v = self.piste.prendre();
        if !v.is_empty() {
            self.entree.pousser_i16(&v);
            return true;
        }
        if self.piste.finie() {
            self.entree.fermer();
            return false;
        }
        true
    }

    /// Assez de son d'avance pour partir avec l'image (ou plus rien ne viendra).
    fn pret(&self) -> bool {
        self.entree.en_attente() >= self.trames_ms(AVANCE_DEPART_MS) || self.piste.finie()
    }

    /// Le film est-il encore dans la scène ?
    fn present(&self, etat: &Etat) -> bool {
        let v = if self.couche.is_empty() { etat.scene.video.as_ref() } else { etat.scene.videos.get(&self.couche) };
        v.is_some_and(|v| v.fichier == self.fichier)
    }
}

#[derive(Default)]
pub struct Son {
    audio: Option<Audio>,
    temps: f64,
    chargements: u64,
    film: Option<Film>,
    /// Bilan périodique : trames tirées et heure au bilan précédent.
    bilan_trames: Option<(u64, std::time::Instant)>,
}

impl Drop for Son {
    fn drop(&mut self) {
        if self.audio.is_some() {
            eprintln!("{}", self.bilan());
        }
    }
}

impl Son {
    /// Sans sortie (essais) : le mélangeur n'avance que quand on le fait produire.
    pub fn sans_sortie() -> Son {
        Son { audio: Some(Audio::sans_sortie(stella_son::FREQUENCE)), temps: 0.0, chargements: 0, film: None, bilan_trames: None }
    }

    /// Ouvre la sortie son (après `SDL_Init`).
    pub fn ouvrir() -> Son {
        let mode = std::env::var("STELLA_SON").unwrap_or_default();
        let audio = match mode.as_str() {
            "aucun" => return Son::default(),
            "factice" => Audio::sdl_factice(),
            _ => Audio::sdl(),
        };
        match audio {
            Ok(a) => {
                eprintln!("son : pilote {}{}", stella_son::sortie_sdl::SortieSdl::pilote(), format_peripherique(&a));
                Son { audio: Some(a), temps: 0.0, chargements: 0, film: None, bilan_trames: None }
            }
            Err(e) => {
                eprintln!("son : pas de sortie ({e}), le jeu continue sans son");
                Son::default()
            }
        }
    }

    /// Après chaque image du moteur : pistes à jouer, arrêter, fondre (`scene.sons`).
    pub fn image(&mut self, etat: &Etat, _dt: f64) {
        let Some(a) = self.audio.as_mut() else { return };
        let charge = etat.sauvegarde.chargements != self.chargements;
        if etat.scene.temps < self.temps || charge {
            // Partie chargée, ou moteur réinitialisé (retour au titre) : rien ne doit
            // continuer, les sons de l'état chargé repartent.
            a.oublier();
        }
        self.chargements = etat.sauvegarde.chargements;
        self.temps = etat.scene.temps;
        let r = Reglages::depuis(|n| etat.vars.lire(n).map(String::from), a.suivi.canaux());
        a.image(&etat.scene, r, &etat.vfs);
        if let Some(f) = self.film.as_mut() {
            if !f.present(etat) {
                a.arreter_video();
                self.film = None;
            } else if !f.pomper() && f.parti {
                // Tout est passé au mélangeur (un film retenu attend son départ).
                self.film = None;
            }
        }
        if charge {
            let m = a.melangeur();
            let m = m.lock().unwrap_or_else(|p| p.into_inner());
            let v: Vec<String> = m.pistes().into_iter().map(|p| format!("{p} {}", m.volume(&p).unwrap_or(-1))).collect();
            eprintln!("son : partie chargée, pistes reprises : {}", v.join(", "));
        }
    }

    /// Chargement d'une partie : tout s'arrête, les sons de la partie chargée repartent à
    /// l'image suivante.
    pub fn oublier(&mut self) {
        if let Some(a) = self.audio.as_mut() {
            a.oublier();
        }
    }

    /// `SDL_EVENT_AUDIO_DEVICE_REMOVED` : `id` est le périphérique retiré.
    pub fn peripherique_retire(&mut self, id: u32) {
        if let Some(a) = self.audio.as_mut()
            && a.peripherique_retire(id)
        {
            eprintln!("son : périphérique {id} perdu, sortie rouverte ({})", stella_son::sortie_sdl::SortieSdl::pilote());
        }
    }

    /// Son d'une vidéo : entrée où le décodeur pousse le PCM (joué au volume `s.videovol`).
    /// `None` sans sortie son.
    pub fn video(&mut self, canaux: usize, frequence: u32) -> Option<stella_son::EntreeAudio> {
        self.audio.as_mut().map(|a| a.video(canaux, frequence))
    }

    /// Pistes son des films que le rendu vient d'ouvrir (`Rendu::sortir_audio`). Une seule
    /// piste vidéo à la fois : la dernière ouverte l'emporte.
    pub fn films<P: SourcePcm + 'static>(&mut self, pistes: Vec<(String, P)>, etat: &Etat) {
        for (couche, piste) in pistes {
            let v = if couche.is_empty() { etat.scene.video.as_ref() } else { etat.scene.videos.get(&couche) };
            let (Some(v), Some(a)) = (v, self.audio.as_mut()) else { continue };
            let entree = a.video(piste.canaux(), piste.frequence());
            // Film plein écran : retenu jusqu'à son départ (première image), pour que la
            // trame 0 sorte avec l'image 0. Vidéo de couche : jouée tout de suite.
            let retenu = couche.is_empty();
            if retenu {
                entree.retenir();
            }
            let mut f = Film { couche, fichier: v.fichier.clone(), piste: Box::new(piste), entree, parti: !retenu };
            f.pomper();
            self.film = Some(f);
        }
    }

    /// Vrai pour donner au rendu le feu vert du film plein écran : son entrée a
    /// [`AVANCE_DEPART_MS`] d'avance (ou le décodeur a fini). Le décodeur est vidé au passage.
    pub fn film_pret(&mut self) -> bool {
        match self.film.as_mut() {
            Some(f) if f.couche.is_empty() && !f.parti => {
                f.pomper();
                f.pret()
            }
            _ => false,
        }
    }

    /// Le film plein écran `fichier` a présenté sa première image : son son part.
    pub fn film_demarre(&mut self, fichier: &str) {
        if let Some(f) = self.film.as_mut().filter(|f| f.couche.is_empty() && f.fichier == fichier) {
            f.entree.demarrer();
            f.parti = true;
        }
    }

    /// Une sortie son existe (le rendu peut attendre le son des films).
    pub fn actif(&self) -> bool {
        self.audio.is_some()
    }

    /// Fin ou arrêt de la vidéo.
    pub fn arreter_video(&mut self) {
        if let Some(a) = self.audio.as_mut() {
            a.arreter_video();
        }
    }

    /// Passage en arrière-plan : couper le son.
    pub fn pause(&mut self) {
        if let Some(a) = self.audio.as_mut() {
            a.pause();
        }
    }

    /// Retour au premier plan.
    pub fn reprise(&mut self) {
        if let Some(a) = self.audio.as_mut() {
            a.reprendre();
        }
    }

    /// Bilan (fin de partie, journal) : trames tirées, lectures commencées, erreurs.
    pub fn bilan(&self) -> String {
        let Some(a) = &self.audio else { return "son : aucune sortie".into() };
        let m = a.melangeur();
        let m = m.lock().map(|m| (m.trames, m.erreurs.len())).unwrap_or((0, 0));
        format!(
            "son : {:.1} s tirées par le périphérique, {} lectures, {} erreurs",
            m.0 as f64 / stella_son::FREQUENCE as f64,
            a.suivi.trace.len(),
            m.1 + a.suivi.erreurs.len()
        )
    }

    /// Mélangeur (essais).
    pub fn audio(&self) -> Option<&Audio> {
        self.audio.as_ref()
    }

    /// Bilan périodique (journal) : rythme auquel le périphérique tire le mélangeur depuis
    /// le bilan précédent (1,00 = temps réel ; nettement moins : le son se coupe ou la
    /// sortie est en pause), silence rendu faute de PCM du film (manques, en trames).
    pub fn bilan_periodique(&mut self) -> String {
        let Some(a) = &self.audio else { return "son : aucune sortie".into() };
        let (trames, frequence) = {
            let m = a.melangeur();
            let m = m.lock().unwrap_or_else(|p| p.into_inner());
            (m.trames, m.frequence)
        };
        let maintenant = std::time::Instant::now();
        let rythme = match self.bilan_trames {
            Some((t0, h0)) => {
                let s = maintenant.duration_since(h0).as_secs_f64();
                format!("{:.2}", (trames - t0) as f64 / frequence.max(1) as f64 / s.max(1e-3))
            }
            None => "?".into(),
        };
        self.bilan_trames = Some((trames, maintenant));
        let film = match &self.film {
            Some(f) => format!(" ; film {} : {} trames de manque", f.fichier, f.entree.manques()),
            None => String::new(),
        };
        format!("son : rythme {rythme}, {:.1} s tirées{film}", trames as f64 / frequence.max(1) as f64)
    }
}

/// Format du périphérique ouvert (fréquence, canaux, trames par tampon), pour le journal.
fn format_peripherique(a: &Audio) -> String {
    use sdl3_sys::everything::*;
    let id = a.peripherique();
    if id == 0 {
        return String::new();
    }
    let mut spec = SDL_AudioSpec { format: SDL_AUDIO_F32, channels: 0, freq: 0 };
    let mut trames = 0;
    if unsafe { SDL_GetAudioDeviceFormat(SDL_AudioDeviceID(id), &mut spec, &mut trames) } {
        format!(", périphérique {id} : {} Hz, {} canaux, {} trames par tampon", spec.freq, spec.channels, trames)
    } else {
        String::new()
    }
}

#[cfg(test)]
mod essais {
    use super::*;
    use std::rc::Rc;
    use stella_donnees::Vfs;
    use stella_hote::Config;

    /// Piste d'essai : rien pendant `attente` appels (décodeur lent à démarrer), puis des
    /// blocs de 20 ms d'une rampe non nulle, jusqu'à `total` trames.
    struct Lente {
        attente: u32,
        donnees: usize,
        total: usize,
    }

    impl SourcePcm for Lente {
        fn prendre(&mut self) -> Vec<i16> {
            if self.attente > 0 {
                self.attente -= 1;
                return Vec::new();
            }
            let n = 960.min(self.total - self.donnees);
            let v = (0..n).flat_map(|i| {
                let x = ((self.donnees + i) % 1000 + 1) as i16 * 16;
                [x, x]
            });
            let v: Vec<i16> = v.collect();
            self.donnees += n;
            v
        }
        fn finie(&self) -> bool {
            self.donnees >= self.total
        }
        fn frequence(&self) -> u32 {
            48_000
        }
        fn canaux(&self) -> usize {
            2
        }
    }

    const FILM: &str = "movie/hd/op01.mp4";

    fn etat_avec_film() -> Etat {
        let vide = std::env::temp_dir().join(format!("stella-essai-son-{}", std::process::id()));
        std::fs::create_dir_all(&vide).unwrap();
        let config = Config { achat: stella_hote::ticket::Achat::pour(&vide), dossier_jeu: vide.clone(), dossier_sauvegarde: vide.join("sav"), plateforme: "windows".into(), section_ini: "windows".into() };
        let mut e = Etat::nouveau(Rc::new(Vfs::ouvrir(&vide).unwrap()), config, 1920, 1080);
        e.scene.video = Some(stella_scene::Video { fichier: FILM.into(), couche: None, boucle: false, passable: true, debut: 0.0, duree: Some(60_000.0), finie: false });
        e
    }

    fn son() -> Son {
        Son { audio: Some(Audio::sans_sortie(48_000)), temps: 0.0, chargements: 0, film: None, bilan_trames: None }
    }

    /// Décodeur lent : rien ne sort (ni trou compté) avant le départ, le feu vert ne vient
    /// qu'avec 100 ms d'avance, et la première trame après le départ est la trame 0 du film.
    #[test]
    fn film_lent_sans_trou() {
        let etat = etat_avec_film();
        let mut s = son();
        s.films(vec![(String::new(), Lente { attente: 12, donnees: 0, total: 48_000 * 10 })], &etat);
        let m = s.audio.as_ref().unwrap().melangeur();
        let mut pcm = vec![0f32; 2 * 800];
        let mut images = 0;
        while !s.film_pret() {
            s.image(&etat, 1000.0 / 60.0);
            m.lock().unwrap().produire(&mut pcm);
            assert!(pcm.iter().all(|&x| x == 0.0), "rien avant le départ");
            images += 1;
            assert!(images < 60, "feu vert jamais donné");
        }
        assert!(images >= 6, "feu vert trop tôt ({images} images)");
        let f = s.film.as_ref().unwrap();
        assert!(f.entree.en_attente() >= 4800 && f.entree.manques() == 0 && f.entree.tirees() == 0);
        s.film_demarre(FILM);
        m.lock().unwrap().produire(&mut pcm);
        assert!(pcm[0] != 0.0 && pcm[1] != 0.0, "la trame 0 sort au départ");
        // Mélange à volume plein : la trame 0 de la piste (16 / 32768) telle quelle.
        assert!((pcm[0] - 16.0 / 32768.0).abs() < 1e-4, "trame 0 : {}", pcm[0]);
        assert_eq!(s.film.as_ref().unwrap().entree.manques(), 0);
    }

    /// Décodeur rapide : l'entrée ne garde pas plus d'environ une seconde d'avance.
    #[test]
    fn avance_bornee() {
        let etat = etat_avec_film();
        let mut s = son();
        s.films(vec![(String::new(), Lente { attente: 0, donnees: 0, total: 48_000 * 300 })], &etat);
        s.film_demarre(FILM);
        let m = s.audio.as_ref().unwrap().melangeur();
        let mut pcm = vec![0f32; 2 * 800];
        for _ in 0..600 {
            s.image(&etat, 1000.0 / 60.0);
            m.lock().unwrap().produire(&mut pcm);
            let f = s.film.as_ref().unwrap();
            assert!(f.entree.en_attente() <= 48_000 + 960, "avance {}", f.entree.en_attente());
        }
        let f = s.film.as_ref().unwrap();
        assert_eq!(f.entree.manques(), 0);
        assert_eq!(f.entree.tirees(), 600 * 800);
    }
}
