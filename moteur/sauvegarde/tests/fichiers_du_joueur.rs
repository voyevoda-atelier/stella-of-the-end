//! Essais sur de vrais fichiers de sauvegarde, lus seulement si la variable
//! `STELLA_SAUVEGARDES` donne un dossier (copie des `*.dat` du joueur) : aucun fichier du
//! jeu n'est dans le dépôt.

use mlua::{Lua, Value};
use stella_sauvegarde::archive::{self, Genre, Valeur};
use stella_sauvegarde::partie::Partie;
use stella_sauvegarde::pluto;

fn fichiers() -> Vec<std::path::PathBuf> {
    let Ok(d) = std::env::var("STELLA_SAUVEGARDES") else {
        eprintln!("STELLA_SAUVEGARDES absent : essai sauté");
        return Vec::new();
    };
    let mut v: Vec<_> = std::fs::read_dir(d).unwrap().filter_map(|e| e.ok().map(|e| e.path())).filter(|p| p.extension().is_some_and(|x| x == "dat")).collect();
    v.sort();
    v
}

fn tables(g: Genre, r: &archive::Objet) -> Vec<(String, Vec<u8>)> {
    let l = match g {
        Genre::Partie => r.champ(30).and_then(Valeur::objet).and_then(|o| o.champ(2)),
        Genre::Global => r.champ(2),
        Genre::Systeme => r.champ(1),
    };
    l.and_then(Valeur::liste)
        .unwrap_or(&[])
        .iter()
        .filter_map(|p| {
            let t = p.liste()?;
            let v = t.get(1)?.octets()?.to_vec();
            pluto::est_pluto(&v).then(|| (String::from_utf8_lossy(t[0].octets().unwrap()).into_owned(), v))
        })
        .collect()
}

#[test]
fn relecture_et_reecriture_identiques() {
    for f in fichiers() {
        let o = std::fs::read(&f).unwrap();
        let (g, _, brut) = archive::lire_conteneur(&o).unwrap();
        let r = archive::lire_brut(g, &brut).unwrap();
        assert_eq!(archive::ecrire_brut(&r).unwrap(), brut, "{}", f.display());
        if g == Genre::Partie {
            let p = Partie::depuis_objet(&r).unwrap();
            assert_eq!(archive::ecrire_brut(&p.vers_objet()).unwrap(), brut, "modèle, {}", f.display());
        }
        for (_, v) in tables(g, &r) {
            assert_eq!(pluto::ecrire(&pluto::lire(&v).unwrap()), v);
        }
    }
}

/// `pluto.unpersist` puis `pluto.persist` dans notre Lua : même table (comparée par Lua),
/// et les octets sont-ils les mêmes ? (l'ordre de `lua_next` dépend de l'histoire de la
/// table ; on le mesure sans l'exiger).
#[test]
fn passage_par_lua() {
    let lua = Lua::new();
    lua.load(
        r#"function egal(a, b, vus)
            if type(a) ~= type(b) then return false end
            if type(a) ~= "table" then return a == b end
            vus = vus or {}
            if vus[a] then return vus[a] == b end
            vus[a] = b
            for k, v in pairs(a) do
                if type(k) ~= "table" and not egal(v, b[k], vus) then return false end
            end
            for k in pairs(b) do if a[k] == nil then return false end end
            return true
        end"#,
    )
    .exec()
    .unwrap();
    for f in fichiers() {
        let (g, _, r) = archive::lire(&std::fs::read(&f).unwrap()).unwrap();
        for (nom, v) in tables(g, &r) {
            let t = pluto::vers_lua(&lua, &v).unwrap();
            let mut ign = Vec::new();
            let d = pluto::depuis_lua(&t, &mut ign).unwrap();
            assert!(ign.is_empty());
            let t2 = pluto::vers_lua(&lua, &d).unwrap();
            let egal: mlua::Function = lua.globals().get("egal").unwrap();
            assert!(egal.call::<bool>((t.clone(), t2)).unwrap(), "{nom}");
            let d2 = pluto::depuis_lua(&t, &mut ign).unwrap();
            assert_eq!(d, d2);
            eprintln!("{nom} : {} octets, réécrit par notre Lua {} octets, identique : {}", v.len(), d.len(), d == v);
            let _ = Value::Nil;
        }
    }
}
