//! Balises natives du moteur. Chaque balise inconnue, et chaque balise connue dont un
//! effet n'est pas encore rendu, est consignée au journal des manques.

use crate::moteur::{Attente, Origine, Partage, Sortie, appeler_lua, table_balise, texte_nombre};
use mlua::{Lua, Value};
use stella_donnees::Balise;
use stella_scene::{Tween, Video};

fn nombre(b: &Balise, k: &str) -> Option<f64> {
    b.param(k).and_then(|v| v.trim().parse::<f64>().ok())
}

fn vrai(b: &Balise, k: &str) -> bool {
    b.param(k).map(|v| v.trim() == "1" || v.trim() == "true").unwrap_or(false)
}

/// Exécute une balise native.
pub fn executer(lua: &Lua, etat: &Partage, b: &Balise, origine: Origine) -> Result<(), String> {
    let nom = b.nom.as_str();
    crate::sauvegarde::noter(etat, b);
    match nom {
        // ---------------------------------------------------------------- déroulement
        "jump" => {
            let r = etat.borrow_mut().sauter(b.param("file"), b.param("label"));
            if let Err(e) = r {
                etat.borrow_mut().manque("jump", &e, || "saut impossible".into());
            }
        }
        "call" => {
            let r = etat.borrow_mut().appeler(b.param("file"), b.param("label"));
            if let Err(e) = r {
                etat.borrow_mut().manque("call", &e, || "appel impossible".into());
            }
        }
        "return" => {
            let r = etat.borrow_mut().retourner();
            if let Err(e) = r {
                etat.borrow_mut().manque("return", &e, || "pile vide".into());
            }
        }
        "stop" => {
            let mut e = etat.borrow_mut();
            e.attente = Attente::Arret;
            crate::automatique::sur_stop(&mut e);
        }
        "automode" => crate::automatique::balise(&mut etat.borrow_mut(), b),
        "wait" => attendre(lua, etat, b),
        // Pas natif dans cette révision (le jeu le filtre) : une image.
        "wt" => {
            let mut e = etat.borrow_mut();
            e.attente = Attente::une_image(e.temps);
        }
        "@" | "l" => {
            etat.borrow_mut().attente = Attente::Clic;
            gestionnaire(lua, etat, "onClickWaitIn");
        }
        "calllua" => {
            let Some(f) = b.param("function") else {
                etat.borrow_mut().manque("calllua", "sans function", String::new);
                return Ok(());
            };
            let p = table_balise(lua, b).map_err(|e| e.to_string())?;
            appeler_lua(lua, etat, f, Some(p));
        }
        "exit" => {
            let mut e = etat.borrow_mut();
            e.tracer("exit");
            e.sortie = Some(Sortie::Quitter("balise exit".into()));
        }
        "reset" => {
            let mut e = etat.borrow_mut();
            e.tracer("reset");
            e.reinitialiser = true;
        }
        "var" => variable(etat, b),
        "exec" => exec(etat, b),
        "callnative" => appel_natif(etat, b),
        "skip" | "autosave" | "alreadyread" | "writebacklog" | "backlog" | "hide" | "rclick"
        | "prohibit" | "debug" => {
            let mut e = etat.borrow_mut();
            for (k, v) in &b.params {
                e.autorisations.insert(format!("{nom}.{k}"), v.clone());
            }
            if nom == "skip" && b.param("allow").is_some() {
                // `allow="0"` arrête le saut commandé et le saut au contrôle
                // (ce dernier est relâché, avec son événement, à l'image suivante par
                // `Moteur::saut_par_ctrl`).
                if !e.saut_permis() {
                    e.commander_saut(false, false);
                }
                e.maj_saut();
            }
        }

        // ---------------------------------------------------------------- entrées
        "setonpush" => {
            if let Some(k) = nombre(b, "key") {
                etat.borrow_mut().sur_appui.insert(k as i64, b.params.clone());
            }
        }
        "delonpush" => {
            if let Some(k) = nombre(b, "key") {
                etat.borrow_mut().sur_appui.remove(&(k as i64));
            }
        }
        "keyconfig" => {
            let role = nombre(b, "role").unwrap_or(-1.0) as i64;
            let touches: Vec<i64> =
                b.param("keys").unwrap_or("").split(',').filter_map(|t| t.trim().parse::<f64>().ok()).map(|n| n as i64).collect();
            etat.borrow_mut().roles.insert(role, touches);
        }
        "setoncontrolskipin" | "setoncontrolskipout" | "deloncontrolskipin" | "deloncontrolskipout"
        | "setoncommandskipin" | "setoncommandskipout" | "deloncommandskipin" | "deloncommandskipout"
        | "setonautomodein" | "setonautomodeout" | "delonautomodein" | "delonautomodeout" | "setonwindowbutton"
        | "delonwindowbutton" => {
            // Gestionnaires d'événements système : saut par Ctrl (émis par `Moteur`), boutons
            // de la fenêtre (`Moteur::bouton_fenetre`), mode automatique (`automatique.rs`) ;
            // saut commandé : gardé, jamais émis (le jeu n'en pose pas ; noté s'il en pose).
            let mut e = etat.borrow_mut();
            let mut cle = nom[3..].to_string();
            if cle == "onwindowbutton" {
                cle = format!("{cle}.{}", b.param("button").unwrap_or("0"));
            }
            if nom.starts_with("set") {
                if !matches!(cle.as_str(), "oncontrolskipin" | "oncontrolskipout" | "onautomodein" | "onautomodeout")
                    && !cle.starts_with("onwindowbutton")
                {
                    e.manque("événement", nom, || "gestionnaire noté, événement jamais émis".into());
                }
                e.sur_systeme.insert(cle, b.params.clone());
            } else if cle == "onwindowbutton.0" && b.param("button").is_none() {
                e.sur_systeme.retain(|k, _| !k.starts_with("onwindowbutton"));
            } else {
                e.sur_systeme.remove(&cle);
            }
        }
        "lyevent" => {
            // mode init : enregistre ; delete : retire ; enable/disable : (dés)active les
            // événements de la couche et de ses descendants.
            let mut e = etat.borrow_mut();
            let id = b.param("id").unwrap_or("").to_string();
            let ty = b.param("type").unwrap_or("click").to_string();
            match b.param("mode").unwrap_or("init") {
                "delete" | "del" => {
                    e.evenements_couche.remove(&(id, ty));
                }
                m @ ("enable" | "disable") => {
                    let actif = if m == "enable" { "1" } else { "0" };
                    for ((cid, cty), p) in e.evenements_couche.iter_mut() {
                        if *cty == ty && stella_scene::couche::est_dans(cid, &id) {
                            p.retain(|(k, _)| k != "@actif");
                            p.push(("@actif".into(), actif.into()));
                        }
                    }
                }
                "init" => {
                    e.evenements_couche.insert((id, ty), b.params.clone());
                }
                m => {
                    let m = m.to_string();
                    e.manque("lyevent", &m, || format!("mode inconnu {:?}", b.params));
                }
            }
        }
        "mouse" => {
            let mut e = etat.borrow_mut();
            if let (Some(x), Some(y)) = (nombre(b, "left"), nombre(b, "top")) {
                e.entrees.souris = (x, y);
            }
        }

        // ---------------------------------------------------------------- couches
        "lyc" => {
            let mut e = etat.borrow_mut();
            let Some(id) = b.param("id").map(str::to_string) else {
                e.manque("lyc", "sans id", String::new);
                return Ok(());
            };
            let fichier = b.param("file").map(|f| image(&e, f));
            if let Some(f) = &fichier
                && f.is_empty()
            {
                e.manque("image", b.param("file").unwrap_or(""), || "image introuvable".into());
            }
            let props: Vec<(String, String)> =
                b.params.iter().filter(|(k, _)| k != "id" && k != "file" && k != "eq").cloned().collect();
            e.tracer(format!("lyc {id} {}", fichier.clone().unwrap_or_default()));
            e.scene.creer_couche(&id, fichier, &props);
        }
        "lyprop" => {
            let mut e = etat.borrow_mut();
            let Some(id) = b.param("id").map(str::to_string) else { return Ok(()) };
            let props: Vec<(String, String)> = b.params.iter().filter(|(k, _)| k != "id" && k != "eq").cloned().collect();
            if !e.scene.modifier(&id, &props) {
                e.manque("lyprop", "couche absente", || format!("couche {id}"));
            }
        }
        "lydel" => {
            let mut e = etat.borrow_mut();
            if let Some(id) = b.param("id") {
                let n = e.scene.supprimer(id);
                if n > 0 {
                    e.tracer(format!("lydel {id} ({n})"));
                }
            }
        }
        "lytween" => {
            let mut e = etat.borrow_mut();
            let (Some(id), Some(p)) = (b.param("id"), b.param("param")) else { return Ok(()) };
            let fin = (b.param("handler").is_some()).then(|| b.params.clone());
            let saut = e.saut;
            // Un seul des trois est lu : `loop`, sinon `repeat`, sinon `yoyo` (n trajets en plus).
            let (boucle, yoyo) = match (nombre(b, "loop"), nombre(b, "repeat"), nombre(b, "yoyo")) {
                (Some(n), _, _) | (None, Some(n), _) => (n as i64, false),
                (None, None, Some(n)) => (n as i64, n != 0.0),
                _ => (0, false),
            };
            let t = Tween {
                couche: id.to_string(),
                propriete: p.to_string(),
                de: nombre(b, "from").unwrap_or_else(|| {
                    e.scene.couches.get(id).map(|c| c.nombre_ou(p, stella_scene::Couche::defaut(p))).unwrap_or(0.0)
                }),
                vers: nombre(b, "to").unwrap_or(0.0),
                duree: if saut { 0.0 } else { nombre(b, "time").unwrap_or(0.0) },
                delai: if saut { 0.0 } else { nombre(b, "delay").unwrap_or(0.0) },
                courbe: b.param("ease").unwrap_or("none").to_string(),
                boucle,
                yoyo,
                supprimer: vrai(b, "delete"),
                fin,
                ecoule: 0.0,
                suite: None,
                pause: if saut { 0.0 } else { nombre(b, "loopdelay").unwrap_or(0.0).max(0.0) },
            };
            if stella_scene::tween::courbe(&t.courbe, 0.5).is_none() {
                e.manque("courbe", &t.courbe.clone(), || "courbe inconnue, linéaire employée".into());
            }
            e.scene.ajouter_tween(t);
        }
        "lytweendel" => {
            // Valeur finale posée, tween fini, rappel de fin exécuté.
            let mut e = etat.borrow_mut();
            if let Some(id) = b.param("id") {
                for ev in e.scene.finir_tweens(id, b.param("param")) {
                    if let stella_scene::Evenement::FinTween { fin, .. } = ev {
                        e.empiler_rappel(&fin, false);
                    }
                }
            }
        }
        "tweenset" => etat.borrow_mut().scene.ouvrir_suite(),
        "/tweenset" => etat.borrow_mut().scene.fermer_suite(),
        "flip" => etat.borrow_mut().scene.flip(),
        "trans" => {
            let mut e = etat.borrow_mut();
            let genre = nombre(b, "type").unwrap_or(1.0) as u8;
            let duree = if e.saut { 0.0 } else { nombre(b, "time").unwrap_or(0.0) };
            // `rule` n'est lu que pour `type=2` (exécutable, Rev.3137, gestionnaire de `trans`).
            let regle = if genre == 2 { b.param("rule").map(|r| (r, image(&e, r))) } else { None };
            if let Some((origine, "")) = regle.as_ref().map(|(o, c)| (*o, c.as_str())) {
                // Image de règle introuvable : l'original note l'erreur (en mode débogage
                // seulement) et rend la main aussitôt, sans transition, sans valider l'arbre
                // (pas de flip : les changements restent en préparation jusqu'à la validation
                // suivante) et sans mettre le script en attente.
                e.tracer(format!("trans type=2 time={duree} rule={origine} : règle absente, ignorée"));
                e.manque("règle", origine, || "absente".into());
                return Ok(());
            }
            let regle = regle.map(|(_, c)| c);
            let vague = nombre(b, "vague").unwrap_or(0.0);
            e.tracer(format!("trans type={genre} time={duree}{}", regle.as_deref().map(|r| format!(" rule={r}")).unwrap_or_default()));
            if genre == 0 {
                // Flip immédiat, puis une image sans clic.
                e.scene.flip();
                e.attente = Attente::une_image(e.temps);
                return Ok(());
            }
            e.scene.commencer_transition(genre, duree, regle, vague);
            // La transition met elle-même le script en attente : `input=0` → état 4 ;
            // `input=2` → état 4, sauf en saut (état 2) ; sinon état 2 (un clic la finit).
            let entree = match b.param("input").map(str::trim) {
                Some("0") => false,
                Some("2") => e.saut,
                _ => true,
            };
            e.attente = Attente::Transition { entree };
        }
        "scetween" => {
            let mut e = etat.borrow_mut();
            crate::texte::effet(&mut e, &b.params);
        }
        "scetweendel" => {
            // Arrête les effets de caractères en cours : tout paraît.
            let mut e = etat.borrow_mut();
            let temps = e.scene.temps;
            for m in e.scene.messages.values_mut() {
                m.completer(temps);
            }
        }
        "wordparts" => {
            let mut e = etat.borrow_mut();
            let id = e.scene.message_courant.clone().unwrap_or_default();
            let p = b.param("parts").unwrap_or("").to_string();
            e.scene.messages.entry(id).or_default().mots = if p == "^" { String::new() } else { p };
        }
        "indent" => {
            // Retrait après un caractère ouvrant de `pair` (voir texte.rs) ; `range="0"` coupe.
            // En anglais, la paire est celle du japonais (「」（）『』) : sans effet sur le texte.
            let mut e = etat.borrow_mut();
            let id = e.scene.message_courant.clone().unwrap_or_default();
            let actif = b.param("range").is_some_and(|r| r != "0");
            let paires = if actif { b.param("pair").unwrap_or("").to_string() } else { String::new() };
            let m = e.scene.messages.entry(id).or_default();
            m.retrait_paires = paires;
            m.retrait = 0.0;
        }
        "glyph" => {
            let mut e = etat.borrow_mut();
            let id = e.scene.message_courant.clone().unwrap_or_default();
            let n = |k: &str| nombre(b, k).unwrap_or(0.0) as f32;
            let icone = match (b.param("layer"), b.param("homing")) {
                (Some(l), Some(h)) if h != "0" => Some((l.to_string(), n("left"), n("top"))),
                _ => None,
            };
            e.scene.messages.entry(id.clone()).or_default().icone = icone;
            crate::texte::suivre_icone(&mut e, &id);
        }
        "anime" => {
            let mut e = etat.borrow_mut();
            let Some(id) = b.param("id").map(str::to_string) else { return Ok(()) };
            match b.param("mode").unwrap_or("") {
                "init" => {
                    let fichier = b.param("file").map(|f| image(&e, f));
                    let clip = b.param("clip").unwrap_or("").to_string();
                    let props = vec![("clip".to_string(), clip.clone())];
                    if e.scene.existe(&id) {
                        if let Some(c) = e.scene.couches.get_mut(&id) {
                            c.fichier = fichier.clone();
                        }
                        e.scene.modifier(&id, &props);
                    } else {
                        e.scene.creer_couche(&id, fichier.clone(), &props);
                    }
                    let boucle = nombre(b, "loop").map(|v| v as i64);
                    let cadre = stella_scene::anime::Cadre { fichier, clip };
                    e.scene.animes.insert(id, stella_scene::Anime::init(cadre, boucle));
                }
                "add" => {
                    let t = nombre(b, "time").unwrap_or(0.0).max(0.0) as u32;
                    let fichier = b.param("file").map(|f| image(&e, f));
                    let clip = b.param("clip").unwrap_or("").to_string();
                    if let Some(a) = e.scene.animes.get_mut(&id) {
                        a.ajouter(stella_scene::anime::Cadre { fichier, clip }, t);
                    }
                }
                "end" => {
                    let t = nombre(b, "time").unwrap_or(0.0).max(0.0) as u32;
                    if let Some(a) = e.scene.animes.get_mut(&id) {
                        a.fin(t);
                    }
                }
                m => e.manque("anime", m, || format!("{:?}", b.params)),
            }
        }
        "lyshader" => {
            // Charge un shader sous un nom ; `[lyprop shader=nom]` l'applique (rendu : crate effets).
            let mut e = etat.borrow_mut();
            if let (Some(id), Some(f)) = (b.param("id"), b.param("file")) {
                e.tracer(format!("lyshader {id} {f}"));
                e.scene.shaders.insert(id.to_string(), f.to_string());
            }
        }
        "lyprop2" => {
            let mut e = etat.borrow_mut();
            e.tracer(format!("{nom} {:?}", b.params));
            e.manque("effet", nom, || format!("{:?}", b.params));
        }
        "caption" => {
            let mut e = etat.borrow_mut();
            let d = b.param("data").unwrap_or("").to_string();
            e.tracer(format!("caption {d}"));
        }

        // ---------------------------------------------------------------- texte
        "chgmsg" => {
            let mut e = etat.borrow_mut();
            let id = b.param("id").unwrap_or("").to_string();
            let avant = e.scene.message_courant.clone().unwrap_or_default();
            e.vars.poser("s.current_message_layer", id.clone());
            e.pile_messages.push(avant);
            e.scene.messages.entry(id.clone()).or_default();
            e.scene.message_courant = Some(id);
            // Crée la couche si elle manque (avec ses propriétés d'avant un `lydel`).
            crate::texte::courant(&mut e);
        }
        "/chgmsg" => {
            let mut e = etat.borrow_mut();
            let avant = e.pile_messages.pop().unwrap_or_default();
            e.vars.poser("s.current_message_layer", avant.clone());
            e.scene.message_courant = Some(avant);
        }
        "print" => {
            let mut e = etat.borrow_mut();
            let d = b.param("data").unwrap_or("").to_string();
            let id = e.scene.message_courant.clone().unwrap_or_default();
            e.tracer(format!("print [{id}] {d}"));
            crate::texte::imprimer(&mut e, &d);
        }
        "rt" => {
            let mut e = etat.borrow_mut();
            let id = e.scene.message_courant.clone().unwrap_or_default();
            let vide = e.scene.messages.get(&id).is_none_or(|m| m.glyphes.last().is_none_or(|g| g.ligne < m.ligne));
            if !(vrai(b, "omitblankline") && vide) {
                crate::texte::imprimer(&mut e, "\n");
            }
        }
        "rp" => crate::texte::effacer(&mut etat.borrow_mut()),
        "font" | "/font" | "fontinit" => {
            let mut e = etat.borrow_mut();
            let id = e.scene.message_courant.clone().unwrap_or_default();
            e.tracer(format!("{nom} [{id}] {:?}", b.params));
            crate::texte::police(&mut e, nom, &b.params);
        }

        // ---------------------------------------------------------------- son et vidéo
        n if crate::sons::BALISES.contains(&n) => {
            crate::sons::executer(&mut etat.borrow_mut(), nom, b);
        }
        "video" => {
            let mut e = etat.borrow_mut();
            let f = b.param("file").unwrap_or("").to_string();
            let mut fichier = e.resoudre(&f);
            // Films plein écran du profil Windows (`movie/<nom>.dat`, WMV3 1080p, illisibles
            // par MediaCodec) : la conversion 1080p faite par le joueur (outil
            // `stella-films-1080p`) si elle existe, dans le dossier `STELLA_FILMS_HD` puis dans
            // `movie/hd/` ; sinon le MP4 720p du profil mobile (`movie/mb/<nom>.mp4`). Une version
            // dont la durée est illisible cède la place à la suivante (le rendu fait de même si
            // elle ne donne pas sa première image).
            if let Some(nom) = fichier.strip_prefix("movie/").and_then(|n| n.strip_suffix(".dat")).map(str::to_string) {
                let externe = std::env::var_os("STELLA_FILMS_HD").map(|d| std::path::Path::new(&d).join(format!("{nom}.mp4"))).filter(|p| p.is_file());
                let mut candidats: Vec<String> = externe.map(|p| p.to_string_lossy().into_owned()).into_iter().collect();
                candidats.extend(["hd", "mb"].iter().map(|d| format!("movie/{d}/{nom}.mp4")).filter(|m| e.vfs.existe(m)));
                let mut choisi = None;
                for (i, c) in candidats.iter().enumerate() {
                    if crate::medias::duree_video(&e.vfs, c).is_some() {
                        choisi = Some(c.clone());
                        break;
                    }
                    if let Some(suivant) = candidats.get(i + 1) {
                        e.tracer(format!("vidéo {c} : durée illisible, {suivant} essayée à la place"));
                    }
                }
                if let Some(c) = choisi.or_else(|| candidats.first().cloned()) {
                    fichier = c;
                }
            }
            let duree = crate::medias::duree_video(&e.vfs, &fichier);
            if duree.is_none() {
                // « absente » : fichier qui manque à l'archive du jeu lui-même (ainsi
                // `ef_warning.ogv` et `ef_noise3.ogv`) ; une vidéo de couche absente laisse la
                // couche vide, sans attente, comme l'original.
                let raison = if e.vfs.existe(&fichier) { "illisible (durée inconnue)" } else { "absente" };
                e.manque("vidéo", &fichier, || raison.into());
                if b.param("id").is_none() {
                    // Vidéo plein écran absente ou illisible : le script continue comme si elle
                    // était finie (sinon il attendrait une fin qui ne vient jamais).
                    e.tracer(format!("vidéo {fichier} {raison} : passée"));
                    return Ok(());
                }
            }
            e.tracer(format!("vidéo {fichier} couche={}", b.param("id").unwrap_or("-")));
            let v = Video {
                fichier,
                couche: b.param("id").map(str::to_string),
                boucle: vrai(b, "loop"),
                passable: b.param("skip").map(|v| v != "0").unwrap_or(true),
                debut: e.scene.temps,
                duree,
                finie: false,
            };
            match v.couche.clone() {
                Some(id) => {
                    // La vidéo devient l'image de la couche ; `loop` : nombre de lectures (-1 infini).
                    let mut v = v;
                    v.boucle = nombre(b, "loop").is_some_and(|n| n < 0.0 || n > 1.0);
                    // La couche est recréée comme par `lyc` : ses propriétés repartent des
                    // valeurs par défaut. Constaté sur la capture de l'original logo/g-14 :
                    // `ef_monitor02_off` posée sur la couche de `ef_warning` (agrandie à 200 %,
                    // mode écran) paraît à 100 %, en mode normal.
                    e.scene.creer_couche(&id, None, &[]);
                    e.scene.videos.insert(id, v);
                }
                None => {
                    if !v.boucle {
                        // Vidéo plein écran : le script attend sa fin.
                        e.attente = Attente::Video { entree: v.passable };
                    }
                    e.scene.video = Some(v);
                }
            }
        }

        // ---------------------------------------------------------------- sauvegardes
        "save" => crate::sauvegarde::balise_save(lua, etat, b),
        "load" => crate::sauvegarde::balise_load(lua, etat, b),
        "savess" => crate::sauvegarde::balise_savess(etat, b),
        "file" => crate::sauvegarde::balise_file(etat, b),
        // `[takess]` : garde l'écran affiché (avant l'ouverture d'un menu) pour `[savess]`.
        "takess" => {
            let mut e = etat.borrow_mut();
            let s = Box::new(e.scene.clone());
            e.instantane = Some(s);
        }

        // ---------------------------------------------------------------- inconnues
        _ => {
            let o = match origine {
                Origine::Script => "script",
                Origine::File => "file",
                Origine::Lua => "e:tag",
            };
            etat.borrow_mut().manque("balise", nom, || format!("depuis {o}, paramètres {:?}", b.params));
        }
    }
    Ok(())
}

/// Chemin d'image : chemin magique résolu, extension ajoutée si elle manque.
pub fn image(e: &crate::moteur::Etat, f: &str) -> String {
    let c = e.resoudre(f);
    if e.vfs.existe(&c) {
        return c;
    }
    for ext in [".png", ".jpg", ".jpeg"] {
        let x = format!("{c}{ext}");
        if e.vfs.existe(&x) {
            return x;
        }
    }
    // Vignette demandée par `[savess]` dans cette image, écrite à la fin de l'image : le
    // rendu la lira dès qu'elle existe.
    for x in [c.clone(), format!("{c}.png")] {
        if let Some(p) = e.vfs.chemin_sauvegarde(&x)
            && e.sauvegarde.vignettes.iter().any(|(v, _, _)| *v == p)
        {
            return x;
        }
    }
    String::new()
}

/// `[wait]` (gestionnaire relu dans l'exécutable) : échéance = maintenant + `time` (0 par
/// défaut, l'attente finit alors à l'image suivante) ; `scenario` : fin de l'apparition du
/// texte ; `se` : fin du son (inconnu : pas d'attente) ; `video` : fin de la vidéo.
/// `input="1"` → état 1 (un clic la finit, et affiche tout le texte) ; `"2"` → pas
/// d'attente en saut, sinon état 4 ; absent ou autre → état 4.
fn attendre(lua: &Lua, etat: &Partage, b: &Balise) {
    let entree = {
        let mut e = etat.borrow_mut();
        let entree = match b.param("input").map(str::trim) {
            Some("1") => true,
            Some("2") if e.saut => return,
            _ => false,
        };
        let son = match b.param("se") {
            Some(se) => {
                let p = format!("se.{se}");
                if !e.scene.sons.contains_key(&p) {
                    return;
                }
                // `time` court après la fin du son (voir `Attente::Attendre`).
                Some(p)
            }
            None => None,
        };
        let duree = nombre(b, "time").unwrap_or(0.0);
        let fin = if son.is_some() { duree } else { e.temps + duree };
        e.attente = Attente::Attendre { fin, entree, texte: vrai(b, "scenario"), son, video: vrai(b, "video") };
        entree
    };
    if entree {
        gestionnaire(lua, etat, "onClickWaitIn");
    }
}

/// Appelle le gestionnaire Lua d'un événement (`setEventHandler`).
pub fn gestionnaire(lua: &Lua, etat: &Partage, evenement: &str) {
    let f = etat.borrow().gestionnaires.get(evenement).cloned();
    if let Some(f) = f {
        appeler_lua(lua, etat, &f, None);
    }
}

fn variable(etat: &Partage, b: &Balise) {
    let mut e = etat.borrow_mut();
    let Some(nom) = b.param("name").map(str::to_string) else {
        e.manque("var", "sans name", || format!("{:?}", b.params));
        return;
    };
    if let Some(sys) = b.param("system") {
        crate::systeme::fonction(&mut e, &nom, sys, b);
        return;
    }
    if let Some(d) = b.param("data") {
        // « $expression » : calculée par le moteur (cond() et set_eval d'adv/system.lua).
        let d = if d.starts_with('$') {
            let r = {
                let vars = &e.vars;
                crate::variables::substituer(d, &|n| vars.lire(n).unwrap_or("0").to_string())
            };
            r.unwrap_or_else(|err| {
                e.manque("expression", d, || err);
                String::new()
            })
        } else {
            d.to_string()
        };
        e.vars.poser(&nom, d);
    } else {
        e.manque("var", "sans data ni system", || format!("{:?}", b.params));
    }
}

fn exec(etat: &Partage, b: &Balise) {
    let mut e = etat.borrow_mut();
    let c = b.param("command").unwrap_or("");
    match c {
        "skip" => {
            // `mode` absent bascule ; accepté même sans permission.
            let actif = b.param("mode").map(|m| m != "0").unwrap_or(!e.saut_commande);
            e.commander_saut(actif, true);
            if e.saut {
                e.scene.finir_transition();
            }
        }
        "automode" => crate::automatique::exec(&mut e, b),
        "fullscreen" | "minimize" => {
            // Fenêtre : rien à faire sans fenêtre ; noté pour la future fenêtre SDL.
            e.manque("exec", c, || "commande de fenêtre sans effet".into());
        }
        _ => e.manque("exec", c, || format!("{:?}", b.params)),
    }
}

fn appel_natif(etat: &Partage, b: &Balise) {
    let mut e = etat.borrow_mut();
    let module = b.param("module").unwrap_or("").to_string();
    let methode = b.param("method").unwrap_or("").to_string();
    let resultat = b.param("result").unwrap_or("t.result").to_string();
    let r: Option<String> = if crate::steam::est_module_steam(&module, e.module_steam.as_deref()) {
        crate::steam::appel_natif(&methode, e.achat.is_some()).map(str::to_string)
    } else if module.to_lowercase().starts_with("iarsys") {
        // Module de fenêtre de l'édition Windows.
        match methode.as_str() {
            "GetExecName" => crate::systeme::nom_executable(&e.vfs),
            "GetDllVersion" => Some("1".into()),
            "GetDesktopSize" => Some(format!("{},{}", e.scene.largeur, e.scene.hauteur)),
            _ => None,
        }
    } else {
        None
    };
    match r {
        Some(v) => e.vars.poser(&resultat, v),
        None => {
            e.manque("callnative", &format!("{module}:{methode}"), || format!("{:?}", b.params));
            e.vars.poser(&resultat, "");
        }
    }
}

/// Texte d'un nombre pour les variables système.
pub fn n(v: f64) -> String {
    texte_nombre(v)
}

pub fn table_vide(lua: &Lua) -> Value {
    lua.create_table().map(Value::Table).unwrap_or(Value::Nil)
}
