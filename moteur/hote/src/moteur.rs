//! Cœur de l'hôte : état du moteur, pile de scripts, file de balises, attentes et boucle
//! par image.
//!
//! Modèle d'exécution retenu (lecture des scripts système du jeu, vérifiée
//! dans l'exécutable, Rev.3137 ; voir `docs/original-engine.md`) :
//!
//! - Chaque niveau de pile a son curseur : position, file de balises et état d'attente.
//!   `call` et les rappels empilent un niveau neuf (file vide, état 0) ; `return` restaure
//!   tout le niveau d'en dessous, attente interrompue comprise ; `jump` remplace le
//!   curseur (la file en cours est perdue) ; `return` sur le dernier niveau quitte.
//! - Un rappel (`handler="calllua"`) ouvre un niveau sans fichier (`file == ""`) dont le
//!   seul contenu est la balise réservée (ligne 0, donc filtrée), refermé par un `return`
//!   implicite. Les rappels de touches ne partent que dans les états 1 et 3, un par image,
//!   et la fonction s'exécute à l'image suivante.
//! - Par image, la fin de l'attente est testée avant d'exécuter, et la suite part dans la
//!   même image ; sauf une `[trans]` finie par un clic, qui reprend à l'image suivante.
//!
//! - Le script courant (`.iet`/`.asb`) avance instruction par instruction. Une balise du
//!   script passe d'abord par le filtre Lua (`e:setTagFilter(tags)`) : `tags[nom](e, p)`
//!   renvoie 1 si elle l'a traitée, 0 (ou rien) pour laisser faire le moteur.
//! - `e:tag{…}` exécute tout de suite une balise **native**, sans filtre (le filtre
//!   `tags.wait` rappelle lui-même `wait` : le filtrer bouclerait).
//! - `e:enqueueTag{…}` met une balise native en file ; la file passe avant l'instruction
//!   suivante du script, une balise par pas, en respectant les attentes qu'elle pose.
//! - Une image : temps et animations, entrées, `onEnterFrame`, appuis (`setonpush`,
//!   clic), puis le script jusqu'à la prochaine attente.

use crate::entrees::Entrees;
use crate::journal::Journal;
use crate::variables::Variables;
use mlua::{Function, Lua, Table, Value};
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::path::PathBuf;
use std::rc::Rc;
use stella_donnees::{Balise, Instruction, Script, Vfs};
use stella_scene::Scene;

/// Réglages de lancement.
#[derive(Debug, Clone)]
pub struct Config {
    pub dossier_jeu: PathBuf,
    /// Dossier des sauvegardes (jamais dans le dossier du jeu).
    pub dossier_sauvegarde: PathBuf,
    /// Plateforme simulée (`windows`) : section de `system.ini` et valeur de `game.os`.
    pub plateforme: String,
    /// Section de `system.ini` à lire.
    pub section_ini: String,
    /// Preuve d'achat : ticket du joueur et dossier privé où garder la copie acceptée.
    pub achat: crate::ticket::Achat,
}

/// Un niveau de pile. Le niveau du haut garde sa file et son attente dans `Etat::file`
/// et `Etat::attente` ; les niveaux d'en dessous les gardent ici.
#[derive(Debug, Clone)]
pub struct Cadre {
    /// Vide pour un niveau de rappel.
    pub fichier: String,
    pub script: Rc<Script>,
    pub pc: usize,
    pub file: VecDeque<Balise>,
    pub attente: Attente,
    /// Balise réservée d'un niveau de rappel.
    pub rappel: Option<Balise>,
}

impl Cadre {
    pub fn nouveau(fichier: String, script: Rc<Script>, pc: usize) -> Cadre {
        Cadre { fichier, script, pc, file: VecDeque::new(), attente: Attente::Aucune, rappel: None }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Attente {
    Aucune,
    /// `[wait]` : échéance absolue (ms, horloge de `e:now()`), finie quand elle est
    /// strictement dépassée et que les conditions sont remplies. `entree` : état 1 (un clic
    /// la termine), sinon état 4. `texte` : fin de l'apparition du texte (`scenario`).
    /// Avec `son` (`se=`), `fin` est la durée (`time`) à attendre **après** le signal de fin
    /// du son ; l'attente devient une échéance absolue quand ce signal arrive.
    Attendre { fin: f64, entree: bool, texte: bool, son: Option<String>, video: bool },
    /// `[@]` : clic de page (état 1).
    Clic,
    /// `[trans]` : fin de la transition ; `entree` : état 2 (un clic la finit), sinon 4.
    Transition { entree: bool },
    /// Vidéo plein écran (`[video]` sans `id`).
    Video { entree: bool },
    /// `stop` : jusqu'à un `jump`, `call` ou `return` venu d'un rappel.
    Arret,
    /// `setScriptStatus(4)` : arrêt jusqu'à `setScriptStatus(0)`.
    ArretSansEntree,
}

impl Attente {
    /// Une image d'attente, sans clic (état 4) : `[wt]`, `[trans type=0]`, rappel de touche.
    pub fn une_image(maintenant: f64) -> Attente {
        Attente::Attendre { fin: maintenant, entree: false, texte: false, son: None, video: false }
    }
}

/// Fin de partie demandée.
#[derive(Debug, Clone, PartialEq)]
pub enum Sortie {
    Quitter(String),
    Erreur(String),
}

pub struct Etat {
    pub vfs: Rc<Vfs>,
    pub config: Config,
    /// Module natif de Steam nommé par `script.ini` (`steam_dll_02`), si le jeu demande Steam.
    pub module_steam: Option<String>,
    /// Preuve d'achat acceptée au démarrage (voir `ticket.rs`).
    pub achat: Option<crate::ticket::Licence>,
    pub journal: Journal,
    pub vars: Variables,
    pub scene: Scene,
    pub pile: Vec<Cadre>,
    pub scripts: HashMap<String, Rc<Script>>,
    pub file: VecDeque<Balise>,
    pub attente: Attente,
    /// Temps écoulé depuis le lancement (ms).
    pub temps: f64,
    pub image: u64,
    pub chemins_magiques: BTreeMap<String, String>,
    pub filtre_balises: Option<Table>,
    pub filtre_evenements: Option<Function>,
    /// Événement (`onEnterFrame`…) → nom de fonction Lua.
    pub gestionnaires: BTreeMap<String, String>,
    pub entrees: Entrees,
    /// Gestionnaires d'événements système (`setoncontrolskipin`… sans « set ») ; pour les
    /// boutons de fenêtre, clé `onwindowbutton.<button>`.
    pub sur_systeme: BTreeMap<String, Vec<(String, String)>>,
    /// `setonpush` : touche → paramètres de la balise.
    pub sur_appui: BTreeMap<i64, Vec<(String, String)>>,
    /// `keyconfig` : rôle → touches.
    pub roles: BTreeMap<i64, Vec<i64>>,
    /// Saut au contrôle actif (état de l'original) : une touche du rôle 14 tenue
    /// pendant que le saut est permis ; reflété dans `s.status.controlskip`.
    pub saut_tenu: bool,
    /// Saut commandé : `[exec command="skip" mode=…]`, reflété dans
    /// `s.status.commandskip`.
    pub saut_commande: bool,
    /// Saut forcé par le moteur (relecture des balises au chargement ; l'original
    /// a l'équivalent pour son saut de débogage) : vaut même si le saut n'est pas permis.
    pub saut_force: bool,
    /// Appuis arrivés pendant qu'un niveau de rappel tournait (état 0, ou 4 le temps
    /// d'une image) : examinés dès que l'état revient à 1 ou 3, pour ne pas les perdre.
    /// Le booléen : clic du rôle 0 parmi eux.
    pub appuis_differes: (Vec<i64>, bool),
    /// Mode automatique (`automatique.rs`).
    pub auto: crate::automatique::ModeAuto,
    /// `setonsoundfinish` : piste → paramètres.
    pub sur_fin_son: BTreeMap<String, Vec<(String, String)>>,
    /// Gestionnaires d'événements de couche (`lyevent`) : (couche, type) → paramètres.
    pub evenements_couche: BTreeMap<(String, String), Vec<(String, String)>>,
    /// Autorisations (`skip allow=…`, `automode allow=…`…).
    pub autorisations: BTreeMap<String, String>,
    /// Saut effectif : `[skip allow]` et (saut commandé ou saut au
    /// contrôle), ou saut forcé. Attentes et transitions passées. Recalculé par
    /// `maj_saut` ; ne pas l'écrire directement.
    pub saut: bool,
    pub sortie: Option<Sortie>,
    pub reinitialiser: bool,
    pub hasard: u64,
    /// Instructions exécutées dans l'image (garde-fou contre les boucles sans attente).
    pub pas_image: u64,
    /// Dernier point d'exécution (pour les messages d'erreur).
    pub lieu: String,
    /// Couches de message empilées par `chgmsg`.
    pub pile_messages: Vec<String>,
    /// Couche survolée par le pointeur (événements rollover/rollout).
    pub survolee: Option<String>,
    /// Polices de l'archive (mise en page du texte).
    pub polices: stella_texte::Polices,
    /// Polices d'images `<face>_<taille>.rft` (gaiji), par chemin.
    pub polices_rft: std::collections::HashMap<String, Option<std::rc::Rc<stella_effets::rft::PoliceRft>>>,
    /// Balises à rejouer, marques de lecture, vignettes demandées (voir `sauvegarde`).
    pub sauvegarde: crate::sauvegarde::Memoire,
    /// Image de l'écran prise par `[takess]` (la scène telle qu'affichée), que `[savess]`
    /// réduit ensuite ; sans `takess`, la vignette montre l'écran du moment.
    pub instantane: Option<Box<stella_scene::Scene>>,
    /// Une attente d'état 1 vient de finir : elle est gardée pour `onClickWaitOut`, qui
    /// lit encore sa raison (`keyClickEnd` : `getScriptWaitReason`).
    pub sortie_clic: Option<Attente>,
}

pub type Partage = Rc<RefCell<Etat>>;

pub const LIMITE_PAS: u64 = 200_000;

/// Texte d'un nombre comme Lua 5.1 (`tostring`).
pub fn texte_nombre(n: f64) -> String {
    if n.fract() == 0.0 && n.abs() < 1e15 { format!("{}", n as i64) } else { format!("{n}") }
}

/// Valeur Lua → texte de paramètre.
pub fn valeur_texte(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(String::from_utf8_lossy(&s.as_bytes()).into_owned()),
        Value::Integer(i) => Some(i.to_string()),
        Value::Number(n) => Some(texte_nombre(*n)),
        Value::Boolean(b) => Some(if *b { "1" } else { "0" }.into()),
        _ => None,
    }
}

impl Etat {
    pub fn nouveau(vfs: Rc<Vfs>, config: Config, largeur: u32, hauteur: u32) -> Etat {
        Etat {
            vfs,
            config,
            module_steam: None,
            achat: None,
            journal: Default::default(),
            vars: Default::default(),
            scene: Scene::nouvelle(largeur, hauteur),
            pile: Vec::new(),
            scripts: HashMap::new(),
            file: VecDeque::new(),
            attente: Attente::Aucune,
            sortie_clic: None,
            temps: 0.0,
            image: 0,
            chemins_magiques: BTreeMap::new(),
            filtre_balises: None,
            filtre_evenements: None,
            gestionnaires: BTreeMap::new(),
            sur_systeme: BTreeMap::new(),
            entrees: Default::default(),
            sur_appui: BTreeMap::new(),
            roles: BTreeMap::new(),
            saut_tenu: false,
            saut_commande: false,
            saut_force: false,
            appuis_differes: (Vec::new(), false),
            auto: Default::default(),
            sur_fin_son: BTreeMap::new(),
            evenements_couche: BTreeMap::new(),
            autorisations: BTreeMap::new(),
            saut: false,
            sortie: None,
            reinitialiser: false,
            hasard: 0x9E37_79B9_7F4A_7C15,
            pas_image: 0,
            lieu: String::new(),
            pile_messages: Vec::new(),
            survolee: None,
            polices: Default::default(),
            polices_rft: Default::default(),
            sauvegarde: Default::default(),
            instantane: None,
        }
    }

    pub fn manque(&mut self, categorie: &str, nom: &str, circ: impl FnOnce() -> String) {
        let lieu = self.lieu.clone();
        self.journal.manque(categorie, nom, || format!("{} ({lieu})", circ()));
    }

    pub fn tracer(&mut self, ligne: impl Into<String>) {
        let l = format!("[{:>8.0} ms #{:>5}] {}", self.temps, self.image, ligne.into());
        self.journal.tracer(l);
    }

    /// Résout un chemin magique (`:bg/black` → `image/bg/black`).
    pub fn resoudre(&self, chemin: &str) -> String {
        if let Some(reste) = chemin.strip_prefix(':') {
            let (nom, suite) = reste.split_once('/').unwrap_or((reste, ""));
            if let Some(base) = self.chemins_magiques.get(nom) {
                return if suite.is_empty() { base.clone() } else { format!("{base}/{suite}") };
            }
        }
        chemin.to_string()
    }

    /// Chemin réel d'un fichier du dossier de sauvegarde, si `chemin` y mène.
    pub fn chemin_sauvegarde(&self, chemin: &str) -> Option<PathBuf> {
        let base = self.config.dossier_sauvegarde.to_string_lossy().replace('\\', "/");
        let c = chemin.replace('\\', "/");
        // Le dossier entier, suivi de « / » : « re.dat » n'est pas dans le dossier « re ».
        let reste = c.strip_prefix(base.trim_end_matches('/'))?.strip_prefix('/')?;
        if reste.is_empty() || reste.split('/').any(|m| m.is_empty() || m == "." || m == "..") {
            return None;
        }
        Some(self.config.dossier_sauvegarde.join(reste))
    }

    /// Lecture d'un fichier par le moteur : sauvegardes, sinon données du jeu.
    pub fn lire_fichier(&self, chemin: &str) -> Option<Vec<u8>> {
        let c = self.resoudre(chemin);
        if let Some(p) = self.chemin_sauvegarde(&c) {
            return std::fs::read(p).ok();
        }
        self.vfs.lire(&c).ok()
    }

    pub fn fichier_existe(&self, chemin: &str) -> bool {
        let c = self.resoudre(chemin);
        if let Some(p) = self.chemin_sauvegarde(&c) {
            return p.is_file();
        }
        self.vfs.existe(&c)
    }

    pub fn charger_script(&mut self, fichier: &str) -> Result<Rc<Script>, String> {
        let cle = stella_donnees::vfs::normaliser(fichier);
        if let Some(s) = self.scripts.get(&cle) {
            return Ok(s.clone());
        }
        let d = self.vfs.lire(fichier).map_err(|e| format!("script {fichier} : {e}"))?;
        let s = Rc::new(Script::lire(fichier, &d).map_err(|e| format!("script {fichier} : {e}"))?);
        self.scripts.insert(cle, s.clone());
        Ok(s)
    }

    /// Position d'une étiquette (sans `*`) ; la position suivant l'étiquette.
    fn position(script: &Script, etiquette: Option<&str>) -> Option<usize> {
        match etiquette {
            None | Some("") => Some(0),
            Some(e) => script.etiquettes.get(e.trim_start_matches('*')).map(|i| i + 1),
        }
    }

    /// `jump` : remplace le curseur du niveau courant (file perdue, état 0).
    pub fn sauter(&mut self, fichier: Option<&str>, etiquette: Option<&str>) -> Result<(), String> {
        let f = match fichier {
            Some(f) if !f.is_empty() => f.to_string(),
            _ => self.pile.last().map(|c| c.fichier.clone()).ok_or("jump sans script courant")?,
        };
        let s = self.charger_script(&f)?;
        let pc = Etat::position(&s, etiquette).ok_or_else(|| format!("étiquette {etiquette:?} absente de {f}"))?;
        let c = Cadre::nouveau(f, s, pc);
        match self.pile.last_mut() {
            Some(d) => *d = c,
            None => self.pile.push(c),
        }
        self.file.clear();
        self.attente = Attente::Aucune;
        Ok(())
    }

    /// Empile un niveau neuf (file vide, état 0) en gardant celui du dessous.
    fn empiler(&mut self, c: Cadre) {
        if let Some(d) = self.pile.last_mut() {
            d.file = std::mem::take(&mut self.file);
            d.attente = std::mem::replace(&mut self.attente, Attente::Aucune);
        }
        self.pile.push(c);
        self.file.clear();
        self.attente = Attente::Aucune;
    }

    /// `call` : empile un niveau.
    pub fn appeler(&mut self, fichier: Option<&str>, etiquette: Option<&str>) -> Result<(), String> {
        let f = match fichier {
            Some(f) if !f.is_empty() => f.to_string(),
            _ => self.pile.last().map(|c| c.fichier.clone()).ok_or("call sans script courant")?,
        };
        let s = self.charger_script(&f)?;
        let pc = Etat::position(&s, etiquette).ok_or_else(|| format!("étiquette {etiquette:?} absente de {f}"))?;
        self.empiler(Cadre::nouveau(f, s, pc));
        Ok(())
    }

    /// Rappel (`handler=…`) : niveau sans fichier dont le seul contenu est la balise
    /// réservée, ligne 0 (elle passe par le filtre). `image_suivante` : la balise ne part
    /// qu'à l'image suivante (rappels de touches).
    pub fn empiler_rappel(&mut self, params: &[(String, String)], image_suivante: bool) {
        let get = |k: &str| params.iter().find(|(a, _)| a == k).map(|(_, v)| v.clone());
        let Some(h) = get("handler") else { return };
        let b = Balise { nom: h, params: params.to_vec(), ligne: 0 };
        let script = Rc::new(Script { instructions: vec![Instruction::Balise(b.clone())], etiquettes: HashMap::new() });
        let f = get("function").unwrap_or_default();
        self.tracer(format!("rappel {f} : niveau {} (attente du dessous {:?})", self.pile.len() + 1, self.attente));
        let mut c = Cadre::nouveau(String::new(), script, 0);
        c.rappel = Some(b);
        self.empiler(c);
        if image_suivante {
            self.attente = Attente::une_image(self.temps);
        }
    }

    /// `return` : dépile et restaure le niveau d'en dessous ; sur le dernier niveau, quitte.
    pub fn retourner(&mut self) -> Result<(), String> {
        if self.pile.len() <= 1 {
            self.tracer("return sur le dernier niveau : fin du programme");
            self.sortie = Some(Sortie::Quitter("return sur pile vide".into()));
            return Ok(());
        }
        self.pile.pop();
        let d = self.pile.last_mut().unwrap();
        self.file = std::mem::take(&mut d.file);
        self.attente = std::mem::replace(&mut d.attente, Attente::Aucune);
        Ok(())
    }

    /// `[skip allow]` : vrai sauf `allow="0"` (permis au démarrage dans l'original).
    pub fn saut_permis(&self) -> bool {
        self.autorisations.get("skip.allow").is_none_or(|v| v.trim() != "0")
    }

    /// Recalcule le saut effectif, comme le test de l'original.
    pub fn maj_saut(&mut self) {
        self.saut = self.saut_permis() && (self.saut_commande || self.saut_tenu) || self.saut_force;
    }

    /// Saut commandé : `forcer` (balise `exec`) l'accepte même quand le saut
    /// n'est pas permis ; il ne prend alors effet qu'à la permission.
    pub fn commander_saut(&mut self, actif: bool, forcer: bool) {
        if (!actif || forcer || self.saut_permis()) && actif != self.saut_commande {
            self.saut_commande = actif;
            self.vars.poser("s.status.commandskip", if actif { "1" } else { "0" }.to_string());
        }
        self.maj_saut();
    }

    /// État du curseur courant, numéroté comme l'exécutable : 0 en cours, 1 attente de
    /// clic, 2 transition passable, 3 arrêt, 4 attente sans clic.
    pub fn statut_script(&self) -> i64 {
        match &self.attente {
            Attente::Aucune | Attente::Video { .. } => 0,
            Attente::Clic | Attente::Attendre { entree: true, .. } => 1,
            Attente::Attendre { entree: false, .. } => 4,
            Attente::Transition { entree: true } => 2,
            Attente::Transition { entree: false } => 4,
            Attente::Arret => 3,
            Attente::ArretSansEntree => 4,
        }
    }

    /// L'attente du niveau courant est-elle finie ? Le saut équivaut à un clic dans les
    /// états 1 et 2 seulement.
    pub fn attente_finie(&mut self) -> bool {
        if self.saut && matches!(self.statut_script(), 1 | 2) {
            // `[@]` dont le texte paraît encore : ce premier clic l'affiche, l'attente
            // finit à l'image suivante (voir `clic`).
            if !self.clic() && self.attente == Attente::Clic {
                return false;
            }
        }
        let maintenant = self.temps;
        // `wait se=… time=…` : le délai court à partir de la fin du son.
        if let Attente::Attendre { fin, son: Some(p), .. } = &mut self.attente
            && !self.scene.sons.contains_key(p.as_str())
        {
            *fin += maintenant;
            if let Attente::Attendre { son, .. } = &mut self.attente {
                *son = None;
            }
        }
        let fini = match &self.attente {
            Attente::Aucune => true,
            Attente::Attendre { fin, texte, son, video, .. } => {
                maintenant > *fin
                    && (!*texte || self.texte_paru())
                    && son.as_ref().map(|p| !self.scene.sons.contains_key(p)).unwrap_or(true)
                    && (!*video || self.scene.video.is_none())
            }
            Attente::Clic => false,
            Attente::Transition { .. } => self.scene.transition.is_none(),
            Attente::Video { .. } => self.saut || self.scene.video.is_none(),
            Attente::Arret | Attente::ArretSansEntree => false,
        };
        if fini {
            if self.statut_script() == 1 {
                self.sortie_clic = Some(self.attente.clone());
            }
            self.attente = Attente::Aucune;
        }
        fini
    }

    /// Tout le texte des couches de message a-t-il paru ?
    pub fn texte_paru(&self) -> bool {
        let temps = self.scene.temps;
        self.scene.messages.values().all(|m| temps >= m.fin())
    }

    fn completer_texte(&mut self) {
        let temps = self.scene.temps;
        for m in self.scene.messages.values_mut() {
            m.completer(temps);
        }
    }

    /// Un clic (rôle 0) sur le niveau courant. Renvoie vrai s'il a fini une attente d'état 1.
    pub fn clic(&mut self) -> bool {
        let avant = self.attente.clone();
        match avant.clone() {
            Attente::Clic if !self.texte_paru() => {
                // `[@]` ou `[l]` dont le texte paraît encore : le clic l'affiche en entier
                // (`s.clickskip=1`) sans finir l'attente ; seul le clic suivant avance (état 1
                // de la boucle d'origine : texte entier ? sinon, l'afficher). Vaut pour toute entrée du rôle 0 et pour le saut.
                self.completer_texte();
                self.vars.poser("s.clickskip", "1");
                self.tracer("clic sur [@] : texte affiché en entier, attente gardée");
                return false;
            }
            Attente::Clic => {
                self.attente = Attente::Aucune;
            }
            Attente::Attendre { entree: true, texte, .. } => {
                if texte && !self.texte_paru() {
                    self.completer_texte();
                    self.vars.poser("s.clickskip", "1");
                }
                self.attente = Attente::Aucune;
            }
            Attente::Transition { entree: true } => {
                // Finie par un clic : la suite attend l'image suivante.
                self.scene.finir_transition();
                self.vars.poser("s.clickskip", "1");
                self.attente = Attente::une_image(self.temps);
                return false;
            }
            Attente::Video { entree: true } => {
                self.scene.video = None;
                self.attente = Attente::Aucune;
                return false;
            }
            _ => return false,
        }
        self.sortie_clic = Some(avant);
        true
    }

    pub fn hasard(&mut self) -> u64 {
        // xorshift64*, graine fixe : le mode sans fenêtre reste reproductible.
        let mut x = self.hasard;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.hasard = x;
        x.wrapping_mul(0x2545F4914F6CDD1D) >> 33
    }
}

/// L'objet `e` (gardé dans le registre de Lua).
pub fn objet_e(lua: &Lua) -> Value {
    lua.named_registry_value::<Value>("stella_e").unwrap_or(Value::Nil)
}

/// Résout un nom de fonction à points (`fn.pop`, `steam.unlockcheck`).
pub fn fonction_lua(lua: &Lua, nom: &str) -> Option<Function> {
    let mut v = Value::Table(lua.globals());
    for morceau in nom.split('.') {
        v = match v {
            Value::Table(t) => t.get::<Value>(morceau).ok()?,
            _ => return None,
        };
    }
    match v {
        Value::Function(f) => Some(f),
        _ => None,
    }
}

/// Table Lua des paramètres d'une balise (`[1]` = nom).
pub fn table_balise(lua: &Lua, b: &Balise) -> mlua::Result<Table> {
    let t = lua.create_table()?;
    t.raw_set(1, b.nom.as_str())?;
    for (k, v) in &b.params {
        t.raw_set(k.as_str(), v.as_str())?;
    }
    Ok(t)
}

/// Balise tirée d'une table Lua (`{"lyc", id=…}`).
pub fn balise_de_table(etat: &Partage, t: &Table) -> mlua::Result<Balise> {
    let mut nom = String::new();
    let mut params = Vec::new();
    let mut positionnels: Vec<(i64, String)> = Vec::new();
    for paire in t.clone().pairs::<Value, Value>() {
        let (k, v) = paire?;
        match k {
            Value::Integer(1) => nom = valeur_texte(&v).unwrap_or_default(),
            Value::Number(n) if n == 1.0 => nom = valeur_texte(&v).unwrap_or_default(),
            Value::Integer(i) => {
                if let Some(s) = valeur_texte(&v) {
                    positionnels.push((i, s));
                }
            }
            Value::Number(n) => {
                if let Some(s) = valeur_texte(&v) {
                    positionnels.push((n as i64, s));
                }
            }
            Value::String(s) => {
                let k = String::from_utf8_lossy(&s.as_bytes()).into_owned();
                match valeur_texte(&v) {
                    Some(val) => params.push((k, val)),
                    None => {
                        let ty = v.type_name();
                        let n = nom.clone();
                        etat.borrow_mut().manque("paramètre", &format!("{k}:{ty}"), || format!("balise {n}"));
                    }
                }
            }
            _ => {}
        }
    }
    positionnels.sort();
    for (rang, (_, v)) in positionnels.into_iter().enumerate() {
        params.push((rang.to_string(), v));
    }
    params.sort();
    Ok(Balise { nom, params, ligne: 0 })
}

/// D'où vient une balise exécutée.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Origine {
    Script,
    File,
    Lua,
}

/// Exécute une instruction du script courant (déjà avancée).
fn executer_instruction(lua: &Lua, etat: &Partage, ins: Instruction) -> Result<(), String> {
    match ins {
        Instruction::Etiquette(_) => Ok(()),
        Instruction::Lua { code, ligne } => {
            let nom = format!("{}:{ligne}", etat.borrow().lieu);
            if let Err(e) = lua.load(&code).set_name(nom).exec() {
                erreur_lua(etat, "bloc [lua]", &e);
            }
            Ok(())
        }
        Instruction::Texte { texte, ligne } => {
            let b = Balise { nom: "print".into(), params: vec![("data".into(), texte)], ligne };
            crate::natives::executer(lua, etat, &b, Origine::Script)
        }
        Instruction::Balise(mut b) => {
            // Valeurs « $… » calculées avant tout (variable seule ou expression,
            // `variables::substituer`) ; une expression illisible donne une chaîne vide.
            {
                let mut e = etat.borrow_mut();
                let mut erreurs = Vec::new();
                for (_, v) in b.params.iter_mut() {
                    if v.starts_with('$') {
                        let r = {
                            let vars = &e.vars;
                            crate::variables::substituer(v, &|n| vars.lire(n).unwrap_or("0").to_string())
                        };
                        *v = r.unwrap_or_else(|err| {
                            erreurs.push((v.clone(), err));
                            String::new()
                        });
                    }
                }
                for (v, err) in erreurs {
                    e.manque("expression", &v, || err);
                }
            }
            if matches!(b.nom.as_str(), "if" | "elseif" | "elsif" | "else" | "/if" | "endif") {
                return condition(etat, &b);
            }
            // Filtre Lua.
            let filtre = etat.borrow().filtre_balises.clone();
            if let Some(f) = filtre
                && let Ok(Value::Function(fun)) = f.get::<Value>(b.nom.as_str())
            {
                let p = table_balise(lua, &b).map_err(|e| e.to_string())?;
                match fun.call::<Value>((objet_e(lua), p)) {
                    Ok(r) => {
                        let traite = match r {
                            Value::Integer(i) => i != 0,
                            Value::Number(n) => n != 0.0,
                            Value::Boolean(v) => v,
                            _ => false,
                        };
                        if traite {
                            return Ok(());
                        }
                    }
                    Err(e) => {
                        erreur_lua(etat, &format!("tags.{}", b.nom), &e);
                        return Ok(());
                    }
                }
            }
            crate::natives::executer(lua, etat, &b, Origine::Script)
        }
    }
}

/// `[if]`, `[elseif]`, `[else]`, `[/if]` dans un script à balises.
fn condition(etat: &Partage, b: &Balise) -> Result<(), String> {
    let mut e = etat.borrow_mut();
    match b.nom.as_str() {
        "if" => {
            let ex = b.param("estimate").or(b.param("exp")).or(b.param("cond")).unwrap_or("0").to_string();
            let v = {
                let vars = &e.vars;
                crate::variables::evaluer_vrai(&ex, &|n| vars.lire(n).unwrap_or("0").to_string())
            };
            let v = v.unwrap_or_else(|err| {
                e.manque("expression", &ex, || err);
                false
            });
            if !v {
                sauter_branche(&mut e, true);
            }
        }
        // Atteindre « else » ou « elseif » en exécutant une branche : aller au « /if ».
        "elseif" | "elsif" | "else" => sauter_branche(&mut e, false),
        _ => {}
    }
    Ok(())
}

/// Avance jusqu'à la branche suivante (`chercher_branche`) ou jusqu'après `/if`.
fn sauter_branche(e: &mut Etat, chercher_branche: bool) {
    let Some(c) = e.pile.last() else { return };
    let script = c.script.clone();
    let mut pc = c.pc;
    let mut profondeur = 0;
    while pc < script.instructions.len() {
        let ins = &script.instructions[pc];
        pc += 1;
        if let Instruction::Balise(b) = ins {
            match b.nom.as_str() {
                "if" => profondeur += 1,
                "/if" | "endif" => {
                    if profondeur == 0 {
                        break;
                    }
                    profondeur -= 1;
                }
                "else" if profondeur == 0 && chercher_branche => break,
                "elseif" | "elsif" if profondeur == 0 && chercher_branche => {
                    let ex = b.param("estimate").or(b.param("exp")).unwrap_or("0").to_string();
                    let vars = &e.vars;
                    if crate::variables::evaluer_vrai(&ex, &|n| vars.lire(n).unwrap_or("0").to_string()).unwrap_or(false) {
                        break;
                    }
                }
                _ => {}
            }
        }
    }
    if let Some(c) = e.pile.last_mut() {
        c.pc = pc;
    }
}

pub fn erreur_lua(etat: &Partage, ou: &str, e: &mlua::Error) {
    let mut et = etat.borrow_mut();
    let t = e.to_string();
    let premiere = t.lines().next().unwrap_or("").to_string();
    et.tracer(format!("ERREUR Lua dans {ou} : {t}"));
    et.journal.manque("erreur-lua", &premiere, || ou.to_string());
}

/// Appelle une fonction Lua par son nom avec `(e, p)`.
pub fn appeler_lua(lua: &Lua, etat: &Partage, nom: &str, p: Option<Table>) {
    let Some(f) = fonction_lua(lua, nom) else {
        etat.borrow_mut().manque("fonction-lua", nom, || "fonction absente".into());
        return;
    };
    let e = objet_e(lua);
    let p = match p {
        Some(t) => Value::Table(t),
        None => lua.create_table().map(Value::Table).unwrap_or(Value::Nil),
    };
    if let Err(err) = f.call::<Value>((e, p)) {
        erreur_lua(etat, nom, &err);
    }
}

/// `onClickWaitOut` après la fin d'une attente d'état 1, sa raison encore lisible.
pub fn sortie_clic(lua: &Lua, etat: &Partage) {
    let Some(a) = etat.borrow_mut().sortie_clic.take() else { return };
    etat.borrow_mut().attente = a.clone();
    crate::natives::gestionnaire(lua, etat, "onClickWaitOut");
    let mut e = etat.borrow_mut();
    if e.attente == a {
        e.attente = Attente::Aucune;
    }
}

/// Fait avancer le script jusqu'à la prochaine attente.
///
/// En saut, une attente entrée pendant cette image n'est pas examinée avant l'image
/// suivante : l'original rend la main dès que l'exécution des balises
/// (état 0) entre dans une attente, sauf en saut de débogage ; il passe donc au
/// plus une attente par image pendant un saut, tenu ou commandé.
pub fn executer_script(lua: &Lua, etat: &Partage) -> Result<(), String> {
    let mut execute = false;
    loop {
        {
            let mut e = etat.borrow_mut();
            if e.sortie.is_some() || e.reinitialiser {
                return Ok(());
            }
            if execute && e.saut && !e.saut_force && e.attente != Attente::Aucune {
                return Ok(());
            }
            e.pas_image += 1;
            if e.pas_image > LIMITE_PAS {
                let lieu = e.lieu.clone();
                e.manque("boucle", "pas", || format!("plus de {LIMITE_PAS} instructions sans attente vers {lieu}"));
                return Ok(());
            }
            let fini = e.attente_finie();
            drop(e);
            sortie_clic(lua, etat);
            if !fini {
                return Ok(());
            }
        }
        let suivante = etat.borrow_mut().file.pop_front();
        if let Some(b) = suivante {
            execute = true;
            crate::natives::executer(lua, etat, &b, Origine::File)?;
            continue;
        }
        let ins = {
            let mut e = etat.borrow_mut();
            let Some(c) = e.pile.last_mut() else {
                e.attente = Attente::Arret;
                return Ok(());
            };
            if c.pc >= c.script.instructions.len() {
                let f = c.fichier.clone();
                if f.is_empty() {
                    // Fin d'un niveau de rappel : `return` implicite.
                    e.retourner()?;
                    continue;
                }
                if e.pile.len() <= 1 {
                    e.manque("script", "fin de fichier", || format!("fin de {f} au dernier niveau : fin du programme"));
                    e.sortie = Some(Sortie::Quitter(format!("fin de {f}")));
                    return Ok(());
                }
                e.manque("script", "fin de fichier", || format!("fin de {f} atteinte sans return ni stop"));
                e.attente = Attente::Arret;
                return Ok(());
            }
            let i = c.script.instructions[c.pc].clone();
            let ligne = match &i {
                Instruction::Balise(b) => b.ligne,
                Instruction::Lua { ligne, .. } | Instruction::Texte { ligne, .. } => *ligne,
                _ => 0,
            };
            c.pc += 1;
            e.lieu = format!("{}:{ligne}", e.pile.last().unwrap().fichier);
            i
        };
        execute = true;
        executer_instruction(lua, etat, ins)?;
    }
}
