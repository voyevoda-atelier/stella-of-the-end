//! Le moteur Artemis réécrit dans une fenêtre SDL3, sur Android (Vulkan) et sur le Mac
//! (Metal).
//!
//! Point d'entrée commun : [`lancer_arguments`], appelé tel quel par `SDL_main` de l'app
//! Android (`android/rust`) et par le binaire `stella-fenetre` du Mac.
//!
//! ```text
//! <dossier du jeu> [--sauvegardes <dossier>] [--fixe] [--duree S] [--gestes demandes|artemis] [--bavard]
//!                  [--entrees] [--windowstouch 0|1] [--evenements <essai.txt>] [--captures <dossier>]
//!                  [--ticket <steam-ticket.bin>] [--donnees <dossier>]
//! ```
//!
//! - `--fixe` : le moteur tourne sans fenêtre jusqu'au premier écran qui attend le joueur
//!   (l'écran de langue), puis s'arrête ; seule cette image est affichée ;
//! - `--duree S` : quitter après S secondes (essais) ;
//! - `--gestes artemis` : codes tactiles d'Artemis au lieu de la correspondance par défaut
//!   (voir `stella_tactile::gestes`) ;
//! - `--bavard` : journal du moteur, des doigts et des touches sur la sortie d'erreur ;
//! - `--entrees` : journal des doigts, touches et boutons seulement ;
//! - `--windowstouch V` : valeur de `s.windowstouch` (écran tactile sous Windows, d'où
//!   l'interface tablette du jeu) ; `1` par défaut sur Android, valeur du moteur ailleurs ;
//! - `--evenements F` : essai rejouable, entrées injectées dans SDL (voir [`essai`]) ;
//! - `--captures D` : dossier des captures demandées par l'essai ;
//! - `--ticket F` : preuve d'achat à lire (défaut : `steam-ticket.bin` du dossier du jeu) ;
//! - `--donnees D` : dossier privé où garder la preuve d'achat acceptée (l'app Android y
//!   met son stockage interne). Voir `stella_hote::ticket`.

pub mod affichage;
pub mod boucle;
pub mod changement;
pub mod essai;
pub mod fenetre;
pub mod son;
pub mod vignettes;

pub use boucle::jouer_moteur;

use std::path::PathBuf;
use stella_tactile::Correspondance;

#[derive(Clone, Debug)]
pub struct Options {
    pub jeu: PathBuf,
    pub sauvegardes: PathBuf,
    pub fixe: bool,
    pub duree: Option<f64>,
    pub correspondance: Correspondance,
    pub bavard: bool,
    /// Journal des doigts, touches et boutons seulement (`--bavard` le comprend).
    pub entrees: bool,
    pub windowstouch: Option<String>,
    pub evenements: Option<PathBuf>,
    pub captures: Option<PathBuf>,
    pub ticket: Option<PathBuf>,
    pub donnees: Option<PathBuf>,
}

impl Options {
    /// Réglages par défaut pour un jeu et un dossier de sauvegarde.
    pub fn pour(jeu: PathBuf, sauvegardes: PathBuf) -> Options {
        Options {
            jeu,
            sauvegardes,
            fixe: false,
            duree: None,
            correspondance: Correspondance::default(),
            bavard: false,
            entrees: false,
            windowstouch: cfg!(target_os = "android").then(|| "1".to_string()),
            evenements: None,
            captures: None,
            ticket: None,
            donnees: None,
        }
    }

    /// Preuve d'achat : réglages par défaut, puis `--ticket` et `--donnees`.
    pub fn achat(&self) -> stella_hote::ticket::Achat {
        let mut a = stella_hote::ticket::Achat::pour(&self.jeu);
        if let Some(t) = &self.ticket {
            a.ticket = t.clone();
        }
        if let Some(d) = &self.donnees {
            a.dossier_prive = d.clone();
        }
        a
    }

    /// Lit une option propre à la fenêtre ; `Ok(false)` si `x` n'en est pas une.
    pub fn option(&mut self, x: &str, val: &mut dyn FnMut() -> Result<String, String>) -> Result<bool, String> {
        match x {
            "--fixe" => self.fixe = true,
            "--duree" => self.duree = Some(val()?.parse().map_err(|_| "--duree : nombre de secondes")?),
            "--gestes" => {
                self.correspondance = match val()?.as_str() {
                    "demandes" => Correspondance::default(),
                    "artemis" => Correspondance::artemis(),
                    v => return Err(format!("--gestes : {v} inconnu (demandes, artemis)")),
                }
            }
            "--bavard" => {
                self.bavard = true;
                self.entrees = true;
            }
            "--entrees" => self.entrees = true,
            "--windowstouch" => self.windowstouch = Some(val()?),
            "--evenements" => self.evenements = Some(val()?.into()),
            "--captures" => self.captures = Some(val()?.into()),
            "--ticket" => self.ticket = Some(val()?.into()),
            "--donnees" => self.donnees = Some(val()?.into()),
            _ => return Ok(false),
        }
        Ok(true)
    }
}

pub fn options(args: &[String]) -> Result<Options, String> {
    let mut jeu: Option<PathBuf> = None;
    let mut sauvegardes = None;
    let mut o = Options::pour(PathBuf::new(), PathBuf::new());
    let mut a = args.iter();
    while let Some(x) = a.next() {
        let mut val = || a.next().cloned().ok_or(format!("valeur manquante après {x}"));
        if x == "--sauvegardes" {
            sauvegardes = Some(PathBuf::from(val()?));
        } else if o.option(x, &mut val)? {
        } else if !x.starts_with("--") && jeu.is_none() {
            jeu = Some(PathBuf::from(x));
        } else {
            return Err(format!("option inconnue : {x}"));
        }
    }
    o.jeu = jeu.ok_or("usage : <dossier du jeu> [--sauvegardes <dossier>] [--fixe] [--duree S] [--gestes demandes|artemis] [--bavard] [--entrees] [--windowstouch 0|1] [--evenements F] [--captures D] [--ticket F] [--donnees D]")?;
    o.sauvegardes = sauvegardes.unwrap_or_else(|| o.jeu.join("save"));
    Ok(o)
}

/// Lit les arguments (sans le nom du programme) et lance le jeu dans une fenêtre.
pub fn lancer_arguments(args: &[String]) -> Result<(), String> {
    let o = options(args)?;
    boucle::lancer(&o)
}
