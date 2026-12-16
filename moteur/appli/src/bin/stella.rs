//! Moteur Artemis réécrit. Avec `--fenetre` : le jeu dans une fenêtre (boucle unique de
//! `stella-plateforme`, la même que l'app Android), à la souris, au clavier ou au doigt.
//! Sinon, mode sans fenêtre : fait tourner les scripts du jeu du joueur, simule
//! des clics et écrit un journal des couches, des textes, des sons et des manques.
//!
//! ```text
//! stella --jeu <dossier du jeu> --fenetre [--sauvegardes <dossier>] [--ticket <fichier>] [--donnees <dossier>]
//!        [--journal <fichier>]
//!        [--captures <dossier>] et les options de fenêtre de `stella_plateforme` (`--fixe`,
//!        `--duree S`, `--gestes`, `--windowstouch V`, `--evenements <essai.txt>`, `--bavard`)
//! stella --jeu <dossier du jeu> [--sauvegardes <dossier>] [--journal <fichier>]
//!        [--images N] [--clic-apres N] [--clic x,y] [--clics x,y;x,y…] [--jusqua <script>] [--apres N]
//!        [--etat <fichier.json>] [--captures <dossier>] [--capture N,N…] [--capture-avant-clic]
//!        [--lua N:code] [--lua-au-clic K:code]
//! ```
//!
//! - `--clic-apres N` : un clic quand le script attend un clic (ou est arrêté) depuis N
//!   images (défaut 30) ;
//! - `--clic x,y` : position des clics simulés (défaut : centre de l'écran) ;
//! - `--jusqua S` : s'arrêter `--apres` images (défaut 600) après l'entrée dans le
//!   script de scène S (`scr.ip.file`) ;
//! - `--etat` : écrire l'état de scène final (JSON) ;
//! - `--captures D` : dossier des images rendues (wgpu, hors écran) : aux numéros
//!   d'image donnés par `--capture`, et avant chaque clic simulé avec `--capture-avant-clic`
//!   (`c-0001.png`…, une par clic, comme une capture par appui) ;
//! - `--masquer id,id` : couches cachées dans les captures (pour isoler une couche).
//! - `--lua N:code` : exécute du Lua après l'image N ; `--lua-au-clic K:code` : avant le
//!   K-ième clic simulé (essais de sauvegarde : `tag{"save", file="x.dat"}`,
//!   `tag{"load", file="x.dat"}`). Répétables.
//!
//! Les vignettes demandées par `[savess]` sont rendues si `--captures` est donné (le rendu
//! existe alors), sinon abandonnées.

use std::path::PathBuf;
use std::process::ExitCode;
use stella_hote::{Attente, Config, Moteur, Sortie};

struct Options {
    jeu: PathBuf,
    sauvegardes: PathBuf,
    ticket: Option<PathBuf>,
    donnees: Option<PathBuf>,
    journal: Option<PathBuf>,
    images: u64,
    clic_apres: u64,
    clic: Option<(f64, f64)>,
    /// Positions des premiers clics, dans l'ordre (ensuite `clic`).
    clics: Vec<(f64, f64)>,
    jusqua: Option<String>,
    apres: u64,
    etat: Option<PathBuf>,
    captures: Option<PathBuf>,
    capture: Vec<u64>,
    capture_avant_clic: bool,
    lua: Vec<(u64, String)>,
    lua_au_clic: Vec<(u32, String)>,
    fenetre: bool,
    /// Couches cachées dans les captures (`--masquer id,id` : isoler une couche).
    masquer: Vec<String>,
    /// Réglages de la fenêtre.
    #[cfg(feature = "fenetre")]
    f: stella_plateforme::Options,
    /// Scénario d'entrées (`--scenario fichier`), une étape par ligne :
    /// `attendre <script>` (clics automatiques jusqu'à ce script), `couche <id>` (de même,
    /// jusqu'à ce que la couche existe), `texte <motif>` (de même, jusqu'à ce qu'une couche
    /// de message contienne le motif), `images <n>`,
    /// `souris x y`, `clic x y`, `droit` (clic droit = touche 2), `fenetre <n>` (bouton
    /// du cadre de la fenêtre), `touche <code>`,
    /// `capture <nom>`, `boutons` (trace les couches cliquables). Le passage s'arrête à la fin.
    scenario: Option<Vec<Vec<String>>>,
}

fn options() -> Result<Options, String> {
    let mut a = std::env::args().skip(1);
    let mut o = Options {
        jeu: PathBuf::new(),
        sauvegardes: std::env::temp_dir().join("stella-sauvegardes"),
        ticket: None,
        donnees: None,
        journal: None,
        images: 60 * 60 * 5,
        clic_apres: 30,
        clic: None,
        clics: Vec::new(),
        jusqua: None,
        apres: 600,
        etat: None,
        captures: None,
        capture: Vec::new(),
        capture_avant_clic: false,
        lua: Vec::new(),
        lua_au_clic: Vec::new(),
        fenetre: false,
        masquer: Vec::new(),
        #[cfg(feature = "fenetre")]
        f: stella_plateforme::Options::pour(PathBuf::new(), PathBuf::new()),
        scenario: None,
    };
    while let Some(x) = a.next() {
        let mut val = || a.next().ok_or(format!("valeur manquante après {x}"));
        match x.as_str() {
            "--jeu" => o.jeu = val()?.into(),
            "--sauvegardes" => o.sauvegardes = val()?.into(),
            "--ticket" => o.ticket = Some(val()?.into()),
            "--donnees" => o.donnees = Some(val()?.into()),
            "--journal" => o.journal = Some(val()?.into()),
            "--images" => o.images = val()?.parse().map_err(|_| "--images")?,
            "--clic-apres" => o.clic_apres = val()?.parse().map_err(|_| "--clic-apres")?,
            "--clic" => {
                let v = val()?;
                let (x, y) = v.split_once(',').ok_or("--clic x,y")?;
                o.clic = Some((x.parse().map_err(|_| "--clic")?, y.parse().map_err(|_| "--clic")?));
            }
            "--clics" => {
                for p in val()?.split(';').filter(|p| !p.is_empty()) {
                    let (x, y) = p.split_once(',').ok_or("--clics x,y;x,y")?;
                    o.clics.push((x.trim().parse().map_err(|_| "--clics")?, y.trim().parse().map_err(|_| "--clics")?));
                }
            }
            "--jusqua" => o.jusqua = Some(val()?),
            "--apres" => o.apres = val()?.parse().map_err(|_| "--apres")?,
            "--etat" => o.etat = Some(val()?.into()),
            "--sans-fenetre" => o.fenetre = false,
            "--fenetre" => o.fenetre = true,
            "--masquer" => o.masquer = val()?.split(',').filter(|x| !x.is_empty()).map(str::to_string).collect(),
            "--scenario" => {
                let f = val()?;
                let t = std::fs::read_to_string(&f).map_err(|e| format!("{f} : {e}"))?;
                let etapes = t
                    .lines()
                    .map(|l| l.split('#').next().unwrap_or("").split_whitespace().map(str::to_string).collect::<Vec<_>>())
                    .filter(|l| !l.is_empty())
                    .collect();
                o.scenario = Some(etapes);
            }
            "--captures" => o.captures = Some(val()?.into()),
            "--capture" => {
                for n in val()?.split(',').filter(|n| !n.is_empty()) {
                    o.capture.push(n.trim().parse().map_err(|_| "--capture")?);
                }
            }
            "--capture-avant-clic" => o.capture_avant_clic = true,
            "--lua" | "--lua-au-clic" => {
                let v = val()?;
                let (n, code) = v.split_once(':').ok_or(format!("{x} N:code"))?;
                let n: u64 = n.trim().parse().map_err(|_| format!("{x} N:code"))?;
                if x == "--lua" {
                    o.lua.push((n, code.to_string()));
                } else {
                    o.lua_au_clic.push((n as u32, code.to_string()));
                }
            }
            #[cfg(feature = "fenetre")]
            _ if o.f.option(&x, &mut || a.next().ok_or(format!("valeur manquante après {x}")))? => {}
            _ => return Err(format!("option inconnue {x}")),
        }
    }
    if o.jeu.as_os_str().is_empty() {
        return Err("usage : stella --jeu <dossier du jeu> [options]".into());
    }
    Ok(o)
}

fn principal() -> Result<(), String> {
    let mut o = options()?;
    let config = Config {
        achat: {
            let mut a = stella_hote::ticket::Achat::pour(&o.jeu);
            if let Some(t) = &o.ticket {
                a.ticket = t.clone();
            }
            if let Some(d) = &o.donnees {
                a.dossier_prive = d.clone();
            }
            a
        },
        dossier_jeu: o.jeu.clone(),
        dossier_sauvegarde: o.sauvegardes.clone(),
        plateforme: "windows".into(),
        section_ini: "WINDOWS".into(),
    };
    let m = Moteur::nouveau(config)?;
    {
        let mut e = m.etat.borrow_mut();
        if let Some(j) = &o.journal {
            let f = std::fs::File::create(j).map_err(|e| format!("journal : {e}"))?;
            e.journal.sortie = Some(Box::new(std::io::BufWriter::new(f)));
        } else {
            e.journal.sortie = Some(Box::new(std::io::stdout()));
        }
        e.journal.bavard = true;
    }
    if o.fenetre {
        #[cfg(feature = "fenetre")]
        {
            o.f.jeu = o.jeu.clone();
            o.f.sauvegardes = o.sauvegardes.clone();
            o.f.captures = o.captures.clone();
            stella_plateforme::jouer_moteur(&m, &o.f)?;
            let e = m.etat.borrow();
            eprintln!("--- {} images, {:.1} s de jeu ---", e.image, e.temps / 1000.0);
            eprint!("{}", e.journal.bilan());
            return Ok(());
        }
        #[cfg(not(feature = "fenetre"))]
        return Err("compilé sans la fonction « fenetre »".into());
    }
    let (l, h) = {
        let e = m.etat.borrow();
        (e.scene.largeur as f64, e.scene.hauteur as f64)
    };
    let (cx, cy) = o.clic.unwrap_or((l / 2.0, h / 2.0));
    let mut rendu = match &o.captures {
        Some(d) => {
            std::fs::create_dir_all(d).map_err(|e| format!("{}: {e}", d.display()))?;
            let mut r = stella_rendu::Rendu::nouveau(l as u32, h as u32)?;
            // Essai du mode de la fenêtre : films plein écran sans attente du décodeur.
            r.attente_bloquante = std::env::var_os("STELLA_ESSAI_FILM_SANS_ATTENTE").is_none();
            Some(r)
        }
        None => None,
    };
    let mut n_clic = 0u32;
    let mut n_clic_lua = 0u32;
    let executer_lua = |code: &str| {
        m.etat.borrow_mut().tracer(format!("lua d'essai : {code}"));
        if let Err(e) = m.lua.load(code).set_name("essai").exec() {
            m.etat.borrow_mut().tracer(format!("ERREUR lua d'essai : {e}"));
        }
    };
    let capturer = |rendu: &mut Option<stella_rendu::Rendu>, nom: String| -> Result<(), String> {
        let (Some(r), Some(d)) = (rendu.as_mut(), &o.captures) else { return Ok(()) };
        let e = m.etat.borrow();
        let im = if o.masquer.is_empty() {
            r.rendre_image(&e.vfs, &e.scene)?
        } else {
            let mut sc = e.scene.clone();
            for id in &o.masquer {
                for c in [&mut sc.couches, &mut sc.valide] {
                    if let Some(c) = c.get_mut(id) {
                        c.proprietes.insert("visible".into(), "0".into());
                    }
                }
            }
            r.rendre_image(&e.vfs, &sc)?
        };
        // Texte des couches de message à côté de l'image (mesures de mise en page).
        let mut t = String::new();
        for (id, msg) in &e.scene.messages {
            let mut ligne = u32::MAX;
            for g in &msg.glyphes {
                if g.ligne != ligne {
                    t.push_str(&format!("\n{id}\t{}\t", g.ligne));
                    ligne = g.ligne;
                }
                t.push(g.c);
            }
        }
        if !t.is_empty() {
            let _ = std::fs::write(d.join(format!("{nom}.txt")), t.trim_start());
        }
        stella_rendu::image::ecrire_png(&d.join(nom), &im)
    };
    let dt = 1000.0 / 60.0;
    let mut attente_depuis = 0u64;
    let mut entree_scene: Option<u64> = None;
    let mut dernier_script = String::new();
    let mut pause = 0u64;
    for i in 0..o.images {
        m.image(dt).map_err(|e| format!("image {i} : {e}"))?;
        if let Some(s) = m.sortie() {
            match s {
                Sortie::Quitter(r) => eprintln!("fin demandée par le jeu : {r}"),
                Sortie::Erreur(r) => return Err(r),
            }
            break;
        }
        for (_, code) in o.lua.iter().filter(|(n, _)| *n == i + 1) {
            executer_lua(code);
        }
        stella_appli::vignettes(&m, rendu.as_mut());
        // Vidéos que le rendu n'a pu ouvrir ou décoder (aux captures précédentes) : le script
        // n'attend pas la fin d'une vidéo plein écran qui ne s'affichera pas.
        if let Some(r) = rendu.as_mut() {
            for (f, raison) in r.videos_illisibles() {
                if !m.video_illisible(&f, &raison) {
                    // Vidéo de couche (ou plein écran déjà arrêtée) : seulement le journal.
                    m.etat.borrow_mut().tracer(format!("vidéo {f} : {raison}"));
                }
            }
            for (f, s, raison) in r.films_remplaces() {
                m.etat.borrow_mut().tracer(format!("vidéo {f} sans première image ({raison}) : {s} à la place"));
            }
            for f in r.films_demarres() {
                m.video_demarree(&f);
            }
        }
        if o.capture.contains(&(i + 1)) {
            capturer(&mut rendu, format!("i-{:05}.png", i + 1))?;
            // Essai de la pose dans une fenêtre 1280×800 (bandes noires en haut et en bas).
            if std::env::var_os("STELLA_ESSAI_PRESENTATION").is_some()
                && let (Some(r), Some(d)) = (rendu.as_mut(), &o.captures)
            {
                let e = m.etat.borrow();
                let im = r.rendre_presentation(&e.vfs, &e.scene, [1280, 800])?;
                stella_rendu::image::ecrire_png(&d.join(format!("p-{:05}.png", i + 1)), &im)?;
            }
        }
        let script = m.evaluer("scr and scr.ip and scr.ip.file");
        if script != dernier_script {
            m.etat.borrow_mut().tracer(format!("scène {script}"));
            dernier_script = script.clone();
        }
        if let Some(j) = &o.jusqua
            && entree_scene.is_none()
            && &script == j
        {
            entree_scene = Some(i);
        }
        if let Some(d) = entree_scene
            && i >= d + o.apres
        {
            break;
        }
        // Scénario : les étapes s'enchaînent ; seule `attendre` laisse les clics automatiques.
        if let Some(sc) = o.scenario.as_mut() {
            let Some(et) = sc.first().cloned() else { break };
            let nb = |k: usize| et.get(k).and_then(|v| v.parse::<f64>().ok()).unwrap_or(0.0);
            let mut suivante = true;
            match et[0].as_str() {
                "attendre" => suivante = et.get(1) == Some(&script),
                "couche" => suivante = et.get(1).is_some_and(|id| m.etat.borrow().scene.existe(id)),
                "texte" => {
                    let motif = et[1..].join(" ");
                    let e = m.etat.borrow();
                    suivante = e.scene.messages.values().any(|msg| msg.glyphes.iter().map(|g| g.c).collect::<String>().contains(&motif));
                }
                "images" => {
                    if pause == 0 {
                        pause = nb(1) as u64;
                    }
                    pause -= 1;
                    suivante = pause == 0;
                }
                "souris" => m.etat.borrow_mut().entrees.souris = (nb(1), nb(2)),
                "clic" => m.cliquer(nb(1), nb(2)),
                "droit" => m.appuyer(2),
                "fenetre" => {
                    let pris = m.bouton_fenetre(nb(1) as u8);
                    eprintln!("image {} : bouton de fenêtre {} pris par le jeu : {pris}", i + 1, nb(1));
                }
                "touche" => m.appuyer(nb(1) as i64),
                "capture" => capturer(&mut rendu, format!("{}.png", et.get(1).map(String::as_str).unwrap_or("s")))?,
                "boutons" => {
                    let b: Vec<String> = m.couches_cliquables().into_iter().map(|(id, r, _)| format!("{id}@{:?}", r)).collect();
                    eprintln!("image {} : boutons {}", i + 1, b.join(" "));
                }
                x => return Err(format!("étape de scénario inconnue {x}")),
            }
            if suivante {
                sc.remove(0);
            }
            if !matches!(et[0].as_str(), "attendre" | "couche" | "texte") {
                continue;
            }
        }
        let attend = matches!(m.etat.borrow().attente, Attente::Clic | Attente::Arret);
        if attend {
            attente_depuis += 1;
            if attente_depuis >= o.clic_apres {
                n_clic_lua += 1;
                for (_, code) in o.lua_au_clic.iter().filter(|(k, _)| *k == n_clic_lua) {
                    executer_lua(code);
                }
                if o.capture_avant_clic {
                    n_clic += 1;
                    capturer(&mut rendu, format!("c-{n_clic:04}.png"))?;
                }
                let (x, y) = if o.clics.is_empty() { (cx, cy) } else { o.clics.remove(0) };
                let boutons: Vec<String> = m.couches_cliquables().into_iter().map(|(id, r, _)| format!("{id}@{:?}", r)).collect();
                m.etat.borrow_mut().tracer(format!("clic simulé ({x},{y}) ; boutons {}", boutons.join(" ")));
                m.cliquer(x, y);
                attente_depuis = 0;
            }
        } else {
            attente_depuis = 0;
        }
    }
    if let Some(r) = &rendu {
        for x in &r.manques {
            eprintln!("rendu : image illisible {x}");
        }
    }
    let e = m.etat.borrow();
    if let Some(p) = &o.etat {
        std::fs::write(p, e.scene.vers_json()).map_err(|e| e.to_string())?;
    }
    eprintln!("--- {} images, {:.1} s de jeu, script {} ---", e.image, e.temps / 1000.0, dernier_script);
    eprintln!("pile : {:?}", e.pile.iter().map(|c| format!("{}@{}", c.fichier, c.pc)).collect::<Vec<_>>());
    eprintln!("attente : {:?}", e.attente);
    eprintln!("--- manques (catégorie, nom, occurrences, première circonstance) ---");
    eprint!("{}", e.journal.bilan());
    if let Some(j) = &o.jusqua
        && entree_scene.is_none()
    {
        return Err(format!("scène {j} jamais atteinte"));
    }
    Ok(())
}

fn main() -> ExitCode {
    match principal() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}
