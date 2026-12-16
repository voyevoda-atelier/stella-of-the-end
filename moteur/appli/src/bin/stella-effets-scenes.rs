//! Images des effets en situation : lance une scène depuis le titre (comme le chantier
//! « parcours » : `title_start(scène)` une fois le titre affiché, langue choisie au premier
//! lancement), avance le texte par des clics, et à l'entrée du bloc voulu capture une série
//! d'images rendues hors écran (une toutes les `--pas` images, `--nombre` fois), sans plus
//! cliquer.
//!
//! ```text
//! stella-effets-scenes --jeu <dossier du jeu> --sortie <dossier> [--langue en]
//!        --cas nom:scène:bloc[:shader][;…] [--pas 10] [--nombre 12] [--avant N]
//! ```
//!
//! Avec `:shader`, seules les images où une couche porte ce shader (`shader=` de lyprop)
//! sont capturées (abandon 6000 images après l'entrée du bloc).
//!
//! `--avant N` : commencer la série N images avant l'entrée du bloc (images gardées en
//! mémoire de scène, rendues à la volée). Les captures citent des scènes du jeu : à garder
//! hors des dépôts.

use std::path::PathBuf;
use std::process::ExitCode;
use stella_hote::{Config, Moteur, Sortie};

/// Boutons de l'écran courant (`btn`, adv/button.lua) : « couche|p1|p2 » séparés par `\n`.
const BOUTONS: &str = r#"(function()
  local out = {}
  if type(btn) ~= "table" or not btn.name or type(btn[btn.name]) ~= "table" then return "" end
  local p = btn[btn.name].p
  if type(p) ~= "table" then return "" end
  for k, v in pairs(p) do
    if type(k) == "string" and type(v) == "table" and v.id then
      local ok, id = pcall(getBtnID, k)
      out[#out + 1] = tostring(ok and id or "") .. "|" .. tostring(v.p1 or "") .. "|" .. tostring(v.p2 or "")
    end
  end
  return tostring(btn.name) .. "\n" .. table.concat(out, "\n")
end)()"#;

struct Cas {
    nom: String,
    scene: String,
    bloc: String,
    shader: Option<String>,
}

fn boutons(m: &Moteur) -> (String, Vec<(String, String, String)>) {
    let t = m.evaluer(BOUTONS);
    let mut l = t.lines();
    let groupe = l.next().unwrap_or("").to_string();
    let v = l
        .filter_map(|x| {
            let mut p = x.splitn(3, '|');
            Some((p.next()?.to_string(), p.next()?.to_string(), p.next()?.to_string()))
        })
        .collect();
    (groupe, v)
}

/// Clique au centre du rectangle de la couche `id` (ou d'une de ses filles).
fn cliquer_couche(m: &Moteur, id: &str) -> bool {
    let base = id.trim_end_matches('.');
    for (c, [x, y, w, h], _) in m.couches_cliquables() {
        if c == base || c.starts_with(&format!("{base}.")) {
            m.cliquer(x + w / 2.0, y + h / 2.0);
            return true;
        }
    }
    false
}

fn un_cas(jeu: &PathBuf, sortie: &PathBuf, langue: &str, cas: &Cas, pas: u64, nombre: u64, avant: u64) -> Result<String, String> {
    let sv = std::env::temp_dir().join(format!("stella-effets-sv-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&sv);
    let m = Moteur::nouveau(Config { achat: stella_hote::ticket::Achat::pour(&jeu), dossier_jeu: jeu.clone(), dossier_sauvegarde: sv.clone(), plateforme: "windows".into(), section_ini: "WINDOWS".into() })?;
    let (l, h) = {
        let e = m.etat.borrow();
        (e.scene.largeur, e.scene.hauteur)
    };
    let mut rendu = stella_rendu::Rendu::nouveau(l, h)?;
    let dossier = sortie.join(&cas.nom);
    std::fs::create_dir_all(&dossier).map_err(|e| e.to_string())?;
    let dt = 1000.0 / 60.0;
    let (mut lance, mut au_titre, mut attente, mut arret) = (false, 0u32, 0u32, 0u32);
    let mut historique: std::collections::VecDeque<stella_scene::Scene> = Default::default();
    let mut entree: Option<u64> = None;
    let mut n = 0u64;
    // Première image où le shader voulu est visible (les captures partent de là).
    let mut vu: Option<u64> = None;
    for i in 0..2_000_000u64 {
        m.image(dt).map_err(|e| format!("image {i} : {e}"))?;
        if let Some(s) = m.sortie() {
            return Err(match s {
                Sortie::Quitter(r) => format!("fin demandée par le jeu : {r}"),
                Sortie::Erreur(r) => r,
            });
        }
        let (fichier, bloc) = (m.evaluer("scr and scr.ip and scr.ip.file"), m.evaluer("scr and scr.ip and scr.ip.block"));
        if avant > 0 && entree.is_none() {
            historique.push_back(m.etat.borrow().scene.clone());
            if historique.len() as u64 > avant {
                historique.pop_front();
            }
        }
        if entree.is_none() && lance && fichier == cas.scene && bloc == cas.bloc {
            entree = Some(i);
            eprintln!("{} : entrée dans {} {} à l'image {i}", cas.nom, cas.scene, cas.bloc);
            let e = m.etat.borrow();
            for (k, sc) in historique.iter().enumerate().filter(|(k, _)| (*k as u64) % pas == 0) {
                let im = rendu.rendre_image(&e.vfs, sc)?;
                stella_rendu::image::ecrire_png(&dossier.join(format!("avant-{:04}.png", historique.len() - k)), &im)?;
            }
        }
        if let Some(d) = entree {
            let visible = match &cas.shader {
                Some(sh) => m.etat.borrow().scene.couches.values().any(|c| c.proprietes.get("shader") == Some(sh)),
                None => true,
            };
            if visible && vu.is_none() {
                vu = Some(i);
            }
            let phase = vu.map(|v| (i - v) % pas == 0).unwrap_or(false);
            if cas.shader.is_some() && i - d > 6000 {
                if n == 0 {
                    return Err("shader jamais vu".into());
                }
                for x in &rendu.manques {
                    eprintln!("rendu : {x}");
                }
                let _ = std::fs::remove_dir_all(&sv);
                return Ok(format!("{n} images (shader disparu ensuite)"));
            }
            if visible && phase && std::env::var_os("STELLA_EFFETS_DEBUG").is_some() {
                let e = m.etat.borrow();
                for (id, c) in &e.scene.couches {
                    if c.proprietes.contains_key("shader") || c.proprietes.contains_key("intermediate_render") {
                        eprintln!("  {i} {id} {:?} {:?}", c.fichier, c.proprietes);
                    }
                }
                eprintln!("  transition : {:?}", e.scene.transition.as_ref().map(|t| (t.genre, t.duree, t.ecoule, t.regle.clone())));
                drop(e);
                if let Ok(x) = std::env::var("STELLA_EFFETS_EVAL") {
                    eprintln!("  {x} = {}", m.evaluer(&x));
                }
            }
            if visible && phase {
                let e = m.etat.borrow();
                let im = rendu.rendre_image(&e.vfs, &e.scene)?;
                stella_rendu::image::ecrire_png(&dossier.join(format!("i-{:04}.png", i - d)), &im)?;
                n += 1;
                if n >= nombre {
                    if let Some(j) = std::env::var_os("STELLA_EFFETS_ETAT") {
                        let _ = j;
                        std::fs::write(dossier.join("etat.json"), e.scene.vers_json()).map_err(|e| e.to_string())?;
                    }
                    for x in &rendu.manques {
                        eprintln!("rendu : {x}");
                    }
                    if std::env::var_os("STELLA_EFFETS_BILAN").is_some() {
                        eprintln!("{}", e.journal.bilan());
                    }
                    let _ = std::fs::remove_dir_all(&sv);
                    return Ok(format!("{} images", n));
                }
            }
            // Shader pas encore paru : on continue d'avancer le texte (il peut venir après un clic).
            if vu.is_some() {
                continue;
            }
        }
        let statut = m.etat.borrow().statut_script();
        if statut >= 3 {
            let (groupe, bs) = boutons(&m);
            if groupe == "lang"
                && let Some((id, _, _)) = bs.iter().find(|(_, _, p2)| p2 == langue)
            {
                if cliquer_couche(&m, id) {
                    continue;
                }
            }
            if bs.iter().any(|(_, p1, _)| p1 == "start") {
                au_titre += 1;
                if au_titre == 60 {
                    if lance {
                        return Err("retour au titre avant le bloc".into());
                    }
                    lance = true;
                    m.evaluer(&format!("title_start({:?})", cas.scene));
                }
                continue;
            }
            au_titre = 0;
            arret += 1;
            if arret >= 120 {
                m.cliquer(l as f64 / 2.0, h as f64 / 2.0);
                arret = 0;
            }
        } else {
            arret = 0;
        }
        if statut == 1 {
            attente += 1;
            if attente > 3 {
                attente = 0;
                m.cliquer(l as f64 / 2.0, h as f64 / 2.0);
            }
        } else {
            attente = 0;
        }
    }
    Err("bloc jamais atteint".into())
}

fn principal() -> Result<(), String> {
    let mut a = std::env::args().skip(1);
    let (mut jeu, mut sortie, mut langue) = (PathBuf::new(), PathBuf::from("effets-scenes"), "en".to_string());
    let (mut cas, mut pas, mut nombre, mut avant) = (Vec::new(), 10u64, 12u64, 0u64);
    while let Some(x) = a.next() {
        let mut val = || a.next().ok_or(format!("valeur manquante après {x}"));
        match x.as_str() {
            "--jeu" => jeu = val()?.into(),
            "--sortie" => sortie = val()?.into(),
            "--langue" => langue = val()?,
            "--pas" => pas = val()?.parse().map_err(|_| "--pas")?,
            "--nombre" => nombre = val()?.parse().map_err(|_| "--nombre")?,
            "--avant" => avant = val()?.parse().map_err(|_| "--avant")?,
            "--cas" => {
                for c in val()?.split(';').filter(|c| !c.is_empty()) {
                    let v: Vec<&str> = c.split(':').collect();
                    if v.len() != 3 && v.len() != 4 {
                        return Err(format!("--cas nom:scène:bloc[:shader] ({c})"));
                    }
                    cas.push(Cas { nom: v[0].into(), scene: v[1].into(), bloc: v[2].into(), shader: v.get(3).map(|x| x.to_string()) });
                }
            }
            _ => return Err(format!("option inconnue {x}")),
        }
    }
    if jeu.as_os_str().is_empty() || cas.is_empty() {
        return Err("usage : stella-effets-scenes --jeu <dossier> --sortie <dossier> --cas nom:scène:bloc".into());
    }
    let mut erreurs = 0;
    for c in &cas {
        match un_cas(&jeu, &sortie, &langue, c, pas.max(1), nombre, avant) {
            Ok(r) => eprintln!("{} : {r}", c.nom),
            Err(e) => {
                eprintln!("{} : échec : {e}", c.nom);
                erreurs += 1;
            }
        }
    }
    if erreurs > 0 { Err(format!("{erreurs} cas en échec")) } else { Ok(()) }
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
