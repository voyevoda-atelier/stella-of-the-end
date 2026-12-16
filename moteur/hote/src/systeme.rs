//! Fonctions système de la balise `var` (`[var name=… system=…]`) et variables `s.`
//! posées par le moteur.

use crate::moteur::{Etat, texte_nombre};
use stella_donnees::{Balise, Vfs};

/// Nom de l'exécutable d'origine (ce que renverrait `GetExecName` sous Windows).
pub fn nom_executable(vfs: &Vfs) -> Option<String> {
    if let Ok(d) = vfs.lire("script.ini") {
        let ini = stella_donnees::ini::Ini::lire(&String::from_utf8_lossy(&d));
        if let Some(n) = ini.valeur("", "steam_exename") {
            return Some(n.to_string());
        }
    }
    let mut v: Vec<String> = std::fs::read_dir(&vfs.dossier)
        .ok()?
        .flatten()
        .map(|e| e.file_name().to_string_lossy().to_string())
        .filter(|n| n.to_lowercase().ends_with(".exe"))
        .collect();
    v.sort();
    v.into_iter().next()
}

/// Variables `s.` posées au lancement.
pub fn variables_initiales(e: &mut Etat) {
    let sauvegarde = e.config.dossier_sauvegarde.to_string_lossy().replace('\\', "/");
    let jeu = e.config.dossier_jeu.to_string_lossy().replace('\\', "/");
    let v = &mut e.vars;
    v.poser("s.savepath", sauvegarde);
    v.poser("s.datapath", jeu);
    // Version du moteur d'origine (révision lue dans les fichiers du jeu).
    v.poser("s.engineversion", "3137");
    v.poser("s.windowsversion", "10.0");
    v.poser("s.windowstouch", "0");
    v.poser("s.windowsfeaturelevel", "11.0");
    v.poser("s.llp64", "1");
    v.poser("s.clickskip", "0");
    v.poser("s.videovol", "1000");
    // Valeur posée par l'exécutable à son initialisation.
    v.poser("s.automodewait", "1000");
    v.poser("s.status.automode", "0");
    v.poser("s.status.controlskip", "0");
    v.poser("s.enterbuttonassign", "0");
    v.poser("s.current_message_layer", "");
}

/// `[var name=N system=S …]`.
pub fn fonction(e: &mut Etat, nom: &str, sys: &str, b: &Balise) {
    let largeur = e.scene.largeur;
    let hauteur = e.scene.hauteur;
    match sys {
        "delete" => e.vars.supprimer(nom),
        "os" => {
            let p = e.config.plateforme.clone();
            e.vars.poser(nom, p)
        }
        "screen_width" => e.vars.poser(nom, largeur.to_string()),
        "screen_height" => e.vars.poser(nom, hauteur.to_string()),
        "fullscreen" => e.vars.poser(nom, "0"),
        "date" => {
            let (a, mo, j, h, mi, s) = date_locale();
            for (k, val) in [("year", a), ("month", mo), ("day", j), ("hour", h), ("minute", mi), ("second", s)] {
                e.vars.poser(&format!("{nom}.{k}"), val.to_string());
            }
            e.vars.poser(nom, "1");
        }
        "file_crc" => {
            let f = b.param("file").unwrap_or("").to_string();
            match e.vfs.crc32(&f) {
                Ok(c) => e.vars.poser(nom, format!("{c:08x}")),
                Err(_) => e.vars.poser(nom, ""),
            }
        }
        "get_exe_parameter" => {
            // Aucun paramètre de ligne de commande d'origine : rien sous `nom.`.
            e.vars.supprimer(nom);
        }
        "length" => {
            let s = b.param("source").unwrap_or("");
            e.vars.poser(nom, s.chars().count().to_string());
        }
        "url_encode" | "url_decode" => {
            let s = b.param("source").unwrap_or("").to_string();
            e.manque("var-system", sys, || "renvoie la source inchangée".into());
            e.vars.poser(nom, s);
        }
        "get_layer_info" => {
            let id = b.param("id").unwrap_or("").to_string();
            let c = e.scene.couches.get(&id).cloned();
            match c {
                Some(c) => {
                    let (w, h) = crate::medias::taille_couche(&e.vfs, &c);
                    let vals = [
                        ("left", c.nombre_ou("left", 0.0)),
                        ("top", c.nombre_ou("top", 0.0)),
                        ("width", w),
                        ("height", h),
                        ("alpha", c.nombre_ou("alpha", 255.0)),
                    ];
                    for (k, v) in vals {
                        e.vars.poser(&format!("{nom}.{k}"), texte_nombre(v));
                    }
                    e.vars.poser(nom, "1");
                }
                None => {
                    e.manque("get_layer_info", "couche absente", || format!("couche {id}"));
                    e.vars.supprimer(nom);
                }
            }
        }
        "get_message_tags" => {
            // Balises de police en vigueur sur une couche de message, une entrée par balise :
            // `nom.0 = "font,clé,valeur,…"` (forme des chaînes `,size,` `,spacebottom,` …
            // de l'exécutable). Avec `allfont=1`, toutes les clés numériques y figurent
            // (0 si non posées) : la balise Lua `gaiji` lit `size` et `spacebottom`.
            let id = b.param("id").map(str::to_string).or_else(|| e.scene.message_courant.clone()).unwrap_or_default();
            let police = e.scene.messages.get(&id).map(|m| m.police.clone()).unwrap_or_default();
            let mut v = police.clone();
            if b.param("allfont") == Some("1") {
                for k in ["size", "spacetop", "spacemiddle", "spacebottom", "kerning", "rubysize", "shadow", "outline"] {
                    v.entry(k.to_string()).or_insert_with(|| if k == "size" { "24".into() } else { "0".into() });
                }
            }
            let mut t = String::from("font");
            for (k, x) in &v {
                t.push(',');
                t.push_str(k);
                t.push(',');
                t.push_str(x);
            }
            e.vars.supprimer(nom);
            e.vars.poser(&format!("{nom}.0"), t);
            e.vars.poser(nom, "1");
        }
        "get_message_layer_width" => {
            let (l, _) = crate::texte::taille(e);
            e.vars.poser(nom, format!("{}", l.ceil()))
        }
        "get_message_layer_height" => {
            let (_, h) = crate::texte::taille(e);
            e.vars.poser(nom, format!("{}", h.ceil()))
        }
        _ => {
            e.manque("var-system", sys, || format!("{:?}", b.params));
            e.vars.supprimer(nom);
        }
    }
}

/// Date et heure locales du système, fuseau et heure d'été compris (`localtime_r` : sur
/// Mac la variable `TZ` ou `/etc/localtime`, sur Android le réglage du téléphone, que
/// bionic lit quand `TZ` est absente). Sert à l'horodatage des sauvegardes.
fn date_locale() -> (i64, i64, i64, i64, i64, i64) {
    let s = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    date_locale_de(s)
}

/// Date locale d'un instant (secondes depuis 1970) ; en UTC si le système ne sait pas.
fn date_locale_de(s: i64) -> (i64, i64, i64, i64, i64, i64) {
    // SAFETY : `localtime_r` n'écrit que dans `tm`, fourni ici ; `t` vit pendant l'appel.
    unsafe {
        let t = s as libc::time_t;
        let mut tm: libc::tm = std::mem::zeroed();
        if !libc::localtime_r(&t, &mut tm).is_null() {
            return (
                tm.tm_year as i64 + 1900,
                tm.tm_mon as i64 + 1,
                tm.tm_mday as i64,
                tm.tm_hour as i64,
                tm.tm_min as i64,
                tm.tm_sec as i64,
            );
        }
    }
    date_utc(s)
}

/// Date UTC d'un instant (algorithme civil de Howard Hinnant).
fn date_utc(s: i64) -> (i64, i64, i64, i64, i64, i64) {
    let jours = s.div_euclid(86400);
    let sec = s.rem_euclid(86400);
    let z = jours + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m, d, sec / 3600, (sec / 60) % 60, sec % 60)
}

#[cfg(test)]
mod essais_date {
    use super::*;

    unsafe extern "C" {
        fn tzset();
    }

    /// Fuseau imposé par `TZ` : heure d'hiver, heure d'été, et un fuseau à demi-heure.
    /// Seul essai du programme qui touche `TZ`.
    #[test]
    fn fuseau_et_heure_d_ete() {
        let poser = |tz: &str| unsafe {
            std::env::set_var("TZ", tz);
            tzset();
        };
        // 2026-12-15 12:00:00 UTC et 2026-07-01 12:00:00 UTC.
        let (hiver, ete) = (1_797_336_000, 1_782_907_200);
        assert_eq!(date_utc(hiver), (2026, 12, 15, 12, 0, 0));
        assert_eq!(date_utc(ete), (2026, 7, 1, 12, 0, 0));
        poser("Europe/Paris");
        assert_eq!(date_locale_de(hiver), (2026, 12, 15, 13, 0, 0));
        assert_eq!(date_locale_de(ete), (2026, 7, 1, 14, 0, 0));
        poser("America/New_York");
        assert_eq!(date_locale_de(hiver), (2026, 12, 15, 7, 0, 0));
        assert_eq!(date_locale_de(ete), (2026, 7, 1, 8, 0, 0));
        poser("Asia/Kolkata");
        assert_eq!(date_locale_de(hiver), (2026, 12, 15, 17, 30, 0));
        // Changement de jour : 23 h 30 UTC à Tokyo.
        poser("Asia/Tokyo");
        assert_eq!(date_locale_de(hiver + 11 * 3600 + 1800), (2026, 12, 16, 8, 30, 0));
        poser("UTC");
        assert_eq!(date_locale_de(hiver), date_utc(hiver));
        unsafe { std::env::remove_var("TZ") };
        unsafe { tzset() };
    }
}
