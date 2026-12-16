//! Menus étendus : réglages modifiés puis relus après une relance, chapitre choisi depuis
//! le titre (le jeu n'a pas de relecture de scènes dans ses extras : la table
//! `csv.extra_scene` et l'écran `ui_scene` du modèle Artemis n'existent pas), saut rapide,
//! mode automatique et retour en arrière par l'historique.
//!
//! Chaque fonction rend une étape au format de `menus.rs` (`etape`, `ok`, `resultat`…).

use crate::bilan::nouveaux_manques;
use crate::pilote::Pilote;
use serde_json::{Value, json};

/// Réglages modifiés à l'écran CONFIG : (clé de `conf`, bouton à cliquer pour la changer).
/// Les bascules `messkip` (sauter aussi le texte non lu) et `effect` ; le curseur `aspeed`
/// (vitesse du mode automatique, `r_aspeed`) est cliqué à 20 % de sa largeur.
pub const BASCULES: &[(&str, &str, &str)] = &[("messkip", "messkip1", "messkip2"), ("effect", "effect1", "effect2")];

fn manques_json(p: &Pilote, avant: &std::collections::BTreeMap<(String, String), (u64, String)>) -> (Vec<String>, Vec<String>) {
    let n = nouveaux_manques(avant, &p.manques());
    let erreurs = n.iter().filter(|(c, ..)| c == "erreur-lua").map(|(_, n, k, ou)| format!("{n} ×{k} ({ou})")).collect();
    let autres = n
        .iter()
        .filter(|(c, ..)| c != "erreur-lua")
        .map(|(c, n, k, ou)| format!("{c} {n} ×{k} ({})", ou.chars().take(120).collect::<String>()))
        .collect();
    (erreurs, autres)
}

fn images(p: &mut Pilote, n: u32) -> Result<(), String> {
    for _ in 0..n {
        p.pas()?;
    }
    Ok(())
}

/// Valeurs de `conf` relues dans le jeu.
pub fn lire_conf(p: &Pilote, cles: &[&str]) -> Vec<(String, String)> {
    cles.iter().map(|k| (k.to_string(), p.evaluer(&format!("conf and conf.{k}")))).collect()
}

pub const CLES_CONF: &[&str] = &["messkip", "effect", "r_aspeed", "aspeed"];

/// À l'écran CONFIG (page 1) : inverse chaque bascule de `BASCULES` et déplace le curseur
/// `aspeed`. Rend l'étape et les valeurs attendues après relance.
pub fn modifier_reglages(p: &mut Pilote) -> Result<(Value, Vec<(String, String)>), String> {
    let avant_m = p.manques();
    let avant = lire_conf(p, CLES_CONF);
    let mut actions = Vec::new();
    for (cle, b0, b1) in BASCULES {
        let bs = p.boutons();
        // Le bouton de l'état courant est « désactivé » : cliquer l'autre.
        let cible = bs.iter().find(|b| (b.cle == *b0 || b.cle == *b1) && !b.desactive).map(|b| b.cle.clone());
        match cible {
            Some(c) => {
                let r = p.cliquer_bouton(&c).map(|b| b.couche);
                actions.push(format!("{cle} : {c} {r:?}"));
            }
            None => actions.push(format!("{cle} : aucun bouton {b0}/{b1} cliquable")),
        }
        images(p, 30)?;
    }
    match p.rectangle_bouton_nomme("aspeed") {
        Some([x, y, w, h]) => {
            p.cliquer(x + w * 0.2, y + h / 2.0);
            actions.push(format!("aspeed : clic à 20 % ({:.0},{:.0})", x + w * 0.2, y + h / 2.0));
        }
        None => actions.push("aspeed : curseur absent".into()),
    }
    images(p, 30)?;
    let apres = lire_conf(p, CLES_CONF);
    let changees: Vec<String> = avant
        .iter()
        .zip(&apres)
        .filter(|(a, b)| a.1 != b.1)
        .map(|(a, b)| format!("{} {} → {}", a.0, a.1, b.1))
        .collect();
    let (erreurs, manques) = manques_json(p, &avant_m);
    let ok = changees.len() >= 3 && erreurs.is_empty();
    Ok((
        json!({"etape": "CONFIG : réglages modifiés", "capture_originale": "05-config.png", "action": actions.join(" ; "),
            "resultat": format!("changés : {}", if changees.is_empty() { "aucun".into() } else { changees.join(", ") }),
            "ok": ok, "ecran_apres": p.groupe, "erreurs_lua": erreurs, "manques": manques}),
        apres,
    ))
}

/// Relance du jeu sur le même dossier de sauvegarde : les réglages doivent être gardés.
pub fn relire_reglages(p: &Pilote, attendu: &[(String, String)]) -> Value {
    let lu = lire_conf(p, CLES_CONF);
    let ecarts: Vec<String> = attendu.iter().zip(&lu).filter(|(a, b)| a.1 != b.1).map(|(a, b)| format!("{} attendu {} lu {}", a.0, a.1, b.1)).collect();
    json!({"etape": "Relance : réglages gardés", "action": "nouveau moteur sur le même dossier de sauvegarde",
        "resultat": if ecarts.is_empty() { format!("{lu:?}") } else { ecarts.join(", ") },
        "ok": ecarts.is_empty(), "ecran_apres": p.groupe})
}

/// Clique `n` fois sur le texte (attente de clic) ; rend le nombre de blocs de texte vus.
pub fn avancer(p: &mut Pilote, n: usize, images_max: u32) -> Result<usize, String> {
    let depart = p.textes.len();
    for _ in 0..images_max {
        p.pas()?;
        p.avancer_texte();
        if p.textes.len() >= depart + n {
            break;
        }
    }
    Ok(p.textes.len() - depart)
}

/// Historique : retour à la première réplique de la page par son bouton (`log_click`
/// jump), confirmation, puis contrôle du fichier et du bloc atteints.
pub fn historique_retour(p: &mut Pilote) -> Result<Value, String> {
    let avant_m = p.manques();
    let cible = p.evaluer("(function() local no = flg.blog and (flg.blog.page + 1) local v = no and log.stack[no] return v and (tostring(v.file)..'|'..tostring(v.block)..'|'..no..'/'..#log.stack) or '?' end)()");
    let r = p.cliquer_bouton("btn01").map(|b| b.couche);
    let mut fini = false;
    for _ in 0..240 {
        p.pas()?;
        if p.groupe == "dlg" {
            break;
        }
    }
    let dialogue = p.groupe == "dlg";
    if dialogue {
        let _ = p.cliquer_bouton("bt_yes");
    }
    let n0 = p.textes.len();
    for _ in 0..1800 {
        p.pas()?;
        if p.textes.len() > n0 && p.statut() == 1 {
            fini = true;
            break;
        }
    }
    let atteint = format!("{}|{}", p.scene, p.bloc);
    let mut morceaux = cible.split('|');
    let (f, b) = (morceaux.next().unwrap_or(""), morceaux.next().unwrap_or(""));
    let bon_bloc = !f.is_empty() && p.scene.ends_with(f.trim_start_matches(':').rsplit('/').next().unwrap_or(f)) && p.bloc == b;
    let (erreurs, manques) = manques_json(p, &avant_m);
    Ok(json!({"etape": "Historique : retour en arrière", "capture_originale": "14-historique.png",
        "action": "bouton:btn01 puis bt_yes", "resultat": format!("{r:?}, confirmation : {dialogue}, visé {cible}, atteint {atteint}"),
        "ok": fini && dialogue && bon_bloc && erreurs.is_empty(), "ecran_apres": p.groupe, "scene": p.scene,
        "erreurs_lua": erreurs, "manques": manques}))
}

/// Rythme maximal d'un saut, tenu ou commandé, à 60 images par seconde : l'original passe
/// au plus une attente par image (sa boucle par image rend la main dès qu'elle entre dans
/// une attente), donc au plus une réplique par image.
const SAUT_MAX_PAR_S: f64 = 60.0;

/// Saut rapide depuis le menu en roue : sans aucun clic, les répliques doivent défiler.
/// Arrêt par clic droit, puis contrôle que le défilement cesse.
pub fn saut(p: &mut Pilote) -> Result<Value, String> {
    let avant_m = p.manques();
    let r = p.cliquer_bouton("skip").map(|b| b.couche);
    let n0 = p.textes.len();
    let t0 = p.temps();
    // Aucun clic, jusqu'à dix répliques passées (au plus deux secondes de jeu) : plus loin,
    // le saut atteint la séquence d'ouverture, où l'arrêter met le jeu en mode automatique.
    while p.temps() - t0 < 2000.0 && p.textes.len() - n0 < 10 {
        p.pas()?;
    }
    let pendant = p.textes.len() - n0;
    let duree = p.temps() - t0;
    let par_s = pendant as f64 * 1000.0 / duree;
    let drapeau = p.evaluer("flg.skipmode and 1 or 0");
    // Arrêt : clic gauche (stopbyclick des réglages par défaut).
    p.cliquer(960.0, 540.0);
    images(p, 60)?;
    let n1 = p.textes.len();
    let t1 = p.temps();
    while p.temps() - t1 < 3000.0 {
        p.pas()?;
    }
    let apres = p.textes.len() - n1;
    // Retour à une attente de clic (une vidéo atteinte par le saut se passe d'un clic).
    reprendre(p)?;
    let (erreurs, manques) = manques_json(p, &avant_m);
    Ok(json!({"etape": "Saut rapide", "action": "bouton:skip (menu en roue)",
        "resultat": format!("{r:?} ; répliques en {duree:.0} ms sans clic : {pendant}, soit {par_s:.0}/s (borne {SAUT_MAX_PAR_S}) (flg.skipmode={drapeau}) ; après un clic, en 3 s : {apres}"),
        "ok": pendant >= 10 && par_s <= SAUT_MAX_PAR_S && apres <= 1 && erreurs.is_empty(), "repliques_pendant": pendant,
        "repliques_par_s": par_s, "repliques_apres": apres,
        "ecran_apres": p.groupe, "scene": p.scene, "erreurs_lua": erreurs, "manques": manques}))
}

/// Clic à mi-texte : pendant qu'une réplique paraît, un premier appui l'affiche en entier
/// (`s.clickskip=1`) sans avancer ; seul le second passe à la réplique suivante. Pour le
/// clic gauche (le toucher d'un doigt), Entrée (13) et la molette vers le bas (137), touches
/// `CLICK` du jeu (`list_*.tbl`).
pub fn clic_mi_texte(p: &mut Pilote) -> Result<Vec<Value>, String> {
    let mut v = Vec::new();
    for (touche, nom) in [(1i64, "clic gauche"), (13, "Entrée"), (137, "molette vers le bas")] {
        let avant_m = p.manques();
        reprendre(p)?;
        let appuyer = |p: &mut Pilote| {
            if touche == 1 {
                p.cliquer(960.0, 540.0);
            } else {
                p.touche(touche);
            }
        };
        // Avance jusqu'au début d'une réplique encore en train de paraître trois images plus
        // tard (au plus cinq essais : une réplique courte peut paraître plus vite).
        let mut paru_avant = true;
        for _ in 0..5 {
            reprendre(p)?;
            let n0 = p.textes.len();
            appuyer(p);
            let mut i = 0;
            while p.textes.len() == n0 && i < 600 {
                p.pas()?;
                i += 1;
            }
            images(p, 3)?;
            paru_avant = p.m.etat.borrow().texte_paru();
            if !paru_avant {
                break;
            }
        }
        p.lua("e:tag{\"var\", name=\"s.clickskip\", data=\"0\"}")?;
        let n1 = p.textes.len();
        appuyer(p);
        images(p, 30)?;
        let premier = p.textes.len() - n1;
        let paru = p.m.etat.borrow().texte_paru();
        let clickskip = p.evaluer("e:var('s.clickskip')");
        let statut = p.statut();
        appuyer(p);
        let mut i = 0;
        while p.textes.len() == n1 && i < 600 {
            p.pas()?;
            i += 1;
        }
        let second = p.textes.len() - n1;
        let (erreurs, manques) = manques_json(p, &avant_m);
        let ok = !paru_avant && premier == 0 && paru && clickskip == "1" && statut == 1 && second >= 1 && erreurs.is_empty();
        v.push(json!({"etape": format!("Clic à mi-texte ({nom})"), "action": format!("touche {touche} pendant l'apparition, puis encore"),
            "resultat": format!("texte en cours avant : {} ; après le premier appui : {premier} réplique(s), texte entier {paru}, \
                s.clickskip={clickskip}, statut {statut} ; après le second : {second} réplique(s)", !paru_avant),
            "ok": ok, "ecran_apres": p.groupe, "scene": p.scene, "erreurs_lua": erreurs, "manques": manques}));
    }
    Ok(v)
}

/// Saut tenu (rôle 14 : Ctrl, ou 140, trois doigts sur l'écran), dans l'écran de jeu, menu
/// fermé : tant que la touche est tenue, les répliques défilent sans clic ; au relâchement,
/// le défilement cesse. Deux passes : « Read Lines Only » (`conf.messkip=0`) avec Ctrl,
/// « All Lines » (`conf.messkip=1`) avec 140. L'original fait passer le texte lu comme le
/// non lu dans les deux cas (le réglage ne vaut que pour le bouton SKIP). L'histoire déjà
/// jouée a tout marqué comme lu : la première passe fait passer le texte pour non lu
/// (`getAread` du jeu remplacé le temps de la passe) ; l'état relevé est `scr.areadflag`.
pub fn saut_tenu(p: &mut Pilote) -> Result<Vec<Value>, String> {
    let mut v = Vec::new();
    for (messkip, touche, reglage) in [(0, 17i64, "Read Lines Only"), (1, 140, "All Lines")] {
        let avant_m = p.manques();
        reprendre(p)?;
        p.lua(&format!("conf.messkip = {messkip}"))?;
        if messkip == 0 {
            p.lua("parcours_getAread = getAread getAread = function() return nil end scr.areadflag = nil")?;
        }
        let lu = p.evaluer("scr.areadflag and 1 or 0");
        let n0 = p.textes.len();
        let t0 = p.temps();
        p.m.etat.borrow_mut().entrees.enfoncer(touche);
        let mut controlskip = String::new();
        let mut drapeau = String::new();
        // Touche tenue, aucun clic, jusqu'à huit répliques passées (au plus une seconde de
        // jeu) : plus loin, le saut quitte la première scène et atteint la vidéo d'ouverture.
        while p.temps() - t0 < 1000.0 && p.textes.len() - n0 < 8 {
            p.pas()?;
            if controlskip.is_empty() {
                controlskip = p.evaluer("e:var('s.status.controlskip')");
                drapeau = p.evaluer("flg.skip and 1 or 0");
            }
        }
        let pendant = p.textes.len() - n0;
        let duree = p.temps() - t0;
        let lu = format!("{lu} → {}", p.evaluer("scr.areadflag and 1 or 0"));
        let par_s = pendant as f64 * 1000.0 / duree.max(1.0);
        p.m.etat.borrow_mut().entrees.relacher(touche);
        images(p, 2)?;
        let relache = (p.evaluer("e:var('s.status.controlskip')"), p.m.etat.borrow().saut);
        images(p, 58)?;
        let n1 = p.textes.len();
        let t1 = p.temps();
        while p.temps() - t1 < 3000.0 {
            p.pas()?;
        }
        let apres = p.textes.len() - n1;
        reprendre(p)?;
        if messkip == 0 {
            p.lua("getAread = parcours_getAread parcours_getAread = nil")?;
        }
        let (erreurs, manques) = manques_json(p, &avant_m);
        let ok = pendant >= 5 && par_s <= SAUT_MAX_PAR_S && apres <= 1 && controlskip == "1" && relache.0 == "0" && !relache.1 && erreurs.is_empty();
        v.push(json!({"etape": format!("Saut tenu ({reglage}, touche {touche})"), "action": format!("touche {touche} tenue, au plus 1 s"),
            "resultat": format!("texte lu : {lu} ; répliques en {duree:.0} ms : {pendant}, soit {par_s:.0}/s (borne {SAUT_MAX_PAR_S}) (s.status.controlskip={controlskip}, flg.skip={drapeau}) ; \
                après le relâchement ({relache:?}), en 3 s : {apres}"),
            "ok": ok, "repliques_pendant": pendant, "repliques_par_s": par_s, "repliques_apres": apres, "texte_lu": lu,
            "ecran_apres": p.groupe, "scene": p.scene, "erreurs_lua": erreurs, "manques": manques}));
    }
    Ok(v)
}

/// Attend une attente de clic du texte ou de l'interface ; clique une vidéo plein écran.
pub fn reprendre(p: &mut Pilote) -> Result<(), String> {
    for i in 0..60 * 60 {
        if [1, 3].contains(&p.statut()) {
            return Ok(());
        }
        p.pas()?;
        if i % 30 == 29 && p.m.etat.borrow().scene.video.is_some() {
            p.cliquer(960.0, 540.0);
        }
    }
    Ok(())
}

/// Mode automatique depuis le menu en roue : les répliques doivent avancer sans clic.
/// Pour chaque attente de clic `[@]`, le délai jusqu'à l'avance est mesuré et comparé à la
/// règle de l'exécutable : `s.automodewait` après le début de l'attente (texte paru), et
/// pas avant la fin signalée des voix de `syncse` (durée arrondie au multiple de `buffer`
/// par `sons.rs`). `s.automodewait` est comparé au réglage du jeu (`getASpeed()`).
pub fn auto(p: &mut Pilote) -> Result<Value, String> {
    let avant_m = p.manques();
    let r = p.cliquer_bouton("auto").map(|b| b.couche);
    let reglage = p.evaluer("getASpeed and getASpeed()");
    let n0 = p.textes.len();
    let t0 = p.temps();
    // Attente de clic en cours : (début, échéance attendue, avec voix).
    let mut en_cours: Option<(f64, f64, bool)> = None;
    let (mut sans_voix, mut avec_voix): (Vec<f64>, Vec<f64>) = (Vec::new(), Vec::new());
    let mut ecarts = Vec::new();
    let mut attente_lue = String::new();
    // Jusqu'à trois répliques de chaque sorte (au plus 4 min de jeu).
    while p.temps() - t0 < 240000.0 && (sans_voix.len() < 3 || avec_voix.len() < 3) {
        p.pas()?;
        let (clic, maintenant, attendu, voix) = {
            let e = p.m.etat.borrow();
            // Début du compte : attente `[@]` et texte entièrement paru (règle de l'exécutable).
            let clic = matches!(e.attente, stella_hote::Attente::Clic) && e.auto.actif && e.texte_paru();
            let w: f64 = e.vars.lire("s.automodewait").and_then(|v| v.parse().ok()).unwrap_or(1000.0);
            let fin_voix = e
                .auto
                .syncse
                .iter()
                .filter_map(|id| e.scene.sons.get(&format!("se.{id}")))
                // Les sons vivent sur l'horloge de la scène (qui court plus vite pendant un
                // saut) : reste à jouer, ramené sur l'horloge de l'hôte.
                .filter_map(|s| s.duree.map(|d| e.temps + (s.debut + d - e.scene.temps)))
                .fold(None, |m: Option<f64>, f| Some(m.map_or(f, |m| m.max(f))));
            let att = (e.temps + w).max(fin_voix.unwrap_or(0.0));
            (clic, e.temps, att, fin_voix.is_some_and(|f| f > e.temps + w))
        };
        match (&en_cours, clic) {
            (None, true) => {
                en_cours = Some((maintenant, attendu, voix));
                attente_lue = p.evaluer("e:var('s.automodewait')");
            }
            (Some((debut, att, voix)), false) if !matches!(p.m.etat.borrow().attente, stella_hote::Attente::Clic) => {
                let mesure = maintenant - debut;
                let prevu = att - debut;
                // Avance à la première image strictement après l'échéance.
                if mesure < prevu || mesure > prevu + 2.0 * p.dt + 1.0 {
                    ecarts.push(format!("{mesure:.0} ms mesurés pour {prevu:.0} prévus{} ({} {})", if *voix { " (voix)" } else { "" }, p.scene, p.bloc));
                }
                if *voix {
                    avec_voix.push(mesure)
                } else {
                    sans_voix.push(mesure)
                }
                en_cours = None;
            }
            _ => {}
        }
    }
    let avance = p.textes.len() - n0;
    let drapeau = p.evaluer("flg.automode and 1 or 0");
    let moyenne = |v: &[f64]| if v.is_empty() { "—".to_string() } else { format!("{:.0} ms (×{})", v.iter().sum::<f64>() / v.len() as f64, v.len()) };
    let reglage_ok = reglage.trim() == attente_lue.trim();
    // Arrêt : avec le réglage `autoclick`=1 du jeu, un clic passe seulement à la réplique
    // suivante ; le clic droit arrête (`csv.advkey.list.AUTOSKIP`, vsync.lua).
    let autoclic = p.evaluer("conf.autoclick");
    p.cliquer(960.0, 540.0);
    images(p, 60)?;
    let apres_clic = p.m.etat.borrow().auto.actif;
    p.touche(2);
    images(p, 120)?;
    let arrete = !p.m.etat.borrow().auto.actif && p.evaluer("flg.automode and 1 or 0") == "0";
    let (erreurs, manques) = manques_json(p, &avant_m);
    Ok(json!({"etape": "Mode automatique", "action": "bouton:auto (menu en roue)",
        "resultat": format!("{r:?} ; flg.automode={drapeau} ; s.automodewait={attente_lue}, réglage getASpeed()={reglage} ; répliques sans clic : {avance} ; délai par réplique sans voix {}, avec voix {}{} ; conf.autoclick={autoclic}, toujours en marche après un clic : {apres_clic}, arrêté par le clic droit : {arrete} (écran {})",
            moyenne(&sans_voix), moyenne(&avec_voix),
            if ecarts.is_empty() { String::new() } else { format!(" ; hors règle : {}", ecarts.join(", ")) }, p.groupe),
        "ok": avance >= 2 && ecarts.is_empty() && reglage_ok && arrete && (autoclic.trim() != "1" || apres_clic) && erreurs.is_empty(), "repliques": avance,
        "delais_sans_voix": sans_voix, "delais_avec_voix": avec_voix,
        "ecran_apres": p.groupe, "scene": p.scene, "erreurs_lua": erreurs, "manques": manques}))
}

/// Première scène jouée par le script de chapitre `nom` (`script/<nom>.ast`) : son
/// `excall` vers un label de la scène de flux, puis le premier `excall` avec `file` à
/// partir de ce label (`label = { block, label = rang de la balise }`). Les `.ast` sont des
/// tables Lua : lus dans un état Lua à part.
pub fn premiere_scene(p: &Pilote, nom: &str) -> Result<String, String> {
    // Un seul état Lua, gardé tant que ses tables servent.
    let l = mlua::Lua::new();
    let lire = |f: &str| -> Result<mlua::Table, String> {
        let d = p.m.etat.borrow().vfs.lire(&format!("script/{f}.ast")).map_err(|e| e.to_string())?;
        l.load(&d[..]).exec().map_err(|e| e.to_string())?;
        l.globals().get::<mlua::Table>("ast").map_err(|e| e.to_string())
    };
    let chap = lire(nom)?;
    let b0: mlua::Table = chap.get("block_00000").map_err(|e| e.to_string())?;
    let (mut flux, mut label) = (String::new(), String::new());
    for t in b0.sequence_values::<mlua::Table>().flatten() {
        if t.get::<String>(1).ok().as_deref() == Some("excall") {
            flux = t.get::<String>("file").unwrap_or_default();
            label = t.get::<String>("label").unwrap_or_default();
            break;
        }
    }
    let f = lire(&flux)?;
    let l: mlua::Table = f.get::<mlua::Table>("label").and_then(|t| t.get(label.as_str())).map_err(|e| format!("label {label} : {e}"))?;
    let bloc: String = l.get("block").map_err(|e| e.to_string())?;
    let rang: i64 = l.get("label").map_err(|e| e.to_string())?;
    let b: mlua::Table = f.get(bloc.as_str()).map_err(|e| e.to_string())?;
    for i in rang.. {
        let Ok(t) = b.get::<mlua::Table>(i) else { break };
        if t.get::<String>(1).ok().as_deref() == Some("excall")
            && let Ok(s) = t.get::<String>("file")
        {
            return Ok(s);
        }
    }
    Err(format!("aucun excall après {flux}:{label}"))
}

/// Chapitre choisi depuis le titre (`user_chapclick` → `title_start(p2)`) : le script lancé
/// doit être `init[p2]`.
pub fn chapitre(p: &mut Pilote, cle: &str) -> Result<Value, String> {
    let avant_m = p.manques();
    let bs = p.boutons();
    let b = bs.iter().find(|b| b.cle == cle).cloned();
    let Some(b) = b else {
        return Ok(json!({"etape": format!("CHAPTER : {cle}"), "ok": false, "resultat": "bouton absent (chapitre non débloqué ?)"}));
    };
    let attendu = premiere_scene(p, &b.p2).unwrap_or_else(|e| format!("? ({e})"));
    let r = p.cliquer_bouton(cle).map(|b| b.couche);
    let n0 = p.textes.len();
    let mut texte = false;
    for _ in 0..60 * 60 {
        p.pas()?;
        if p.textes.len() > n0 && p.statut() == 1 {
            texte = true;
            break;
        }
    }
    let bon = p.scene == attendu;
    let (erreurs, manques) = manques_json(p, &avant_m);
    Ok(json!({"etape": format!("CHAPTER : {cle}"), "action": format!("bouton:{cle}"),
        "resultat": format!("{r:?} ; script attendu {attendu}, scène atteinte {}", p.scene),
        "ok": texte && bon && erreurs.is_empty(), "ecran_apres": p.groupe, "scene": p.scene, "erreurs_lua": erreurs, "manques": manques}))
}
