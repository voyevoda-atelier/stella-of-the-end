//! Essais du son sur le jeu du joueur (aucun fichier du jeu n'est gardé ni écrit hors du
//! dossier de sortie demandé).
//!
//! ```text
//! stella-son-essais prologue --jeu <dossier du jeu> --sortie <dossier> [--images N]
//!                            [--scenes <préfixe>] [--fondu-enchaine <musique>]
//!                            [--clic-pendant-voix] [--voiceskip 0|1]
//! stella-son-essais reglages --jeu <dossier du jeu> --sortie <dossier>
//! stella-son-essais chargement --jeu <dossier du jeu> --sortie <dossier>
//! stella-son-essais film --fichier <film.mp4> [--seuil 0.001]
//! stella-son-essais depart-film --jeu <dossier du jeu> --fichier <film.mp4>
//! stella-son-essais sdl-factice
//! ```
//!
//! - `depart-film` : départ d'un film plein écran comme dans la fenêtre (rendu non
//!   bloquant, son de stella-plateforme, mélangeur avancé de 1/60 s par image) : image où
//!   le film part, attente du son, trou éventuel avant la première trame du film.
//!
//! - `film` : son d'un film par le même chemin que la boucle (piste du décodeur, entrée PCM
//!   du mélangeur poussée à chaque image de 1/60 s, rendu hors ligne) : instant du premier
//!   échantillon au-dessus du seuil, compté depuis l'image où le film s'ouvre.
//!
//! - `chargement` : pendant le prologue, sauvegarde (`[save]`) quand une musique joue
//!   depuis 10 s, continue jusqu'à ce que la musique change, puis charge (`[load]`) :
//!   la musique sauvegardée doit reprendre, au même volume effectif.
//!
//! - `reglages` : pendant le prologue, quand une musique et une voix jouent, change chaque
//!   volume de l'écran des réglages par les fonctions que ses curseurs appellent
//!   (`volume_master`, `volume_bgm`, `volume_movie`, `sesys_voslider`), puis mesure le
//!   volume effectif de chaque piste dans le mélangeur et le niveau du son rendu.
//!
//! - `prologue` : fait tourner le moteur depuis le lancement (premier dialogue validé, puis
//!   un clic quand le texte attend et qu'aucune voix ne joue) jusqu'à la sortie des
//!   scènes dont le nom commence par `--scenes` (défaut : le prologue, `01_stella_01`),
//!   rend le son hors ligne à chaque image et écrit `prologue.wav` (16 bits). Avec
//!   `--fondu-enchaine M`, la fonction `bgm_play` des scripts du jeu est appelée une fois
//!   pour la musique `M`, 10 s après le début de la première musique : les scripts passent
//!   alors par `sxfade` (fondu enchaîné réel) sans faire avancer l'histoire. Il recalcule ensuite le même mélange
//!   par une voie directe et indépendante (PCM décodé en entier, gains échantillon par
//!   échantillon, en f64, à partir des seuls états de scène relevés) et compare les deux :
//!   rapport signal sur écart, niveaux, durées des lectures, fondus.
//! - `sdl-factice` : ouvre la sortie SDL3 avec le pilote `dummy` (rien n'est joué), vérifie
//!   que le fil audio tire le mélangeur, puis la pause et la reprise.

use stella_donnees::Vfs;
use stella_hote::{Attente, Config, Moteur, Sortie};
use stella_scene::Son;
use stella_son::decodage::{self, Octets, Pcm};
use stella_son::{courbe, suivi, wav, HorsLigne, Reglages, FREQUENCE};
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::process::ExitCode;

/// État relevé après une image : temps, sons de la scène, réglages de volume.
struct Releve {
    temps: f64,
    /// Trame du rendu à partir de laquelle cet état s'applique.
    trame: usize,
    sons: BTreeMap<String, Son>,
    reglages: Reglages,
}

fn prologue(args: &[String]) -> Result<(), String> {
    let mut jeu = None;
    let mut sortie = None;
    let mut images: u64 = 60 * 60 * 15;
    let mut prefixe = "01_stella_01".to_string();
    let mut fondu_enchaine: Option<String> = None;
    let mut sans_attendre_voix = false;
    let mut voiceskip: Option<String> = None;
    let mut i = 0;
    while i < args.len() {
        if args[i] == "--clic-pendant-voix" {
            sans_attendre_voix = true;
            i += 1;
            continue;
        }
        let v = args.get(i + 1).cloned().ok_or(format!("valeur manquante après {}", args[i]))?;
        match args[i].as_str() {
            "--jeu" => jeu = Some(PathBuf::from(v)),
            "--sortie" => sortie = Some(PathBuf::from(v)),
            "--images" => images = v.parse().map_err(|_| "--images")?,
            "--scenes" => prefixe = v,
            "--fondu-enchaine" => fondu_enchaine = Some(v),
            "--voiceskip" => voiceskip = Some(v),
            x => return Err(format!("option inconnue {x}")),
        }
        i += 2;
    }
    let (jeu, sortie) = (jeu.ok_or("--jeu manquant")?, sortie.ok_or("--sortie manquant")?);
    std::fs::create_dir_all(&sortie).map_err(|e| e.to_string())?;
    let sauvegardes = sortie.join("sauvegardes");
    let _ = std::fs::remove_dir_all(&sauvegardes);
    let m = Moteur::nouveau(Config {
        achat: stella_hote::ticket::Achat::pour(&jeu),
        dossier_jeu: jeu,
        dossier_sauvegarde: sauvegardes,
        plateforme: "windows".into(),
        section_ini: "WINDOWS".into(),
    })?;
    {
        let mut e = m.etat.borrow_mut();
        let f = std::fs::File::create(sortie.join("journal.txt")).map_err(|e| e.to_string())?;
        e.journal.sortie = Some(Box::new(std::io::BufWriter::new(f)));
    }
    let (l, h) = {
        let e = m.etat.borrow();
        (e.scene.largeur as f64, e.scene.hauteur as f64)
    };
    // Premier lancement : le dialogue de départ a trois boutons ; le premier est validé.
    let mut clics = vec![(l / 2.0, 472.0 * h / 1080.0)];
    let mut hl = HorsLigne::nouveau(FREQUENCE);
    let mut releves: Vec<Releve> = Vec::new();
    let dt = 1000.0 / 60.0;
    let mut attente = 0;
    let mut dans_prologue = false;
    let mut script = String::new();
    for n in 0..images {
        m.image(dt).map_err(|e| format!("image {n} : {e}"))?;
        if let Some(s) = m.sortie() {
            if let Sortie::Erreur(r) = s {
                return Err(r);
            }
            break;
        }
        script = m.evaluer("scr and scr.ip and scr.ip.file");
        if script.starts_with(&prefixe) {
            dans_prologue = true;
        } else if dans_prologue {
            break;
        }
        {
            let e = m.etat.borrow();
            let reglages = Reglages::depuis(|k| e.vars.lire(k).map(String::from), hl.suivi.canaux());
            hl.image(&e.scene, reglages.clone(), &e.vfs);
            releves.push(Releve { temps: e.scene.temps, trame: hl.trames() as usize, sons: e.scene.sons.clone(), reglages });
        }
        if let Some(mus) = &fondu_enchaine {
            let pret = {
                let e = m.etat.borrow();
                e.scene.sons.get("bgm").map(|s| e.scene.temps - s.debut > 10_000.0).unwrap_or(false)
            };
            if pret {
                let r = m.evaluer(&format!("bgm_play({{file=\"{mus}\", time=2000}})"));
                let e = m.etat.borrow();
                println!(
                    "fondu enchaîné demandé à {:.1} s ({r}) : pistes {:?}",
                    e.scene.temps / 1000.0,
                    e.scene.sons.iter().filter(|(k, _)| k.starts_with("bgm")).map(|(k, s)| format!("{k}={} entrée {} sortie {:?}", s.fichier, s.entree, s.sortie)).collect::<Vec<_>>()
                );
                fondu_enchaine = None;
            }
        }
        if let Some(v) = voiceskip.take() {
            if dans_prologue {
                m.evaluer(&format!("(function() conf.voiceskip={v} end)()"));
            } else {
                voiceskip = Some(v);
            }
        }
        let voix = !sans_attendre_voix && m.etat.borrow().scene.sons.values().any(|s| s.fichier.contains("/vo/"));
        if matches!(m.etat.borrow().attente, Attente::Clic | Attente::Arret) && !voix {
            attente += 1;
            if attente >= 30 {
                let (x, y) = if clics.is_empty() { (l / 2.0, h / 2.0) } else { clics.remove(0) };
                m.cliquer(x, y);
                attente = 0;
            }
        } else {
            attente = 0;
        }
    }
    let temps_fin = hl.trames() as f64 * 1000.0 / FREQUENCE as f64;
    if !dans_prologue {
        return Err("prologue jamais atteint".into());
    }
    let vfs = m.etat.borrow().vfs.clone();
    let wav_sortie = sortie.join("prologue.wav");
    wav::ecrire_16(&wav_sortie, FREQUENCE, 2, &hl.pcm).map_err(|e| e.to_string())?;
    println!(
        "rendu : {} images, {:.1} s de son, dernier script {script}, {} lectures, {} erreurs, fichier {}",
        releves.len(),
        temps_fin / 1000.0,
        hl.suivi.trace.len(),
        hl.suivi.erreurs.len() + hl.melangeur.erreurs.len(),
        wav_sortie.display()
    );
    for e in hl.suivi.erreurs.iter().chain(&hl.melangeur.erreurs) {
        println!("  erreur : {e}");
    }
    comparer(&releves, &hl.pcm, &vfs)
}

// ---------------------------------------------------------------------------------------
// Référence directe.

/// Une lecture : fichier et début, présente sur une suite d'images.
struct LectureRef {
    piste: String,
    fichier: String,
    debut: f64,
    /// Relevés où la lecture est présente, avec son nom de piste à ce moment (une lecture
    /// renommée par un fondu enchaîné change de nom).
    images: Vec<(usize, String)>,
}

fn lectures(releves: &[Releve]) -> Vec<LectureRef> {
    let mut v: Vec<LectureRef> = Vec::new();
    let mut ouvertes: HashMap<(String, u64), usize> = HashMap::new();
    for (i, r) in releves.iter().enumerate() {
        for (piste, s) in &r.sons {
            let cle = (s.fichier.clone(), s.debut.to_bits());
            let k = *ouvertes.entry(cle).or_insert_with(|| {
                v.push(LectureRef { piste: piste.clone(), fichier: s.fichier.clone(), debut: s.debut, images: Vec::new() });
                v.len() - 1
            });
            // Une lecture renommée (fondu enchaîné) garde son identité ; on suit son nom.
            v[k].piste = piste.clone();
            v[k].images.push((i, piste.clone()));
        }
    }
    v
}

/// Valeur d'un fondu linéaire de `de` vers `vers` en `duree` ms commencé à `t0`, au temps `t`.
fn lineaire(de: f64, vers: f64, duree: f64, t0: f64, t: f64) -> f64 {
    if duree <= 0.0 || t >= t0 + duree {
        vers
    } else if t <= t0 {
        de
    } else {
        de + (vers - de) * (t - t0) / duree
    }
}

/// Facteurs (fondu, gain) et panoramique d'une lecture au temps `t`, d'après l'état `s` et
/// l'histoire des états précédents (`avant` : valeurs au début du dernier changement).
struct Etats {
    /// (début du fondu de gain, valeur de départ).
    gain_depart: Option<(f64, f64)>,
    pan_depart: Option<(f64, f64)>,
    sortie_depart: Option<(f64, f64)>,
}

fn facteur_entree(s: &Son, t: f64) -> f64 {
    if s.entree > 0.0 { lineaire(0.0, 1000.0, s.entree, s.debut, t) } else { 1000.0 }
}

fn comparer(releves: &[Releve], rendu: &[f32], vfs: &Vfs) -> Result<(), String> {
    let f = FREQUENCE as f64;
    let n = rendu.len() / 2;
    let mut reference = vec![0f64; n * 2];
    let mut cache: HashMap<String, Pcm> = HashMap::new();
    let _ = &f;
    let lects = lectures(releves);
    println!("lectures relevées : {}", lects.len());
    {
        // Ce que le passage a exercé (dernier état de chaque lecture).
        let mut vus: BTreeMap<&str, usize> = BTreeMap::new();
        for l in &lects {
            let (i, p) = l.images.last().unwrap();
            let s = &releves[*i].sons[p];
            let mut compter = |k: &'static str, oui: bool| {
                if oui {
                    *vus.entry(k).or_default() += 1;
                }
            };
            compter("fondu d'entrée", s.entree > 0.0);
            compter("fondu de sortie", s.sortie.is_some());
            compter("gain progressif", s.fondu.is_some());
            compter("gain", s.gain.is_some());
            compter("panoramique", s.pan.is_some());
            compter("boucle", s.boucle);
            compter("fondu enchaîné", l.piste == "bgm.ancienne");
            compter("rééchantillonnage", cache_freq(vfs, &l.fichier) != Some(FREQUENCE));
        }
        println!("exercé : {vus:?}");
    }
    let mut rapports = Vec::new();
    for l in &lects {
        let pcm = match cache.get(&l.fichier) {
            Some(p) => p.clone(),
            None => {
                let p = suivi::pcm_complet(vfs, &l.fichier)?;
                cache.insert(l.fichier.clone(), p.clone());
                p
            }
        };
        // Longueurs de l'intro et de la suite (boucle sur la suite seule).
        let intro = decodage::decoder_tout(Octets::from(vfs.lire(&l.fichier).map_err(|e| e.to_string())?))?.trames();
        let total = pcm.trames();
        let fs = pcm.frequence as f64;
        let c = pcm.canaux;
        let mut etats = Etats { gain_depart: None, pan_depart: None, sortie_depart: None };
        let mut precedent: Option<&Son> = None;
        // Horloge de la lecture : elle avance avec le rendu depuis l'image où elle est
        // apparue, et commence à la position atteinte à cet instant.
        let (k0, t0_lecture) = (releves[l.images[0].0].trame, releves[l.images[0].0].temps);
        let saut0 = ((t0_lecture - l.debut).max(0.0) * fs / 1000.0).round();
        let mut energie = 0f64;
        let mut premiere = None;
        let mut derniere = 0usize;
        let mut min_ampl = f64::MAX;
        let mut max_ampl = 0f64;
        for (i, piste) in &l.images {
            let i = *i;
            let r = &releves[i];
            let s = &r.sons[piste];
            // Débuts des fondus : valeur atteinte au moment du changement.
            if precedent.map(|p| p.fondu != s.fondu).unwrap_or(s.fondu.is_some())
                && let Some((_, _, t0)) = s.fondu
            {
                let avant = precedent.map(|p| gain_de(p, &etats, t0)).unwrap_or(1000.0);
                etats.gain_depart = Some((t0, avant));
            }
            if precedent.map(|p| p.pan != s.pan).unwrap_or(s.pan.is_some())
                && let Some((_, d, t0)) = s.pan
            {
                let avant = if precedent.is_none() && d > 0.0 { 0.0 } else { precedent.map(|p| pan_de(p, &etats, t0)).unwrap_or(0.0) };
                etats.pan_depart = Some((t0, avant));
            }
            if precedent.map(|p| p.sortie != s.sortie).unwrap_or(s.sortie.is_some())
                && let Some((_, t0)) = s.sortie
            {
                etats.sortie_depart = Some((t0, facteur_entree(s, t0)));
            }
            precedent = Some(s);
            // Intervalle rendu avec cet état : jusqu'au relevé suivant.
            let a = r.trame;
            let b = releves.get(i + 1).map(|x| x.trame).unwrap_or(n).min(n);
            let maitre = if suivi::groupe(piste) == stella_son::Groupe::Musique { r.reglages.musique } else { r.reglages.effets };
            let segain = suivi::canal(piste).and_then(|k| r.reglages.canaux.get(&k).copied());
            for k in a..b {
                let t = t0_lecture + (k - k0) as f64 * 1000.0 / f;
                // Position dans la source (même fréquence ou interpolation linéaire).
                let p = saut0 + (k - k0) as f64 * fs / f;
                if p < 0.0 {
                    continue;
                }
                let pi = p.floor() as u64;
                let pos = |q: u64| -> Option<u64> {
                    if q < total {
                        Some(q)
                    } else if s.boucle {
                        let debut_boucle = if intro < total { intro } else { 0 };
                        Some(debut_boucle + (q - debut_boucle) % (total - debut_boucle))
                    } else {
                        None
                    }
                };
                let Some(q0) = pos(pi) else { continue };
                let x = p - pi as f64;
                let lire = |q: u64, voie: usize| pcm.echantillons[q as usize * c + voie.min(c - 1)] as f64;
                let val = |voie: usize| {
                    let v0 = lire(q0, voie);
                    if x == 0.0 { v0 } else { pos(pi + 1).map(|q1| v0 + (lire(q1, voie) - v0) * x).unwrap_or(v0) }
                };
                // Volume.
                let mut fondu = facteur_entree(s, t);
                if let (Some((d, _)), Some((t0, de))) = (s.sortie, etats.sortie_depart) {
                    fondu = lineaire(de, 0.0, d, t0, t);
                }
                let gain = gain_de(s, &etats, t);
                let mut facteurs = Vec::new();
                if s.entree > 0.0 || s.sortie.is_some() {
                    facteurs.push(fondu as i32);
                }
                if s.gain.is_some() {
                    facteurs.push(gain as i32);
                }
                if let Some(g) = segain {
                    facteurs.push(g);
                }
                let v = courbe::volume(maitre, &facteurs);
                let ampl = courbe::amplitude(v) as f64;
                let (g, d) = courbe::balance(pan_de(s, &etats, t) as i32);
                let (gg, dd) = (ampl * g as f64, ampl * d as f64);
                let (vg, vd) = (val(0), val(1));
                reference[2 * k] += vg * gg;
                reference[2 * k + 1] += vd * dd;
                energie += vg * vg + vd * vd;
                premiere.get_or_insert(k);
                derniere = k;
                min_ampl = min_ampl.min(ampl);
                max_ampl = max_ampl.max(ampl);
            }
        }
        rapports.push((l, premiere, derniere, energie, min_ampl, max_ampl, total as f64 * 1000.0 / fs));
    }
    if let Ok(d) = std::env::var("STELLA_SON_REFERENCE") {
        // Diagnostic : référence directe en WAV flottant.
        let v: Vec<f32> = reference.iter().map(|&x| x as f32).collect();
        wav::ecrire_flottant(std::path::Path::new(&d), FREQUENCE, 2, &v).map_err(|e| e.to_string())?;
    }
    // Comparaison.
    let mut sig = 0f64;
    let mut err = 0f64;
    let mut pire = 0f64;
    let mut pire_k = 0;
    for k in 0..n * 2 {
        let r = reference[k];
        let e = rendu[k] as f64 - r;
        sig += r * r;
        err += e * e;
        if e.abs() > pire {
            pire = e.abs();
            pire_k = k / 2;
        }
    }
    let rsb = 10.0 * (sig / err.max(1e-30)).log10();
    let rms = |v: f64| 20.0 * (v / (n as f64 * 2.0)).sqrt().max(1e-12).log10();
    println!(
        "mélange rendu contre référence directe : RSB {rsb:.1} dB ; niveau de la référence {:.1} dBFS, de l'écart {:.1} dBFS ; pire écart {pire:.5} à {:.3} s",
        rms(sig),
        rms(err),
        pire_k as f64 / f
    );
    // Par lecture : RSB local, présence, durée.
    println!("par lecture (piste, fichier, début s, présent s, durée du fichier s, amplitude min-max, RSB local dB) :");
    let mut faibles = 0;
    for (l, a, b, _, amin, amax, duree) in &rapports {
        let Some(a) = *a else {
            println!("  {} {} : jamais audible", l.piste, l.fichier);
            continue;
        };
        let (mut s2, mut e2) = (0f64, 0f64);
        for k in a..=*b {
            for v in 0..2 {
                let r = reference[2 * k + v];
                s2 += r * r;
                let e = rendu[2 * k + v] as f64 - r;
                e2 += e * e;
            }
        }
        let local = 10.0 * (s2 / e2.max(1e-30)).log10();
        if local < 40.0 && s2 > 1e-6 {
            faibles += 1;
        }
        println!(
            "  {:<8} {:<34} {:>8.3} {:>8.3} {:>8.3}  {:.3}-{:.3}  {:.1}",
            l.piste,
            l.fichier,
            l.debut / 1000.0,
            (*b - a + 1) as f64 / f,
            duree / 1000.0,
            amin,
            amax,
            local
        );
    }
    println!("lectures sous 40 dB de RSB local : {faibles}");
    Ok(())
}

fn cache_freq(vfs: &Vfs, f: &str) -> Option<u32> {
    decodage::entete(&vfs.lire(f).ok()?).ok().map(|(_, fr)| fr)
}

fn gain_de(s: &Son, e: &Etats, t: f64) -> f64 {
    match (s.fondu, e.gain_depart) {
        (Some((vers, d, t0)), Some((_, de))) => lineaire(de, vers, d, t0, t),
        _ => s.gain.unwrap_or(1000.0),
    }
}

fn pan_de(s: &Son, e: &Etats, t: f64) -> f64 {
    match (s.pan, e.pan_depart) {
        (Some((vers, d, t0)), Some((_, de))) => lineaire(de, vers, d, t0, t),
        (Some((vers, _, _)), None) => vers,
        _ => 0.0,
    }
}

// ---------------------------------------------------------------------------------------

fn sdl_factice() -> Result<(), String> {
    use stella_son::melangeur::{Commande, Lecture, Morceau, Source};
    use std::time::Duration;
    // Pilote factice exigé avant toute ouverture : jamais de son sur les haut-parleurs.
    unsafe { std::env::set_var("SDL_AUDIO_DRIVER", "dummy") };
    let mut audio = stella_son::Audio::sdl_factice()?;
    let pilote = stella_son::sortie_sdl::SortieSdl::pilote();
    println!("pilote SDL : {pilote}");
    if pilote != "dummy" {
        return Err("le pilote factice n'a pas été retenu".into());
    }
    // Source silencieuse en boucle (même si le pilote changeait, rien ne s'entendrait).
    let pcm = Pcm { canaux: 2, frequence: 44100, echantillons: std::sync::Arc::new(vec![0.0; 2 * 44100]) };
    let source = Source::nouvelle(Morceau::Memoire { pcm, pos: 0 }, None, true)?;
    let m = audio.melangeur();
    m.lock().unwrap().appliquer(Commande::Jouer {
        piste: "bgm".into(),
        lecture: Box::new(Lecture { source, groupe: stella_son::Groupe::Musique, canal: None, gain: None, pan: 0, entree_ms: 0.0, ecoule_ms: 0.0 }),
    });
    let trames = || m.lock().unwrap().trames;
    std::thread::sleep(Duration::from_millis(600));
    let t1 = trames();
    println!("après 0,6 s : {t1} trames tirées par le fil audio ({:.2} s)", t1 as f64 / FREQUENCE as f64);
    audio.pause();
    std::thread::sleep(Duration::from_millis(100));
    let t2 = trames();
    std::thread::sleep(Duration::from_millis(500));
    let t3 = trames();
    println!("en pause : {t2} puis {t3} trames 0,5 s plus tard");
    audio.reprendre();
    std::thread::sleep(Duration::from_millis(500));
    let t4 = trames();
    println!("après reprise et 0,5 s : {t4} trames (+{})", t4 - t3);
    // Perte du périphérique : un autre périphérique retiré ne change rien ; le nôtre fait
    // rouvrir la sortie, en gardant l'état de pause.
    let dev = audio.peripherique();
    let autre = audio.peripherique_retire(dev.wrapping_add(1000));
    audio.pause();
    let rouverte = audio.peripherique_retire(dev);
    std::thread::sleep(Duration::from_millis(300));
    let t5 = trames();
    std::thread::sleep(Duration::from_millis(300));
    let t6 = trames();
    audio.reprendre();
    std::thread::sleep(Duration::from_millis(500));
    let t7 = trames();
    println!(
        "périphérique {dev} : retrait d'un autre → réouverture {autre} ; retrait du nôtre → réouverture {rouverte} (nouveau {}), en pause {t5} puis {t6}, après reprise {t7}",
        audio.peripherique()
    );
    let joue = m.lock().unwrap().joue("bgm");
    drop(audio);
    if t1 == 0 || t3 != t2 || t4 <= t3 || !joue || autre || !rouverte || t6 != t5 || t7 <= t6 {
        return Err("sortie SDL factice : comportement inattendu".into());
    }
    println!("sortie SDL factice : correcte");
    Ok(())
}

fn reglages(args: &[String]) -> Result<(), String> {
    let mut jeu = None;
    let mut sortie = None;
    let mut i = 0;
    while i + 1 < args.len() {
        match args[i].as_str() {
            "--jeu" => jeu = Some(PathBuf::from(&args[i + 1])),
            "--sortie" => sortie = Some(PathBuf::from(&args[i + 1])),
            x => return Err(format!("option inconnue {x}")),
        }
        i += 2;
    }
    let (jeu, sortie) = (jeu.ok_or("--jeu manquant")?, sortie.ok_or("--sortie manquant")?);
    std::fs::create_dir_all(&sortie).map_err(|e| e.to_string())?;
    let sauvegardes = sortie.join("sauvegardes");
    let _ = std::fs::remove_dir_all(&sauvegardes);
    let m = Moteur::nouveau(Config { achat: stella_hote::ticket::Achat::pour(&jeu), dossier_jeu: jeu, dossier_sauvegarde: sauvegardes, plateforme: "windows".into(), section_ini: "WINDOWS".into() })?;
    {
        let mut e = m.etat.borrow_mut();
        let f = std::fs::File::create(sortie.join("journal.txt")).map_err(|e| e.to_string())?;
        e.journal.sortie = Some(Box::new(std::io::BufWriter::new(f)));
    }
    let (l, h) = {
        let e = m.etat.borrow();
        (e.scene.largeur as f64, e.scene.hauteur as f64)
    };
    let mut clics = vec![(l / 2.0, 472.0 * h / 1080.0)];
    let mut hl = HorsLigne::nouveau(FREQUENCE);
    let dt = 1000.0 / 60.0;
    let image = |m: &Moteur, hl: &mut HorsLigne| -> Result<(), String> {
        m.image(dt)?;
        let e = m.etat.borrow();
        let r = Reglages::depuis(|k| e.vars.lire(k).map(String::from), hl.suivi.canaux());
        hl.image(&e.scene, r, &e.vfs);
        Ok(())
    };
    // Avancer jusqu'à une voix qui commence pendant qu'une musique joue.
    let mut attente = 0;
    let mut voix = None;
    for _ in 0..60 * 60 * 10 {
        image(&m, &mut hl)?;
        {
            let e = m.etat.borrow();
            if e.scene.sons.contains_key("bgm") {
                voix = e.scene.sons.iter().find(|(_, s)| s.fichier.contains("/vo/") && e.scene.temps - s.debut < 200.0).map(|(k, _)| k.clone());
            }
        }
        if voix.is_some() {
            break;
        }
        let parle = m.etat.borrow().scene.sons.values().any(|s| s.fichier.contains("/vo/"));
        if matches!(m.etat.borrow().attente, Attente::Clic | Attente::Arret) && !parle {
            attente += 1;
            if attente >= 30 {
                let (x, y) = if clics.is_empty() { (l / 2.0, h / 2.0) } else { clics.remove(0) };
                m.cliquer(x, y);
                attente = 0;
            }
        } else {
            attente = 0;
        }
    }
    let voix = voix.ok_or("aucune voix sur une musique dans le prologue")?;
    let id = voix.trim_start_matches("se.").to_string();
    let ch = m.evaluer(&format!("scr.sesys.buff[{id}] and scr.sesys.buff[{id}].ch or (scr.sesys.buff['{id}'] and scr.sesys.buff['{id}'].ch)"));
    println!("musique et voix ({voix}, personnage {ch}) à {:.1} s", m.etat.borrow().scene.temps / 1000.0);
    let lire = |m: &Moteur, hl: &HorsLigne| {
        let e = m.etat.borrow();
        let v = |k: &str| e.vars.lire(k).unwrap_or("-").to_string();
        (
            format!("s.sevol {} s.bgmvol {} s.videovol {}", v("s.sevol"), v("s.bgmvol"), v("s.videovol")),
            hl.melangeur.volume("bgm").unwrap_or(-1),
            hl.melangeur.volume(&voix).unwrap_or(-1),
        )
    };
    let rms = |hl: &HorsLigne, depuis: usize| {
        let x = &hl.pcm[depuis..];
        (x.iter().map(|v| (*v as f64).powi(2)).sum::<f64>() / x.len().max(1) as f64).sqrt()
    };
    let essais: Vec<(&str, String, String)> = vec![
        ("général 90 → 45", "conf.master=45 volume_master()".into(), "conf.master=90 volume_master()".into()),
        ("musique 17 → 51", "conf.bgm=51 volume_bgm()".into(), "conf.bgm=17 volume_bgm()".into()),
        ("voix 82 → 41", "conf.voice=41 sesys_voslider('voice')".into(), "conf.voice=82 sesys_voslider('voice')".into()),
        (
            "voix du personnage → 50",
            format!("conf['{ch}']=50 sesys_voslider('{ch}')"),
            format!("conf['{ch}']=nil sesys_voslider('{ch}')"),
        ),
        ("vidéo 33 → 66", "conf.movie=66 volume_movie()".into(), "conf.movie=33 volume_movie()".into()),
        ("muet général", "conf.fl_master=0 volume_master() sesys_voslider('voice')".into(), "conf.fl_master=1 volume_master() sesys_voslider('voice')".into()),
        ("muet musique", "conf.fl_bgm=0 volume_bgm()".into(), "conf.fl_bgm=1 volume_bgm()".into()),
        ("muet voix", "conf.fl_voice=0 sesys_voslider('voice')".into(), "conf.fl_voice=1 sesys_voslider('voice')".into()),
    ];
    let essayer = |m: &Moteur, hl: &mut HorsLigne, piste: &str, nom: &str, faire: &str, defaire: &str| -> Result<(), String> {
        let (e0, b0, v0) = lire(m, hl);
        let p0 = hl.melangeur.volume(piste).unwrap_or(-1);
        let avant = rms(hl, hl.pcm.len().saturating_sub(2 * 1600));
        m.evaluer(&format!("(function() {faire} end)()"));
        image(m, hl)?;
        let debut = hl.pcm.len();
        image(m, hl)?;
        let (e1, b, v) = lire(m, hl);
        let p1 = hl.melangeur.volume(piste).unwrap_or(-1);
        let apres = rms(hl, debut);
        println!("{nom:<24} : {e0} → {e1}");
        println!("{:<24}   musique {b0} → {b}, voix {v0} → {v}, {piste} {p0} → {p1} ; niveau rendu {avant:.4} → {apres:.4}", "");
        m.evaluer(&format!("(function() {defaire} end)()"));
        image(m, hl)?;
        image(m, hl)?;
        Ok(())
    };
    // Laisser le fondu d'entrée de la voix finir.
    for _ in 0..20 {
        image(&m, &mut hl)?;
    }
    for (nom, faire, defaire) in &essais {
        essayer(&m, &mut hl, &voix, nom, faire, defaire)?;
    }
    // Effets : attendre un effet (pas une voix) en cours.
    let mut effet = None;
    for _ in 0..60 * 60 * 5 {
        image(&m, &mut hl)?;
        let e = m.etat.borrow();
        effet = e
            .scene
            .sons
            .iter()
            .find(|(k, s)| k.starts_with("se.") && s.fichier.contains("/se/") && e.scene.temps - s.debut > 400.0 && e.scene.temps - s.debut < 600.0)
            .map(|(k, _)| k.clone());
        drop(e);
        if effet.is_some() {
            break;
        }
        if matches!(m.etat.borrow().attente, Attente::Clic | Attente::Arret) {
            attente += 1;
            if attente >= 30 {
                m.cliquer(l / 2.0, h / 2.0);
                attente = 0;
            }
        }
    }
    let effet = effet.ok_or("aucun effet en cours")?;
    println!("effet en cours : {effet} à {:.1} s", m.etat.borrow().scene.temps / 1000.0);
    essayer(&m, &mut hl, &effet, "effets 50 → 10", "conf.se=10 sesys_voslider('se')", "conf.se=50 sesys_voslider('se')")?;
    essayer(&m, &mut hl, &effet, "muet effets", "conf.fl_se=0 sesys_voslider('se')", "conf.fl_se=1 sesys_voslider('se')")?;
    let (etat1, _, _) = lire(&m, &hl);
    println!("retour : {etat1}");
    Ok(())
}

fn chargement(args: &[String]) -> Result<(), String> {
    let mut jeu = None;
    let mut sortie = None;
    let mut i = 0;
    while i + 1 < args.len() {
        match args[i].as_str() {
            "--jeu" => jeu = Some(PathBuf::from(&args[i + 1])),
            "--sortie" => sortie = Some(PathBuf::from(&args[i + 1])),
            x => return Err(format!("option inconnue {x}")),
        }
        i += 2;
    }
    let (jeu, sortie) = (jeu.ok_or("--jeu manquant")?, sortie.ok_or("--sortie manquant")?);
    std::fs::create_dir_all(&sortie).map_err(|e| e.to_string())?;
    let sauvegardes = sortie.join("sauvegardes");
    let _ = std::fs::remove_dir_all(&sauvegardes);
    let m = Moteur::nouveau(Config { achat: stella_hote::ticket::Achat::pour(&jeu), dossier_jeu: jeu, dossier_sauvegarde: sauvegardes, plateforme: "windows".into(), section_ini: "WINDOWS".into() })?;
    {
        let mut e = m.etat.borrow_mut();
        let f = std::fs::File::create(sortie.join("journal.txt")).map_err(|e| e.to_string())?;
        e.journal.sortie = Some(Box::new(std::io::BufWriter::new(f)));
    }
    let (l, h) = {
        let e = m.etat.borrow();
        (e.scene.largeur as f64, e.scene.hauteur as f64)
    };
    let mut clics = vec![(l / 2.0, 472.0 * h / 1080.0)];
    let mut hl = HorsLigne::nouveau(FREQUENCE);
    let mut chargements = 0u64;
    let mut attente = 0;
    let mut pas = |m: &Moteur, hl: &mut HorsLigne, cliquer: bool| -> Result<(), String> {
        m.image(1000.0 / 60.0)?;
        {
            let e = m.etat.borrow();
            if e.sauvegarde.chargements != chargements {
                chargements = e.sauvegarde.chargements;
                hl.oublier();
            }
            let r = Reglages::depuis(|k| e.vars.lire(k).map(String::from), hl.suivi.canaux());
            hl.image(&e.scene, r, &e.vfs);
        }
        if cliquer && matches!(m.etat.borrow().attente, Attente::Clic | Attente::Arret) {
            attente += 1;
            if attente >= 30 {
                let (x, y) = if clics.is_empty() { (l / 2.0, h / 2.0) } else { clics.remove(0) };
                m.cliquer(x, y);
                attente = 0;
            }
        } else {
            attente = 0;
        }
        Ok(())
    };
    let musique = |m: &Moteur| m.etat.borrow().scene.sons.get("bgm").map(|s| (s.fichier.clone(), m.etat.borrow().scene.temps - s.debut));
    let lua = |m: &Moteur, code: &str| m.lua.load(code).set_name("essai").exec().map_err(|e| e.to_string());
    // 1. Une musique qui joue depuis 10 s.
    let mut n = 0;
    while !musique(&m).is_some_and(|(_, t)| t > 10_000.0) {
        pas(&m, &mut hl, true)?;
        n += 1;
        if n > 60 * 60 * 10 {
            return Err("aucune musique".into());
        }
    }
    let (f0, _) = musique(&m).unwrap();
    let v0 = hl.melangeur.volume("bgm").unwrap_or(-1);
    lua(&m, r#"tag{"save", file="essai.dat"}"#)?;
    pas(&m, &mut hl, false)?;
    println!("sauvegarde à {:.1} s : musique {f0}, volume effectif {v0}", m.etat.borrow().scene.temps / 1000.0);
    // 2. Avancer jusqu'à ce que la musique change ou s'arrête.
    let mut n = 0;
    while musique(&m).map(|(f, _)| f) == Some(f0.clone()) {
        pas(&m, &mut hl, true)?;
        n += 1;
        if n > 60 * 60 * 10 {
            return Err("la musique ne change jamais".into());
        }
    }
    let apres = musique(&m).map(|(f, _)| f).unwrap_or_else(|| "aucune".into());
    println!("plus tard ({:.1} s) : musique {apres}", m.etat.borrow().scene.temps / 1000.0);
    // 3. Chargement.
    lua(&m, r#"tag{"load", file="essai.dat"}"#)?;
    let debut = hl.pcm.len();
    for _ in 0..180 {
        pas(&m, &mut hl, false)?;
    }
    let (f1, t1) = musique(&m).ok_or("aucune musique après le chargement")?;
    let v1 = hl.melangeur.volume("bgm").unwrap_or(-1);
    let x = &hl.pcm[debut..];
    let rms = (x.iter().map(|v| (*v as f64).powi(2)).sum::<f64>() / x.len().max(1) as f64).sqrt();
    let e = m.etat.borrow();
    println!(
        "après le chargement ({} chargement, 3 s) : musique {f1} depuis {:.1} s, volume effectif {v1}, pistes du mélangeur {:?}, niveau rendu {rms:.4}",
        e.sauvegarde.chargements,
        t1 / 1000.0,
        hl.melangeur.pistes()
    );
    if f1 != f0 || v1 != v0 || rms == 0.0 {
        return Err("la musique n'a pas repris comme sauvegardée".into());
    }
    println!("chargement : correct");
    Ok(())
}

fn film(args: &[String]) -> Result<(), String> {
    let mut fichier = None;
    let mut seuil = 0.001f32;
    let mut i = 0;
    while i + 1 < args.len() {
        match args[i].as_str() {
            "--fichier" => fichier = Some(PathBuf::from(&args[i + 1])),
            "--seuil" => seuil = args[i + 1].parse().map_err(|_| "--seuil")?,
            x => return Err(format!("option inconnue {x}")),
        }
        i += 2;
    }
    let fichier = fichier.ok_or("--fichier manquant")?;
    let mut piste = stella_video::PisteAudio::ouvrir(&fichier).ok_or("pas de piste son")?;
    println!("piste : {} Hz, {} canaux", piste.frequence, piste.canaux);
    let mut hl = HorsLigne::nouveau(FREQUENCE);
    let entree = hl.video(piste.canaux as usize, piste.frequence);
    let c = piste.canaux.max(1) as u64;
    let mut pousse = 0u64; // trames poussées
    let mut brut: Vec<f32> = Vec::new(); // voie gauche telle que décodée
    let image_ms = 1000.0 / 60.0;
    // Image k : la boucle rend le son jusqu'à l'instant de l'image (son.image), puis pousse
    // ce que le décodeur a prêt. Hors ligne, le décodeur doit suivre le temps réel : on
    // attend qu'il ait donné au moins de quoi couvrir l'image suivante.
    for k in 0..(60 * 3) {
        hl.rendre_jusqua(k as f64 * image_ms);
        let besoin = ((k + 2) as f64 * image_ms / 1000.0 * piste.frequence as f64) as u64;
        let debut = std::time::Instant::now();
        while pousse < besoin && !piste.finie() && debut.elapsed().as_secs() < 10 {
            let v = piste.prendre();
            if v.is_empty() {
                std::thread::sleep(std::time::Duration::from_millis(1));
                continue;
            }
            pousse += v.len() as u64 / c;
            brut.extend(v.iter().step_by(c as usize).map(|&x| x as f32 / 32768.0));
            entree.pousser_i16(&v);
        }
    }
    hl.rendre_jusqua(3000.0);
    let premier = hl.pcm.iter().position(|x| x.abs() > seuil).map(|n| n / 2);
    match premier {
        Some(n) => println!(
            "premier échantillon au-dessus de {seuil} : trame {n}, {:.4} s après l'ouverture du film ; manques {} ; trames tirées {}",
            n as f64 / FREQUENCE as f64,
            entree.manques(),
            entree.tirees()
        ),
        None => println!("aucun son au-dessus de {seuil} dans les 3 premières secondes"),
    }
    let brut_premier = brut.iter().position(|x| x.abs() > seuil);
    println!("décodé : premier échantillon au-dessus de {seuil} à {:?} s", brut_premier.map(|n| n as f64 / piste.frequence as f64));
    // Décalage du rendu sur le décodé (voie gauche), par corrélation sur 1,0 à 2,5 s
    // (même fréquence seulement : sinon le rééchantillonnage brouille la mesure).
    if piste.frequence == FREQUENCE {
        let rendu: Vec<f32> = hl.pcm.iter().step_by(2).copied().collect();
        let (a, b) = (48_000usize, 120_000usize);
        let mut meilleur = (0i64, f64::MIN);
        for d in -4800i64..=4800 {
            let mut s = 0.0f64;
            for n in a..b {
                let m = n as i64 + d;
                if m >= 0 && (m as usize) < rendu.len() && n < brut.len() {
                    s += brut[n] as f64 * rendu[m as usize] as f64;
                }
            }
            if s > meilleur.1 {
                meilleur = (d, s);
            }
        }
        println!("rendu en retard de {} trames ({:.2} ms) sur le décodé", meilleur.0, meilleur.0 as f64 / 48.0);
    }
    Ok(())
}

fn depart_film(args: &[String]) -> Result<(), String> {
    let (mut jeu, mut fichier) = (None, None);
    let mut i = 0;
    while i + 1 < args.len() {
        match args[i].as_str() {
            "--jeu" => jeu = Some(PathBuf::from(&args[i + 1])),
            "--fichier" => fichier = Some(args[i + 1].clone()),
            x => return Err(format!("option inconnue {x}")),
        }
        i += 2;
    }
    let (jeu, fichier) = (jeu.ok_or("--jeu manquant")?, fichier.ok_or("--fichier manquant")?);
    let config = Config { achat: stella_hote::ticket::Achat::pour(&jeu), dossier_jeu: jeu.clone(), dossier_sauvegarde: std::env::temp_dir().join("stella-depart-film"), plateforme: "windows".into(), section_ini: "WINDOWS".into() };
    let mut etat = stella_hote::moteur::Etat::nouveau(std::rc::Rc::new(Vfs::ouvrir(&jeu).map_err(|e| e.to_string())?), config, 1920, 1080);
    etat.scene.video = Some(stella_scene::Video { fichier: fichier.clone(), couche: None, boucle: false, passable: true, debut: 0.0, duree: None, finie: false });
    let mut rendu = stella_rendu::Rendu::nouveau(1920, 1080)?;
    rendu.attente_bloquante = false;
    rendu.attendre_son = true;
    let mut son = stella_plateforme::son::Son::sans_sortie();
    let m = son.audio().ok_or("pas de mélangeur")?.melangeur();
    let image_ms = 1000.0 / 60.0;
    let mut sortie: Vec<f32> = Vec::new();
    let mut tampon = vec![0f32; 2 * 800];
    let mut depart = None;
    let mut cede = None;
    let debut = std::time::Instant::now();
    for k in 0..(60 * 20) {
        let t0 = std::time::Instant::now();
        etat.scene.temps = k as f64 * image_ms;
        son.image(&etat, image_ms);
        rendu.rendre_image(&etat.vfs, &etat.scene)?;
        let pistes = rendu.sortir_audio();
        if !pistes.is_empty() && cede.is_none() {
            cede = Some(k);
        }
        son.films(pistes, &etat);
        if son.film_pret() {
            rendu.son_pret();
        }
        for f in rendu.films_demarres() {
            son.film_demarre(&f);
            depart = Some(k);
            let v = etat.scene.video.as_mut().unwrap();
            v.debut = etat.scene.temps;
        }
        for (f, r) in rendu.videos_illisibles() {
            return Err(format!("{f} illisible : {r}"));
        }
        // Le mélangeur tire 1/60 s pendant la présentation de cette image.
        m.lock().map_err(|_| "verrou")?.produire(&mut tampon);
        sortie.extend_from_slice(&tampon);
        if depart.is_some_and(|d| k >= d + 120) {
            break;
        }
        // Temps réel : le décodeur a 1/60 s par image, comme dans la fenêtre.
        if let Some(r) = std::time::Duration::from_secs_f64(image_ms / 1000.0).checked_sub(t0.elapsed()) {
            std::thread::sleep(r);
        }
    }
    let d = depart.ok_or("le film n'est jamais parti")?;
    println!(
        "piste cédée à l'image {:?}, film parti à l'image {d} ({:.0} ms après l'ouverture, {:.1} s réelles)",
        cede,
        d as f64 * image_ms,
        debut.elapsed().as_secs_f64()
    );
    // Avant le départ : silence ; au départ : la trame 0 du film (celle du décodé).
    let a = d * 800;
    let avant = sortie[..2 * a].iter().any(|&x| x != 0.0);
    let premier = sortie[2 * a..].chunks(2).position(|c| c[0] != 0.0 || c[1] != 0.0);
    let mut brut = stella_video::PisteAudio::ouvrir(std::path::Path::new(&fichier)).ok_or("piste")?;
    let mut b: Vec<i16> = Vec::new();
    let t = std::time::Instant::now();
    while b.len() < 2 * 48_000 && t.elapsed().as_secs() < 10 {
        let v = brut.prendre();
        if v.is_empty() {
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        b.extend(v);
    }
    let premier_brut = b.chunks(2).position(|c| c[0] != 0 || c[1] != 0);
    println!("son avant le départ : {avant} ; première trame non nulle après le départ : {premier:?} ; dans le décodé : {premier_brut:?}");
    let ecart = sortie[2 * a..].iter().zip(b.iter()).take(2 * 48_000).map(|(x, y)| (x - *y as f32 / 32768.0).abs()).fold(0.0f32, f32::max);
    println!("écart maximal sur la première seconde, sortie contre décodé : {ecart:.6}");
    Ok(())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let r = match args.first().map(String::as_str) {
        Some("prologue") => prologue(&args[1..]),
        Some("sdl-factice") => sdl_factice(),
        Some("reglages") => reglages(&args[1..]),
        Some("chargement") => chargement(&args[1..]),
        Some("film") => film(&args[1..]),
        Some("depart-film") => depart_film(&args[1..]),
        _ => Err("usage : stella-son-essais prologue --jeu <dossier> --sortie <dossier> | sdl-factice".into()),
    };
    match r {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}
