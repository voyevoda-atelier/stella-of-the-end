//! Fichiers abîmés : tronqués, octets changés, version inconnue, tailles absurdes. La
//! lecture doit toujours rendre une erreur, jamais paniquer, boucler ni réserver une
//! mémoire démesurée. Données synthétiques seulement (aucun fichier du jeu).

use std::panic::{AssertUnwindSafe, catch_unwind};
use stella_donnees::Balise;
use stella_sauvegarde::archive::{self, Genre, VERSION};
use stella_sauvegarde::fichiers::{self, Globales};
use stella_sauvegarde::partie::{Niveau, Partie};
use stella_sauvegarde::pluto::{self, Pluto};

fn bal(nom: &str, p: &[(&str, &str)]) -> Balise {
    Balise { nom: nom.into(), params: p.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(), ligne: 3 }
}

fn table_pluto() -> Vec<u8> {
    let t = Pluto::Table {
        reference: 1,
        meta: Box::new(Pluto::Nil),
        paires: vec![
            (Pluto::Chaine(2, b"a".to_vec()), Pluto::Nombre(3, 1.5)),
            (Pluto::Chaine(4, b"b".to_vec()), Pluto::Booleen(5, 1)),
            (
                Pluto::Chaine(6, b"t".to_vec()),
                Pluto::Table { reference: 7, meta: Box::new(Pluto::Nil), paires: vec![(Pluto::Nombre(8, 1.0), Pluto::Renvoi(1))] },
            ),
        ],
    };
    pluto::ecrire(&t)
}

fn partie() -> Vec<u8> {
    let mut p = Partie::default();
    p.pile = vec![
        Niveau { fichier: "a.asb".into(), index: 11, courante: Some(bal("calllua", &[("function", "f")])), ..Default::default() },
        Niveau { fichier: "b.asb".into(), index: 3, etat: 1, etat_precedent: 1, file: vec![bal("wait", &[("time", "0")])], ..Default::default() },
    ];
    p.enregistreur.noter(&bal("lyc", &[("id", "1.0"), ("file", "x")]), "");
    p.enregistreur.noter(&bal("chgmsg", &[("id", "m")]), "");
    p.enregistreur.noter(&bal("print", &[("data", "texte")]), "m");
    p.enregistreur.noter(&bal("splay", &[("file", "s")]), "");
    p.message_courant = "m".into();
    p.sur_appui = vec![(27, bal("setonpush", &[("key", "27")]))];
    p.roles = vec![(0, vec![1, 124])];
    p.gestionnaires = vec![("onLoad".into(), "restore".into())];
    p.variables = vec![("scr".into(), table_pluto())];
    p.ecrire().unwrap()
}

fn globales() -> Vec<u8> {
    Globales { marques: vec![("a.asb".into(), vec![1, 2, 3])], variables: vec![("g.x".into(), table_pluto())] }.ecrire().unwrap()
}

fn systeme() -> Vec<u8> {
    fichiers::ecrire_systeme(&[("s.a".into(), b"1".to_vec()), ("s.b".into(), b"deux".to_vec())]).unwrap()
}

/// Toutes les lectures possibles d'un fichier : aucune ne doit paniquer.
fn lire_tout(o: &[u8]) -> bool {
    let r = catch_unwind(AssertUnwindSafe(|| {
        let a = Partie::lire(o).is_ok();
        let b = Globales::lire(o).is_ok();
        let c = fichiers::lire_systeme(o).is_ok();
        a || b || c
    }));
    match r {
        Ok(lu) => lu,
        Err(_) => panic!("panique sur {} octets", o.len()),
    }
}

/// Générateur pseudo-aléatoire reproductible (xorshift).
struct Hasard(u64);
impl Hasard {
    fn suivant(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
}

#[test]
fn fichiers_tronques() {
    for (nom, f) in [("partie", partie()), ("globales", globales()), ("systeme", systeme())] {
        assert!(lire_tout(&f), "{nom} intact illisible");
        for n in 0..f.len() {
            assert!(!lire_tout(&f[..n]), "{nom} tronqué à {n} accepté");
        }
        let mut plus = f.clone();
        plus.push(0);
        assert!(!lire_tout(&plus), "{nom} : octet en trop accepté");
    }
}

#[test]
fn version_et_genre() {
    let f = partie();
    let (g, v, brut) = archive::lire_conteneur(&f).unwrap();
    assert_eq!((g, v), (Genre::Partie, VERSION));
    let autre = archive::ecrire_conteneur(Genre::Partie, VERSION + 1, &brut);
    let e = Partie::lire(&autre).unwrap_err();
    assert!(e.contains("version"), "{e}");
    let e = Globales::lire(&f).unwrap_err();
    assert!(e.contains("BOWS"), "{e}");
    // Taille annoncée absurde : refusée sans réserver la mémoire.
    let mut x = f.clone();
    x[8..12].copy_from_slice(&u32::MAX.to_le_bytes());
    assert!(Partie::lire(&x).is_err());
    // Taille annoncée trop petite : la décompression s'arrête là.
    let mut x = f.clone();
    x[8..12].copy_from_slice(&10u32.to_le_bytes());
    assert!(Partie::lire(&x).is_err());
}

/// Contenu décompressé modifié puis recompressé (le flux zlib reste valide) : chaque
/// octet changé, chaque mot remplacé par des valeurs limites, puis des changements
/// multiples au hasard.
#[test]
fn contenu_abime() {
    let mut h = Hasard(0x5EED_1234_ABCD_0001);
    for (genre, f) in [(Genre::Partie, partie()), (Genre::Global, globales()), (Genre::Systeme, systeme())] {
        let (_, _, brut) = archive::lire_conteneur(&f).unwrap();
        let refaire = |b: &[u8]| archive::ecrire_conteneur(genre, VERSION, b);
        for i in 0..brut.len() {
            let mut b = brut.clone();
            b[i] ^= 0xFF;
            lire_tout(&refaire(&b));
            if i + 4 <= brut.len() {
                for mot in [0u32, 1, 0x7FFF_FFFF, 0xFFFF_FFFF, brut.len() as u32] {
                    let mut b = brut.clone();
                    b[i..i + 4].copy_from_slice(&mot.to_le_bytes());
                    lire_tout(&refaire(&b));
                }
            }
        }
        for _ in 0..3000 {
            let mut b = brut.clone();
            for _ in 0..1 + h.suivant() % 6 {
                let i = (h.suivant() as usize) % b.len();
                b[i] = h.suivant() as u8;
            }
            if h.suivant() % 4 == 0 {
                let n = (h.suivant() as usize) % b.len();
                b.truncate(n);
            }
            lire_tout(&refaire(&b));
        }
    }
}

/// Variables Pluto abîmées : la lecture et la conversion vers Lua rendent une erreur.
#[test]
fn pluto_abime() {
    let f = table_pluto();
    let lua = mlua::Lua::new();
    let mut h = Hasard(0xC0FF_EE00_1234_5678);
    let essai = |o: &[u8]| {
        let r = catch_unwind(AssertUnwindSafe(|| {
            let _ = pluto::lire(o);
            let _ = pluto::vers_lua(&lua, o);
        }));
        assert!(r.is_ok(), "panique sur une valeur Pluto de {} octets", o.len());
    };
    for n in 0..f.len() {
        essai(&f[..n]);
    }
    for i in 0..f.len() {
        for mot in [0u32, 1, 5, 0xFFFF_FFFF] {
            if i + 4 <= f.len() {
                let mut b = f.clone();
                b[i..i + 4].copy_from_slice(&mot.to_le_bytes());
                essai(&b);
            }
        }
    }
    for _ in 0..3000 {
        let mut b = f.clone();
        for _ in 0..1 + h.suivant() % 4 {
            let i = (h.suivant() as usize) % b.len();
            b[i] = h.suivant() as u8;
        }
        essai(&b);
    }
    // Imbrication profonde : refusée, sans débordement de pile.
    let mut prof = Vec::new();
    for r in 1..=10_000u32 {
        prof.extend([1u32, r, 5, 0].iter().flat_map(|x| x.to_le_bytes()));
        prof.extend([0u32, 0].iter().flat_map(|x| x.to_le_bytes()));
    }
    essai(&prof);
}
