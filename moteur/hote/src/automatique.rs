//! Mode automatique, comme l'exécutable d'origine (Rev.3137) :
//!
//! - balise `automode` : chaque attribut n'est lu que s'il est donné ;
//!   `stopbyclick` et `stopbystop` valent vrai sauf « 0 » exactement ; `syncse` est une
//!   liste d'`id` de canaux de son séparés par des virgules (vide : aucune) ; `layer` :
//!   couche d'icône montrée pendant le mode ; `allow` (lu même absent) : « 0 » arrête le
//!   mode et l'interdit, toute autre valeur l'autorise ;
//! - bascule : n'a lieu que si l'état change et que
//!   (arrêt, ou `force`, ou mode autorisé). Marche : icône visible, `s.status.automode`=1,
//!   événement `onautomodein`. Arrêt : icône cachée, `s.status.automode`=0, échéance
//!   effacée (si aucune autre attente n'est en cours), événement `onautomodeout` ;
//! - `exec command=automode` : sans `mode`, mise en marche non forcée
//!   (il faut `allow`) ; avec `mode`, bascule forcée vers `mode` ≠ « 0 » ;
//! - à chaque image, dans l'attente de clic `[@]` (état 1) : si le mode
//!   est en marche, le texte entièrement paru et aucune échéance posée, l'échéance devient
//!   maintenant + `s.automodewait` (ms ; 1000 à l'initialisation du moteur). Quand
//!   l'échéance est strictement dépassée : si un canal de `syncse` joue encore (jusqu'au
//!   signal de fin du son, au multiple de `buffer` : voir `sons.rs`), on attend ; sinon on
//!   avance comme un clic. L'avance efface l'échéance (état 0) ;
//! - arrêt par les entrées : touches du rôle 10 si `stopbyclick`, sinon du rôle 11
//!   (`keyconfig`), vu en tête de chaque image ; par `[stop]` si `stopbystop` ;
//!   par la réinitialisation du moteur. Le saut n'arrête pas le mode
//!   (les scripts s'en chargent) ; une vidéo ou une autre attente que `[@]` suspend
//!   simplement le compte.
//!
//! Stella pose `stopbyclick` et vide les rôles 10 et 11 : c'est son Lua (clic, menu, fin
//! de scène) qui arrête le mode par `exec command=automode mode=0`.

use crate::moteur::Etat;
use stella_donnees::Balise;

#[derive(Debug, Clone)]
pub struct ModeAuto {
    /// `allow`.
    pub permis: bool,
    /// En marche.
    pub actif: bool,
    /// `stopbyclick`, `stopbystop`.
    pub arret_clic: bool,
    pub arret_stop: bool,
    /// `syncse` : `id` des canaux de son attendus.
    pub syncse: Vec<String>,
    /// `layer` : couche d'icône.
    pub couche: Option<String>,
    /// Échéance (ms, horloge de l'hôte) ; `None` : pas posée .
    pub echeance: Option<f64>,
    /// Événements système à émettre (`onautomodein`, `onautomodeout`).
    pub evenements: Vec<&'static str>,
}

impl Default for ModeAuto {
    fn default() -> Self {
        // Valeurs avant toute balise : non autorisé, arrêt par clic et par `[stop]` (le
        // constructeur n'a pas été relu : les scripts donnent toujours ces attributs).
        ModeAuto { permis: false, actif: false, arret_clic: true, arret_stop: true, syncse: Vec::new(), couche: None, echeance: None, evenements: Vec::new() }
    }
}

/// Vrai sauf « 0 » exactement (comparaison de l'exécutable : longueur 1 et caractère '0').
fn vrai(v: &str) -> bool {
    v != "0"
}

/// Balise `automode`.
pub fn balise(e: &mut Etat, b: &Balise) {
    if let Some(c) = b.param("layer") {
        e.auto.couche = Some(c.to_string());
    }
    if let Some(v) = b.param("stopbyclick") {
        e.auto.arret_clic = vrai(v);
    }
    if let Some(v) = b.param("stopbystop") {
        e.auto.arret_stop = vrai(v);
    }
    if let Some(v) = b.param("syncse") {
        e.auto.syncse = v.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
    }
    let allow = b.param("allow").unwrap_or("");
    if allow == "0" {
        basculer(e, false, false);
        e.auto.permis = false;
    } else {
        e.auto.permis = true;
    }
}

/// `exec command=automode [mode=…]`.
pub fn exec(e: &mut Etat, b: &Balise) {
    match b.param("mode") {
        None => basculer(e, true, false),
        Some(m) => basculer(e, vrai(m), true),
    }
}

/// Bascule du mode.
pub fn basculer(e: &mut Etat, marche: bool, force: bool) {
    if !((!marche || force || e.auto.permis) && marche != e.auto.actif) {
        return;
    }
    e.auto.actif = marche;
    if let Some(c) = e.auto.couche.clone()
        && let Some(couche) = e.scene.couches.get_mut(&c)
    {
        couche.proprietes.insert("visible".into(), if marche { "1" } else { "0" }.into());
    }
    e.vars.poser("s.status.automode", if marche { "1" } else { "0" }.to_string());
    if !marche {
        e.auto.echeance = None;
    }
    e.tracer(format!("automode {}", if marche { "marche" } else { "arrêt" }));
    e.auto.evenements.push(if marche { "onautomodein" } else { "onautomodeout" });
}

/// `[stop]` : arrête le mode si `stopbystop`.
pub fn sur_stop(e: &mut Etat) {
    if e.auto.arret_stop {
        basculer(e, false, false);
    }
}

/// Une image, avant le script : arrêt par les touches du rôle 10 (`stopbyclick`) ou 11.
/// Vrai si le mode vient d'être arrêté (l'original ne traite alors rien d'autre de
/// l'image).
pub fn arret_par_entree(e: &mut Etat) -> bool {
    if !e.auto.actif {
        return false;
    }
    let role = if e.auto.arret_clic { 10 } else { 11 };
    let appui = e.roles.get(&role).is_some_and(|ks| ks.iter().any(|&k| e.entrees.appui(k)));
    if appui {
        basculer(e, false, false);
    }
    appui
}

/// Une image dans l'attente `[@]` : vrai s'il faut avancer comme un clic.
pub fn avance(e: &mut Etat) -> bool {
    let maintenant = e.temps;
    if e.auto.actif && e.auto.echeance.is_none() && e.texte_paru() {
        let attente = e.vars.lire("s.automodewait").and_then(|v| v.trim().parse::<f64>().ok()).unwrap_or(1000.0);
        e.auto.echeance = Some(maintenant + attente);
    }
    let Some(fin) = e.auto.echeance else { return false };
    if fin >= maintenant {
        return false;
    }
    if e.auto.actif && e.auto.syncse.iter().any(|id| e.scene.sons.contains_key(&format!("se.{id}"))) {
        return false;
    }
    e.auto.echeance = None;
    true
}

#[cfg(test)]
mod essais {
    use super::*;
    use crate::moteur::Config;
    use std::rc::Rc;
    use stella_scene::Son;

    fn etat() -> Etat {
        let d = std::env::temp_dir().join(format!("stella-auto-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let config = Config { achat: crate::ticket::Achat::pour(&d), dossier_jeu: d.clone(), dossier_sauvegarde: d.join("sav"), plateforme: "windows".into(), section_ini: "windows".into() };
        let vfs = Rc::new(stella_donnees::Vfs::ouvrir(&d).unwrap());
        let mut e = Etat::nouveau(vfs, config, 1920, 1080);
        crate::systeme::variables_initiales(&mut e);
        e
    }

    fn b(nom: &str, p: &[(&str, &str)]) -> Balise {
        Balise { nom: nom.into(), params: p.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(), ligne: 1 }
    }

    /// Images de 1/60 s jusqu'à l'avance ; rend l'instant (ms depuis `t0`).
    fn jusqu_a_avance(e: &mut Etat, t0: f64, max: f64) -> Option<f64> {
        while e.temps - t0 < max {
            e.temps += 1000.0 / 60.0;
            e.scene.temps = e.temps;
            let fin: Vec<String> = e.scene.sons.iter().filter(|(_, s)| s.duree.is_some_and(|d| e.temps - s.debut >= d)).map(|(k, _)| k.clone()).collect();
            for k in fin {
                e.scene.sons.remove(&k);
            }
            if avance(e) {
                return Some(e.temps - t0);
            }
        }
        None
    }

    #[test]
    fn autorisation_et_bascule() {
        let mut e = etat();
        assert_eq!(e.vars.lire("s.automodewait"), Some("1000"));
        // Sans allow : exec sans mode ne met pas en marche ; avec mode, forcé.
        exec(&mut e, &b("exec", &[("command", "automode")]));
        assert!(!e.auto.actif);
        exec(&mut e, &b("exec", &[("command", "automode"), ("mode", "1")]));
        assert!(e.auto.actif && e.vars.lire("s.status.automode") == Some("1"));
        assert_eq!(std::mem::take(&mut e.auto.evenements), vec!["onautomodein"]);
        // allow=0 arrête et interdit.
        balise(&mut e, &b("automode", &[("allow", "0")]));
        assert!(!e.auto.actif && !e.auto.permis && e.vars.lire("s.status.automode") == Some("0"));
        assert_eq!(std::mem::take(&mut e.auto.evenements), vec!["onautomodeout"]);
        // allow absent : autorisé ; exec sans mode suffit alors.
        balise(&mut e, &b("automode", &[("stopbyclick", "0"), ("stopbystop", "0"), ("syncse", "1,3")]));
        assert!(e.auto.permis && !e.auto.arret_clic && !e.auto.arret_stop);
        assert_eq!(e.auto.syncse, vec!["1", "3"]);
        exec(&mut e, &b("exec", &[("command", "automode")]));
        assert!(e.auto.actif);
        // [stop] sans stopbystop : le mode reste.
        sur_stop(&mut e);
        assert!(e.auto.actif);
        e.auto.arret_stop = true;
        sur_stop(&mut e);
        assert!(!e.auto.actif);
        // syncse vide : liste vide.
        balise(&mut e, &b("automode", &[("syncse", "")]));
        assert!(e.auto.syncse.is_empty());
    }

    /// Échéance posée quand le texte est paru, avance strictement après ; une voix de
    /// `syncse` retarde l'avance jusqu'à sa fin signalée ; sans voix, l'attente seule.
    #[test]
    fn echeance_et_voix() {
        let mut e = etat();
        balise(&mut e, &b("automode", &[("allow", "1")]));
        exec(&mut e, &b("exec", &[("command", "automode"), ("mode", "1")]));
        e.vars.poser("s.automodewait", "500");
        let t0 = e.temps;
        let t = jusqu_a_avance(&mut e, t0, 5000.0).unwrap();
        assert!((500.0..540.0).contains(&t), "sans voix : {t}");
        // Voix de 1,2 s, fin signalée à 3 s (tampon 3000) sur le canal 1.
        balise(&mut e, &b("automode", &[("syncse", "1")]));
        let duree = crate::sons::fin_signalee(1200.0, Some(3000));
        assert_eq!(duree, 3000.0);
        e.scene.sons.insert("se.1".into(), Son { fichier: "voice/x.ogg".into(), debut: e.temps, duree: Some(duree), ..Default::default() });
        let t0 = e.temps;
        let t = jusqu_a_avance(&mut e, t0, 10000.0).unwrap();
        assert!((3000.0..3040.0).contains(&t), "voix : {t}");
        // Voix plus courte que l'attente : l'attente l'emporte.
        e.scene.sons.insert("se.1".into(), Son { fichier: "voice/y.ogg".into(), debut: e.temps, duree: Some(200.0), ..Default::default() });
        let t0 = e.temps;
        let t = jusqu_a_avance(&mut e, t0, 10000.0).unwrap();
        assert!((500.0..540.0).contains(&t), "voix courte : {t}");
        // Mode arrêté : plus d'avance.
        basculer(&mut e, false, false);
        let t0 = e.temps;
        assert_eq!(jusqu_a_avance(&mut e, t0, 3000.0), None);
    }

    /// Arrêt par les touches du rôle 10 (stopbyclick) ou 11.
    #[test]
    fn arret_par_touche() {
        let mut e = etat();
        balise(&mut e, &b("automode", &[("allow", "1"), ("stopbyclick", "1")]));
        exec(&mut e, &b("exec", &[("command", "automode"), ("mode", "1")]));
        e.roles.insert(10, vec![1]);
        e.roles.insert(11, vec![2]);
        e.entrees.appuyer(2);
        e.entrees.nouvelle_image();
        assert!(!arret_par_entree(&mut e) && e.auto.actif, "rôle 11 ignoré avec stopbyclick");
        e.entrees.appuyer(1);
        e.entrees.nouvelle_image();
        assert!(arret_par_entree(&mut e) && !e.auto.actif);
    }
}
