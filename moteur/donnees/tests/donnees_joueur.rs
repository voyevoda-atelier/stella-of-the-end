//! Essais sur les fichiers du joueur (variable `STELLA_JEU` = dossier du jeu).
//! Sans elle, ils ne font rien et le disent.

use stella_donnees::{Instruction, Script, Vfs, dossier_essai, ini, script};

fn vfs() -> Option<Vfs> {
    let Some(d) = dossier_essai() else {
        eprintln!("STELLA_JEU absent : essai sur les données du joueur sauté");
        return None;
    };
    Some(Vfs::ouvrir(&d).expect("ouverture des archives"))
}

#[test]
fn archives_et_casse() {
    let Some(v) = vfs() else { return };
    assert!(v.nombre() > 0);
    // Sans tenir compte de la casse ni du sens des barres.
    let a = v.lire("system/first.iet").unwrap();
    assert_eq!(v.lire("SYSTEM\\First.IET").unwrap(), a);
    assert!(v.existe("system.ini"));
}

#[test]
fn asb_aller_retour_octet_pour_octet() {
    let Some(v) = vfs() else { return };
    for nom in ["system/ui.asb", "system/save.asb", "system/script.asb"] {
        if !v.existe(nom) {
            continue;
        }
        let d = v.lire(nom).unwrap();
        let s = Script::lire(nom, &d).unwrap();
        assert_eq!(script::ecrire_asb(&s).unwrap(), d, "{nom}");
    }
}

#[test]
fn system_ini_windows() {
    let Some(v) = vfs() else { return };
    let t = String::from_utf8(v.lire("system.ini").unwrap()).unwrap();
    let s = ini::Systeme::depuis(&ini::Ini::lire(&t), "WINDOWS").unwrap();
    assert!(s.largeur > 0 && s.hauteur > 0);
    let boot = Script::lire(&s.script_depart, &v.lire(&s.script_depart).unwrap()).unwrap();
    assert!(boot.instructions.iter().any(|i| matches!(i, Instruction::Lua { .. })));
}
