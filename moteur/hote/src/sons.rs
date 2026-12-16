//! Balises natives de son → état de scène (`scene.sons`), joué par la crate `stella-son`.
//!
//! Établi dans l'exécutable (Rev.3137, gestionnaires des balises de son) :
//!
//! - `splay` (= `sfadein`) coupe net les deux emplacements de musique (courante et ancienne)
//!   puis joue `file` avec un fondu d'entrée de `time` ms ; `loop` absent = **boucle**, seul
//!   « 0 » l'empêche ;
//! - `sxfade` coupe l'ancienne musique, fait de la courante l'ancienne avec un fondu de
//!   sortie de `time` ms, puis joue la nouvelle avec un fondu d'entrée de `time` ms ;
//! - `sstop` (= `sfadeout`) : fondu de sortie de `time` ms (0 : arrêt net) de la musique
//!   courante seulement ;
//! - `seplay` (= `sefadein`) coupe net le son du canal `id`, puis, **si `skippable` vaut
//!   autre chose que 0 et qu'un saut est en cours, ne joue rien** ; sinon joue `file`
//!   (`loop` absent ou « 0 » = une fois) ;
//! - `sestop`, `sefade`, `sepan` : comme leurs équivalents de musique, sur le canal `id` ;
//! - `gain`, `pan`, `time`, `buffer` sont lus par `atoi` (entiers) ;
//! - `setonsoundfinish` s'attache au son en cours du canal `id` (sans `id` : à la musique
//!   courante) ; rien n'est noté si le canal est muet ; un nouveau son sur le canal
//!   l'emporte avec l'ancien ; un arrêt (`sestop`, avec ou sans fondu) ne le déclenche pas.
//!
//! **Moment de la fin signalée** (`CSoundPlayer` : ouverture,
//! mise à jour par image, lecture) : le son est lu en flux dans un tampon
//! DirectSound de deux moitiés de `buffer` ms (2000 ms si `buffer` est absent ou ≤ 0 ;
//! `-1` : tampon statique du fichier entier, seulement pour wasm dans les scripts). Une
//! moitié est remplie quand le curseur de lecture entre dans l'autre. Après la moitié qui
//! contient le dernier échantillon, la suivante est remplie de silence, puis le son est
//! arrêté et le rappel de fin appelé quand le curseur y entre : l'arrêt, l'état « joue »
//! lu par le mode automatique et `wait se=…`, et `setonsoundfinish` tombent à
//! `(⌊durée / buffer⌋ + 1) × buffer` après le début, à l'image près — 3 s pour une voix de
//! 1,2 s avec le `sebuff=3000` des scripts Windows, 2 s pour une musique sans boucle.
//! Voir [`fin_signalee`].
//!
//! Pistes : `bgm` (musique courante), `bgm.ancienne` (musique qui s'éteint), `se.<id>`.

use crate::moteur::Etat;
use stella_donnees::Balise;
use stella_scene::Son;

pub const MUSIQUE: &str = "bgm";
pub const ANCIENNE: &str = "bgm.ancienne";

/// Balises traitées ici.
pub const BALISES: &[&str] = &[
    "splay",
    "sfadein",
    "sxfade",
    "sstop",
    "sfadeout",
    "sfade",
    "span",
    "seplay",
    "sefadein",
    "sestop",
    "sefadeout",
    "sefade",
    "sepan",
    "setonsoundfinish",
    "delonsoundfinish",
];

/// `atoi` du C : entier en tête de la chaîne, 0 sinon.
fn atoi(v: &str) -> i64 {
    let t = v.trim_start();
    let (signe, r) = match t.as_bytes().first() {
        Some(b'-') => (-1, &t[1..]),
        Some(b'+') => (1, &t[1..]),
        _ => (1, t),
    };
    let n: String = r.chars().take_while(|c| c.is_ascii_digit()).collect();
    signe * n.parse::<i64>().unwrap_or(0)
}

fn entier(b: &Balise, k: &str) -> Option<f64> {
    b.param(k).map(|v| atoi(v) as f64)
}

/// `loop` : seul « 0 » exactement vaut faux ; absent : `defaut`.
fn boucle(b: &Balise, defaut: bool) -> bool {
    b.param("loop").map(|v| v != "0").unwrap_or(defaut)
}

/// Durée exacte d'un son (ms), `X_b` compris après `X_a` (lecture sans boucle).
pub fn duree(e: &Etat, fichier: &str) -> Option<f64> {
    let d = crate::medias::duree_ogg(&e.vfs.lire(fichier).ok()?)?;
    let suite = fichier.rsplit_once('.').and_then(|(t, x)| t.strip_suffix("_a").map(|base| format!("{base}_b.{x}")));
    match suite {
        Some(b) if e.vfs.existe(&b) => Some(d + crate::medias::duree_ogg(&e.vfs.lire(&b).ok()?)?),
        _ => Some(d),
    }
}

/// Instant (ms après le début) où Artemis signale la fin d'un son sans boucle de `duree`
/// ms, lu avec un tampon de `buffer` ms (attribut `buffer`, `None` s'il est absent).
pub fn fin_signalee(duree: f64, buffer: Option<i64>) -> f64 {
    match buffer {
        Some(-1) => duree,
        Some(b) if b > 0 => {
            let h = b as f64;
            ((duree / h).floor() + 1.0) * h
        }
        _ => ((duree / 2000.0).floor() + 1.0) * 2000.0,
    }
}

fn nouveau(e: &mut Etat, b: &Balise, defaut_boucle: bool) -> Option<Son> {
    let f = b.param("file")?;
    let fichier = e.resoudre(f);
    let buffer = b.param("buffer").map(atoi);
    let d = duree(e, &fichier).map(|d| fin_signalee(d, buffer));
    if d.is_none() {
        e.manque("son", &fichier, || "durée inconnue (fichier absent ou non Ogg)".into());
    }
    let t = e.scene.temps;
    Some(Son {
        fichier,
        boucle: boucle(b, defaut_boucle),
        gain: entier(b, "gain"),
        debut: t,
        fondu: None,
        duree: d,
        entree: entier(b, "time").unwrap_or(0.0).max(0.0),
        pan: entier(b, "pan").map(|p| (p, 0.0, t)),
        sortie: None,
    })
}

fn arreter(e: &mut Etat, piste: &str, temps: f64) {
    let t = e.scene.temps;
    if temps > 0.0 {
        if let Some(s) = e.scene.sons.get_mut(piste) {
            s.sortie = Some((temps, t));
        }
    } else {
        e.scene.sons.remove(piste);
    }
}

/// Exécute une balise de son. Faux si ce n'en est pas une.
pub fn executer(e: &mut Etat, nom: &str, b: &Balise) -> bool {
    let t = e.scene.temps;
    let temps = entier(b, "time").unwrap_or(0.0).max(0.0);
    let canal = || format!("se.{}", b.param("id").unwrap_or(""));
    match nom {
        "splay" | "sfadein" => {
            e.sur_fin_son.remove(MUSIQUE);
            e.scene.sons.remove(MUSIQUE);
            e.scene.sons.remove(ANCIENNE);
            if let Some(s) = nouveau(e, b, true) {
                e.tracer(format!("son {MUSIQUE} {}{}", s.fichier, if s.boucle { " (boucle)" } else { "" }));
                e.scene.sons.insert(MUSIQUE.into(), s);
            }
        }
        "sxfade" => {
            e.sur_fin_son.remove(MUSIQUE);
            e.scene.sons.remove(ANCIENNE);
            if let Some(mut a) = e.scene.sons.remove(MUSIQUE)
                && temps > 0.0
            {
                a.sortie = Some((temps, t));
                e.scene.sons.insert(ANCIENNE.into(), a);
            }
            if let Some(s) = nouveau(e, b, true) {
                e.tracer(format!("son {MUSIQUE} {} (fondu enchaîné {temps} ms)", s.fichier));
                e.scene.sons.insert(MUSIQUE.into(), s);
            }
        }
        "sstop" | "sfadeout" => {
            arreter(e, MUSIQUE, temps);
            e.tracer(format!("arrêt son {MUSIQUE} ({temps} ms)"));
        }
        "seplay" | "sefadein" => {
            let piste = canal();
            e.scene.sons.remove(&piste);
            // Le rappel de fin appartenait au son remplacé.
            e.sur_fin_son.remove(b.param("id").unwrap_or(""));
            if b.param("skippable").map(|v| atoi(v) != 0).unwrap_or(false) && e.saut {
                return true;
            }
            if let Some(s) = nouveau(e, b, false) {
                e.tracer(format!("son {piste} {}{}", s.fichier, if s.boucle { " (boucle)" } else { "" }));
                e.scene.sons.insert(piste, s);
            }
        }
        "sestop" | "sefadeout" => {
            let piste = canal();
            arreter(e, &piste, temps);
        }
        "sfade" | "sefade" => {
            let piste = if nom == "sfade" { MUSIQUE.to_string() } else { canal() };
            let g = entier(b, "gain").unwrap_or(0.0);
            if let Some(s) = e.scene.sons.get_mut(&piste) {
                s.gain = Some(g);
                s.fondu = Some((g, temps, t));
            }
        }
        "span" | "sepan" => {
            let piste = if nom == "span" { MUSIQUE.to_string() } else { canal() };
            let p = entier(b, "pan").unwrap_or(0.0);
            if let Some(s) = e.scene.sons.get_mut(&piste) {
                s.pan = Some((p, temps, t));
            }
        }
        "setonsoundfinish" => {
            // Attaché au son en cours : rien si le canal (ou la musique) ne joue pas.
            let (cle, piste) = match b.param("id") {
                Some(id) => (id.to_string(), format!("se.{id}")),
                None => (MUSIQUE.to_string(), MUSIQUE.to_string()),
            };
            if e.scene.sons.contains_key(&piste) {
                e.sur_fin_son.insert(cle, b.params.clone());
            }
        }
        "delonsoundfinish" => {
            e.sur_fin_son.remove(b.param("id").unwrap_or(MUSIQUE));
        }
        _ => return false,
    }
    true
}

#[cfg(test)]
mod essais {
    #[test]
    fn moment_de_la_fin() {
        use super::fin_signalee;
        // Voix de 1,2 s, sebuff=3000 : fin signalée à 3 s ; 4 s : 6 s ; 3 s pile : 6 s.
        assert_eq!(fin_signalee(1200.0, Some(3000)), 3000.0);
        assert_eq!(fin_signalee(4000.0, Some(3000)), 6000.0);
        assert_eq!(fin_signalee(3000.0, Some(3000)), 6000.0);
        // Sans buffer : moitiés de 2 s. Tampon statique : fin exacte.
        assert_eq!(fin_signalee(500.0, None), 2000.0);
        assert_eq!(fin_signalee(500.0, Some(0)), 2000.0);
        assert_eq!(fin_signalee(500.0, Some(-1)), 500.0);
    }

    #[test]
    fn atoi_du_c() {
        assert_eq!(super::atoi("950"), 950);
        assert_eq!(super::atoi(" -12x"), -12);
        assert_eq!(super::atoi("1.9"), 1);
        assert_eq!(super::atoi(""), 0);
    }
}
