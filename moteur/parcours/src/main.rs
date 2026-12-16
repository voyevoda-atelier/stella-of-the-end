//! `stella-parcours` : joue Stella of The End sans fenêtre avec le moteur réécrit et relève
//! tout ce qui empêche de le jouer du début à la fin.
//!
//! ```text
//! stella-parcours --jeu <dossier du jeu> --sortie <dossier> [--mode histoire,scenes,menus]
//!                 [--scenes 01_stella_02_1,…] [--garde S] [--images-max N] [--clic-apres N]
//!                 [--trace] [--langue en]
//! ```
//!
//! - `histoire` : depuis un dossier de sauvegarde vide, choisit la langue, avance chaque
//!   réplique, passe le titre par START et suit l'enchaînement des scènes jusqu'au générique
//!   et au retour au titre ;
//! - `scenes` : chaque scène lancée seule depuis le titre (`title_start`, ui/title.lua),
//!   pour qu'un blocage n'arrête pas le reste ;
//! - `menus` : titre, chargement, réglages (modifiés, puis relus après une relance),
//!   chapitres (scène atteinte), extras (galerie, musique ; le jeu n'a pas de relecture de
//!   scènes), menu en jeu, historique et retour en arrière, sauvegarde, saut, mode
//!   automatique, confirmation de sortie.
//!
//! Contrôle de non-régression : code de sortie 0 si tout passe (histoire finie et toutes
//! ses répliques lues, chaque scène isolée et chaque étape de menu réussies), 1 sinon, 2 si
//! le parcours lui-même n'a pas pu tourner. Les écarts connus et expliqués sont des
//! exceptions étroites (`exceptions.rs`), listées dans le bilan du rapport.
//!
//! Pour chaque scène : répliques lues contre les répliques anglaises attendues (perdues, en
//! double, dans le désordre, texte imprimé différent), erreurs Lua, balises inconnues,
//! fichiers absents, attentes sans fin (délai de garde, état complet de la pile), mémoire.
//! Les rapports (`parcours.json`, `parcours.md`) citent des noms de blocs et de fichiers du
//! jeu : les garder hors du dépôt.

mod attendu;
mod bilan;
mod exceptions;
mod menus;
mod menus_jeu;
mod pilote;

use bilan::Visite;
use pilote::Pilote;
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use stella_hote::Sortie;

pub struct Options {
    pub jeu: PathBuf,
    pub sortie: PathBuf,
    pub modes: Vec<String>,
    pub scenes: Vec<String>,
    /// Délai de garde, en secondes de jeu sans progrès.
    pub garde: f64,
    pub images_max: u64,
    pub clic_apres: u32,
    pub trace: bool,
    pub langue: String,
}

fn options() -> Result<Options, String> {
    let mut a = std::env::args().skip(1);
    let mut o = Options {
        jeu: std::env::var_os("STELLA_JEU").map(PathBuf::from).unwrap_or_default(),
        sortie: PathBuf::from("parcours-sortie"),
        modes: vec!["histoire".into(), "scenes".into(), "menus".into()],
        scenes: Vec::new(),
        garde: 600.0,
        images_max: 20_000_000,
        clic_apres: 3,
        trace: false,
        langue: "en".into(),
    };
    while let Some(x) = a.next() {
        let mut val = || a.next().ok_or(format!("valeur manquante après {x}"));
        match x.as_str() {
            "--jeu" => o.jeu = val()?.into(),
            "--sortie" => o.sortie = val()?.into(),
            "--mode" => o.modes = val()?.split(',').map(str::to_string).collect(),
            "--scenes" => o.scenes = val()?.split(',').filter(|s| !s.is_empty()).map(str::to_string).collect(),
            "--garde" => o.garde = val()?.parse().map_err(|_| "--garde")?,
            "--images-max" => o.images_max = val()?.parse().map_err(|_| "--images-max")?,
            "--clic-apres" => o.clic_apres = val()?.parse().map_err(|_| "--clic-apres")?,
            "--trace" => o.trace = true,
            "--langue" => o.langue = val()?,
            _ => return Err(format!("option inconnue {x}")),
        }
    }
    if o.jeu.as_os_str().is_empty() {
        return Err("usage : stella-parcours --jeu <dossier du jeu> --sortie <dossier> (ou STELLA_JEU)".into());
    }
    Ok(o)
}

pub fn dossier_neuf(d: &Path) -> Result<(), String> {
    if d.exists() {
        std::fs::remove_dir_all(d).map_err(|e| format!("{}: {e}", d.display()))?;
    }
    std::fs::create_dir_all(d).map_err(|e| format!("{}: {e}", d.display()))
}

pub fn copier_dossier(de: &Path, vers: &Path) -> Result<(), String> {
    dossier_neuf(vers)?;
    for e in std::fs::read_dir(de).map_err(|e| e.to_string())?.flatten() {
        if e.path().is_file() {
            std::fs::copy(e.path(), vers.join(e.file_name())).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

/// Écran du titre : un bouton d'action `start`.
pub fn au_titre(p: &Pilote) -> bool {
    p.statut() >= 3 && p.boutons().iter().any(|b| b.cle == "bt_start")
}

/// Écran de choix de la langue (premier lancement) : boutons `ja`, `en`, `cn`.
pub fn choisir_langue(p: &mut Pilote, langue: &str) -> bool {
    if p.statut() < 3 {
        return false;
    }
    let bs = p.boutons();
    if p.groupe == "lang"
        && let Some(b) = bs.iter().find(|b| b.p2 == langue)
    {
        let b = b.clone();
        if let Some([x, y, w, h]) = p.rectangle_bouton(&b) {
            p.cliquer(x + w / 2.0, y + h / 2.0);
            return true;
        }
    }
    false
}

/// Garde : renvoie un texte de blocage si rien n'a progressé depuis `garde` secondes.
pub fn garde(p: &Pilote, garde: f64) -> Option<String> {
    if p.temps() - p.dernier_progres > garde * 1000.0 {
        Some(p.etat_complet())
    } else {
        None
    }
}

struct Histoire {
    visites: Vec<Visite>,
    resultat: String,
    titres: u32,
}

/// Fait avancer jusqu'à ce que `fin` dise d'arrêter ; gère langue, clics, garde.
/// `au_titre_cb` est appelé quand le titre est affiché et stable ; il renvoie vrai pour arrêter.
fn conduire(
    p: &mut Pilote,
    o: &Options,
    visites: &mut Vec<Visite>,
    mut au_titre_cb: impl FnMut(&mut Pilote, &[Visite]) -> Option<String>,
    mut arret: impl FnMut(&Pilote, &[Visite]) -> Option<String>,
) -> Result<String, String> {
    let mut courant: Option<Visite> = None;
    let mut titre_depuis = 0u32;
    let mut stop_depuis = 0u32;
    let mut relances = 0u32;
    let resultat;
    loop {
        if p.image >= o.images_max {
            resultat = format!("arrêt : {} images atteintes", o.images_max);
            break;
        }
        match p.pas()? {
            Some(Sortie::Quitter(r)) => {
                resultat = format!("le jeu a demandé à quitter : {r}");
                break;
            }
            Some(Sortie::Erreur(r)) => {
                resultat = format!("erreur du moteur : {r}");
                break;
            }
            None => {}
        }
        // Visites de scènes.
        let sc = p.scene.clone();
        if courant.as_ref().map(|v| v.scene.as_str()) != Some(sc.as_str()) {
            if let Some(mut v) = courant.take() {
                v.fermer(p, "fin : changement de scène");
                visites.push(v);
            }
            if !sc.is_empty() && sc != "nil" {
                courant = Some(Visite::ouvrir(p, &sc));
            }
        }
        if let Some(r) = arret(p, visites) {
            resultat = r;
            break;
        }
        if choisir_langue(p, &o.langue) {
            continue;
        }
        if au_titre(p) {
            titre_depuis += 1;
            if titre_depuis == 60 {
                if let Some(mut v) = courant.take() {
                    v.fermer(p, "fin : retour au titre");
                    visites.push(v);
                }
                if let Some(r) = au_titre_cb(p, visites) {
                    resultat = r;
                    break;
                }
                p.dernier_progres = p.temps();
            }
            continue;
        }
        titre_depuis = 0;
        p.avancer_texte();
        // Arrêt hors titre (écran d'avertissement, fin de vidéo…) : un clic après 2 s.
        if p.statut() >= 3 {
            stop_depuis += 1;
            if stop_depuis == 120 {
                let (x, y) = p.position_clic;
                p.cliquer(x, y);
                stop_depuis = 0;
            }
        } else {
            stop_depuis = 0;
        }
        if let Some(etat) = garde(p, o.garde) {
            relances += 1;
            let texte = format!("attente sans fin ({} s sans progrès), relance {relances} :\n{etat}", o.garde);
            match courant.as_mut() {
                Some(v) => v.blocages.push(texte),
                None => {
                    let mut v = Visite::ouvrir(p, if sc.is_empty() { "<hors scène>" } else { &sc });
                    v.blocages.push(texte);
                    v.fermer(p, "blocage hors scène");
                    visites.push(v);
                }
            }
            if relances > 2 {
                resultat = "abandon : attente sans fin après deux relances".into();
                break;
            }
            // Relance : clic, Entrée.
            let (x, y) = p.position_clic;
            p.cliquer(x, y);
            p.touche(13);
            p.dernier_progres = p.temps();
        }
    }
    if let Some(mut v) = courant.take() {
        v.fermer(p, &format!("interrompue : {resultat}"));
        visites.push(v);
    }
    Ok(resultat)
}

fn histoire(o: &Options) -> Result<(Histoire, Pilote), String> {
    let d = o.sortie.join("histoire");
    dossier_neuf(&d)?;
    let sv = d.join("sauvegardes");
    let mut p = Pilote::nouveau(&o.jeu, &sv, o.trace.then(|| d.join("trace.txt")))?;
    p.clic_apres = o.clic_apres;
    let mut visites = Vec::new();
    let titres = std::cell::Cell::new(0u32);
    let vus_avant_start: std::cell::RefCell<HashSet<String>> = Default::default();
    let resultat = conduire(
        &mut p,
        o,
        &mut visites,
        |p, vis| {
            titres.set(titres.get() + 1);
            if vis.iter().any(|v| v.scene == "01_stella_16_1") {
                return Some("fin : générique vu et retour au titre".into());
            }
            if titres.get() > 3 {
                return Some(format!("abandon : titre atteint {} fois sans finir l'histoire", titres.get()));
            }
            *vus_avant_start.borrow_mut() = vis.iter().map(|v| v.scene.clone()).collect();
            match p.cliquer_bouton("start") {
                Ok(_) => None,
                Err(e) => Some(format!("titre : {e}")),
            }
        },
        |_p, vis| {
            // Boucle : après START, une scène déjà jouée est rejouée.
            if titres.get() > 0
                && let Some(v) = vis.last()
                && v.scene.starts_with("01_stella")
                && vus_avant_start.borrow().contains(&v.scene)
                && vis.iter().filter(|x| x.scene == v.scene).count() > 1
            {
                return Some(format!("boucle : après START, la scène {} déjà jouée recommence", v.scene));
            }
            None
        },
    )?;
    ecrire_textes(&d.join("textes.tsv"), &p)?;
    Ok((Histoire { visites, resultat, titres: titres.get() }, p))
}

/// Blocs joués et texte imprimé, une ligne par bloc (contient le texte du jeu : à garder pour soi).
fn ecrire_textes(chemin: &Path, p: &Pilote) -> Result<(), String> {
    let mut t = String::new();
    for x in &p.textes {
        t.push_str(&format!("{}\t{}\t{}\t{}\t{}\n", x.image, x.fichier, x.bloc, x.exskip as u8, x.imprime.replace(['\t', '\n'], " ")));
    }
    std::fs::write(chemin, t).map_err(|e| e.to_string())
}

/// Démarrage jusqu'au titre (langue choisie) ; renvoie le dossier de sauvegarde obtenu.
fn amorce(o: &Options) -> Result<PathBuf, String> {
    let d = o.sortie.join("amorce");
    dossier_neuf(&d)?;
    let sv = d.join("sauvegardes");
    let mut p = Pilote::nouveau(&o.jeu, &sv, None)?;
    p.clic_apres = o.clic_apres;
    let mut visites = Vec::new();
    let r = conduire(&mut p, o, &mut visites, |_, _| Some("titre".into()), |_, _| None)?;
    if r != "titre" {
        return Err(format!("amorce : titre jamais atteint ({r})"));
    }
    Ok(sv)
}

fn scene_seule(o: &Options, gabarit: &Path, scene: &str) -> Result<(Vec<Visite>, Pilote, String), String> {
    let d = o.sortie.join("scenes").join(scene);
    dossier_neuf(&d)?;
    let sv = d.join("sauvegardes");
    copier_dossier(gabarit, &sv)?;
    let mut p = Pilote::nouveau(&o.jeu, &sv, o.trace.then(|| d.join("trace.txt")))?;
    p.clic_apres = o.clic_apres;
    let mut visites = Vec::new();
    let lance = std::cell::Cell::new(false);
    let histoire_s = scene.starts_with("01_stella");
    let cible = scene.to_string();
    let r = conduire(
        &mut p,
        o,
        &mut visites,
        |p, vis| {
            if lance.get() {
                return Some(if vis.iter().any(|v| v.scene == cible) { "fin : retour au titre".into() } else { "titre revu sans que la scène ait commencé".into() });
            }
            lance.set(true);
            match p.lua(&format!("title_start({cible:?})")) {
                Ok(()) => None,
                Err(e) => Some(format!("title_start : {e}")),
            }
        },
        |p, vis| {
            if !lance.get() {
                return None;
            }
            let entree = vis.iter().any(|v| v.scene == cible) || p.scene == cible;
            let premiere = p.textes.last().filter(|t| t.fichier == p.scene && t.fichier.starts_with("01_stella"));
            if !histoire_s {
                // Entrées de chapitre, flux, logo : la première réplique d'une scène d'histoire suffit.
                if let Some(t) = premiere {
                    return Some(format!("fin : entrée dans {} ({})", t.fichier, t.bloc));
                }
                return None;
            }
            if histoire_s {
                if entree && p.scene != cible && !p.scene.is_empty() && p.scene != "nil" {
                    return Some(format!("fin : scène quittée pour {}", p.scene));
                }
            }
            None
        },
    )?;
    ecrire_textes(&d.join("textes.tsv"), &p)?;
    Ok((visites, p, r))
}

fn md_visite(j: &Value) -> String {
    let r = &j["repliques"];
    let n = |k: &str| r[k]["nombre"].as_u64().unwrap_or(0);
    let nb = |k: &str| j[k].as_array().map(|a| a.len()).unwrap_or(0);
    let mem = |k: &str| j[k]["rss_kio"].as_u64().unwrap_or(0) / 1024;
    format!(
        "| {} | {} | {}/{} | {} | {} | {} | {} | {} | {} | {} | {} | {}→{} Mio | {} |",
        j["scene"].as_str().unwrap_or(""),
        if !j["blocages"].as_array().is_none_or(|a| a.is_empty()) || !j["fin"].as_str().unwrap_or("").starts_with("fin") {
            "BLOQUÉE"
        } else if bilan::passee(j) {
            "passée"
        } else {
            "fautive"
        },
        r["lues"].as_u64().unwrap_or(0),
        r["attendues"].as_u64().unwrap_or(0),
        n("perdues"),
        n("doubles"),
        n("desordre"),
        n("texte_different") + n("sans_impression"),
        nb("erreurs_lua"),
        nb("balises_inconnues"),
        nb("fichiers") + nb("fichiers_absents_etat"),
        nb("blocages"),
        mem("memoire_debut"),
        mem("memoire_fin"),
        j["fin"].as_str().unwrap_or(""),
    )
}

const ENTETE: &str = "| scène | état | lues/attendues | perdues | doubles | désordre | texte différent | erreurs Lua | balises inconnues | fichiers absents | blocages | mémoire | fin |\n|---|---|---|---|---|---|---|---|---|---|---|---|---|";

/// Scène des outils de développement, exclue du mode `scenes` par défaut.
const HORS_JEU: &str = "pack";

/// Expressions évaluées dans le Lua du jeu en fin d'histoire (conditions, drapeaux de fin).
const SONDES: &[&str] = &[
    "cond('1==1')",
    "cond('0==1')",
    "get_eval('g.puroro')",
    "get_eval('g.game_clear')",
    "get_eval('g.chap21')",
    "get_language and get_language()",
    "collectgarbage('count')",
    "__parcours_succes()",
    "(function() local n, t = 0, 0 for k in pairs(csv.extra_cgmode or {}) do t = t + 1 if gscr.evset and gscr.evset[k] then n = n + 1 end end return 'images de galerie ouvertes ' .. n .. '/' .. t end)()",
];

fn principal() -> Result<bool, String> {
    let o = options()?;
    std::fs::create_dir_all(&o.sortie).map_err(|e| e.to_string())?;
    let vfs = stella_donnees::Vfs::ouvrir(&o.jeu).map_err(|e| e.to_string())?;
    let attendus = attendu::lire_tout(&vfs, &o.langue)?;
    let total: usize = attendus.values().map(|s| s.repliques.len()).sum();
    eprintln!("{} scènes, {total} répliques attendues ({})", attendus.len(), o.langue);
    let mut rapport = json!({ "langue": o.langue, "repliques_attendues": total, "scenes_attendues": attendus.len() });
    let mut md = format!("# Parcours sans fenêtre de Stella of The End\n\n{} scènes, {total} répliques attendues en `{}`.\n\n", attendus.len(), o.langue);
    let mut tout_bon = true;
    // Échecs non couverts et exceptions justifiées appliquées (contrôle de non-régression).
    let mut echecs: Vec<String> = Vec::new();
    let mut excuses: Vec<String> = Vec::new();

    if o.modes.iter().any(|m| m == "histoire") {
        let debut = std::time::Instant::now();
        let (h, p) = histoire(&o)?;
        let mut js = Vec::new();
        let mut lues: BTreeMap<String, usize> = BTreeMap::new();
        for v in &h.visites {
            let j = bilan::json_visite(v, &p, attendus.get(&v.scene));
            if let Some(n) = j["repliques"]["lues"].as_u64() {
                let e = lues.entry(v.scene.clone()).or_insert(0);
                *e = (*e).max(n as usize);
            }
            js.push(j);
        }
        let n_lues: usize = lues.values().sum();
        let jamais: Vec<&String> = attendus.iter().filter(|(k, s)| !s.repliques.is_empty() && !lues.contains_key(*k)).map(|(k, _)| k).collect();
        eprintln!("histoire : {} ({} images, {:.0} s réelles, {n_lues}/{total} répliques)", h.resultat, p.image, debut.elapsed().as_secs_f64());
        if !h.resultat.starts_with("fin") {
            echecs.push(format!("histoire : {}", h.resultat));
        }
        if n_lues != total {
            echecs.push(format!("histoire : {n_lues}/{total} répliques lues"));
        }
        for j in &js {
            let sc = j["scene"].as_str().unwrap_or("");
            if !bilan::passee(j) {
                match exceptions::scene(sc, j) {
                    Some(r) => excuses.push(format!("histoire, {sc} : {r}")),
                    None => echecs.push(format!("histoire, {sc} : {}", j["fin"].as_str().unwrap_or(""))),
                }
            }
        }
        md.push_str(&format!(
            "## Histoire entière\n\nRésultat : **{}**. {} images ({:.0} min de jeu), {} titres, {} clics, {:.0} s de calcul. Répliques lues (meilleure visite de chaque scène) : **{n_lues} / {total}**. Scènes jamais atteintes : {}.\n\n{ENTETE}\n",
            h.resultat,
            p.image,
            p.temps() / 60000.0,
            h.titres,
            p.clics,
            debut.elapsed().as_secs_f64(),
            jamais.len()
        ));
        for j in &js {
            md.push_str(&md_visite(j));
            md.push('\n');
        }
        md.push('\n');
        let sondes: Vec<Value> = SONDES.iter().map(|x| json!({"expression": x, "valeur": p.evaluer(x)})).collect();
        md.push_str("Sondes Lua en fin d'histoire :\n\n");
        for s in &sondes {
            md.push_str(&format!("- `{}` → `{}`\n", s["expression"].as_str().unwrap_or(""), s["valeur"].as_str().unwrap_or("")));
        }
        md.push('\n');
        rapport["histoire"] = json!({ "sondes": sondes, "resultat": h.resultat, "images": p.image, "titres": h.titres, "repliques_lues": n_lues,
            "jamais_atteintes": jamais, "visites": js, "manques_total": p.m.etat.borrow().journal.bilan() });
    }

    if o.modes.iter().any(|m| m == "scenes") {
        let gabarit = amorce(&o)?;
        // `pack` n'est pas jouable : liste de fichiers pour l'empaquetage, ouverte seulement par
        // la ligne de commande de développement (`extend/auth.lua:36`), sans texte et sans
        // `linknext` (elle tourne en rond) ; on ne la joue que si elle est demandée.
        let liste: Vec<String> = if o.scenes.is_empty() {
            attendus.keys().filter(|k| *k != HORS_JEU).cloned().collect()
        } else {
            o.scenes.clone()
        };
        let mut lignes = Vec::new();
        let mut js = Vec::new();
        let mut passees = 0;
        for s in &liste {
            let t0 = std::time::Instant::now();
            let (visites, p, r) = scene_seule(&o, &gabarit, s)?;
            let mut jv: Vec<Value> = visites.iter().filter(|v| &v.scene == s).map(|v| bilan::json_visite(v, &p, attendus.get(&v.scene))).collect();
            if jv.is_empty() {
                // Scène jamais entrée : on garde le reste pour le diagnostic.
                let mut v = visites.last().cloned().unwrap_or_else(|| Visite::ouvrir(&p, s));
                v.scene = s.clone();
                v.fin = if r.starts_with("fin") { r.clone() } else { format!("jamais entrée : {r}") };
                jv.push(bilan::json_visite(&v, &p, attendus.get(s)));
            }
            let mut j = jv.remove(0);
            j["resultat"] = json!(r);
            j["autres_visites"] = json!(visites.iter().filter(|v| &v.scene != s).map(|v| v.scene.clone()).collect::<Vec<_>>());
            j["blocages_hors_scene"] = json!(visites.iter().filter(|v| &v.scene != s).flat_map(|v| v.blocages.clone()).collect::<Vec<_>>());
            let mut ok = bilan::passee(&j) && r.starts_with("fin");
            if !ok && r.starts_with("fin")
                && let Some(raison) = exceptions::scene(s, &j)
            {
                j["exception"] = json!(raison);
                excuses.push(format!("scène {s} : {raison}"));
                ok = true;
            }
            if !ok {
                echecs.push(format!("scène {s} : {}", j["fin"].as_str().unwrap_or("")));
                j["fin"] = json!(format!("{} / {r}", j["fin"].as_str().unwrap_or("")));
            }
            passees += ok as usize;
            eprintln!("{s} : {r} ({:.1} s)", t0.elapsed().as_secs_f64());
            lignes.push(md_visite(&j));
            js.push(j);
        }
        md.push_str(&format!("## Scènes isolées\n\n{passees} / {} passées.\n\n{ENTETE}\n", liste.len()));
        for l in lignes {
            md.push_str(&l);
            md.push('\n');
        }
        md.push('\n');
        rapport["scenes"] = json!(js);
    }

    if o.modes.iter().any(|m| m == "menus") {
        let (mut etapes, _) = menus::parcourir(&o)?;
        for e in etapes.iter_mut() {
            if e["ok"].as_bool().unwrap_or(false) {
                continue;
            }
            let nom = e["etape"].as_str().unwrap_or("").to_string();
            match exceptions::etape(e) {
                Some(r) => {
                    e["exception"] = json!(r);
                    excuses.push(format!("menus, {nom} : {r}"));
                }
                None => echecs.push(format!("menus, {nom} : {}", e["resultat"].as_str().unwrap_or(""))),
            }
        }
        md.push_str(&menus::markdown(&etapes));
        rapport["menus"] = json!(etapes);
    }

    tout_bon &= echecs.is_empty();
    md.push_str(&format!(
        "## Bilan de non-régression\n\n**{}** : {} échec(s), {} exception(s) justifiée(s).\n\n",
        if tout_bon { "tout passe" } else { "ÉCHEC" },
        echecs.len(),
        excuses.len()
    ));
    for x in &echecs {
        md.push_str(&format!("- échec : {x}\n"));
    }
    for x in &excuses {
        md.push_str(&format!("- exception : {x}\n"));
    }
    for x in &echecs {
        eprintln!("ÉCHEC {x}");
    }
    eprintln!("{} : {} échec(s), {} exception(s) justifiée(s)", if tout_bon { "tout passe" } else { "ÉCHEC" }, echecs.len(), excuses.len());
    rapport["non_regression"] = json!({"ok": tout_bon, "echecs": echecs, "exceptions": excuses});
    std::fs::write(o.sortie.join("parcours.json"), serde_json::to_string_pretty(&rapport).unwrap()).map_err(|e| e.to_string())?;
    std::fs::write(o.sortie.join("parcours.md"), md).map_err(|e| e.to_string())?;
    eprintln!("rapport : {}", o.sortie.join("parcours.md").display());
    Ok(tout_bon)
}

fn main() -> ExitCode {
    match principal() {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::from(1),
        Err(e) => {
            eprintln!("{e}");
            ExitCode::from(2)
        }
    }
}
