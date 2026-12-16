//! Hôte des scripts d'Artemis réécrit en Rust : Lua 5.1 embarqué (`mlua`), objet
//! `e`, variables, balises natives, pile de scripts, file de balises et boucle par image.
//! Les scripts Lua d'origine du jeu tournent tels quels, lus dans le dossier du joueur.
//!
//! L'état de scène ([`stella_scene::Scene`]) ne dépend d'aucun affichage : le rendu le lit.

pub mod entrees;
pub mod journal;
pub mod medias;
pub mod moteur;
pub mod natives;
pub mod objet_e;
pub mod pluto;
pub mod sauvegarde;
pub mod sons;
pub mod texte;
pub mod steam;
pub mod systeme;
pub mod ticket;
pub mod variables;
#[cfg(test)]
mod essais_boucle;
pub mod atteinte;
pub mod automatique;

pub use moteur::{Attente, Config, Etat, Partage, Sortie};

use mlua::{Lua, Value};
use moteur::{Cadre, executer_script, fonction_lua, objet_e};
use std::cell::RefCell;
use std::rc::Rc;
use stella_donnees::{Vfs, ini};
use stella_scene::{Evenement, Scene};

pub struct Moteur {
    pub lua: Lua,
    pub etat: Partage,
    pub script_depart: String,
}

impl Moteur {
    /// Ouvre le jeu du joueur, contrôle ses fichiers d'origine et la preuve d'achat, et
    /// prépare Lua.
    pub fn nouveau(config: Config) -> Result<Moteur, String> {
        let mut vfs = Vfs::ouvrir(&config.dossier_jeu).map_err(|e| format!("dossier du jeu : {e}"))?;
        vfs.monter_sauvegardes(&config.dossier_sauvegarde);
        let vfs = Rc::new(vfs);
        if vfs.nombre() == 0 {
            return Err("aucune archive .pfs dans le dossier du jeu".into());
        }
        // Steam : fichiers d'origine et preuve d'achat (voir steam.rs et ticket.rs).
        let script_ini = steam::script_ini_steam(&vfs);
        let mut achat = None;
        if let Some(ini) = &script_ini {
            steam::verifier_fichiers(&vfs, ini)?;
            let app = steam::app_id(ini).ok_or("steam_appid absent de script.ini")?;
            let l = ticket::controler(&config.achat, app).map_err(|r| r.message())?;
            eprintln!("preuve d'achat acceptée (AppID {}, {} licence(s))", l.app_id, l.licences);
            achat = Some(l);
        }
        let ini_texte = String::from_utf8_lossy(&vfs.lire("system.ini").map_err(|e| e.to_string())?).into_owned();
        let systeme = ini::Systeme::depuis(&ini::Ini::lire(&ini_texte), &config.section_ini)
            .ok_or_else(|| format!("section [{}] absente ou incomplète dans system.ini", config.section_ini))?;
        std::fs::create_dir_all(&config.dossier_sauvegarde).map_err(|e| format!("dossier de sauvegarde : {e}"))?;
        let mut etat = Etat::nouveau(vfs, config, systeme.largeur, systeme.hauteur);
        etat.module_steam = script_ini.as_ref().and_then(steam::module);
        etat.achat = achat;
        systeme::variables_initiales(&mut etat);
        sauvegarde::lire_globales(&mut etat)?;
        let etat = Rc::new(RefCell::new(etat));
        let lua = Lua::new();
        let e = objet_e::installer(&lua, &etat).map_err(|e| e.to_string())?;
        lua.set_named_registry_value("stella_e", e).map_err(|e| e.to_string())?;
        let m = Moteur { lua, etat, script_depart: systeme.script_depart };
        m.demarrer_script()?;
        Ok(m)
    }

    fn demarrer_script(&self) -> Result<(), String> {
        let mut e = self.etat.borrow_mut();
        let s = e.charger_script(&self.script_depart)?;
        e.pile = vec![Cadre::nouveau(self.script_depart.clone(), s, 0)];
        e.attente = Attente::Aucune;
        e.file.clear();
        Ok(())
    }

    /// `reset` : on repart du script de départ ; l'état Lua est gardé (les scripts s'y
    /// attendent : `auth_entication`, `flag_fullscreen`), l'écran et les sons sont vidés.
    fn reinitialiser(&self) -> Result<(), String> {
        {
            let mut e = self.etat.borrow_mut();
            e.reinitialiser = false;
            let (l, h) = (e.scene.largeur, e.scene.hauteur);
            // Les shaders chargés par lyshader restent (le Lua, gardé, ne les recharge pas).
            let shaders = std::mem::take(&mut e.scene.shaders);
            e.scene = Scene::nouvelle(l, h);
            e.scene.shaders = shaders;
            e.sur_appui.clear();
            e.evenements_couche.clear();
            e.sur_fin_son.clear();
            e.pile_messages.clear();
            e.sauvegarde.enregistreur = Default::default();
            e.saut_commande = false;
            e.saut_force = false;
            e.maj_saut();
            crate::automatique::basculer(&mut e, false, false);
            e.auto = Default::default();
            e.tracer("--- reset ---");
        }
        self.demarrer_script()
    }

    pub fn sortie(&self) -> Option<Sortie> {
        self.etat.borrow().sortie.clone()
    }

    /// Simule un clic (bouton gauche) à la position donnée, pour l'image suivante.
    pub fn cliquer(&self, x: f64, y: f64) {
        let mut e = self.etat.borrow_mut();
        e.entrees.souris = (x, y);
        // Une image de survol (rollover) avant l'appui, comme une vraie souris.
        e.entrees.appuyer_apres(1, 1);
    }

    /// Simule l'appui d'une touche (code Windows) pour l'image suivante.
    pub fn appuyer(&self, touche: i64) {
        self.etat.borrow_mut().entrees.appuyer(touche);
    }

    /// Une image de `dt` millisecondes.
    pub fn image(&self, dt: f64) -> Result<(), String> {
        if self.etat.borrow().reinitialiser {
            self.reinitialiser()?;
        }
        let evenements = {
            let mut e = self.etat.borrow_mut();
            e.image += 1;
            e.temps += dt;
            e.pas_image = 0;
            e.entrees.nouvelle_image();
            let pas = if e.saut { 1e9 } else { dt };
            e.scene.avancer(pas)
        };
        for ev in evenements {
            self.evenement_scene(ev);
        }
        natives::gestionnaire(&self.lua, &self.etat, "onEnterFrame");
        // Mode automatique arrêté par une touche : l'original n'en fait pas plus de l'image.
        let arrete = automatique::arret_par_entree(&mut self.etat.borrow_mut());
        if !arrete {
            self.appuis();
            self.mode_automatique();
        }
        self.evenements_auto();
        executer_script(&self.lua, &self.etat)?;
        Ok(())
    }

    fn evenement_scene(&self, ev: Evenement) {
        match ev {
            Evenement::FinTween { fin, .. } => self.gestionnaire_balise(&fin, false),
            Evenement::FinSon(piste) => {
                let id = piste.strip_prefix("se.").unwrap_or(&piste).to_string();
                let p = self.etat.borrow_mut().sur_fin_son.remove(&id);
                if let Some(p) = p {
                    self.gestionnaire_balise(&p, false);
                }
            }
            Evenement::FinTransition | Evenement::FinVideo(_) => {}
        }
    }

    /// Mode automatique dans l'attente `[@]` : avance comme un clic à l'échéance. Hors de
    /// cette attente, l'échéance est effacée (l'original l'efface à chaque avance). Un
    /// niveau de rappel (gestionnaire `calllua`, que l'original exécute sans quitter son
    /// état d'attente) ne touche pas au compte.
    fn mode_automatique(&self) {
        let avance = {
            let mut e = self.etat.borrow_mut();
            if e.pile.last().is_some_and(|c| c.fichier.is_empty()) {
                false
            } else if matches!(e.attente, moteur::Attente::Clic) {
                automatique::avance(&mut e)
            } else {
                e.auto.echeance = None;
                false
            }
        };
        if avance && self.etat.borrow_mut().clic() {
            moteur::sortie_clic(&self.lua, &self.etat);
        }
    }

    /// Événements `onautomodein` / `onautomodeout` en attente.
    fn evenements_auto(&self) {
        let ev = std::mem::take(&mut self.etat.borrow_mut().auto.evenements);
        for cle in ev {
            self.evenement_systeme(cle);
        }
    }

    /// Paramètres d'une balise munie de `handler=…` : ouvre un niveau de rappel.
    fn gestionnaire_balise(&self, p: &[(String, String)], touche: bool) {
        let mut e = self.etat.borrow_mut();
        match p.iter().find(|(a, _)| a == "handler").map(|(_, v)| v.as_str()) {
            Some("calllua") => e.empiler_rappel(p, touche),
            Some(h) => {
                let h = h.to_string();
                e.manque("handler", &h, || format!("{p:?}"));
            }
            None => {}
        }
    }

    /// Événement système : filtre d'abord (`eventFilter`), puis le gestionnaire si le filtre
    /// rend 0. Faux si aucun gestionnaire n'est enregistré.
    fn evenement_systeme(&self, cle: &str) -> bool {
        let Some(p) = self.etat.borrow().sur_systeme.get(cle).cloned() else { return false };
        let nom = format!("set{}", cle.split('.').next().unwrap_or(cle));
        let r = self.filtrer(&nom, &p);
        self.etat.borrow_mut().tracer(format!("{nom} → filtre {r}"));
        if r == 0 {
            if p.iter().any(|(a, _)| a == "handler") {
                self.gestionnaire_balise(&p, false);
            } else {
                // `label="last"` (saut à une étiquette ?) : sens non établi.
                self.etat.borrow_mut().manque("événement", &nom, || format!("gestionnaire sans handler {p:?}"));
            }
        }
        true
    }

    /// Saut tenu : rôle 14 de `keyconfig` (le jeu y met `17,117,140,261` : Ctrl, F6, trois
    /// doigts sur l'écran, et un bouton de manette ; `keys=""` le coupe). Sans déclaration du
    /// rôle, Ctrl seul. `s.status.controlskip` vaut 1 tant qu'une de ses touches est tenue ;
    /// `setoncontrolskipin` quand la première est prise, `setoncontrolskipout` quand la
    /// dernière est lâchée (ou que le rôle est coupé).
    ///
    /// Comme l'original, à chaque image après
    /// `onEnterFrame` : le saut au contrôle suit la touche tenue (remplacements de
    /// `overrideKey` compris : le jeu y coupe Ctrl quand le réglage l'interdit) mais ne
    /// s'engage que si le saut est permis (`[skip allow]`). Il fait passer le texte, lu ou
    /// non : l'original ne l'arrête pas sur un texte non lu (seul le saut commandé s'y
    /// arrête, et le jeu le lance toujours avec `unread="1"`) ; le réglage « Read Lines
    /// Only » du jeu ne vaut que pour son bouton SKIP.
    fn saut_par_ctrl(&self) {
        let (avant, maintenant) = {
            let e = self.etat.borrow();
            let touches = e.roles.get(&14).cloned().unwrap_or_else(|| vec![17]);
            let tenue = touches.iter().any(|&k| e.entrees.tenue(k));
            (e.saut_tenu, tenue && e.saut_permis())
        };
        if avant != maintenant {
            {
                let mut e = self.etat.borrow_mut();
                e.saut_tenu = maintenant;
                e.vars.poser("s.status.controlskip", if maintenant { "1" } else { "0" }.to_string());
                e.maj_saut();
                e.tracer(format!("saut au contrôle {}", if maintenant { "pris" } else { "lâché" }));
            }
            self.evenement_systeme(if maintenant { "oncontrolskipin" } else { "oncontrolskipout" });
        } else {
            self.etat.borrow_mut().maj_saut();
        }
    }

    /// À appeler par le lecteur quand le décodage de la vidéo plein écran `fichier` échoue en
    /// route : le script continue comme si elle était finie, et le journal le dit. Sans
    /// effet si cette vidéo n'est plus celle qui joue. Vrai si elle a été arrêtée.
    pub fn video_illisible(&self, fichier: &str, raison: &str) -> bool {
        let mut e = self.etat.borrow_mut();
        if e.scene.video.as_ref().is_none_or(|v| v.fichier != fichier) {
            return false;
        }
        e.scene.video = None;
        e.manque("vidéo", fichier, || format!("décodage interrompu : {raison}"));
        e.tracer(format!("vidéo {fichier} illisible en cours de lecture ({raison}) : passée"));
        true
    }

    /// À appeler par le lecteur quand la vidéo plein écran `fichier` montre sa première image
    /// (fenêtre : le décodeur n'est pas attendu) : son horloge part de maintenant, pour que
    /// l'attente du décodeur ne raccourcisse pas le film. Vrai si c'est bien elle qui joue.
    pub fn video_demarree(&self, fichier: &str) -> bool {
        let mut e = self.etat.borrow_mut();
        let t = e.scene.temps;
        let Some(v) = e.scene.video.as_mut().filter(|v| v.fichier == fichier) else { return false };
        let attente = t - v.debut;
        v.debut = t;
        e.tracer(format!("vidéo {fichier} : première image après {attente:.0} ms d'attente du décodeur"));
        true
    }

    /// Bouton de la fenêtre (0 : fermeture ; 1, 2 : autres boutons du cadre Windows), pour
    /// la boucle de fenêtre. Vrai si le jeu l'a pris en charge ; sinon la fenêtre agit seule.
    pub fn bouton_fenetre(&self, bouton: u8) -> bool {
        self.evenement_systeme(&format!("onwindowbutton.{bouton}"))
    }

    /// Filtre d'événements Lua (`e:setEventFilter`) : 0 = le moteur traite.
    fn filtrer(&self, nom: &str, p: &[(String, String)]) -> i64 {
        let f = self.etat.borrow().filtre_evenements.clone();
        let Some(f) = f else { return 0 };
        let t = match self.lua.create_table() {
            Ok(t) => t,
            Err(_) => return 0,
        };
        for (k, v) in p {
            let _ = t.set(k.as_str(), v.as_str());
        }
        match f.call::<Value>((objet_e(&self.lua), nom, t)) {
            Ok(Value::Integer(i)) => i,
            Ok(Value::Number(n)) => n as i64,
            Ok(_) => 0,
            Err(err) => {
                moteur::erreur_lua(&self.etat, "eventFilter", &err);
                0
            }
        }
    }

    /// Couches cliquables (`lyevent click` actif, visibles) : (id, x, y, largeur, hauteur,
    /// paramètres), dans l'ordre d'affichage.
    pub fn couches_cliquables(&self) -> Vec<(String, [f64; 4], Vec<(String, String)>)> {
        let e = self.etat.borrow();
        let mut v = Vec::new();
        for id in e.scene.ordre() {
            let Some(p) = e.evenements_couche.get(&(id.clone(), "click".to_string())) else { continue };
            if p.iter().any(|(k, val)| k == "@actif" && val == "0") {
                continue;
            }
            if let Some(r) = self.rectangle(&e, id) {
                v.push((id.clone(), r, p.clone()));
            }
        }
        v
    }

    /// Couche cliquable sous le pointeur : test d'atteinte de l'original (`atteinte.rs` :
    /// transformation complète, découpe, alpha et `clickablethreshold`). L'original fait
    /// tester chaque couche pour elle-même ; ici la plus haute atteinte l'emporte (un seul
    /// rappel par image).
    fn couche_cliquee(&self) -> Option<Vec<(String, String)>> {
        let (x, y) = self.etat.borrow().entrees.souris;
        let ids = self.couches_cliquables();
        let e = self.etat.borrow();
        ids.into_iter()
            .filter(|(id, _, _)| atteinte::atteinte(&e, id, x, y))
            .last()
            .map(|(_, _, p)| p.into_iter().filter(|(k, _)| !k.starts_with('@')).collect())
    }

    /// Couche cliquable que le test d'atteinte retient au point (`x`, `y`) (pilotes, essais).
    pub fn couche_au_point(&self, x: f64, y: f64) -> Option<String> {
        let ids = self.couches_cliquables();
        let e = self.etat.borrow();
        ids.into_iter().filter(|(id, _, _)| atteinte::atteinte(&e, id, x, y)).last().map(|(id, _, _)| id)
    }

    /// Survol : `rollout` de l'ancienne couche, `rollover` de la nouvelle.
    fn survol(&self) {
        let (x, y) = self.etat.borrow().entrees.souris;
        let dessous = {
            let e = self.etat.borrow();
            let mut trouve: Option<String> = None;
            for id in e.scene.ordre() {
                let a_evt = ["rollover", "rollout"].iter().any(|t| {
                    e.evenements_couche
                        .get(&(id.clone(), t.to_string()))
                        .is_some_and(|p| !p.iter().any(|(k, v)| k == "@actif" && v == "0"))
                });
                if !a_evt {
                    continue;
                }
                if atteinte::atteinte(&e, id, x, y) {
                    trouve = Some(id.clone());
                }
            }
            trouve
        };
        let avant = self.etat.borrow().survolee.clone();
        if avant == dessous {
            return;
        }
        self.etat.borrow_mut().survolee = dessous.clone();
        for (id, ty) in [(avant, "rollout"), (dessous, "rollover")] {
            let Some(id) = id else { continue };
            let p = self.etat.borrow().evenements_couche.get(&(id, ty.to_string())).cloned();
            if let Some(p) = p {
                let p: Vec<(String, String)> = p.into_iter().filter(|(k, _)| !k.starts_with('@')).collect();
                if self.filtrer("lyevent", &p) == 0 {
                    self.gestionnaire_balise(&p, false);
                }
            }
        }
    }

    /// Rectangle absolu d'une couche visible (positions des ancêtres cumulées).
    fn rectangle(&self, e: &Etat, id: &str) -> Option<[f64; 4]> {
        let (mut ax, mut ay) = (0.0, 0.0);
        let mut morceaux = String::new();
        for m in id.split('.') {
            if !morceaux.is_empty() {
                morceaux.push('.');
            }
            morceaux.push_str(m);
            if let Some(c) = e.scene.couches.get(&morceaux) {
                if !c.visible() {
                    return None;
                }
                ax += c.nombre_ou("left", 0.0);
                ay += c.nombre_ou("top", 0.0);
            }
        }
        let (w, h) = medias::taille_couche(&e.vfs, e.scene.couches.get(id)?);
        Some([ax, ay, w, h])
    }

    /// Appuis de l'image. Les rappels de touches (`setonpush`, `lyevent click`) ne partent
    /// que si le niveau courant est dans l'état 1 ou 3, un appui par image ; le niveau de
    /// `setonpush` est empilé d'abord (sa fonction part à l'image suivante), celui du clic
    /// de couche par-dessus (il s'exécute avant : `btn_clickex` note le bouton,
    /// `setonpush_calllua` l'exécute).
    ///
    /// Un rappel de couche (`rollout` du survol, par exemple) empile son niveau aussitôt,
    /// comme l'original ; un appui qui arrive pendant que ce niveau tourne
    /// n'est pas examiné (l'original ne regarde les touches qu'en états 1 et 3) mais il est
    /// gardé, puis traité dès que l'état revient à 1 ou 3 : aucune entrée ne se perd parce
    /// qu'un gestionnaire tourne.
    fn appuis(&self) {
        self.survol();
        self.saut_par_ctrl();
        let mut appuis = self.etat.borrow().entrees.appuis();
        let statut = self.etat.borrow().statut_script();
        // Clic : une touche du rôle 0 (keyconfig) tout juste appuyée.
        let mut clic = {
            let e = self.etat.borrow();
            e.roles.get(&0).map(|ks| ks.iter().any(|&k| e.entrees.appui(k))).unwrap_or(false)
        };
        // Film passable (`video skip=2`) : les touches du rôle 1 le passent. Le script les
        // pose juste avant le film (`keyconfig role=1`, touches MOVIESKIP ou CANCEL : clic
        // droit, Échap…) et les retire après ; il fait de même pour les vidéos du démarrage.
        // Elles finissent l'attente comme un clic.
        clic |= {
            let e = self.etat.borrow();
            matches!(e.attente, moteur::Attente::Video { entree: true })
                && e.roles.get(&1).is_some_and(|ks| ks.iter().any(|&k| e.entrees.appui(k)))
        };
        {
            let mut e = self.etat.borrow_mut();
            let rappel = e.pile.last().is_some_and(|c| c.fichier.is_empty());
            if rappel && !matches!(statut, 1 | 3) {
                if !appuis.is_empty() || clic {
                    e.tracer(format!("appuis {appuis:?} gardés pendant un rappel"));
                }
                let d = &mut e.appuis_differes;
                for k in appuis {
                    if !d.0.contains(&k) {
                        d.0.push(k);
                    }
                }
                d.1 |= clic;
                return;
            }
            let (garde, clic_garde) = std::mem::take(&mut e.appuis_differes);
            if matches!(statut, 1 | 3) {
                for k in garde {
                    if !appuis.contains(&k) {
                        appuis.push(k);
                    }
                }
                clic |= clic_garde;
            }
        }
        if clic {
            self.etat.borrow_mut().clic();
            moteur::sortie_clic(&self.lua, &self.etat);
        }
        if !matches!(statut, 1 | 3) {
            return;
        }
        for k in appuis {
            // Filtres dans l'ordre du jeu : clic de couche, puis touche.
            let mut couche = if k == 1 { self.couche_cliquee() } else { None };
            if let Some(p) = &couche {
                let r = self.filtrer("lyevent", p);
                let f = p.iter().find(|(k, _)| k == "function").map(|(_, v)| v.clone()).unwrap_or_default();
                self.etat.borrow_mut().tracer(format!("lyevent click → filtre {r}, {f}"));
                if r != 0 {
                    couche = None;
                }
            }
            let mut touche = self.etat.borrow().sur_appui.get(&k).cloned();
            if let Some(p) = touche.as_mut() {
                if !p.iter().any(|(a, _)| a == "key") {
                    p.push(("key".into(), k.to_string()));
                }
                let r = self.filtrer("setonpush", p);
                self.etat.borrow_mut().tracer(format!("setonpush {k} → filtre {r}"));
                if r != 0 {
                    touche = None;
                }
            }
            if let Some(p) = &touche {
                self.gestionnaire_balise(p, true);
            }
            if let Some(p) = &couche {
                self.gestionnaire_balise(p, false);
            }
            if touche.is_some() || couche.is_some() {
                break;
            }
        }
    }

    /// La fonction Lua `nom` existe-t-elle ?
    pub fn fonction_existe(&self, nom: &str) -> bool {
        fonction_lua(&self.lua, nom).is_some()
    }

    /// Bloc du script en cours (`scr.ip.block`), vide hors d'un script de scène.
    pub fn bloc_courant(&self) -> String {
        self.lua
            .load("return scr and scr.ip and type(scr.ip.block) == 'string' and scr.ip.block or ''")
            .eval::<String>()
            .unwrap_or_default()
    }

    /// Images que le bloc en cours et les `blocs` suivants (`linknext`) nomment par
    /// `file`/`face` et `path` (`:fg/`, `:ev/`…), résolues comme les balises d'image et
    /// présentes dans l'archive : de quoi les décoder à l'avance. Lecture seule de `ast`.
    pub fn images_a_venir(&self, blocs: usize) -> Vec<String> {
        const LUA: &str = r#"
            local n, r, vus = ..., {}, {}
            local b = scr and scr.ip and scr.ip.block
            local i = 0
            while type(ast) == "table" and type(b) == "string" and type(ast[b]) == "table" and i <= n do
                for _, t in ipairs(ast[b]) do
                    if type(t) == "table" and type(t.path) == "string" then
                        for _, k in ipairs({ "file", "face" }) do
                            local f = t[k]
                            if type(f) == "string" and f ~= "" and not vus[t.path .. f] then
                                vus[t.path .. f] = true
                                r[#r + 1] = t.path .. f
                            end
                        end
                    end
                end
                b = ast[b].linknext
                i = i + 1
            end
            return r
        "#;
        let noms: Vec<String> = self.lua.load(LUA).call(blocs).unwrap_or_default();
        let e = self.etat.borrow();
        noms.iter().map(|n| natives::image(&e, n)).filter(|c| !c.is_empty()).collect()
    }

    /// Valeur d'une expression Lua (outils d'essai : `scr.ip.file`, `game.os`…).
    pub fn evaluer(&self, expr: &str) -> String {
        match self.lua.load(format!("return {expr}")).eval::<Value>() {
            Ok(v) => moteur::valeur_texte(&v).unwrap_or_else(|| v.type_name().to_string()),
            Err(e) => format!("<erreur {e}>"),
        }
    }
}
