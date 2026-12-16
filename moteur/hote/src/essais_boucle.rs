//! Essais de la boucle d'exécution, sans données du jeu : scripts `.iet` fabriqués ici.
//! Un essai par point de la relecture de la spécification (points 1 à 8, le 5 dans
//! `stella-texte` et le 7 dans `stella-scene::tween`).

use crate::moteur::{Attente, Cadre, Config, Etat, Partage, executer_script};
use crate::{natives, objet_e};
use mlua::Lua;
use std::cell::RefCell;
use std::rc::Rc;
use stella_donnees::{Balise, Script, Vfs, vfs::normaliser};
use stella_scene::{Glyphe, Message};

/// Image de 60 Hz.
const IMAGE: f64 = 1000.0 / 60.0;

fn essai(scripts: &[(&str, &str)]) -> (Lua, Partage) {
    let vide = std::env::temp_dir().join(format!("stella-essai-vide-{}", std::process::id()));
    std::fs::create_dir_all(&vide).unwrap();
    let config = Config {
        achat: crate::ticket::Achat::pour(&vide),
        dossier_jeu: vide.clone(),
        dossier_sauvegarde: vide.join("sav"),
        plateforme: "windows".into(),
        section_ini: "windows".into(),
    };
    let vfs = Rc::new(Vfs::ouvrir(&vide).unwrap());
    let mut e = Etat::nouveau(vfs, config, 1920, 1080);
    for (nom, texte) in scripts {
        let s = Script::lire(nom, texte.as_bytes()).unwrap();
        e.scripts.insert(normaliser(nom), Rc::new(s));
    }
    let premier = scripts[0].0;
    let s = e.scripts[&normaliser(premier)].clone();
    e.pile = vec![Cadre::nouveau(premier.into(), s, 0)];
    let etat = Rc::new(RefCell::new(e));
    let lua = Lua::new();
    let o = objet_e::installer(&lua, &etat).unwrap();
    lua.set_named_registry_value("stella_e", o).unwrap();
    lua.globals().set("e", lua.named_registry_value::<mlua::Value>("stella_e").unwrap()).unwrap();
    (lua, etat)
}

fn balise(nom: &str, params: &[(&str, &str)]) -> Balise {
    Balise { nom: nom.into(), params: params.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(), ligne: 1 }
}

fn image(lua: &Lua, etat: &Partage) {
    etat.borrow_mut().temps += IMAGE;
    etat.borrow_mut().pas_image = 0;
    executer_script(lua, etat).unwrap();
}

fn natif(lua: &Lua, etat: &Partage, nom: &str, params: &[(&str, &str)]) {
    natives::executer(lua, etat, &balise(nom, params), crate::moteur::Origine::Script).unwrap();
}

/// Point 1 : file et attente propres à chaque niveau ; `call` empile un niveau neuf,
/// `return` restaure l'attente interrompue, `jump` perd la file.
#[test]
fn point1_niveaux_de_pile() {
    let (lua, etat) = essai(&[("a.iet", "[stop]\n"), ("b.iet", "*l\n[stop]\n")]);
    {
        let mut e = etat.borrow_mut();
        e.attente = Attente::Clic;
        e.file.push_back(balise("lydel", &[("id", "1")]));
        e.appeler(Some("b.iet"), Some("l")).unwrap();
        assert_eq!(e.pile.len(), 2);
        assert!(e.file.is_empty(), "niveau neuf : file vide");
        assert_eq!(e.attente, Attente::Aucune, "niveau neuf : état 0");
    }
    // `reservedCommands` du niveau d'en dessous.
    let n: i64 = lua.load("return #e:getScriptStack()[1].reservedCommands").eval().unwrap();
    assert_eq!(n, 1);
    {
        let mut e = etat.borrow_mut();
        e.attente = Attente::Arret;
        e.retourner().unwrap();
        assert_eq!(e.attente, Attente::Clic, "return restaure l'attente interrompue");
        assert_eq!(e.file.len(), 1, "return restaure la file");
        e.sauter(Some("b.iet"), Some("l")).unwrap();
        assert!(e.file.is_empty(), "jump perd la file");
        assert_eq!(e.attente, Attente::Aucune);
        // `return` sur le dernier niveau : fin du programme.
        e.retourner().unwrap();
        assert!(e.sortie.is_some());
    }
    // Un rappel ouvre un niveau sans fichier, refermé par un `return` implicite.
    let (lua, etat) = essai(&[("a.iet", "[stop]\n")]);
    lua.load("function f() x = 1 end").exec().unwrap();
    {
        let mut e = etat.borrow_mut();
        e.attente = Attente::Clic;
        let p = vec![("handler".to_string(), "calllua".to_string()), ("function".to_string(), "f".to_string())];
        e.empiler_rappel(&p, false);
        assert_eq!(e.pile.last().unwrap().fichier, "");
    }
    executer_script(&lua, &etat).unwrap();
    assert_eq!(lua.load("return x").eval::<i64>().unwrap(), 1);
    assert_eq!(etat.borrow().pile.len(), 1);
    assert_eq!(etat.borrow().attente, Attente::Clic, "attente de clic retrouvée après le rappel");
}

/// Point 2 : `[wait]` sans condition dure une image et ne prend pas de clic.
#[test]
fn point2_wait_sans_condition() {
    let (lua, etat) = essai(&[("a.iet", "[stop]\n")]);
    natif(&lua, &etat, "wait", &[]);
    let mut e = etat.borrow_mut();
    assert_eq!(e.statut_script(), 4);
    assert!(!e.clic(), "pas de clic dans l'état 4");
    assert!(!e.attente_finie(), "pas finie dans la même image");
    e.temps += IMAGE;
    assert!(e.attente_finie(), "finie à l'image suivante");
}

fn message_en_cours(etat: &Partage) {
    let mut e = etat.borrow_mut();
    let mut m = Message::default();
    for (i, c) in "abc".chars().enumerate() {
        m.glyphes.push(Glyphe { c, x: i as f32 * 10.0, avance: 10.0, ligne: 0, style: 0, debut: 1000.0 * i as f64 });
    }
    e.scene.messages.insert("adv01".into(), m);
}

/// Point 3 : `[wait scenario=1 input=1]` finit avec l'apparition du texte ; un clic
/// affiche tout et pose `s.clickskip` ; le clic de page est `[@]`.
#[test]
fn point3_wait_scenario() {
    let (lua, etat) = essai(&[("a.iet", "[stop]\n")]);
    message_en_cours(&etat);
    natif(&lua, &etat, "wait", &[("scenario", "1"), ("input", "1"), ("time", "0")]);
    {
        let mut e = etat.borrow_mut();
        assert_eq!(e.statut_script(), 1);
        e.temps += IMAGE;
        assert!(!e.attente_finie(), "texte encore en cours");
        assert!(e.clic());
        assert!(e.texte_paru(), "le clic affiche tout");
        assert_eq!(e.vars.lire("s.clickskip"), Some("1"));
        assert_eq!(e.attente, Attente::Aucune);
    }
    // Sans clic, la fin de l'apparition suffit.
    let (lua, etat) = essai(&[("a.iet", "[stop]\n")]);
    message_en_cours(&etat);
    natif(&lua, &etat, "wait", &[("scenario", "1"), ("input", "1")]);
    {
        let mut e = etat.borrow_mut();
        e.scene.temps = 5000.0;
        e.temps += IMAGE;
        assert!(e.attente_finie());
    }
    natif(&lua, &etat, "@", &[]);
    let mut e = etat.borrow_mut();
    e.temps += 1e6;
    assert!(!e.attente_finie(), "[@] n'attend qu'un clic");
    assert!(e.clic());
}

/// Point 4 : `getScriptWaitReason().time` est l'échéance absolue sur l'horloge de `e:now()`.
#[test]
fn point4_raison_echeance() {
    let (lua, etat) = essai(&[("a.iet", "[stop]\n")]);
    etat.borrow_mut().temps = 1000.0;
    natif(&lua, &etat, "wait", &[("time", "500"), ("input", "1")]);
    let (t, maintenant): (i64, i64) =
        lua.load("local r = e:getScriptWaitReason() return r.time, e:now()").eval().unwrap();
    assert_eq!(t, 1500);
    assert_eq!(t - maintenant, 500);
}

/// Point 6 : `lytweendel` pose la valeur finale et exécute le rappel de fin.
#[test]
fn point6_lytweendel() {
    let (lua, etat) = essai(&[("a.iet", "[stop]\n")]);
    lua.load("function fin() fini = 1 end").exec().unwrap();
    natif(&lua, &etat, "lyc", &[("id", "5")]);
    natif(
        &lua,
        &etat,
        "lytween",
        &[("id", "5"), ("param", "left"), ("from", "0"), ("to", "300"), ("time", "1000"), ("handler", "calllua"), ("function", "fin")],
    );
    natif(&lua, &etat, "lytweendel", &[("id", "5")]);
    assert_eq!(etat.borrow().scene.couches["5"].proprietes["left"], "300");
    executer_script(&lua, &etat).unwrap();
    assert_eq!(lua.load("return fini").eval::<i64>().unwrap(), 1);
}

/// Point 8 : fin d'attente testée avant d'exécuter, suite dans la même image ; une
/// `[trans]` finie par un clic reprend à l'image suivante.
#[test]
fn point8_ordre_par_image() {
    let (lua, etat) = essai(&[("a.iet", "[wait time=0]\n[lua]\nx = 1\n[/lua]\n[stop]\n")]);
    executer_script(&lua, &etat).unwrap();
    assert_eq!(etat.borrow().statut_script(), 4);
    assert!(lua.load("return x").eval::<Option<i64>>().unwrap().is_none());
    image(&lua, &etat);
    assert_eq!(lua.load("return x").eval::<i64>().unwrap(), 1, "suite dans l'image où l'attente finit");
    assert_eq!(etat.borrow().attente, Attente::Arret);

    let (lua, etat) = essai(&[("a.iet", "[trans type=1 time=1000]\n[lua]\ny = 1\n[/lua]\n[stop]\n")]);
    executer_script(&lua, &etat).unwrap();
    assert_eq!(etat.borrow().statut_script(), 2);
    assert!(etat.borrow_mut().clic() == false);
    executer_script(&lua, &etat).unwrap();
    assert!(lua.load("return y").eval::<Option<i64>>().unwrap().is_none(), "pas dans l'image du clic");
    assert_eq!(etat.borrow().vars.lire("s.clickskip"), Some("1"));
    image(&lua, &etat);
    assert_eq!(lua.load("return y").eval::<i64>().unwrap(), 1);
}

/// Point 5 : `size` est la hauteur montante + descendante ; à 48, cadratin de 33,4 px et
/// majuscule de 24 px (mesurée sur les captures de l'original). Lit la police dans la
/// copie du joueur (`STELLA_JEU`) ; sauté sans elle.
#[test]
fn point5_taille_du_texte() {
    let Some(d) = std::env::var_os("STELLA_JEU") else {
        eprintln!("STELLA_JEU absent : essai sauté");
        return;
    };
    let vfs = Vfs::ouvrir(std::path::Path::new(&d)).unwrap();
    let mut p = stella_texte::Polices::default();
    let f = p.police("font/notoserifjp-medium.otf", &|c| vfs.lire(c).ok()).expect("police");
    use ab_glyph::{Font, ScaleFont};
    let s = f.as_scaled(stella_texte::echelle(&f, 48.0));
    let em = s.h_scale_factor() * f.units_per_em().unwrap();
    assert!((em - 33.4).abs() < 0.05, "cadratin {em}");
    let t = stella_texte::tracer(&f, 48.0, 'I').unwrap();
    assert!((23..=25).contains(&t.hauteur), "majuscule {} px", t.hauteur);
}

/// Expressions `$…` dans un script à balises : `[if estimate]` (first.iet:38), `[jump cond]`
/// (ui.asb:158, 192, 224) et une valeur concaténée (ui.asb:122). Le `jump` natif ignore
/// `cond` ici (c'est le filtre Lua `tags.jump` du jeu qui le lit) ; on vérifie donc la
/// valeur reçue par la balise à travers `[var data=…]`, qui la range telle quelle.
#[test]
fn expressions_dollar_dans_les_balises() {
    let script = "[var name=\"t.check\" data=\"0\"]\n\
                  [var name=\"t.path\" data=\"m\"]\n\
                  [if estimate=\"$t.load != 0\"][var name=\"t.charge\" data=\"1\"][/if]\n\
                  [if estimate=\"$t.check==0\"][var name=\"t.encore\" data=\"1\"][/if]\n\
                  [var name=\"t.fichier\" data=\"$t.path+'02'\"]\n\
                  [var name=\"t.c1\" data=\"$t.check==0\"]\n\
                  [var name=\"t.brut\" data=\"$t.path\"]\n\
                  [stop]\n";
    let (lua, etat) = essai(&[("a.iet", script)]);
    image(&lua, &etat);
    let e = etat.borrow();
    assert_eq!(e.vars.lire("t.charge"), None, "t.load jamais posée : pas de chargement");
    assert_eq!(e.vars.lire("t.encore"), Some("1"));
    assert_eq!(e.vars.lire("t.fichier"), Some("m02"));
    assert_eq!(e.vars.lire("t.c1"), Some("1"));
    assert_eq!(e.vars.lire("t.brut"), Some("m"));
}

/// Règle du texte tirée de l'exécutable : avance FreeType tronquée, cellule élargie de
/// `2 × outline + shadow + kerning`, montante entière. Valeurs constatées sur l'original :
/// « f » de 14 px dans la fenêtre de texte, lignes de base à `top + 188 − 140`
/// (fenêtre), `top + 35` (historique), `top + 36` (dialogue). Sauté sans `STELLA_JEU`.
#[test]
fn regle_du_texte_de_l_executable() {
    let Some(d) = std::env::var_os("STELLA_JEU") else {
        eprintln!("STELLA_JEU absent : essai sauté");
        return;
    };
    let vfs = Vfs::ouvrir(std::path::Path::new(&d)).unwrap();
    let mut p = stella_texte::Polices::default();
    let f = p.police("font/notoserifjp-medium.otf", &|c| vfs.lire(c).ok()).expect("police");
    let style = |v: &[(&str, &str)]| v.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect::<std::collections::BTreeMap<_, _>>();
    let fenetre = style(&[("size", "48"), ("shadow", "1"), ("outline", "1"), ("spacetop", "0"), ("spacemiddle", "-10"), ("spacebottom", "0"), ("kerning", "-2"), ("rubysize", "18"), ("rubyoutline", "1"), ("top", "140")]);
    let avance_f = stella_texte::freetype::avance(&f, 48.0, 'f');
    assert_eq!(avance_f, 13);
    assert_eq!(stella_texte::ligne::largeur(&fenetre, avance_f as f32), 14.0);
    assert_eq!(stella_texte::ligne::pas(&fenetre), 61.0);
    assert_eq!(stella_texte::ligne::base(&fenetre, 0, stella_texte::freetype::montante(&f, 48.0) as f32), 188.0);
    let historique = style(&[("size", "40"), ("outline", "1"), ("spacetop", "0"), ("spacemiddle", "-12"), ("spacebottom", "-10"), ("kerning", "-1"), ("rubysize", "12"), ("rubyoutline", "1")]);
    assert_eq!(stella_texte::ligne::base(&historique, 0, stella_texte::freetype::montante(&f, 40.0) as f32), 35.0);
    let dialogue = style(&[("size", "46"), ("spacetop", "0"), ("spacemiddle", "0"), ("spacebottom", "0"), ("kerning", "0"), ("rubysize", "0")]);
    assert_eq!(stella_texte::ligne::base(&dialogue, 0, stella_texte::freetype::montante(&f, 46.0) as f32), 36.0);
}

/// Saut tenu : toute touche du rôle 14 (`keyconfig`) le déclenche, dont 140 (trois doigts
/// sur l'écran) ; `keys=""` le coupe ; sans déclaration, Ctrl.
#[test]
fn saut_tenu_role_14() {
    let (lua, etat) = essai(&[("a.iet", "[stop]\n")]);
    let m = crate::Moteur { lua, etat: etat.clone(), script_depart: String::new() };
    let tenir = |k: Option<i64>| {
        let mut e = etat.borrow_mut();
        e.entrees.nouvelle_image();
        e.entrees.tenues = k.into_iter().collect();
    };
    let saut = || etat.borrow().vars.lire("s.status.controlskip").map(str::to_string);
    // Sans rôle déclaré : Ctrl.
    tenir(Some(17));
    m.saut_par_ctrl();
    assert_eq!(saut().as_deref(), Some("1"));
    tenir(None);
    m.saut_par_ctrl();
    assert_eq!(saut().as_deref(), Some("0"));
    natif(&m.lua, &etat, "keyconfig", &[("role", "14"), ("keys", "17,117,140,261")]);
    for k in [140, 117, 261, 17] {
        tenir(Some(k));
        m.saut_par_ctrl();
        assert_eq!(saut().as_deref(), Some("1"), "touche {k}");
        tenir(None);
        m.saut_par_ctrl();
        assert_eq!(saut().as_deref(), Some("0"), "touche {k} lâchée");
    }
    // Rôle coupé : 140 tenu ne fait plus rien ; coupé pendant l'appui, le saut s'arrête.
    tenir(Some(140));
    m.saut_par_ctrl();
    natif(&m.lua, &etat, "keyconfig", &[("role", "14"), ("keys", "")]);
    tenir(Some(140));
    m.saut_par_ctrl();
    assert_eq!(saut().as_deref(), Some("0"));
}

/// Vidéo plein écran absente : pas d'attente, le script continue ; illisible en route :
/// `Moteur::video_illisible` la termine.
#[test]
fn video_plein_ecran_absente() {
    let (lua, etat) = essai(&[("a.iet", "[stop]\n")]);
    natif(&lua, &etat, "video", &[("file", "movie/mb/op01.mp4")]);
    {
        let e = etat.borrow();
        assert!(e.scene.video.is_none(), "rien à lire");
        assert!(!matches!(e.attente, Attente::Video { .. }), "pas d'attente sans fichier");
    }
    // Décodage interrompu : la vidéo en cours s'arrête, l'attente se termine.
    {
        let mut e = etat.borrow_mut();
        e.scene.video = Some(stella_scene::Video {
            fichier: "movie/mb/op01.mp4".into(),
            couche: None,
            boucle: false,
            passable: true,
            debut: 0.0,
            duree: Some(60_000.0),
            finie: false,
        });
        e.attente = Attente::Video { entree: true };
    }
    let m = crate::Moteur { lua, etat: etat.clone(), script_depart: String::new() };
    assert!(!m.video_illisible("movie/autre.mp4", "essai"));
    assert!(m.video_illisible("movie/mb/op01.mp4", "essai"));
    assert!(etat.borrow_mut().attente_finie());
}

/// Film passable : une touche du rôle 1 (posé par le script avant le film) le passe ; une
/// touche hors du rôle, ou un film qui ne se passe pas (`skip=0`), ne fait rien.
#[test]
fn film_passe_par_le_role_1() {
    for (passable, touche, passe) in [(true, 2i64, true), (true, 27, true), (true, 5, false), (false, 2, false)] {
        let (lua, etat) = essai(&[("a.iet", "[stop]\n")]);
        let m = crate::Moteur { lua, etat: etat.clone(), script_depart: String::new() };
        natif(&m.lua, &etat, "keyconfig", &[("role", "1"), ("keys", "2,8,27")]);
        {
            let mut e = etat.borrow_mut();
            e.scene.video = Some(stella_scene::Video {
                fichier: "movie/mb/op01.mp4".into(),
                couche: None,
                boucle: false,
                passable,
                debut: 0.0,
                duree: Some(60_000.0),
                finie: false,
            });
            e.attente = Attente::Video { entree: passable };
            e.entrees.nouvelle_image();
            e.entrees.tenues.insert(touche);
        }
        m.appuis();
        let e = etat.borrow();
        assert_eq!(e.scene.video.is_none(), passe, "passable {passable}, touche {touche}");
        assert_eq!(matches!(e.attente, Attente::Video { .. }), !passe, "passable {passable}, touche {touche}");
    }
}

/// `trans type=2` dont l'image de règle manque (13_3, bloc 81, `sig_241`) : comme
/// l'exécutable, ni transition, ni validation de l'arbre, ni attente ; le nom d'origine
/// est noté au journal comme « absente ».
#[test]
fn trans_regle_absente() {
    let (lua, etat) = essai(&[("a.iet", "[stop]\n")]);
    etat.borrow_mut().scene.creer_couche("1.0.0", None, &[]);
    natif(&lua, &etat, "trans", &[("type", "2"), ("time", "500"), ("rule", "image/rule/sig_241.png"), ("vague", "64")]);
    let e = etat.borrow();
    assert!(e.scene.transition.is_none(), "pas de transition");
    assert!(!e.scene.affichage().contains_key("1.0.0"), "arbre non validé : la couche reste en préparation");
    assert!(!matches!(e.attente, Attente::Transition { .. }), "le script n'attend pas");
    let m = e.journal.manques.get(&("règle".to_string(), "image/rule/sig_241.png".to_string()));
    assert!(m.is_some_and(|(c, _)| c.starts_with("absente")), "journal : {:?}", e.journal.manques);
    drop(e);
    // La validation suivante montre la couche, sans transition.
    natif(&lua, &etat, "trans", &[("type", "1"), ("time", "0")]);
    assert!(etat.borrow().scene.affichage().contains_key("1.0.0"));
}

/// Un appui qui tombe dans l'image où le survol empile un rappel (`rollout`) n'est pas
/// perdu : gardé pendant que ce rappel tourne, il part dès que l'état revient à `[stop]`.
/// Clic droit (2), molette (136), toucher (139) par `setonpush`, clic gauche par le rôle 0.
#[test]
fn appui_pendant_un_rappel() {
    for touche in [2i64, 136, 139, 1] {
        // Clic gauche : attente de clic `[l]`, que le clic gardé doit finir.
        let script = if touche == 1 { "[l]\n[stop]\n" } else { "[stop]\n" };
        let (lua, etat) = essai(&[("a.iet", script)]);
        lua.load("appels = {} function sortie(e, p) table.insert(appels, 'sortie') end function touche(e, p) table.insert(appels, 'touche ' .. p.key) end").exec().unwrap();
        let m = crate::Moteur { lua, etat: etat.clone(), script_depart: String::new() };
        natif(&m.lua, &etat, "keyconfig", &[("role", "0"), ("keys", "1,13")]);
        if touche != 1 {
            natif(&m.lua, &etat, "setonpush", &[("key", &touche.to_string()), ("handler", "calllua"), ("function", "touche")]);
        }
        // Image 1 : le script atteint `[stop]`.
        image(&m.lua, &etat);
        assert_eq!(etat.borrow().statut_script(), if touche == 1 { 1 } else { 3 });
        // Image 2 : le pointeur quitte un bouton (rappel empilé) et la touche est appuyée.
        etat.borrow_mut().entrees.nouvelle_image();
        etat.borrow_mut().empiler_rappel(&[("handler".into(), "calllua".into()), ("function".into(), "sortie".into())], false);
        etat.borrow_mut().entrees.tenues.insert(touche);
        m.appuis();
        image(&m.lua, &etat);
        // Image 3 : touche lâchée ; l'appui gardé part.
        etat.borrow_mut().entrees.nouvelle_image();
        m.appuis();
        image(&m.lua, &etat);
        image(&m.lua, &etat);
        let appels: Vec<String> = m.lua.globals().get::<mlua::Table>("appels").unwrap().sequence_values().map(|v| v.unwrap()).collect();
        if touche == 1 {
            assert_eq!(appels, vec!["sortie"], "clic gauche");
            assert_eq!(etat.borrow().statut_script(), 3, "le clic gardé a fini l'attente de clic");
        } else {
            assert_eq!(appels, vec!["sortie".to_string(), format!("touche {touche}")], "touche {touche}");
        }
        assert!(etat.borrow().appuis_differes.0.is_empty());
    }
}

/// Saut au contrôle : Ctrl (sans rôle déclaré) ou 140 (rôle 14) tenu fait passer chaque
/// attente de clic tant qu'il est tenu, s'arrête au relâchement ; sans `[skip allow]`,
/// rien ne s'engage, et la permission rendue pendant l'appui l'engage.
#[test]
fn saut_au_controle_tenu() {
    let pages = "[l]\n[wait time=\"50\" input=\"0\"]\n[l]\n[wait time=\"50\" input=\"0\"]\n[l]\n[wait time=\"50\" input=\"0\"]\n[l]\n[stop]\n";
    for touche in [17i64, 140] {
        let (lua, etat) = essai(&[("a.iet", pages)]);
        let m = crate::Moteur { lua, etat: etat.clone(), script_depart: String::new() };
        if touche == 140 {
            natif(&m.lua, &etat, "keyconfig", &[("role", "14"), ("keys", "17,117,140,261")]);
        }
        // Une image : `m.appuis()` (dont le saut au contrôle) puis le script, comme `image`.
        let pas = |tenue: bool| {
            {
                let mut e = etat.borrow_mut();
                e.entrees.nouvelle_image();
                if tenue {
                    e.entrees.tenues.insert(touche);
                }
            }
            m.appuis();
            image(&m.lua, &etat);
        };
        let pc = || etat.borrow().pile.last().unwrap().pc;
        pas(false);
        assert_eq!((etat.borrow().statut_script(), pc()), (1, 1), "premier [l]");
        // Saut interdit : la touche tenue ne fait rien.
        natif(&m.lua, &etat, "skip", &[("allow", "0")]);
        pas(true);
        assert_eq!((etat.borrow().statut_script(), pc()), (1, 1), "saut interdit");
        assert_eq!(etat.borrow().vars.lire("s.status.controlskip"), None);
        // Permission rendue pendant l'appui : le saut s'engage, le [l] passe ; l'attente
        // sans entrée court jusqu'à son échéance, puis le [l] suivant passe aussi.
        natif(&m.lua, &etat, "skip", &[("allow", "1")]);
        pas(true);
        assert_eq!(etat.borrow().vars.lire("s.status.controlskip"), Some("1"));
        assert!(etat.borrow().saut);
        assert_eq!((etat.borrow().statut_script(), pc()), (4, 2), "premier [l] passé");
        for _ in 0..4 {
            pas(true);
        }
        assert_eq!((etat.borrow().statut_script(), pc()), (4, 4), "deuxième [l] passé");
        // Relâché : arrêt au [l] suivant.
        for _ in 0..6 {
            pas(false);
        }
        assert_eq!(etat.borrow().vars.lire("s.status.controlskip"), Some("0"));
        assert!(!etat.borrow().saut);
        assert_eq!((etat.borrow().statut_script(), pc()), (1, 5), "arrêt au troisième [l]");
        // Saut commandé sans permission : noté, sans effet tant que `allow="0"`.
        natif(&m.lua, &etat, "skip", &[("allow", "0")]);
        natif(&m.lua, &etat, "exec", &[("command", "skip"), ("mode", "1")]);
        assert_eq!(etat.borrow().vars.lire("s.status.commandskip"), Some("1"));
        assert!(!etat.borrow().saut);
        natif(&m.lua, &etat, "skip", &[("allow", "1")]);
        natif(&m.lua, &etat, "exec", &[("command", "skip"), ("mode", "1")]);
        assert!(etat.borrow().saut, "saut commandé une fois permis");
    }
}

/// Rythme du saut : au plus une attente passée par image, tenu ou commandé ; un `[@]` dont
/// le texte paraît encore coûte une image de plus (texte affiché en entier d'abord).
#[test]
fn saut_une_attente_par_image() {
    for commande in [false, true] {
        let (lua, etat) = essai(&[("a.iet", "[l]\n[l]\n[l]\n[l]\n[l]\n[stop]\n")]);
        image(&lua, &etat);
        assert_eq!(etat.borrow().pile.last().unwrap().pc, 1);
        if commande {
            natif(&lua, &etat, "exec", &[("command", "skip"), ("mode", "1")]);
        } else {
            let mut e = etat.borrow_mut();
            e.saut_tenu = true;
            e.maj_saut();
        }
        for n in 2..=5 {
            image(&lua, &etat);
            assert_eq!(etat.borrow().pile.last().unwrap().pc, n, "une attente par image (commandé : {commande})");
        }
    }
}

/// Clic pendant que le texte paraît, sur `[l]`/`[@]` : le premier appui l'affiche en entier
/// (`s.clickskip=1`) sans avancer, le second avance ; vaut pour chaque `[l]` d'une réplique,
/// pour toute touche du rôle 0 (clic gauche ou toucher, Entrée) et pour un appui gardé
/// pendant un rappel. Texte déjà entier (« No Delay ») : un seul appui avance.
#[test]
fn clic_pendant_l_apparition() {
    for touche in [1i64, 13] {
        for rappel in [false, true] {
            let (lua, etat) = essai(&[("a.iet", "[l]\n[l]\n[stop]\n")]);
            let m = crate::Moteur { lua, etat: etat.clone(), script_depart: String::new() };
            natif(&m.lua, &etat, "keyconfig", &[("role", "0"), ("keys", "1,13")]);
            image(&m.lua, &etat);
            let pc = || etat.borrow().pile.last().unwrap().pc;
            let appui = |garde: bool| {
                etat.borrow_mut().entrees.nouvelle_image();
                if garde {
                    // Appui arrivé pendant un rappel de couche : gardé, puis traité.
                    etat.borrow_mut().empiler_rappel(&[("handler".into(), "calllua".into()), ("function".into(), "print".into())], false);
                    etat.borrow_mut().entrees.tenues.insert(touche);
                    m.appuis();
                    image(&m.lua, &etat);
                    etat.borrow_mut().entrees.nouvelle_image();
                } else {
                    etat.borrow_mut().entrees.tenues.insert(touche);
                }
                m.appuis();
                image(&m.lua, &etat);
                etat.borrow_mut().entrees.nouvelle_image();
            };
            for page in 1..=2 {
                message_en_cours(&etat);
                etat.borrow_mut().scene.temps = 500.0;
                etat.borrow_mut().vars.poser("s.clickskip", "0".to_string());
                assert!(!etat.borrow().texte_paru());
                appui(rappel);
                assert_eq!(pc(), page, "premier appui : pas d'avance (touche {touche}, rappel {rappel})");
                assert!(etat.borrow().texte_paru(), "texte affiché en entier");
                assert_eq!(etat.borrow().vars.lire("s.clickskip"), Some("1"));
                assert_eq!(etat.borrow().attente, Attente::Clic);
                appui(false);
                assert_eq!(pc(), page + 1, "second appui : avance");
            }
        }
    }
    // Texte entier dès l'écriture (« No Delay ») : un appui avance.
    let (lua, etat) = essai(&[("a.iet", "[l]\n[stop]\n")]);
    image(&lua, &etat);
    message_en_cours(&etat);
    etat.borrow_mut().scene.temps = 5000.0;
    assert!(etat.borrow_mut().clic());
}

/// `getScriptWaitReason` : `time` seulement avec une échéance ; le `wait` du texte
/// (`scenario`), d'une vidéo ou d'un son sans `time` n'en rend pas (le filtre des touches du
/// jeu ne clique pas quand l'échéance est passée).
#[test]
fn raison_sans_echeance() {
    let (lua, etat) = essai(&[("a.iet", "[stop]\n")]);
    message_en_cours(&etat);
    natif(&lua, &etat, "wait", &[("scenario", "1"), ("input", "1"), ("time", "0")]);
    let (t, tt): (Option<i64>, Option<i64>) = lua.load("local r = e:getScriptWaitReason() return r.time, r.textTween").eval().unwrap();
    assert_eq!((t, tt), (None, Some(1)));
    natif(&lua, &etat, "wait", &[("time", "0"), ("input", "0")]);
    let t: Option<i64> = lua.load("return e:getScriptWaitReason().time").eval().unwrap();
    assert!(t.is_some(), "attente générale : échéance");
}
