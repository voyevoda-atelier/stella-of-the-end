//! Parcours des menus par script : titre, chargement, réglages (deux pages et réglages
//! avancés), chapitres, extras (galerie, musique), confirmation de sortie, puis en jeu :
//! menu en roue, historique, sauvegarde, chargement, réglages, retour au titre.
//!
//! Chaque étape clique un bouton par son action (`p1` des tables `list_windows_en.tbl`) ou
//! sa clé, attend que l'écran (`btn.name`) change, relève les boutons de l'écran ouvert et
//! les manques apparus. Le nom de la capture de l'original qui montre l'écran attendu
//! est noté (captures prises pendant le travail, non publiées).

use crate::Options;
use crate::bilan::nouveaux_manques;
use crate::menus_jeu;
use crate::pilote::Pilote;
use serde_json::{Value, json};

struct Etape<'a> {
    nom: &'a str,
    capture: &'a str,
}

fn attendre(p: &mut Pilote, images: u32, mut fin: impl FnMut(&Pilote) -> bool) -> Result<bool, String> {
    for _ in 0..images {
        p.pas()?;
        if fin(p) {
            // Laisser l'écran finir d'apparaître.
            for _ in 0..30 {
                p.pas()?;
            }
            return Ok(true);
        }
    }
    Ok(false)
}

/// Signature de l'écran : groupe et clés des boutons (un même groupe peut changer de page).
fn signature(p: &Pilote) -> String {
    let mut c: Vec<String> = p.boutons().into_iter().map(|b| b.cle).collect();
    c.sort();
    format!("{}|{}", p.groupe, c.join(","))
}

fn resume_boutons(p: &Pilote) -> Value {
    json!(p.boutons().iter().map(|b| format!("{}:{}{}", b.cle, b.action, if b.desactive { " (désactivé)" } else { "" })).collect::<Vec<_>>())
}

/// Exécute une action, attend un changement d'écran, rend le bilan de l'étape.
fn etape(p: &mut Pilote, e: Etape, action: &str, attendu_change: bool) -> Result<Value, String> {
    let avant = p.groupe.clone();
    let sig = signature(p);
    let manques_avant = p.manques();
    let mut res = String::new();
    let lance = match action.split_once(':') {
        Some(("bouton", b)) => match p.cliquer_bouton(b) {
            Ok(x) => {
                res = format!("bouton {} ({})", x.cle, x.couche);
                true
            }
            Err(err) => {
                res = err;
                false
            }
        },
        Some(("touche", k)) => {
            p.touche(k.parse().unwrap_or(2));
            res = format!("touche {k}");
            true
        }
        Some(("lua", code)) => match p.lua(code) {
            Ok(()) => true,
            Err(err) => {
                res = err;
                false
            }
        },
        _ => false,
    };
    let change = if lance { attendre(p, 360, |p| signature(p) != sig)? } else { false };
    if !change {
        // Rien n'a changé d'écran : on laisse tout de même passer une seconde.
        for _ in 0..60 {
            p.pas()?;
        }
    }
    let nouveaux = nouveaux_manques(&manques_avant, &p.manques());
    let erreurs: Vec<String> = nouveaux.iter().filter(|(c, ..)| c == "erreur-lua").map(|(_, n, k, ou)| format!("{n} ×{k} ({ou})")).collect();
    let ok = lance && (change == attendu_change) && erreurs.is_empty();
    let etat = if ok { Value::Null } else { Value::String(p.etat_complet()) };
    Ok(json!({
        "etat": etat,
        "etape": e.nom,
        "capture_originale": e.capture,
        "action": action,
        "resultat": res,
        "ecran_avant": avant,
        "ecran_apres": p.groupe,
        "change": change,
        "attendu_change": attendu_change,
        "ok": ok,
        "statut_script": p.statut(),
        "scene": p.scene,
        "boutons": resume_boutons(p),
        "erreurs_lua": erreurs,
        "manques": nouveaux.iter().filter(|(c, ..)| c != "erreur-lua").map(|(c, n, k, ou)| format!("{c} {n} ×{k} ({})", ou.chars().take(120).collect::<String>())).collect::<Vec<_>>(),
    }))
}

/// Ferme l'écran courant : bouton de retour s'il y en a un, sinon clic droit.
fn fermer(p: &mut Pilote, nom: &str) -> Result<Value, String> {
    // Bouton de retour (`p1="back"` ou fonction de fermeture) ; jamais `exit` (quitter le jeu).
    let bs = p.boutons();
    let retour = bs
        .iter()
        .find(|b| b.action == "back")
        .or_else(|| bs.iter().find(|b| ["close_ui", "extra_exit", "user_confsubclose"].contains(&b.exec.as_str()) && b.action != "exit"))
        .or_else(|| bs.iter().find(|b| b.cle == "exit" && b.exec == "user_chapclick"))
        .map(|b| b.cle.clone());
    let action = match retour {
        Some(c) => format!("bouton:{c}"),
        None => "touche:2".into(),
    };
    etape(p, Etape { nom, capture: "" }, &action, true)
}

fn jusqu_au_titre(p: &mut Pilote, o: &Options) -> Result<bool, String> {
    let mut visites = Vec::new();
    let r = crate::conduire(p, o, &mut visites, |_, _| Some("titre".into()), |_, _| None)?;
    Ok(r == "titre")
}

pub fn parcourir(o: &Options) -> Result<(Vec<Value>, bool), String> {
    let d = o.sortie.join("menus");
    crate::dossier_neuf(&d)?;
    let sv = d.join("sauvegardes");
    // Données système de fin d'histoire si le mode histoire a tourné (chapitres et extras
    // ouverts), sinon dossier vide.
    let source = o.sortie.join("histoire").join("sauvegardes");
    if source.is_dir() {
        crate::copier_dossier(&source, &sv)?;
    } else {
        crate::dossier_neuf(&sv)?;
    }
    let mut p = Pilote::nouveau(&o.jeu, &sv, o.trace.then(|| d.join("trace.txt")))?;
    p.clic_apres = o.clic_apres;
    let mut v = Vec::new();
    if !jusqu_au_titre(&mut p, o)? {
        v.push(json!({"etape": "démarrage", "ok": false, "resultat": "titre jamais atteint"}));
        return Ok((v, false));
    }
    v.push(json!({"etape": "titre", "capture_originale": "01-titre.png", "ok": true, "ecran_apres": p.groupe,
        "donnees_de_fin": source.is_dir(), "boutons": resume_boutons(&p), "etat": p.etat_complet()}));

    v.push(etape(&mut p, Etape { nom: "LOAD", capture: "03-load.png" }, "bouton:load", true)?);
    if let Some(x) = v.last_mut() {
        x["etat"] = Value::String(p.etat_complet());
    }
    v.push(fermer(&mut p, "LOAD → titre (04-retour-titre.png)")?);

    v.push(etape(&mut p, Etape { nom: "CONFIG", capture: "05-config.png" }, "bouton:conf", true)?);
    v.push(etape(&mut p, Etape { nom: "CONFIG page 2 (son)", capture: "06-config-sound.png" }, "bouton:bt_conf02", true)?);
    v.push(etape(&mut p, Etape { nom: "CONFIG page 1", capture: "05-config.png" }, "bouton:bt_conf01", true)?);
    let (r, conf_attendue) = menus_jeu::modifier_reglages(&mut p)?;
    v.push(r);
    v.push(etape(&mut p, Etape { nom: "Réglages avancés", capture: "07-config-avance.png" }, "bouton:advance2", true)?);
    v.push(fermer(&mut p, "Réglages avancés → CONFIG (08-apres-avance.png)")?);
    v.push(etape(&mut p, Etape { nom: "LOAD depuis CONFIG", capture: "09-load-depuis-config.png" }, "bouton:bt_load", true)?);
    v.push(fermer(&mut p, "LOAD → titre")?);
    if !crate::au_titre(&p) {
        v.push(fermer(&mut p, "retour supplémentaire au titre")?);
    }

    v.push(etape(&mut p, Etape { nom: "CHAPTER", capture: "(grisé dans 01-titre.png avant la fin)" }, "bouton:chap", true)?);
    if !crate::au_titre(&p) {
        v.push(fermer(&mut p, "CHAPTER → titre")?);
    }
    v.push(etape(&mut p, Etape { nom: "EXTRA (galerie)", capture: "(grisé dans 01-titre.png avant la fin)" }, "bouton:bt_extra", true)?);
    // Visionneuse : la première vignette ouvre la couche 600 (ui.asb *cgviewer) ; chaque clic
    // montre la variante suivante, la visionneuse se ferme après la dernière
    // (`[jump cond="$t.check==0" label=cgviewer]`).
    let vignette = ["cg01", "btn01"].into_iter().find(|k| p.rectangle_bouton_nomme(k).is_some());
    if let Some(k) = vignette {
        let manques_avant = p.manques();
        let r = p.cliquer_bouton(k).map(|b| b.couche);
        let ouverte = attendre(&mut p, 300, |q| q.couche_existe("600"))?;
        let mut clics = 0;
        let mut fermee = false;
        if ouverte {
            for _ in 0..40 {
                attendre(&mut p, 300, |q| [1, 3].contains(&q.statut()))?;
                p.cliquer(960.0, 540.0);
                clics += 1;
                if attendre(&mut p, 240, |q| !q.couche_existe("600"))? {
                    fermee = true;
                    break;
                }
            }
        }
        let variantes = p.evaluer("(function() local v = csv.extra_cgmode and appex and appex.cgmd and appex.cgmd[1] and appex.cgmd[1][1] return v and v.max or '?' end)()");
        let nouveaux = nouveaux_manques(&manques_avant, &p.manques());
        v.push(json!({"etape": "EXTRA : visionneuse d'images", "action": format!("bouton:{k}"), "resultat": format!("{r:?}"),
            "ok": ouverte && fermee && variantes == clics.to_string(), "ouverte": ouverte, "fermee": fermee, "clics_avant_fermeture": clics,
            "variantes_premiere_image": variantes, "ecran_apres": p.groupe,
            "manques": nouveaux.iter().map(|(c, n, k, ou)| format!("{c} {n} ×{k} ({})", ou.chars().take(120).collect::<String>())).collect::<Vec<_>>()}));
    }
    if p.groupe != "ttl1" && p.boutons().iter().any(|b| b.cle == "sys02") {
        v.push(etape(&mut p, Etape { nom: "EXTRA musique", capture: "" }, "bouton:sys02", true)?);
        if p.boutons().iter().any(|b| b.cle == "bt_play") {
            v.push(etape(&mut p, Etape { nom: "EXTRA musique : lecture", capture: "" }, "bouton:bt_play", false)?);
        }
    }
    if !crate::au_titre(&p) {
        v.push(fermer(&mut p, "EXTRA → titre")?);
    }

    v.push(etape(&mut p, Etape { nom: "EXIT (confirmation)", capture: "22-quitter-confirmation.png" }, "bouton:bt_exit", true)?);
    v.push(etape(&mut p, Etape { nom: "EXIT : non", capture: "01-titre.png" }, "bouton:bt_no", true)?);

    // En jeu.
    v.push(etape(&mut p, Etape { nom: "START", capture: "" }, "bouton:bt_start", true)?);
    let texte = attendre(&mut p, 60 * 120, |p| p.statut() == 1 && !p.textes.is_empty())?;
    v.push(json!({"etape": "première réplique après START", "ok": texte, "scene": p.scene, "bloc": p.bloc}));
    if texte {
        // Quelques répliques, pour que l'historique ait de quoi revenir en arrière.
        let n = menus_jeu::avancer(&mut p, 6, 60 * 120)?;
        v.push(json!({"etape": "six répliques avancées", "ok": n >= 6, "resultat": format!("{n} répliques"), "scene": p.scene, "bloc": p.bloc}));
        let menu = "menu";
        for (b, nom, cap) in [("blog", "Historique", "14-historique.png"), ("save", "SAVE", "16-save.png"), ("load", "LOAD en jeu", "03-load.png"), ("conf", "CONFIG en jeu", "05-config.png")] {
            if p.groupe != menu {
                v.push(ouvrir_menu(&mut p)?);
            }
            v.push(etape(&mut p, Etape { nom, capture: cap }, &format!("bouton:{b}"), true)?);
            if b == "save" || b == "load" {
                v.push(emplacement(&mut p, &sv, b)?);
            }
            if b == "blog" && p.groupe == "blog" {
                v.push(menus_jeu::historique_retour(&mut p)?);
            }
            if p.groupe != "adv" {
                v.push(fermer(&mut p, &format!("{nom} → menu"))?);
            }
        }
        if p.groupe == menu {
            v.push(fermer(&mut p, "menu → jeu")?);
        }
        v.extend(menus_jeu::saut_tenu(&mut p)?);
        for f in [menus_jeu::saut as fn(&mut Pilote) -> Result<Value, String>, menus_jeu::auto] {
            if p.groupe != menu {
                v.push(ouvrir_menu(&mut p)?);
            }
            v.push(f(&mut p)?);
        }
        if p.groupe != menu {
            v.push(ouvrir_menu(&mut p)?);
        }
        v.push(etape(&mut p, Etape { nom: "Retour au titre (confirmation)", capture: "19-titre-confirmation.png" }, "bouton:title", true)?);
        v.push(etape(&mut p, Etape { nom: "Retour au titre : oui", capture: "20-titre-retour.png" }, "bouton:bt_yes", true)?);
        let titre = attendre(&mut p, 1800, crate::au_titre)?;
        v.push(json!({"etape": "titre revu", "ok": titre, "ecran_apres": p.groupe, "statut_script": p.statut(),
            "boutons": resume_boutons(&p), "etat": if titre { Value::Null } else { Value::String(p.etat_complet()) }}));
    }
    // Chapitre choisi depuis le titre (données de fin d'histoire : chapitres débloqués).
    if crate::au_titre(&p) && source.is_dir() {
        v.push(etape(&mut p, Etape { nom: "CHAPTER (avant choix)", capture: "" }, "bouton:chap", true)?);
        v.push(menus_jeu::chapitre(&mut p, "chap02")?);
        // Texte du chapitre 2 : la première scène, déjà avancée par les étapes de saut,
        // arrive vite à la séquence d'ouverture.
        v.extend(menus_jeu::clic_mi_texte(&mut p)?);
    }
    // Relance sur le même dossier : les réglages modifiés doivent être relus.
    {
        let mut q = Pilote::nouveau(&o.jeu, &sv, None)?;
        q.clic_apres = o.clic_apres;
        if jusqu_au_titre(&mut q, o)? {
            v.push(menus_jeu::relire_reglages(&q, &conf_attendue));
        } else {
            v.push(json!({"etape": "Relance : réglages gardés", "ok": false, "resultat": "titre jamais atteint après relance"}));
        }
    }
    if !p.points_deplaces.is_empty() {
        v.push(json!({"etape": "boutons à centre couvert (test d'atteinte par rectangle)", "ok": true,
            "resultat": p.points_deplaces.join(" ; ")}));
    }
    let ok = v.iter().all(|e| e["ok"].as_bool().unwrap_or(false));
    Ok((v, ok))
}

/// Premier emplacement de l'écran de sauvegarde ou de chargement : clic, confirmation
/// éventuelle (`bt_yes`), puis contrôle des fichiers du dossier de sauvegarde (sauvegarde)
/// ou du retour en jeu (chargement).
fn emplacement(p: &mut Pilote, sv: &std::path::Path, mode: &str) -> Result<Value, String> {
    let liste = |d: &std::path::Path| -> Vec<String> {
        let mut v: Vec<String> = std::fs::read_dir(d).map(|r| r.flatten().map(|e| e.file_name().to_string_lossy().to_string()).collect()).unwrap_or_default();
        v.sort();
        v
    };
    let avant = liste(sv);
    let manques_avant = p.manques();
    let r = p.cliquer_bouton("bt_save01").map(|b| b.couche);
    attendre(p, 240, |q| q.groupe == "dlg")?;
    let dialogue = p.groupe == "dlg";
    if dialogue {
        let _ = p.cliquer_bouton("bt_yes");
    }
    for _ in 0..600 {
        p.pas()?;
    }
    let apres = liste(sv);
    let nouveaux: Vec<String> = apres.iter().filter(|f| !avant.contains(f)).cloned().collect();
    let manques = nouveaux_manques(&manques_avant, &p.manques());
    let ok = match mode {
        "save" => !nouveaux.is_empty(),
        _ => p.groupe == "adv" || p.groupe.is_empty(),
    };
    Ok(json!({"etape": format!("{} : premier emplacement", if mode == "save" { "SAVE" } else { "LOAD" }),
        "capture_originale": if mode == "save" { "17-apres-save.png" } else { "11-load-confirmation.png" },
        "action": "bouton:bt_save01", "resultat": format!("{r:?}, confirmation : {dialogue}, fichiers nouveaux : {nouveaux:?}"),
        "ok": ok, "ecran_apres": p.groupe, "scene": p.scene,
        "erreurs_lua": manques.iter().filter(|(c, ..)| c == "erreur-lua").map(|(_, n, k, ou)| format!("{n} ×{k} ({ou})")).collect::<Vec<_>>(),
        "manques": manques.iter().filter(|(c, ..)| c != "erreur-lua").map(|(c, n, k, ou)| format!("{c} {n} ×{k} ({})", ou.chars().take(120).collect::<String>())).collect::<Vec<_>>()}))
}

/// Menu en jeu par le clic droit : jusqu'à trois appuis, le nombre d'appuis est noté.
fn ouvrir_menu(p: &mut Pilote) -> Result<Value, String> {
    let mut essais = Vec::new();
    for i in 1..=3 {
        // Attendre l'attente de clic avant d'appuyer (les touches ne sont lues qu'en états 1 et 3).
        attendre(p, 600, |p| [1, 3].contains(&p.statut()))?;
        let mut r = etape(p, Etape { nom: "Menu en jeu (clic droit)", capture: "12-menu-jeu.png" }, "touche:2", true)?;
        let ok = p.groupe == "menu";
        r["appui"] = json!(i);
        r["ok"] = json!(ok && r["erreurs_lua"].as_array().is_none_or(|a| a.is_empty()));
        essais.push(r);
        if ok {
            break;
        }
    }
    let mut der = essais.pop().unwrap_or(Value::Null);
    if !essais.is_empty() {
        der["resultat"] = json!(format!(
            "{} ; appuis précédents sans menu : {}",
            der["resultat"].as_str().unwrap_or(""),
            essais.iter().map(|e| format!("{} → {}", e["ecran_avant"].as_str().unwrap_or(""), e["ecran_apres"].as_str().unwrap_or(""))).collect::<Vec<_>>().join(", ")
        ));
    }
    Ok(der)
}

pub fn markdown(etapes: &[Value]) -> String {
    let mut o = String::from("## Menus\n\n| étape | capture de l'original | action | écran avant → après | état | erreurs Lua, manques |\n|---|---|---|---|---|---|\n");
    for e in etapes {
        let s = |k: &str| e[k].as_str().unwrap_or("").to_string();
        let liste = |k: &str| e[k].as_array().map(|a| a.iter().filter_map(|x| x.as_str()).collect::<Vec<_>>().join(" ; ")).unwrap_or_default();
        o.push_str(&format!(
            "| {} | {} | {} {} | {} → {} | {} | {} {} |\n",
            s("etape"),
            s("capture_originale"),
            s("action"),
            s("resultat"),
            s("ecran_avant"),
            s("ecran_apres"),
            if e["ok"].as_bool().unwrap_or(false) { "ok" } else { "ÉCHEC" },
            liste("erreurs_lua"),
            liste("manques")
        ));
    }
    o.push('\n');
    o
}
