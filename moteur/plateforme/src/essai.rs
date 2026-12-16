//! Essais rejouables : une suite d'entrées injectées dans la file d'événements de SDL
//! (`SDL_PushEvent`), traitées par la boucle comme de vraies entrées (doigts, souris,
//! clavier, retour d'Android), et des captures de la fenêtre aux moments voulus.
//!
//! Fichier texte, une commande par ligne (`#` : commentaire). Coordonnées dans le repère du
//! jeu (1920×1080), converties en coordonnées de la fenêtre au moment de l'envoi.
//!
//! ```text
//! stable                     attendre que le jeu attende le joueur depuis 30 images
//! attendre MS                attendre MS millisecondes
//! capture NOM                image de la fenêtre (bandes noires comprises) : NOM.png
//! doigt ID bas|bouge|haut X Y
//! appui X Y                  doigt posé puis levé 80 ms après
//! appui-long X Y MS          doigt posé MS millisecondes
//! glisse X1 Y1 X2 Y2 MS      glissement d'un doigt, une position toutes les 16 ms
//! souris bouge X Y
//! souris bas|haut gauche|droit|milieu X Y
//! clic X Y                   souris : bouge, bas, haut (bouton gauche)
//! molette N                  crans (positif : vers le haut)
//! touche bas|haut NOM        nom de touche SDL (Return, Escape, Left Ctrl, F1…)
//! alt-entree                 Alt+Entrée (plein écran)
//! retour                     bouton retour d'Android (AC_BACK)
//! fermer                     bouton de fermeture de la fenêtre (CLOSE_REQUESTED puis QUIT)
//! taille L H                 taille de la fenêtre en points (Mac)
//! note TEXTE                 ligne dans le journal
//! quitter
//! ```

use sdl3_sys::everything::*;
use std::ffi::CString;
use stella_tactile::Cadrage;

/// Identifiant de l'écran tactile des essais (accepté comme écran direct).
pub const ECRAN_ESSAI: u64 = 0x5354_454C;

#[derive(Clone, Debug, PartialEq)]
pub enum Pas {
    Attendre(f64),
    Stable,
    Capture(String),
    Doigt(u64, u8, f64, f64),
    Souris(u8, Option<u8>, f64, f64),
    Molette(f32),
    Touche(bool, String, bool),
    Retour,
    Fermer,
    Taille(i32, i32),
    Note(String),
    Quitter,
}

/// Ce que la boucle doit faire elle-même.
#[derive(Clone, Debug, PartialEq)]
pub enum Demande {
    Capture(String),
    Taille(i32, i32),
    Quitter,
}

const BAS: u8 = 0;
const BOUGE: u8 = 1;
const HAUT: u8 = 2;

fn nombre(v: Option<&str>, ligne: usize) -> Result<f64, String> {
    v.and_then(|x| x.parse().ok()).ok_or(format!("essai, ligne {ligne} : nombre attendu"))
}

pub fn lire(texte: &str) -> Result<Vec<Pas>, String> {
    let mut pas = Vec::new();
    for (i, l) in texte.lines().enumerate() {
        let n = i + 1;
        let l = l.split('#').next().unwrap_or("").trim();
        if l.is_empty() {
            continue;
        }
        let mut m = l.split_whitespace();
        let cmd = m.next().unwrap_or("");
        let mut f = || nombre(m.next(), n);
        match cmd {
            "stable" => pas.push(Pas::Stable),
            "attendre" => pas.push(Pas::Attendre(f()?)),
            "capture" => pas.push(Pas::Capture(l[7..].trim().to_string())),
            "doigt" => {
                let id = f()? as u64;
                let phase = match m.next() {
                    Some("bas") => BAS,
                    Some("bouge") => BOUGE,
                    Some("haut") => HAUT,
                    _ => return Err(format!("essai, ligne {n} : bas, bouge ou haut")),
                };
                let mut f = || nombre(m.next(), n);
                pas.push(Pas::Doigt(id, phase, f()?, f()?));
            }
            "appui" | "appui-long" => {
                let (x, y) = (f()?, f()?);
                let d = if cmd == "appui" { 80.0 } else { f()? };
                pas.extend([Pas::Doigt(1, BAS, x, y), Pas::Attendre(d), Pas::Doigt(1, HAUT, x, y)]);
            }
            "glisse" => {
                let (x1, y1, x2, y2, d) = (f()?, f()?, f()?, f()?, f()?);
                let k = ((d / 16.0).ceil() as usize).max(1);
                pas.push(Pas::Doigt(1, BAS, x1, y1));
                for j in 1..=k {
                    let t = j as f64 / k as f64;
                    pas.push(Pas::Attendre(d / k as f64));
                    pas.push(Pas::Doigt(1, BOUGE, x1 + (x2 - x1) * t, y1 + (y2 - y1) * t));
                }
                pas.push(Pas::Doigt(1, HAUT, x2, y2));
            }
            "souris" => {
                let quoi = m.next();
                let bouton = |b: Option<&str>| match b {
                    Some("gauche") => Ok(SDL_BUTTON_LEFT as u8),
                    Some("droit") => Ok(SDL_BUTTON_RIGHT as u8),
                    Some("milieu") => Ok(SDL_BUTTON_MIDDLE as u8),
                    _ => Err(format!("essai, ligne {n} : bouton gauche, droit ou milieu")),
                };
                match quoi {
                    Some("bouge") => {
                        let mut f = || nombre(m.next(), n);
                        pas.push(Pas::Souris(BOUGE, None, f()?, f()?));
                    }
                    Some(q @ ("bas" | "haut")) => {
                        let b = bouton(m.next())?;
                        let mut f = || nombre(m.next(), n);
                        pas.push(Pas::Souris(if q == "bas" { BAS } else { HAUT }, Some(b), f()?, f()?));
                    }
                    _ => return Err(format!("essai, ligne {n} : souris bouge|bas|haut")),
                }
            }
            "clic" => {
                let (x, y) = (f()?, f()?);
                let g = SDL_BUTTON_LEFT as u8;
                pas.extend([
                    Pas::Souris(BOUGE, None, x, y),
                    Pas::Attendre(50.0),
                    Pas::Souris(BAS, Some(g), x, y),
                    Pas::Attendre(50.0),
                    Pas::Souris(HAUT, Some(g), x, y),
                ]);
            }
            "molette" => pas.push(Pas::Molette(f()? as f32)),
            "touche" => {
                let bas = match m.next() {
                    Some("bas") => true,
                    Some("haut") => false,
                    _ => return Err(format!("essai, ligne {n} : touche bas|haut NOM")),
                };
                let nom: Vec<&str> = m.collect();
                pas.push(Pas::Touche(bas, nom.join(" "), false));
            }
            "alt-entree" => pas.extend([Pas::Touche(true, "Return".into(), true), Pas::Attendre(50.0), Pas::Touche(false, "Return".into(), true)]),
            "retour" => pas.push(Pas::Retour),
            "fermer" => pas.push(Pas::Fermer),
            "taille" => pas.push(Pas::Taille(f()? as i32, f()? as i32)),
            "note" => pas.push(Pas::Note(l[4..].trim().to_string())),
            "quitter" => pas.push(Pas::Quitter),
            _ => return Err(format!("essai, ligne {n} : commande inconnue « {cmd} »")),
        }
    }
    Ok(pas)
}

/// Lecteur d'un essai, avancé une fois par image.
pub struct Essai {
    pas: Vec<Pas>,
    i: usize,
    /// Heure (ms) à laquelle l'attente en cours finit.
    jusqua: Option<f64>,
    /// Début de l'attente `stable` (ms), pour la limite de 120 s.
    stable_depuis: Option<f64>,
}

impl Essai {
    pub fn new(pas: Vec<Pas>) -> Essai {
        Essai { pas, i: 0, jusqua: None, stable_depuis: None }
    }

    pub fn fini(&self) -> bool {
        self.i >= self.pas.len()
    }

    /// Envoie les entrées dues à l'heure `t` ; `stable` : le jeu attend le joueur depuis
    /// 30 images.
    pub fn avancer(&mut self, t: f64, stable: bool, fenetre: *mut SDL_Window, cadrage: &Cadrage) -> Vec<Demande> {
        let mut demandes = Vec::new();
        while let Some(p) = self.pas.get(self.i).cloned() {
            match p {
                Pas::Attendre(d) => {
                    let fin = *self.jusqua.get_or_insert(t + d);
                    if t < fin {
                        break;
                    }
                    self.jusqua = None;
                }
                Pas::Stable => {
                    let debut = *self.stable_depuis.get_or_insert(t);
                    if !stable && t - debut < 120_000.0 {
                        break;
                    }
                    if !stable {
                        eprintln!("essai : jamais stable en 120 s, on continue");
                    }
                    self.stable_depuis = None;
                }
                Pas::Capture(n) => demandes.push(Demande::Capture(n)),
                Pas::Taille(l, h) => demandes.push(Demande::Taille(l, h)),
                Pas::Quitter => demandes.push(Demande::Quitter),
                Pas::Note(s) => eprintln!("essai : {s}"),
                p => envoyer(&p, fenetre, cadrage),
            }
            self.i += 1;
            // Une seule action par image (entrée, capture, taille) : le moteur voit chaque
            // étape, et une capture montre l'image d'avant l'action suivante.
            if !matches!(self.pas.get(self.i - 1), Some(Pas::Attendre(_) | Pas::Stable | Pas::Note(_))) {
                break;
            }
        }
        demandes
    }
}

/// Pousse l'événement SDL d'une entrée.
fn envoyer(p: &Pas, fenetre: *mut SDL_Window, cadrage: &Cadrage) {
    unsafe {
        let mut e = SDL_Event::default();
        let id = SDL_GetWindowID(fenetre);
        let ts = SDL_GetTicksNS();
        let d = SDL_GetWindowPixelDensity(fenetre).max(0.01) as f64;
        match *p {
            Pas::Doigt(doigt, phase, x, y) => {
                let (px, py) = cadrage.vers_fenetre(x, y);
                let [l, h] = cadrage.fenetre;
                e.tfinger.r#type = match phase {
                    BAS => SDL_EVENT_FINGER_DOWN,
                    BOUGE => SDL_EVENT_FINGER_MOTION,
                    _ => SDL_EVENT_FINGER_UP,
                };
                e.tfinger.timestamp = ts;
                e.tfinger.touchID = SDL_TouchID(ECRAN_ESSAI);
                e.tfinger.fingerID = SDL_FingerID(doigt);
                e.tfinger.x = (px / l as f64) as f32;
                e.tfinger.y = (py / h as f64) as f32;
                e.tfinger.pressure = if phase == HAUT { 0.0 } else { 1.0 };
                e.tfinger.windowID = id;
            }
            Pas::Souris(phase, bouton, x, y) => {
                let (px, py) = cadrage.vers_fenetre(x, y);
                let (sx, sy) = ((px / d) as f32, (py / d) as f32);
                if phase == BOUGE {
                    e.motion.r#type = SDL_EVENT_MOUSE_MOTION;
                    e.motion.timestamp = ts;
                    e.motion.windowID = id;
                    e.motion.which = SDL_MouseID(1);
                    e.motion.x = sx;
                    e.motion.y = sy;
                } else {
                    e.button.r#type = if phase == BAS { SDL_EVENT_MOUSE_BUTTON_DOWN } else { SDL_EVENT_MOUSE_BUTTON_UP };
                    e.button.timestamp = ts;
                    e.button.windowID = id;
                    e.button.which = SDL_MouseID(1);
                    e.button.button = bouton.unwrap_or(SDL_BUTTON_LEFT as u8);
                    e.button.down = phase == BAS;
                    e.button.clicks = 1;
                    e.button.x = sx;
                    e.button.y = sy;
                }
            }
            Pas::Molette(n) => {
                e.wheel.r#type = SDL_EVENT_MOUSE_WHEEL;
                e.wheel.timestamp = ts;
                e.wheel.windowID = id;
                e.wheel.which = SDL_MouseID(1);
                e.wheel.y = n;
                e.wheel.integer_y = n as i32;
                e.wheel.direction = SDL_MOUSEWHEEL_NORMAL;
            }
            Pas::Touche(bas, ref nom, alt) => {
                let c = CString::new(nom.as_str()).unwrap_or_default();
                let k = SDL_GetKeyFromName(c.as_ptr());
                if k == SDLK_UNKNOWN {
                    eprintln!("essai : touche inconnue « {nom} »");
                    return;
                }
                e.key.r#type = if bas { SDL_EVENT_KEY_DOWN } else { SDL_EVENT_KEY_UP };
                e.key.timestamp = ts;
                e.key.windowID = id;
                e.key.key = k;
                e.key.r#mod = if alt { SDL_KMOD_LALT } else { SDL_KMOD_NONE };
                e.key.down = bas;
            }
            Pas::Fermer => {
                // Comme un clic sur le bouton de la dernière fenêtre : les deux événements.
                e.window.r#type = SDL_EVENT_WINDOW_CLOSE_REQUESTED;
                e.window.timestamp = ts;
                e.window.windowID = id;
                SDL_PushEvent(&mut e);
                e = SDL_Event::default();
                e.quit.r#type = SDL_EVENT_QUIT;
                e.quit.timestamp = ts;
            }
            Pas::Retour => {
                e.key.r#type = SDL_EVENT_KEY_DOWN;
                e.key.timestamp = ts;
                e.key.windowID = id;
                e.key.key = SDLK_AC_BACK;
                e.key.down = true;
                SDL_PushEvent(&mut e);
                e.key.r#type = SDL_EVENT_KEY_UP;
                e.key.down = false;
            }
            _ => return,
        }
        if !SDL_PushEvent(&mut e) {
            eprintln!("essai : {}", crate::fenetre::erreur_sdl("SDL_PushEvent"));
        }
    }
}

#[cfg(test)]
mod essais {
    use super::*;

    #[test]
    fn lecture_et_developpement() {
        let p = lire("stable\n# rien\nappui 960 540\nglisse 0 0 0 160 32\ncapture titre 1\nretour\n").unwrap();
        assert_eq!(p[0], Pas::Stable);
        assert_eq!(p[1], Pas::Doigt(1, BAS, 960.0, 540.0));
        assert_eq!(p[3], Pas::Doigt(1, HAUT, 960.0, 540.0));
        // glisse : bas, 2 × (attente, bouge), haut.
        assert_eq!(p[4], Pas::Doigt(1, BAS, 0.0, 0.0));
        assert_eq!(p[8], Pas::Doigt(1, BOUGE, 0.0, 160.0));
        assert_eq!(p[9], Pas::Doigt(1, HAUT, 0.0, 160.0));
        assert_eq!(p[10], Pas::Capture("titre 1".into()));
        assert_eq!(p[11], Pas::Retour);
        assert!(lire("inconnu 3").is_err());
    }
}
