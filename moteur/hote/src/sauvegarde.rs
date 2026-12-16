//! Sauvegardes sur disque, dans le dossier de sauvegarde du joueur (jamais dans le
//! dossier du jeu), au format de l'original (crate `stella-sauvegarde`) :
//!
//! - `[save]` sans fichier : `saveg.dat` (variables `g.`, marques de lecture) et
//!   `system.dat` (variables `s.`), relus au lancement ;
//! - `[save file=…]` : gestionnaire `onSave` des scripts, puis la partie, puis les deux
//!   fichiers ci-dessus ;
//! - `[load file=…]` : la partie remplace l'état (variables, écran rejoué, pile), puis le
//!   gestionnaire `onLoad` des scripts ;
//! - `[savess file=… width=… height=…]` : vignette demandée, faite par qui sait rendre
//!   l'écran (voir [`Memoire::vignettes`]).
//!
//! Chaque fichier est écrit à part puis renommé : une coupure ne laisse jamais une partie
//! abîmée. Les anciennes données `globales.json` sont encore lues si `saveg.dat` manque.

use crate::moteur::{Attente, Cadre, Etat, Origine, Partage};
use mlua::Lua;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::collections::HashMap;
use std::rc::Rc;
use stella_donnees::{Balise, Instruction, Script};
use stella_sauvegarde::fichiers::{self, Globales};
use stella_sauvegarde::partie::{Niveau, Partie, index_artemis, position_depuis_index};
use stella_sauvegarde::{Enregistreur, pluto};

pub const ANCIENNES_GLOBALES: &str = "globales.json";
pub const GLOBAL: &str = "saveg.dat";
pub const SYSTEME: &str = "system.dat";

/// Ce que l'hôte garde pour les sauvegardes.
#[derive(Debug, Default)]
pub struct Memoire {
    /// Balises à rejouer, tenues à jour par [`noter`].
    pub enregistreur: Enregistreur,
    /// Marques de lecture de `saveg.dat`, rendues telles quelles.
    pub marques: Vec<(String, Vec<u32>)>,
    /// Vignettes demandées par `[savess]` (fichier, largeur, hauteur), à rendre par
    /// l'application (le moteur de scripts ne dessine pas).
    pub vignettes: Vec<(PathBuf, u32, u32)>,
    /// Parties chargées depuis le lancement : l'application y voit qu'il faut repartir de
    /// l'état chargé (son : tout couper, puis jouer ce que la partie demande).
    pub chargements: u64,
}

/// Point d'entrée des balises natives : note ce qu'il faudra rejouer.
pub fn noter(etat: &Partage, b: &Balise) {
    let mut e = etat.borrow_mut();
    let m = e.scene.message_courant.clone().unwrap_or_default();
    e.sauvegarde.enregistreur.noter(b, &m);
}

fn est_variable_de_partie(nom: &str) -> bool {
    !(nom.starts_with("g.") || nom.starts_with("s.") || nom.starts_with("t."))
}

// ------------------------------------------------------------------ globales

pub fn ecrire_globales(e: &Etat) -> Result<(), String> {
    let d = &e.config.dossier_sauvegarde;
    let g = Globales {
        marques: e.sauvegarde.marques.clone(),
        variables: e.vars.prefixe("g.").into_iter().map(|(k, v)| (k, pluto::variable_vers_fichier(&v))).collect(),
    };
    fichiers::ecrire_atomique(&d.join(GLOBAL), &g.ecrire()?).map_err(|x| format!("{GLOBAL} : {x}"))?;
    let s: Vec<(String, Vec<u8>)> = e.vars.prefixe("s.").into_iter().map(|(k, v)| (k, v.into_bytes())).collect();
    fichiers::ecrire_atomique(&d.join(SYSTEME), &fichiers::ecrire_systeme(&s)?).map_err(|x| format!("{SYSTEME} : {x}"))
}

/// Met de côté un fichier illisible (`nom.illisible`, `nom.illisible-2`…) pour que la
/// prochaine écriture ne l'efface pas : le joueur ou un outil pourra encore le reprendre.
fn mettre_de_cote(e: &mut Etat, chemin: &std::path::Path, raison: &str) {
    let nom = chemin.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let mut dest = chemin.with_file_name(format!("{nom}.illisible"));
    let mut i = 2;
    while dest.exists() {
        dest = chemin.with_file_name(format!("{nom}.illisible-{i}"));
        i += 1;
    }
    let fait = std::fs::rename(chemin, &dest);
    let ou = dest.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    e.manque("sauvegarde", &nom, || match fait {
        Ok(()) => format!("illisible ({raison}) : mis de côté sous {ou}, réglages par défaut"),
        Err(x) => format!("illisible ({raison}) et impossible à mettre de côté ({x}) : réglages par défaut"),
    });
}

/// Relit `saveg.dat` et `system.dat` (ou l'ancien `globales.json`). Renvoie le nombre de
/// variables rétablies. Un fichier illisible n'empêche pas le jeu de démarrer : il est mis
/// de côté (voir [`mettre_de_cote`]) et les réglages par défaut s'appliquent.
pub fn lire_globales(e: &mut Etat) -> Result<usize, String> {
    let d = e.config.dossier_sauvegarde.clone();
    let mut n = 0;
    let lu = std::fs::read(d.join(GLOBAL)).ok().map(|o| Globales::lire(&o));
    if let Some(Err(x)) = &lu {
        mettre_de_cote(e, &d.join(GLOBAL), x);
    }
    if let Some(Ok(g)) = lu {
        for (k, v) in g.variables {
            if k.starts_with("g.") {
                e.vars.poser(&k, pluto::variable_depuis_fichier(&v));
                n += 1;
            }
        }
        e.sauvegarde.marques = g.marques;
    } else if lu.is_none()
        && let Ok(t) = std::fs::read_to_string(d.join(ANCIENNES_GLOBALES))
    {
        match serde_json::from_str::<BTreeMap<String, String>>(&t) {
            Ok(g) => {
                for (k, v) in g {
                    if k.starts_with("g.") {
                        e.vars.poser(&k, v);
                        n += 1;
                    }
                }
            }
            Err(x) => mettre_de_cote(e, &d.join(ANCIENNES_GLOBALES), &x.to_string()),
        }
    }
    if let Ok(o) = std::fs::read(d.join(SYSTEME)) {
        match fichiers::lire_systeme(&o) {
            Ok(vars) => {
                for (k, v) in vars {
                    if fichiers::systeme_restauree(&k) {
                        e.vars.poser(&k, String::from_utf8_lossy(&v).into_owned());
                        n += 1;
                    }
                }
            }
            Err(x) => mettre_de_cote(e, &d.join(SYSTEME), &x),
        }
    }
    Ok(n)
}

// ------------------------------------------------------------------ partie

/// État d'un niveau, numéroté comme l'exécutable (voir `Etat::statut_script`).
fn statut(a: &Attente) -> u32 {
    match a {
        Attente::Aucune | Attente::Video { .. } => 0,
        Attente::Clic | Attente::Attendre { entree: true, .. } => 1,
        Attente::Transition { entree: true } => 2,
        Attente::Arret => 3,
        Attente::Attendre { entree: false, .. } | Attente::Transition { entree: false } | Attente::ArretSansEntree => 4,
    }
}

/// Attente rétablie d'après l'état sauvé d'un niveau inférieur (le détail, durée ou
/// transition, n'est pas dans le fichier : l'écran est refait de toute façon).
fn attente_de_statut(s: u32, maintenant: f64) -> Attente {
    match s {
        1 => Attente::Clic,
        2 => Attente::Transition { entree: true },
        3 => Attente::Arret,
        4 => Attente::une_image(maintenant),
        _ => Attente::Aucune,
    }
}

/// Chemin d'un fichier de partie nommé par les scripts (relatif au dossier de sauvegarde,
/// ou chemin complet sous ce dossier).
fn chemin_partie(e: &Etat, fichier: &str) -> Option<PathBuf> {
    if let Some(p) = e.chemin_sauvegarde(fichier) {
        return Some(p);
    }
    let f = fichier.replace('\\', "/");
    if f.starts_with('/') || f.contains(':') || f.split('/').any(|m| m == "..") {
        return None;
    }
    Some(e.config.dossier_sauvegarde.join(f))
}

/// Scène et hôte → partie.
pub fn partie_depuis_etat(e: &Etat) -> Partie {
    let n = e.pile.len();
    let pile = e
        .pile
        .iter()
        .enumerate()
        .map(|(i, c)| {
            let haut = i + 1 == n;
            // Dessous, l'original garde aussi la balise qui sera lue au retour ; un niveau
            // de rappel (sans fichier) garde sa balise réservée.
            let courante = if c.fichier.is_empty() {
                c.rappel.clone()
            } else {
                (!haut).then(|| c.script.instructions.get(c.pc)).flatten().and_then(|x| match x {
                    Instruction::Balise(b) => Some(b.clone()),
                    _ => None,
                })
            };
            // Le niveau du haut garde sa file et son attente dans `Etat`, les autres en eux.
            let (file, attente) = if haut { (&e.file, &e.attente) } else { (&c.file, &c.attente) };
            Niveau {
                fichier: c.fichier.clone(),
                index: index_artemis(&c.script, c.pc),
                courante,
                file: file.iter().cloned().collect(),
                etat: statut(attente),
                etat_precedent: haut as u32,
            }
        })
        .collect();
    Partie {
        pile,
        enregistreur: e.sauvegarde.enregistreur.clone(),
        message_courant: e.scene.message_courant.clone().unwrap_or_default(),
        pile_messages: e.pile_messages.clone(),
        sur_appui: e
            .sur_appui
            .iter()
            .map(|(k, p)| (*k as u32, Balise { nom: "setonpush".into(), params: p.clone(), ligne: 0 }))
            .collect(),
        // Un rôle sans touche est écrit [0], comme l'original.
        roles: e
            .roles
            .iter()
            .map(|(r, ts)| (*r as u32, if ts.is_empty() { vec![0] } else { ts.iter().map(|t| *t as u32).collect() }))
            .collect(),
        gestionnaires: e.gestionnaires.iter().map(|(k, v)| (k.clone(), v.clone())).collect(),
        variables: e
            .vars
            .valeurs
            .iter()
            .filter(|(k, _)| est_variable_de_partie(k))
            .map(|(k, v)| (k.clone(), pluto::variable_vers_fichier(v)))
            .collect(),
        ..Default::default()
    }
}

/// Partie → scène et hôte : l'état est vidé, les variables posées, l'écran rejoué, la
/// pile rétablie. Le gestionnaire `onLoad` n'est pas appelé ici.
pub fn etat_depuis_partie(lua: &Lua, etat: &Partage, p: &Partie) -> Result<(), String> {
    // Pile d'abord : un script absent arrête tout avant d'avoir touché à l'état.
    let mut pile = Vec::new();
    {
        let mut e = etat.borrow_mut();
        let temps = e.temps;
        for n in &p.pile {
            let mut c = match (&n.courante, n.fichier.is_empty()) {
                // Niveau de rappel : sa balise réservée est tout son contenu.
                (Some(b), true) => {
                    let s = Rc::new(Script { instructions: vec![Instruction::Balise(b.clone())], etiquettes: HashMap::new() });
                    let mut c = Cadre::nouveau(String::new(), s, (n.index as usize).min(1));
                    c.rappel = Some(b.clone());
                    c
                }
                _ => {
                    let s = e.charger_script(&n.fichier)?;
                    let pc = position_depuis_index(&s, n.index);
                    Cadre::nouveau(n.fichier.clone(), s, pc)
                }
            };
            c.file = n.file.iter().cloned().collect();
            c.attente = attente_de_statut(n.etat, temps);
            pile.push(c);
        }
        if pile.is_empty() {
            return Err("partie sans pile de lecture".into());
        }
        // Une table Pluto abîmée serait passée aux scripts comme une chaîne, et `restore`
        // échouerait après coup : refusée ici, avant de toucher à la partie en cours.
        for (k, v) in &p.variables {
            if v.len() >= 12 && v[..4] == [1, 0, 0, 0] && v[8..12] == [5, 0, 0, 0] && !pluto::est_pluto(v) {
                return Err(format!("variable {k} abîmée (table Pluto illisible)"));
            }
        }
        let (l, h) = (e.scene.largeur, e.scene.hauteur);
        e.scene = stella_scene::Scene::nouvelle(l, h);
        e.sur_appui.clear();
        e.roles.clear();
        e.evenements_couche.clear();
        e.sur_fin_son.clear();
        e.pile_messages.clear();
        e.file.clear();
        e.attente = Attente::Aucune;
        e.sortie_clic = None;
        e.vars.valeurs.retain(|k, _| !est_variable_de_partie(k));
        for (k, v) in &p.variables {
            e.vars.poser(k, pluto::variable_depuis_fichier(v));
        }
        e.saut_force = true;
        e.maj_saut();
    }
    // Une balise qui échoue ne doit pas laisser l'écran à moitié refait : on continue.
    for b in p.balises_a_rejouer() {
        if let Err(x) = crate::natives::executer(lua, etat, &b, Origine::File) {
            etat.borrow_mut().manque("load", &b.nom, || format!("balise rejouée en erreur : {x}"));
        }
    }
    let mut e = etat.borrow_mut();
    e.saut_force = false;
    e.maj_saut();
    let temps = e.scene.temps;
    for m in e.scene.messages.values_mut() {
        m.completer(temps);
    }
    e.scene.finir_transition();
    e.sauvegarde.enregistreur = p.enregistreur.clone();
    e.scene.message_courant = Some(p.message_courant.clone());
    e.vars.poser("s.current_message_layer", p.message_courant.clone());
    e.pile_messages = p.pile_messages.clone();
    e.gestionnaires = p.gestionnaires.iter().cloned().collect();
    // Le niveau du haut reprend en cours d'exécution (l'original sauve entre deux balises
    // et appelle `onLoad`) ; sa file passe dans `Etat`.
    let haut = pile.last_mut().unwrap();
    e.file = std::mem::take(&mut haut.file);
    haut.attente = Attente::Aucune;
    e.pile = pile;
    e.attente = Attente::Aucune;
    Ok(())
}

/// Appelle le gestionnaire d'un événement avec `{file=…}`.
fn gestionnaire_fichier(lua: &Lua, etat: &Partage, evenement: &str, fichier: &str) {
    let f = etat.borrow().gestionnaires.get(evenement).cloned();
    if let Some(f) = f {
        let p = lua.create_table().ok();
        if let Some(t) = &p {
            let _ = t.set("file", fichier);
        }
        crate::moteur::appeler_lua(lua, etat, &f, p);
    }
}

/// `[save]` et `[save file=…]`.
pub fn balise_save(lua: &Lua, etat: &Partage, b: &Balise) {
    if let Some(f) = b.param("file").filter(|f| !f.is_empty()) {
        gestionnaire_fichier(lua, etat, "onSave", f);
        let e = etat.borrow();
        let r = match chemin_partie(&e, f) {
            None => Err(format!("chemin refusé {f}")),
            Some(chemin) => partie_depuis_etat(&e)
                .ecrire()
                .and_then(|o| fichiers::ecrire_atomique(&chemin, &o).map_err(|x| format!("{} : {x}", chemin.display()))),
        };
        drop(e);
        let mut e = etat.borrow_mut();
        match r {
            Ok(()) => e.tracer(format!("partie sauvée : {f}")),
            Err(err) => e.manque("save", f, || format!("partie non sauvée, l'ancien fichier reste intact : {err}")),
        }
    }
    let mut e = etat.borrow_mut();
    if let Err(err) = ecrire_globales(&e) {
        e.manque("save", "système", || format!("réglages et marques de lecture non sauvés, anciens fichiers intacts : {err}"));
    }
}

/// `[load file=…]`.
pub fn balise_load(lua: &Lua, etat: &Partage, b: &Balise) {
    let Some(f) = b.param("file").filter(|f| !f.is_empty()).map(str::to_string) else {
        etat.borrow_mut().manque("load", "sans file", String::new);
        return;
    };
    let lu = {
        let e = etat.borrow();
        chemin_partie(&e, &f).ok_or_else(|| format!("chemin refusé {f}")).and_then(|c| std::fs::read(&c).map_err(|x| format!("{} : {x}", c.display())))
    };
    let r = lu.and_then(|o| Partie::lire(&o)).and_then(|p| etat_depuis_partie(lua, etat, &p));
    match r {
        Ok(()) => {
            etat.borrow_mut().sauvegarde.chargements += 1;
            etat.borrow_mut().tracer(format!("partie chargée : {f}"));
            gestionnaire_fichier(lua, etat, "onLoad", &f);
        }
        Err(err) => etat.borrow_mut().manque("load", &f, || format!("partie non chargée, jeu en cours inchangé : {err}")),
    }
}

/// `[savess file=… width=… height=…]` : vignette demandée.
pub fn balise_savess(etat: &Partage, b: &Balise) {
    let mut e = etat.borrow_mut();
    let nb = |k: &str| b.param(k).and_then(|v| v.trim().parse::<f64>().ok()).unwrap_or(0.0).max(0.0) as u32;
    let (l, h) = (nb("width"), nb("height"));
    match b.param("file").and_then(|f| chemin_partie(&e, f)) {
        Some(p) if l > 0 && h > 0 => e.sauvegarde.vignettes.push((p, l, h)),
        _ => e.manque("savess", "paramètres", || format!("{:?}", b.params)),
    }
}

/// `[file command=delete target=…]` : suppression d'une partie ou d'une vignette, dans le
/// seul dossier de sauvegarde. Les commandes `wasm_sync…` (version navigateur) ne
/// concernent pas ce portage.
pub fn balise_file(etat: &Partage, b: &Balise) {
    let mut e = etat.borrow_mut();
    let commande = b.param("command").unwrap_or("").to_string();
    if commande != "delete" {
        e.manque("file", &commande, || format!("{:?}", b.params));
        return;
    }
    let cible = b.param("target").unwrap_or("").to_string();
    match chemin_partie(&e, &cible) {
        None => e.manque("file", "delete", || format!("chemin refusé {cible}")),
        Some(p) => match std::fs::remove_file(&p) {
            Ok(()) => e.tracer(format!("fichier supprimé : {cible}")),
            Err(x) if x.kind() == std::io::ErrorKind::NotFound => {}
            Err(x) => e.manque("file", "delete", || format!("{} : {x}", p.display())),
        },
    }
}
