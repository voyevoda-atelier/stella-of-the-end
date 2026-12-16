//! L'objet `e` que le moteur passe aux scripts Lua (`function system_initlua(engine)`), et
//! l'environnement Lua (bibliothèque `pluto`, accès aux fichiers limité).
//!
//! `e` est une table de fonctions ; une méthode inconnue est consignée au journal la
//! première fois et répond `nil`.

use crate::moteur::{Attente, Origine, Partage, balise_de_table, valeur_texte};
use mlua::{Function, Lua, MultiValue, Table, Value, Variadic};

fn texte(v: &Value) -> String {
    valeur_texte(v).unwrap_or_default()
}

/// Construit `e` et l'environnement Lua.
pub fn installer(lua: &Lua, etat: &Partage) -> mlua::Result<Table> {
    let e = lua.create_table()?;
    let ajouter = |nom: &str, f: Function| e.raw_set(nom, f);

    // ------------------------------------------------------------ balises
    {
        let et = etat.clone();
        ajouter(
            "tag",
            lua.create_function(move |lua, (_s, t): (Value, Table)| {
                let b = balise_de_table(&et, &t)?;
                crate::natives::executer(lua, &et, &b, Origine::Lua).map_err(mlua::Error::RuntimeError)?;
                Ok(())
            })?,
        )?;
    }
    {
        let et = etat.clone();
        ajouter(
            "enqueueTag",
            lua.create_function(move |_, (_s, t): (Value, Table)| {
                let b = balise_de_table(&et, &t)?;
                et.borrow_mut().file.push_back(b);
                Ok(())
            })?,
        )?;
    }
    // ------------------------------------------------------------ variables et temps
    {
        let et = etat.clone();
        ajouter(
            "var",
            lua.create_function(move |_, (_s, nom): (Value, Value)| {
                let nom = texte(&nom);
                let mut e = et.borrow_mut();
                let v = e.vars.lire(&nom).map(str::to_string);
                if v.is_none() && nom.starts_with("s.") {
                    e.manque("variable-système", &nom, || "absente, vaut \"0\"".into());
                }
                Ok(v.unwrap_or_else(|| "0".into()))
            })?,
        )?;
    }
    {
        let et = etat.clone();
        ajouter("now", lua.create_function(move |_, _: MultiValue| Ok(et.borrow().temps.floor() as i64))?)?;
    }
    {
        let et = etat.clone();
        ajouter("random", lua.create_function(move |_, _: MultiValue| Ok(et.borrow_mut().hasard() as i64))?)?;
    }
    // ------------------------------------------------------------ fichiers
    {
        let et = etat.clone();
        ajouter(
            "include",
            lua.create_function(move |lua, (_s, chemin): (Value, Value)| {
                let chemin = texte(&chemin);
                let d = et.borrow().lire_fichier(&chemin);
                match d {
                    Some(d) => lua.load(&d[..]).set_name(format!("@{chemin}")).exec(),
                    None => {
                        et.borrow_mut().manque("include", &chemin, || "fichier absent".into());
                        Ok(())
                    }
                }
            })?,
        )?;
    }
    {
        let et = etat.clone();
        ajouter(
            "isFileExists",
            lua.create_function(move |_, (_s, chemin): (Value, Value)| Ok(et.borrow().fichier_existe(&texte(&chemin))))?,
        )?;
    }
    {
        // Blocs de texte d'un PNG (`tEXt`) : position des personnages (`comment`).
        let et = etat.clone();
        ajouter(
            "loadPngComments",
            lua.create_function(move |lua, (_s, chemin): (Value, Value)| {
                let e = et.borrow();
                let c = crate::natives::image(&e, &texte(&chemin));
                let Some(d) = (!c.is_empty()).then(|| e.vfs.lire(&c).ok()).flatten() else { return Ok(Value::Nil) };
                let blocs = crate::medias::textes_png(&d);
                if blocs.is_empty() {
                    return Ok(Value::Nil);
                }
                let t = lua.create_table()?;
                for (k, v) in blocs {
                    t.set(k.to_lowercase(), lua.create_string(&v)?)?;
                    t.set(k, lua.create_string(&v)?)?;
                }
                Ok(Value::Table(t))
            })?,
        )?;
    }
    {
        let et = etat.clone();
        ajouter(
            "file",
            lua.create_function(move |lua, (_s, chemin): (Value, Value)| {
                let d = et.borrow().lire_fichier(&texte(&chemin));
                match d {
                    Some(d) => Ok(Value::String(lua.create_string(&d)?)),
                    None => Ok(Value::Nil),
                }
            })?,
        )?;
    }
    {
        let et = etat.clone();
        ajouter(
            "setMagicPath",
            lua.create_function(move |_, (_s, t): (Value, Table)| {
                let nom: String = t.get(1)?;
                let chemin: String = t.get(2)?;
                et.borrow_mut().chemins_magiques.insert(nom, chemin);
                Ok(())
            })?,
        )?;
    }
    // ------------------------------------------------------------ gestionnaires
    {
        let et = etat.clone();
        ajouter(
            "setEventHandler",
            lua.create_function(move |_, (_s, t): (Value, Table)| {
                let mut e = et.borrow_mut();
                for p in t.pairs::<String, Value>() {
                    let (k, v) = p?;
                    match valeur_texte(&v) {
                        Some(f) if !f.is_empty() => {
                            e.gestionnaires.insert(k, f);
                        }
                        _ => {
                            e.gestionnaires.remove(&k);
                        }
                    }
                }
                Ok(())
            })?,
        )?;
    }
    {
        let et = etat.clone();
        ajouter(
            "setTagFilter",
            lua.create_function(move |_, (_s, t): (Value, Option<Table>)| {
                et.borrow_mut().filtre_balises = t;
                Ok(())
            })?,
        )?;
    }
    {
        let et = etat.clone();
        ajouter(
            "setEventFilter",
            lua.create_function(move |_, (_s, f): (Value, Option<Function>)| {
                et.borrow_mut().filtre_evenements = f;
                Ok(())
            })?,
        )?;
    }
    // ------------------------------------------------------------ état du script
    {
        let et = etat.clone();
        ajouter(
            "setScriptStatus",
            lua.create_function(move |_, (_s, n): (Value, i64)| {
                let mut e = et.borrow_mut();
                e.attente = match n {
                    0 => Attente::Aucune,
                    1 => Attente::Clic,
                    2 => Attente::Transition { entree: true },
                    3 => Attente::Arret,
                    4 => Attente::ArretSansEntree,
                    _ => {
                        e.manque("setScriptStatus", &n.to_string(), || "statut inconnu".into());
                        e.attente.clone()
                    }
                };
                Ok(())
            })?,
        )?;
    }
    {
        let et = etat.clone();
        ajouter("getScriptStatus", lua.create_function(move |_, _: MultiValue| Ok(et.borrow().statut_script()))?)?;
    }
    {
        let et = etat.clone();
        ajouter(
            "getScriptStack",
            lua.create_function(move |lua, _: MultiValue| {
                let e = et.borrow();
                let t = lua.create_table()?;
                let n = e.pile.len();
                for (i, c) in e.pile.iter().enumerate() {
                    let f = lua.create_table()?;
                    f.set("file", c.fichier.as_str())?;
                    // Balises réservées du niveau : celle d'un rappel, puis sa file.
                    let file = if i + 1 == n { &e.file } else { &c.file };
                    let rc = lua.create_table()?;
                    for b in c.rappel.iter().chain(file.iter()) {
                        let x = lua.create_table()?;
                        x.set("name", b.nom.as_str())?;
                        x.set("parameter", crate::moteur::table_balise(lua, b)?)?;
                        rc.raw_set(rc.raw_len() + 1, x)?;
                    }
                    f.set("reservedCommands", rc)?;
                    t.raw_set(i + 1, f)?;
                }
                Ok(t)
            })?,
        )?;
    }
    {
        let et = etat.clone();
        ajouter(
            "getScriptWaitReason",
            lua.create_function(move |lua, _: MultiValue| {
                let t = lua.create_table()?;
                // `time` : échéance absolue sur l'horloge de `e:now()` (ms).
                match &et.borrow().attente {
                    Attente::Attendre { fin, texte, son, video, .. } => {
                        // `time` seulement avec une échéance  : le
                        // `wait` du texte (`scenario`), d'une vidéo ou d'un son sans `time` n'en
                        // a pas. Le jeu en dépend : avec une échéance passée, son filtre des
                        // touches (`adv/keyevent.lua`, mode `wait`) n'envoie pas le clic.
                        let echeance = !*texte && !*video && (son.is_none() || *fin > 0.0);
                        if echeance {
                            t.set("time", fin.floor() as i64)?;
                        }
                        if *texte {
                            t.set("textTween", 1)?;
                        }
                        if let Some(p) = son {
                            t.set("sound", p.strip_prefix("se.").unwrap_or(p))?;
                        }
                        if *video {
                            t.set("video", 1)?;
                        }
                    }
                    Attente::Video { .. } => t.set("video", 1)?,
                    _ => {}
                }
                Ok(t)
            })?,
        )?;
    }
    // ------------------------------------------------------------ entrées
    {
        let et = etat.clone();
        ajouter("isDown", lua.create_function(move |_, (_s, k): (Value, i64)| Ok(et.borrow().entrees.tenue(k)))?)?;
    }
    {
        let et = etat.clone();
        ajouter("isDownEdge", lua.create_function(move |_, (_s, k): (Value, i64)| Ok(et.borrow().entrees.appui(k)))?)?;
    }
    {
        let et = etat.clone();
        ajouter("isUpEdge", lua.create_function(move |_, (_s, k): (Value, i64)| Ok(et.borrow().entrees.relache(k)))?)?;
    }
    {
        let et = etat.clone();
        ajouter(
            "overrideKey",
            lua.create_function(move |_, (_s, t): (Value, Table)| {
                let k: Option<i64> = t.get("key")?;
                let s: i64 = t.get::<Option<i64>>("status")?.unwrap_or(0);
                et.borrow_mut().entrees.remplacer(k, s);
                Ok(())
            })?,
        )?;
    }
    {
        let et = etat.clone();
        ajouter(
            "getMousePoint",
            lua.create_function(move |lua, _: MultiValue| {
                let (x, y) = et.borrow().entrees.souris;
                let t = lua.create_table()?;
                t.set("x", x)?;
                t.set("y", y)?;
                Ok(t)
            })?,
        )?;
    }
    {
        let et = etat.clone();
        ajouter(
            "getTouchCount",
            lua.create_function(move |_, _: MultiValue| Ok(if et.borrow().entrees.tenue(1) { 1 } else { 0 }))?,
        )?;
    }
    {
        let et = etat.clone();
        ajouter(
            "getTouchPoint",
            lua.create_function(move |lua, _: MultiValue| {
                let t = lua.create_table()?;
                let e = et.borrow();
                if e.entrees.tenue(1) {
                    let p = lua.create_table()?;
                    p.set("x", e.entrees.souris.0)?;
                    p.set("y", e.entrees.souris.1)?;
                    t.raw_set(1, p)?;
                }
                Ok(t)
            })?,
        )?;
    }
    // ------------------------------------------------------------ surfaces (cache d'images)
    {
        // Les images sont lues à la demande : le cache d'Artemis n'a pas d'équivalent.
        // Ces méthodes répondent « chargé » tout de suite.
        ajouter("bindSurface", lua.create_function(|_, _: MultiValue| Ok(true))?)?;
        ajouter("bindSurfaceAsync", lua.create_function(|_, _: MultiValue| Ok(true))?)?;
        ajouter("unbindSurface", lua.create_function(|_, _: MultiValue| Ok(()))?)?;
        ajouter("clearSurfaceLoadQueue", lua.create_function(|_, _: MultiValue| Ok(()))?)?;
        ajouter("isLoadingSurface", lua.create_function(|_, _: MultiValue| Ok(false))?)?;
    }
    // ------------------------------------------------------------ divers
    {
        let et = etat.clone();
        ajouter(
            "debug",
            lua.create_function(move |_, (_s, v): (Value, Value)| {
                let t = match &v {
                    Value::Table(t) => t.get::<Option<String>>("data")?.unwrap_or_default(),
                    autre => texte(autre),
                };
                et.borrow_mut().tracer(format!("debug {t}"));
                Ok(())
            })?,
        )?;
    }
    for nom in ["setUseMultiTouch", "setFlickSensitivity", "setUseTouchHold"] {
        // Réglages du toucher : sans objet tant que le toucher n'est pas branché.
        let et = etat.clone();
        let n = nom.to_string();
        ajouter(
            nom,
            lua.create_function(move |_, args: Variadic<Value>| {
                let v = args.get(1).map(texte).unwrap_or_default();
                et.borrow_mut().autorisations.insert(format!("e.{n}"), v);
                Ok(())
            })?,
        )?;
    }

    {
        // `restoreFontCache(chemin)` : l'original (`CLua`) charge d'un bloc un
        // cache d'images de caractères préparé à l'avance, puis rend la main, sans attente du
        // script. Ici les caractères sont tracés à la demande : rien à charger.
        let et = etat.clone();
        ajouter(
            "restoreFontCache",
            lua.create_function(move |_, args: Variadic<Value>| {
                let c = args.get(1).map(texte).unwrap_or_default();
                et.borrow_mut().tracer(format!("restoreFontCache {c} : sans objet (caractères tracés à la demande)"));
                Ok(())
            })?,
        )?;
    }

    // Méthodes inconnues : journal, puis `nil`.
    let meta = lua.create_table()?;
    {
        let et = etat.clone();
        meta.set(
            "__index",
            lua.create_function(move |lua, (_t, k): (Value, String)| {
                let et2 = et.clone();
                let nom = k.clone();
                et.borrow_mut().manque("méthode", &k, || "méthode de e non prise en charge".into());
                lua.create_function(move |_, _: MultiValue| {
                    et2.borrow_mut().manque("méthode", &nom, || "méthode de e non prise en charge".into());
                    Ok(Value::Nil)
                })
            })?,
        )?;
    }
    e.set_metatable(Some(meta))?;

    environnement(lua, etat)?;
    Ok(e)
}

/// `pluto`, `print`, et accès aux fichiers limité au dossier de sauvegarde (écriture) et
/// au dossier du jeu (lecture seule).
fn environnement(lua: &Lua, etat: &Partage) -> mlua::Result<()> {
    let g = lua.globals();
    let pluto = lua.create_table()?;
    {
        let et = etat.clone();
        pluto.set(
            "persist",
            lua.create_function(move |lua, (_perm, v): (Value, Value)| {
                let mut ign = Vec::new();
                let d = crate::pluto::persister(&v, &mut ign)?;
                for i in ign {
                    et.borrow_mut().manque("pluto", &i, || "valeur non sauvegardable remplacée par nil".into());
                }
                lua.create_string(&d)
            })?,
        )?;
    }
    {
        let et = etat.clone();
        pluto.set(
            "unpersist",
            lua.create_function(move |lua, (_perm, d): (Value, mlua::LuaString)| match crate::pluto::depersister(lua, &d.as_bytes()) {
                Ok(v) => Ok(v),
                Err(err) => {
                    et.borrow_mut().manque("pluto", "unpersist", || err.to_string());
                    Ok(Value::Nil)
                }
            })?,
        )?;
    }
    g.set("pluto", pluto)?;
    {
        let et = etat.clone();
        g.set(
            "print",
            lua.create_function(move |_, args: Variadic<Value>| {
                let t: Vec<String> = args.iter().map(|v| valeur_texte(v).unwrap_or_else(|| v.type_name().into())).collect();
                et.borrow_mut().tracer(format!("lua: {}", t.join("\t")));
                Ok(())
            })?,
        )?;
    }
    {
        let et = etat.clone();
        g.set(
            "__stella_resoudre",
            lua.create_function(move |_, (chemin, mode): (String, Option<String>)| {
                let mode = mode.unwrap_or_else(|| "r".into());
                let e = et.borrow();
                if let Some(p) = e.chemin_sauvegarde(&chemin) {
                    if !mode.starts_with('r')
                        && let Some(d) = p.parent()
                    {
                        let _ = std::fs::create_dir_all(d);
                    }
                    return Ok(Some(p.to_string_lossy().to_string()));
                }
                let relatif = !chemin.starts_with('/') && !chemin.contains(':');
                if mode.starts_with('r') && !mode.contains('+') && relatif {
                    // Lecture relative : depuis le dossier du jeu, comme l'original.
                    if let Some(p) = e.vfs.chemin_libre(&chemin) {
                        return Ok(Some(p.to_string_lossy().to_string()));
                    }
                    return Ok(None);
                }
                drop(e);
                et.borrow_mut().manque("io", &chemin, || format!("accès refusé (mode {mode})"));
                Ok(None)
            })?,
        )?;
    }
    {
        let et = etat.clone();
        g.set(
            "__stella_refus",
            lua.create_function(move |_, nom: String| {
                et.borrow_mut().manque("lua-os", &nom, || "fonction du système refusée".into());
                Ok(())
            })?,
        )?;
    }
    lua.load(
        r#"
local ouvrir, resoudre, refus = io.open, __stella_resoudre, __stella_refus
io.open = function(chemin, mode)
    local p = resoudre(chemin, mode)
    if not p then return nil, chemin .. ": accès refusé" end
    return ouvrir(p, mode)
end
for _, n in ipairs({"execute", "exit", "remove", "rename", "tmpname"}) do
    os[n] = function() refus("os." .. n) return nil end
end
for _, n in ipairs({"lines", "input", "output", "popen"}) do
    io[n] = function() refus("io." .. n) return nil end
end
os.getenv = function(n) if n == "username" or n == "USERNAME" then return "player" end return nil end
loadfile, dofile = nil, nil
__stella_resoudre, __stella_refus = nil, nil
"#,
    )
    .set_name("environnement")
    .exec()?;
    Ok(())
}
