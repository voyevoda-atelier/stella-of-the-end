//! La seule boucle de fenêtre du moteur (Android et Mac) : événements SDL (doigts, souris,
//! clavier, cycle de vie), une image du moteur par tour (60 au plus par seconde), rendu
//! seulement quand l'image change, son (emplacement), essais rejouables.

use crate::affichage::Affichage;
use crate::changement::{animee, Suivi};
use crate::essai::{Demande, Essai, ECRAN_ESSAI};
use crate::fenetre::Fenetre;
use crate::son::Son;
use crate::Options;
use sdl3_sys::everything::*;
use std::time::{Duration, Instant};
use stella_hote::{Attente, Config, Moteur, Sortie};
use stella_tactile::{Cadrage, Gestes, Image, Phase};

/// Durée d'une image à 60 images/s (ms).
const IMAGE_MS: f64 = 1000.0 / 60.0;

const TITRE: &str = "Stella of The End";

/// Code de touche Windows (celui qu'attendent `keyconfig` et `setonpush`) d'une touche SDL.
pub fn touche_windows(k: SDL_Keycode) -> Option<i64> {
    let c = k.0;
    Some(match k {
        SDLK_RETURN | SDLK_KP_ENTER => 13,
        SDLK_ESCAPE => 27,
        SDLK_SPACE => 32,
        SDLK_BACKSPACE => 8,
        SDLK_TAB => 9,
        SDLK_LSHIFT | SDLK_RSHIFT => 16,
        SDLK_LCTRL | SDLK_RCTRL => 17,
        SDLK_LALT | SDLK_RALT => 18,
        SDLK_PAGEUP => 33,
        SDLK_PAGEDOWN => 34,
        SDLK_END => 35,
        SDLK_HOME => 36,
        SDLK_LEFT => 37,
        SDLK_UP => 38,
        SDLK_RIGHT => 39,
        SDLK_DOWN => 40,
        SDLK_DELETE => 46,
        _ if (SDLK_A.0..=SDLK_Z.0).contains(&c) => (c - SDLK_A.0) as i64 + 65,
        _ if (SDLK_0.0..=SDLK_9.0).contains(&c) => (c - SDLK_0.0) as i64 + 48,
        _ if (SDLK_F1.0..=SDLK_F12.0).contains(&c) => (c - SDLK_F1.0) as i64 + 112,
        _ => return None,
    })
}

/// Code Windows d'un bouton de souris.
fn bouton_windows(b: u8) -> Option<i64> {
    match b as i32 {
        SDL_BUTTON_LEFT => Some(1),
        SDL_BUTTON_RIGHT => Some(2),
        SDL_BUTTON_MIDDLE => Some(4),
        _ => None,
    }
}

/// Entrées tactiles de l'image données au moteur : pointeur, et chaque touche tenue par un
/// geste comme un appui d'une image (`Entrees::simules`), redonné tant qu'elle reste
/// tenue. Le clavier et les boutons de la souris passent, eux, par `Entrees::enfoncer`.
pub fn appliquer(m: &Moteur, im: &Image) {
    let mut e = m.etat.borrow_mut();
    e.entrees.souris = im.souris;
    for &k in &im.tenues {
        e.entrees.simules.push((k, 0, 1));
    }
}

/// Le jeu attend le joueur et l'écran ne s'anime plus.
fn au_repos(m: &Moteur) -> bool {
    let et = m.etat.borrow();
    matches!(et.attente, Attente::Clic | Attente::Arret) && !animee(&et.scene)
}

/// Fait tourner le moteur sans fenêtre jusqu'au premier écran qui attend le joueur (l'écran
/// de langue au premier lancement), immobile depuis 30 images ; rend le nombre d'images.
fn jusqua_attente(m: &Moteur, max: u64) -> Result<u64, String> {
    let mut repos = 0;
    for i in 0..max {
        m.image(IMAGE_MS)?;
        if let Some(s) = m.sortie() {
            return Err(format!("fin demandée par le jeu avant le premier écran : {s:?}"));
        }
        if au_repos(m) {
            repos += 1;
            if repos >= 30 {
                return Ok(i + 1);
            }
        } else {
            repos = 0;
        }
    }
    Ok(max)
}

/// Réglages du moteur propres à la fenêtre, avant sa première image.
fn preparer(m: &Moteur, o: &Options) {
    let mut e = m.etat.borrow_mut();
    if o.bavard {
        e.journal.sortie = Some(Box::new(std::io::stderr()));
        e.journal.bavard = true;
    }
    // Écran tactile sous Windows (`s.windowstouch`) : le jeu en tire `conf.tabletui`
    // (interface tablette) à la création de sa configuration.
    if let Some(v) = &o.windowstouch {
        e.vars.poser("s.windowstouch", v.clone());
        eprintln!("s.windowstouch = {v}");
    }
}

/// Ouvre la fenêtre, crée le moteur sur le jeu du joueur et joue.
pub fn lancer(o: &Options) -> Result<(), String> {
    let fen = Fenetre::ouvrir(TITRE, 1280, 720)?;
    let config = Config {
        achat: o.achat(),
        dossier_jeu: o.jeu.clone(),
        dossier_sauvegarde: o.sauvegardes.clone(),
        plateforme: "windows".into(),
        section_ini: "WINDOWS".into(),
    };
    eprintln!("jeu : {} ; sauvegardes : {}", o.jeu.display(), o.sauvegardes.display());
    let moteur = match Moteur::nouveau(config) {
        Ok(m) => m,
        Err(e) => {
            fen.message(TITRE, &format!("The game could not start.\n\n{e}"));
            return Err(e);
        }
    };
    preparer(&moteur, o);
    jouer(fen, &moteur, o)
}

/// Joue un moteur déjà créé (binaire `stella --fenetre`, journal réglé par l'appelant).
pub fn jouer_moteur(m: &Moteur, o: &Options) -> Result<(), String> {
    let fen = Fenetre::ouvrir(TITRE, 1280, 720)?;
    preparer(m, o);
    jouer(fen, m, o)
}

#[derive(Default)]
struct Compteurs {
    images: u64,
    rendus: u64,
    presentees: u64,
    sans_surface: u64,
    /// Temps de travail d'un tour de boucle (avant la pause), somme et maximum (ms).
    travail_ms: f64,
    travail_max: f64,
}

/// Nombre de fils du processus (`/proc/self/task`, Android et Linux) ; `None` ailleurs.
fn fils() -> Option<usize> {
    std::fs::read_dir("/proc/self/task").ok().map(|d| d.count())
}

/// Film plein écran en cours : fichier, début, images présentées au début.
struct FilmSuivi {
    fichier: String,
    debut: Instant,
    presentees: u64,
}

fn jouer(mut fen: Fenetre, moteur: &Moteur, o: &Options) -> Result<(), String> {
    let (jl, jh) = {
        let e = moteur.etat.borrow();
        (e.scene.largeur, e.scene.hauteur)
    };
    let mut rendu = stella_rendu::Rendu::avec_instance(&fen.instance, Some(&fen.surface), jl, jh)?;
    // Fenêtre : un film qui n'a pas encore d'image n'arrête pas la boucle (événements,
    // arrière-plan, taille) ; il démarre à sa première image.
    rendu.attente_bloquante = false;
    eprintln!("GPU : {:?}", rendu.adaptateur.get_info());
    fen.configurer(&rendu.adaptateur, &rendu.device);
    let mut affichage = Affichage::new(&rendu.device, jl, jh);
    // Pipelines créés avant la première image : ceux de la scène (format des cibles, faits
    // par `Rendu::avec_instance`) et la copie vers la surface (format de la surface ; un
    // autre format plus tard, après un retour d'arrière-plan, en crée un seul de plus).
    if let Some(c) = &fen.config {
        affichage.prechauffer(&rendu.device, c.format);
    }
    let mut gestes = Gestes::new(Default::default(), o.correspondance);
    let mut cadrage = Cadrage::new(fen.taille_pixels(), [jl, jh]);
    gestes.regler(cadrage.echelle(), fen.densite());
    let mut son = Son::ouvrir();
    rendu.attendre_son = son.actif();
    let mut essai = match &o.evenements {
        Some(f) => {
            let t = std::fs::read_to_string(f).map_err(|e| format!("{} : {e}", f.display()))?;
            Some(Essai::new(crate::essai::lire(&t)?))
        }
        None => None,
    };
    if let Some(d) = &o.captures {
        std::fs::create_dir_all(d).map_err(|e| format!("{} : {e}", d.display()))?;
    }

    // Image fixe : le moteur s'arrête au premier écran qui attend le joueur.
    let mut gele = false;
    if o.fixe {
        let t = Instant::now();
        let n = jusqua_attente(moteur, 60 * 120)?;
        eprintln!("image fixe : {n} images du moteur en {:.1} s, puis arrêt du moteur", t.elapsed().as_secs_f64());
        gele = true;
    }

    let depart = Instant::now();
    let ms = |t: Instant| t.duration_since(depart).as_secs_f64() * 1000.0;
    let mut precedente = Instant::now();
    let mut suivi = Suivi::default();
    let mut a_presenter = true;
    let mut arriere_plan = false;
    let mut plein_ecran = false;
    let mut compteurs = Compteurs::default();
    // Bouton de fermeture : image où le jeu l'a déjà pris en charge (SDL envoie
    // WINDOW_CLOSE_REQUESTED puis QUIT pour un même clic sur la dernière fenêtre).
    let mut fermeture_prise: Option<u64> = None;
    // Bloc de script courant : à chaque nouveau bloc, ses images et celles des deux suivants
    // sont décodées à l'avance (les pipelines sont déjà créés au format des cibles du rendu).
    let mut bloc = String::new();
    let mut bilan = Instant::now();
    let mut molette = 0.0f32;
    let mut repos = 0u32;
    let mut film: Option<FilmSuivi> = None;
    let mut presentees_total = 0u64;
    // Bloc du script au dernier préchargement des images.
    let mut bloc = String::new();

    'boucle: loop {
        let debut = Instant::now();

        // Essai rejouable : entrées injectées dans la file de SDL, lues juste après.
        let mut demandes = Vec::new();
        if let Some(es) = &mut essai {
            demandes = es.avancer(ms(debut), repos >= 30, fen.fenetre, &cadrage);
        }
        for d in &demandes {
            match d {
                Demande::Taille(l, h) => unsafe {
                    SDL_SetWindowSize(fen.fenetre, *l, *h);
                },
                Demande::Quitter => {
                    eprintln!("essai : fin");
                    break 'boucle;
                }
                Demande::Capture(_) => {}
            }
        }

        let mut e = SDL_Event::default();
        // Rien à faire en arrière-plan : attendre le retour sans tourner à vide (Android
        // bloque déjà le fil de SDL pendant la pause de l'activité).
        let mut a_traiter = if arriere_plan { unsafe { SDL_WaitEventTimeout(&mut e, 250) } } else { unsafe { SDL_PollEvent(&mut e) } };
        while a_traiter {
            let ty = unsafe { e.r#type };
            if ty == SDL_EVENT_TERMINATING.0 {
                eprintln!("fin demandée par le système");
                break 'boucle;
            } else if ty == SDL_EVENT_WINDOW_CLOSE_REQUESTED.0 || ty == SDL_EVENT_QUIT.0 {
                // Bouton de fermeture (ou Cmd+Q) : le jeu peut le prendre en charge
                // (`setonwindowbutton button=0` : demande de confirmation), sinon on quitte.
                if fermeture_prise == Some(compteurs.images) {
                    // Même clic, second événement : déjà transmis au jeu.
                } else if moteur.bouton_fenetre(0) {
                    eprintln!("fermeture : prise en charge par le jeu");
                    fermeture_prise = Some(compteurs.images);
                } else {
                    eprintln!("fin demandée par le système");
                    break 'boucle;
                }
            } else if ty == SDL_EVENT_WILL_ENTER_BACKGROUND.0 || ty == SDL_EVENT_WINDOW_MINIMIZED.0 {
                if !arriere_plan {
                    eprintln!("arrière-plan");
                    arriere_plan = true;
                    son.pause();
                    // Plus de décodage d'images d'avance jusqu'au retour.
                    rendu.suspendre_chargement(true);
                    // Touches tenues oubliées : leurs relâchements ne viendront pas.
                    moteur.etat.borrow_mut().entrees.physiques.clear();
                    gestes.oublier_contacts();
                }
            } else if ty == SDL_EVENT_AUDIO_DEVICE_REMOVED.0 {
                son.peripherique_retire(unsafe { e.adevice.which }.0);
            } else if ty == SDL_EVENT_DID_ENTER_FOREGROUND.0 || ty == SDL_EVENT_WINDOW_RESTORED.0 {
                if arriere_plan {
                    eprintln!("premier plan");
                    arriere_plan = false;
                    son.reprise();
                    rendu.suspendre_chargement(false);
                    fen.configurer(&rendu.adaptateur, &rendu.device);
                    suivi.oublier();
                    a_presenter = true;
                    precedente = Instant::now();
                }
            } else if ty == SDL_EVENT_LOW_MEMORY.0 {
                eprintln!("mémoire basse : textures oubliées");
                rendu.vider_cache();
                suivi.oublier();
            } else if ty == SDL_EVENT_WINDOW_PIXEL_SIZE_CHANGED.0 || ty == SDL_EVENT_WINDOW_RESIZED.0 {
                fen.configurer(&rendu.adaptateur, &rendu.device);
                a_presenter = true;
            } else if ty == SDL_EVENT_WINDOW_ENTER_FULLSCREEN.0 || ty == SDL_EVENT_WINDOW_LEAVE_FULLSCREEN.0 {
                plein_ecran = ty == SDL_EVENT_WINDOW_ENTER_FULLSCREEN.0;
                eprintln!("plein écran : {plein_ecran}");
            } else if ty == SDL_EVENT_FINGER_DOWN.0 || ty == SDL_EVENT_FINGER_MOTION.0 || ty == SDL_EVENT_FINGER_UP.0 || ty == SDL_EVENT_FINGER_CANCELED.0 {
                let f = unsafe { e.tfinger };
                // Écran tactile direct (téléphone) ou celui des essais ; pas le pavé du Mac.
                let direct = f.touchID.0 == ECRAN_ESSAI || unsafe { SDL_GetTouchDeviceType(f.touchID) } == SDL_TOUCH_DEVICE_DIRECT;
                if direct {
                    let [l, h] = cadrage.fenetre;
                    let p = cadrage.vers_jeu(f.x as f64 * l as f64, f.y as f64 * h as f64);
                    let phase = match ty {
                        x if x == SDL_EVENT_FINGER_DOWN.0 => Phase::Debut,
                        x if x == SDL_EVENT_FINGER_MOTION.0 => Phase::Deplace,
                        x if x == SDL_EVENT_FINGER_UP.0 => Phase::Fin,
                        _ => Phase::Annule,
                    };
                    if o.entrees {
                        eprintln!("doigt {} {phase:?} ({:.0}, {:.0})", f.fingerID.0, p.0, p.1);
                    }
                    gestes.contact(f.fingerID.0, phase, p, ms(Instant::now()));
                }
            } else if ty == SDL_EVENT_MOUSE_MOTION.0 {
                let m = unsafe { e.motion };
                if m.which != SDL_TOUCH_MOUSEID {
                    let d = unsafe { SDL_GetWindowPixelDensity(fen.fenetre) } as f64;
                    gestes.pointeur(cadrage.vers_jeu(m.x as f64 * d, m.y as f64 * d));
                }
            } else if ty == SDL_EVENT_MOUSE_BUTTON_DOWN.0 || ty == SDL_EVENT_MOUSE_BUTTON_UP.0 {
                let b = unsafe { e.button };
                if b.which != SDL_TOUCH_MOUSEID {
                    let d = unsafe { SDL_GetWindowPixelDensity(fen.fenetre) } as f64;
                    let p = cadrage.vers_jeu(b.x as f64 * d, b.y as f64 * d);
                    gestes.pointeur(p);
                    if let Some(k) = bouton_windows(b.button) {
                        if o.entrees {
                            eprintln!("bouton {k} {} en ({:.0}, {:.0})", if b.down { "bas" } else { "haut" }, p.0, p.1);
                        }
                        let mut et = moteur.etat.borrow_mut();
                        et.entrees.souris = p;
                        if b.down {
                            et.entrees.enfoncer(k);
                        } else {
                            et.entrees.relacher(k);
                        }
                    }
                }
            } else if ty == SDL_EVENT_MOUSE_WHEEL.0 {
                let w = unsafe { e.wheel };
                let y = if w.direction == SDL_MOUSEWHEEL_FLIPPED { -w.y } else { w.y };
                molette += y;
                let crans = molette.trunc() as i32;
                if crans != 0 {
                    molette -= crans as f32;
                    gestes.molette(crans);
                }
            } else if ty == SDL_EVENT_KEY_DOWN.0 || ty == SDL_EVENT_KEY_UP.0 {
                let k = unsafe { e.key };
                if k.key == SDLK_AC_BACK {
                    if k.down && !k.repeat {
                        gestes.retour();
                    }
                } else if k.down && k.key == SDLK_RETURN && (k.r#mod & SDL_KMOD_ALT) != SDL_KMOD_NONE {
                    // Alt+Entrée : plein écran, comme le jeu d'origine (sans objet sur Android).
                    if !k.repeat && !cfg!(target_os = "android") {
                        unsafe { SDL_SetWindowFullscreen(fen.fenetre, !plein_ecran) };
                    }
                } else if let Some(t) = touche_windows(k.key) {
                    if o.entrees && !k.repeat {
                        eprintln!("touche {t} {}", if k.down { "bas" } else { "haut" });
                    }
                    let mut et = moteur.etat.borrow_mut();
                    if k.down {
                        if !k.repeat {
                            et.entrees.enfoncer(t);
                        }
                    } else {
                        et.entrees.relacher(t);
                    }
                }
            }
            a_traiter = unsafe { SDL_PollEvent(&mut e) };
        }
        if arriere_plan {
            continue;
        }

        // Taille de la fenêtre : le pliage peut la changer sans événement de taille.
        let taille = fen.taille_pixels();
        if fen.config.as_ref().is_none_or(|c| [c.width, c.height] != taille) {
            fen.configurer(&rendu.adaptateur, &rendu.device);
            a_presenter = true;
        }
        if cadrage.fenetre != taille {
            cadrage = Cadrage::new(taille, [jl, jh]);
            gestes.regler(cadrage.echelle(), fen.densite());
            eprintln!("fenêtre {}×{} : image {:?}", taille[0], taille[1], cadrage.rect);
            a_presenter = true;
        }

        // Une image du moteur.
        let maintenant = Instant::now();
        let dt = (maintenant.duration_since(precedente).as_secs_f64() * 1000.0).clamp(0.0, 100.0);
        precedente = maintenant;
        let entrees = gestes.image(ms(maintenant));
        if o.entrees && !entrees.tenues.is_empty() {
            eprintln!("touches {:?} en ({:.0}, {:.0})", entrees.tenues, entrees.souris.0, entrees.souris.1);
        }
        if !gele {
            appliquer(moteur, &entrees);
            if let Err(err) = moteur.image(dt) {
                eprintln!("moteur : {err}");
                fen.message(TITRE, &format!("The engine stopped.\n\n{err}"));
                return Err(err);
            }
            compteurs.images += 1;
            match moteur.sortie() {
                Some(Sortie::Quitter(r)) => {
                    eprintln!("fin demandée par le jeu : {r}");
                    break 'boucle;
                }
                Some(Sortie::Erreur(r)) => {
                    fen.message(TITRE, &format!("The engine stopped.\n\n{r}"));
                    return Err(r);
                }
                None => {}
            }
            let b = moteur.bloc_courant();
            if b != bloc {
                let v = moteur.images_a_venir(2);
                rendu.precharger(&moteur.etat.borrow().vfs, v.iter().map(String::as_str));
                bloc = b;
            }
            // Vignettes des sauvegardes (`[savess]`), rendues hors écran.
            crate::vignettes::ecrire(moteur, &mut rendu);
            // Son : pistes de la scène et volumes du jeu vers le mélangeur (son.rs).
            son.image(&moteur.etat.borrow(), dt);
            // Nouveau bloc : ses images et celles des deux suivants sont décodées à l'avance
            // par les fils du rendu (sans effet sur l'image rendue).
            let b = moteur.bloc_courant();
            if b != bloc {
                let v = moteur.images_a_venir(2);
                rendu.precharger(&moteur.etat.borrow().vfs, v.iter().map(String::as_str));
                bloc = b;
            }
            // Journal des films plein écran : début, fin, durée, images présentées, fils.
            let courant = moteur.etat.borrow().scene.video.as_ref().map(|v| v.fichier.clone());
            if film.as_ref().map(|f| &f.fichier) != courant.as_ref() {
                if let Some(f) = film.take() {
                    eprintln!(
                        "film : fin de {} après {:.1} s, {} images présentées ; fils {}",
                        f.fichier,
                        f.debut.elapsed().as_secs_f64(),
                        presentees_total + compteurs.presentees - f.presentees,
                        fils().map_or("?".into(), |n| n.to_string())
                    );
                }
                if let Some(fichier) = courant {
                    eprintln!("film : début de {fichier} ; fils {}", fils().map_or("?".into(), |n| n.to_string()));
                    film = Some(FilmSuivi { fichier, debut: Instant::now(), presentees: presentees_total + compteurs.presentees });
                }
            }
        }
        // Essais : le jeu attend le joueur (l'écran peut rester animé : icône d'attente, décor).
        let attend = matches!(moteur.etat.borrow().attente, Attente::Clic | Attente::Arret);
        repos = if attend { repos.saturating_add(1) } else { 0 };

        // Rendu de la scène si elle a changé, présentation si l'image ou la surface a changé.
        {
            let et = moteur.etat.borrow();
            if suivi.a_change(&et.scene) {
                rendu.rendre_vers(&et.vfs, &et.scene, &affichage.vue, stella_rendu::gpu::FORMAT);
                compteurs.rendus += 1;
                // Son des films ouverts par ce rendu (vers la piste `video` du mélangeur).
                son.films(rendu.sortir_audio(), &et);
                a_presenter = true;
            }
        }
        // Film plein écran prêt côté image : il part quand son son a un peu d'avance.
        if son.film_pret() {
            rendu.son_pret();
        }
        // Vidéos que le rendu n'a pu ouvrir ou décoder : le script n'attend pas la fin d'une
        // vidéo plein écran qui ne s'affichera pas.
        for (f, raison) in rendu.videos_illisibles() {
            if !moteur.video_illisible(&f, &raison) {
                // Vidéo de couche (ou plein écran déjà arrêtée) : seulement le journal.
                moteur.etat.borrow_mut().tracer(format!("vidéo {f} : {raison}"));
            }
        }
        // Films plein écran arrivés à leur première image : leur horloge part maintenant.
        for f in rendu.films_demarres() {
            son.film_demarre(&f);
            moteur.video_demarree(&f);
        }
        // Film converti sans première image : la version mobile le remplace (journal).
        for (f, r, raison) in rendu.films_remplaces() {
            moteur.etat.borrow_mut().tracer(format!("vidéo {f} sans première image ({raison}) : {r} à la place"));
        }
        for d in &demandes {
            if let (Demande::Capture(nom), Some(dossier)) = (d, &o.captures) {
                let chemin = dossier.join(format!("{nom}.png"));
                match affichage.capturer(&rendu.device, &rendu.queue, &cadrage).and_then(|im| stella_rendu::image::ecrire_png(&chemin, &im)) {
                    Ok(()) => eprintln!("capture : {}", chemin.display()),
                    Err(x) => eprintln!("capture {nom} : {x}"),
                }
            }
        }
        if a_presenter && fen.config.is_some() {
            let c = fen.config.clone().unwrap();
            match fen.surface.get_current_texture() {
                wgpu::CurrentSurfaceTexture::Success(im) | wgpu::CurrentSurfaceTexture::Suboptimal(im) => {
                    let vue = im.texture.create_view(&Default::default());
                    affichage.copier(&rendu.device, &rendu.queue, &vue, c.format, &cadrage);
                    rendu.queue.present(im);
                    compteurs.presentees += 1;
                    a_presenter = false;
                }
                wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                    eprintln!("surface périmée : reconfiguration");
                    fen.configurer(&rendu.adaptateur, &rendu.device);
                }
                _ => compteurs.sans_surface += 1,
            }
        } else if a_presenter {
            compteurs.sans_surface += 1;
        }

        if bilan.elapsed() >= Duration::from_secs(10) {
            eprintln!(
                "bilan 10 s : {} images du moteur, {} rendus, {} présentées, {} sans surface ; travail {:.1} ms par tour (max {:.1}) ; fils {} ; attente {:?}",
                compteurs.images,
                compteurs.rendus,
                compteurs.presentees,
                compteurs.sans_surface,
                compteurs.travail_ms / compteurs.images.max(1) as f64,
                compteurs.travail_max,
                fils().map_or("?".into(), |n| n.to_string()),
                moteur.etat.borrow().attente
            );
            eprintln!("{}", son.bilan_periodique());
            presentees_total += compteurs.presentees;
            compteurs = Compteurs::default();
            bilan = Instant::now();
        }
        if let Some(d) = o.duree
            && depart.elapsed().as_secs_f64() >= d
        {
            eprintln!("durée d'essai atteinte");
            break;
        }
        // 60 images/s au plus.
        let ecoule = debut.elapsed().as_secs_f64() * 1000.0;
        // Travail du tour, sans l'attente des événements (arrière-plan, pause).
        let travail = maintenant.elapsed().as_secs_f64() * 1000.0;
        compteurs.travail_ms += travail;
        compteurs.travail_max = compteurs.travail_max.max(travail);
        if ecoule < IMAGE_MS {
            std::thread::sleep(Duration::from_secs_f64((IMAGE_MS - ecoule) / 1000.0));
        }
    }
    for x in &rendu.manques {
        eprintln!("rendu : image illisible {x}");
    }
    Ok(())
}
