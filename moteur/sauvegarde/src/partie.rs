//! Modèle d'une partie, tel que l'original l'écrit dans `saveNNNN.dat` (`BOWS`) :
//! pile de lecture des scripts à balises, balises à rejouer (couches, textes, sons),
//! touches, gestionnaires d'événements et variables des scripts.
//!
//! L'original ne sauve pas d'image de l'écran : au chargement il rejoue, pour chaque
//! couche et chaque couche de message, les balises qui les ont faites, puis reprend la
//! lecture là où elle était et appelle le gestionnaire `onLoad` des scripts.
//!
//! Champs de la racine dont le sens est établi (les autres sont gardés tels quels dans
//! [`Partie::reste`]) :
//!
//! | champ | contenu |
//! |---|---|
//! | 3 | niveau courant de la pile (curseur) |
//! | 4 | niveaux inférieurs, du bas vers le haut |
//! | 11, 12 | couche de message courante, pile de `chgmsg` |
//! | 24 | couche de message → balises de texte |
//! | 26 | couche → balises |
//! | 28, 29 | musique en cours (drapeau, balise `splay`) |
//! | 30 | variables des scripts hors `g.`, `s.`, `t.` (Pluto pour les tables) |
//! | 34, 38, 50, 69, 70, 80, 84 | fonctions des gestionnaires d'événements |
//! | 36 | fichiers de macros |
//! | 44, 45 | balises `setoncontrolskipin` / `out` |
//! | 51 | script d'appui droit |
//! | 53 | canaux de son 1 à 12 → balise de son en boucle |
//! | 56 | touche → balise `setonpush` |
//! | 64 | couches de message, ordre de création |
//! | 65 | rôles des touches (`keyconfig`) |
//! | 83 | bouton de fenêtre → balise `setonwindowbutton` |
//!
//! Un curseur (niveau de pile) : 1 et 2 des états (sens à préciser ; 0 et 1 au niveau
//! courant, 0 et 0 dessous dans les fichiers observés), 3 fichier, 4 rang de la balise
//! (étiquettes non comptées), 6 file des balises en attente (`enqueueTag`), 8 une balise.
//! Le rang est celui de la prochaine balise à lire, à tous les niveaux. Dessous, le champ
//! 8 contient cette balise (au retour, la lecture reprend par elle) ; au niveau courant il
//! est vide. Constaté sur `save0161.dat` : l'appel de `save.asb` fait depuis la balise
//! `calllua` de rang 10 de `script.asb` laisse, dessous, le rang 11 et la balise de rang 11 ;
//! notre moteur, qui avance avant d'exécuter, écrit la même chose.

use crate::archive::{Genre, Objet, R, Valeur, objet_vide};
use crate::enregistreur::{Enregistreur, GESTIONNAIRES_BALISES};
use stella_donnees::Balise;
use stella_donnees::script::{Instruction, Script};

/// Champs des fonctions de gestionnaires d'événements (`setEventHandler`).
pub const EVENEMENTS: &[(u32, &str)] = &[
    (34, "onEnterFrame"),
    (38, "onClickWaitIn"),
    (50, "onClickWaitOut"),
    (69, "onSave"),
    (70, "onLoad"),
    (80, "onDebugSkipOut"),
    (84, "onInputEvent"),
];

/// Nombre de canaux de son que l'original écrit toujours (champ 53).
pub const CANAUX: u32 = 12;

/// Un niveau de la pile de lecture. Prévu pour porter aussi, plus tard, l'état et
/// l'attente propres au niveau ; l'original n'en sauve pas (il sauve entre deux balises).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Niveau {
    pub fichier: String,
    /// Rang de la balise dans le script, étiquettes non comptées (voir [`index_artemis`]).
    pub index: u32,
    /// Balise de rang `index` gardée par l'original sous le niveau courant (vide au niveau
    /// courant) ; sans effet sur la reprise.
    pub courante: Option<Balise>,
    /// Balises en attente d'exécution à ce niveau.
    pub file: Vec<Balise>,
    pub etat: u32,
    pub etat_precedent: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Partie {
    /// Du bas vers le haut ; le dernier est le niveau courant.
    pub pile: Vec<Niveau>,
    pub enregistreur: Enregistreur,
    pub message_courant: String,
    pub pile_messages: Vec<String>,
    /// Touche → balise `setonpush`.
    pub sur_appui: Vec<(u32, Balise)>,
    /// Rôle → touches.
    pub roles: Vec<(u32, Vec<u32>)>,
    /// Événement (`onSave`…) → fonction Lua.
    pub gestionnaires: Vec<(String, String)>,
    /// Variables des scripts (hors `g.`, `s.`, `t.`), valeurs telles qu'en fichier.
    pub variables: Vec<(String, Vec<u8>)>,
    /// Racine telle que lue (champs non modélisés), ou vide pour une partie neuve.
    pub reste: Objet,
}

impl Default for Partie {
    fn default() -> Self {
        Partie {
            pile: Vec::new(),
            enregistreur: Enregistreur::default(),
            message_courant: String::new(),
            pile_messages: Vec::new(),
            sur_appui: Vec::new(),
            roles: Vec::new(),
            gestionnaires: Vec::new(),
            variables: Vec::new(),
            reste: racine_neuve(),
        }
    }
}

/// Racine d'une partie neuve : champs nuls, sauf les valeurs constantes observées dans
/// les fichiers de l'original pour les champs dont le sens n'est pas établi (drapeaux à 1,
/// noms de fichiers par défaut du moteur).
pub fn racine_neuve() -> Objet {
    let mut r = objet_vide("partie");
    for c in [1, 2, 5, 57, 58, 61] {
        r.poser(c, Valeur::U8(1));
    }
    r.poser(5, Valeur::U32(1));
    r.poser(35, Valeur::Liste(vec![Valeur::chaine("")]));
    r.poser(36, Valeur::Liste(vec![Valeur::chaine("macro.iet")]));
    r.poser(51, Valeur::chaine("rclick.iet"));
    r.poser(62, Valeur::chaine("backlog"));
    r
}

// ------------------------------------------------------------------ rangs des balises

/// Rang Artemis de la position `pc` d'un script (étiquettes non comptées).
pub fn index_artemis(script: &Script, pc: usize) -> u32 {
    script.instructions[..pc.min(script.instructions.len())].iter().filter(|i| !matches!(i, Instruction::Etiquette(_))).count() as u32
}

/// Position dans le script de la balise de rang `index` (la fin si le rang dépasse).
pub fn position_depuis_index(script: &Script, index: u32) -> usize {
    let mut n = 0u32;
    for (pc, i) in script.instructions.iter().enumerate() {
        if matches!(i, Instruction::Etiquette(_)) {
            continue;
        }
        if n == index {
            return pc;
        }
        n += 1;
    }
    script.instructions.len()
}

// ------------------------------------------------------------------ balises

fn texte(b: &[u8]) -> String {
    String::from_utf8_lossy(b).into_owned()
}

/// Balise → objet ; ligne 0 (balise venue de Lua) → -1 comme l'original.
pub fn objet_balise(b: Option<&Balise>) -> Objet {
    let mut o = Objet::nouveau("balise");
    let (ligne, nom, params) = match b {
        None => (0, Vec::new(), Vec::new()),
        Some(b) => (
            if b.ligne == 0 { -1 } else { b.ligne as i32 },
            b.nom.as_bytes().to_vec(),
            b.params.iter().map(|(k, v)| Valeur::Tuple(vec![Valeur::chaine(k), Valeur::chaine(v)])).collect(),
        ),
    };
    o.champs = vec![(2, Valeur::I32(ligne)), (3, Valeur::Chaine(nom)), (4, Valeur::Liste(params))];
    o
}

/// Objet → balise ; la balise vide (nom vide) → `None`.
pub fn balise_objet(o: &Objet) -> Option<Balise> {
    let nom = o.champ(3).and_then(Valeur::octets).map(texte).unwrap_or_default();
    if nom.is_empty() {
        return None;
    }
    let ligne = match o.champ(2) {
        Some(Valeur::I32(l)) if *l > 0 => *l as u32,
        _ => 0,
    };
    let params = o
        .champ(4)
        .and_then(Valeur::liste)
        .unwrap_or(&[])
        .iter()
        .filter_map(|p| {
            let t = p.liste()?;
            Some((texte(t.first()?.octets()?), texte(t.get(1)?.octets()?)))
        })
        .collect();
    Some(Balise { nom, params, ligne })
}

fn balise_valeur(v: &Valeur) -> Option<Balise> {
    v.objet().and_then(balise_objet)
}

fn chaines(v: Option<&Valeur>) -> Vec<String> {
    v.and_then(Valeur::liste).unwrap_or(&[]).iter().filter_map(|x| x.octets().map(texte)).collect()
}

fn liste_chaines(xs: &[String]) -> Valeur {
    Valeur::Liste(xs.iter().map(|s| Valeur::chaine(s)).collect())
}

/// Liste (chaîne, liste de balises).
fn table_balises(v: Option<&Valeur>) -> Vec<(String, Vec<Balise>)> {
    v.and_then(Valeur::liste)
        .unwrap_or(&[])
        .iter()
        .filter_map(|p| {
            let t = p.liste()?;
            let bs = t.get(1)?.liste()?.iter().filter_map(balise_valeur).collect();
            Some((texte(t.first()?.octets()?), bs))
        })
        .collect()
}

fn valeur_table_balises<'a>(xs: impl Iterator<Item = (&'a String, &'a Vec<Balise>)>) -> Valeur {
    Valeur::Liste(
        xs.map(|(k, bs)| {
            Valeur::Tuple(vec![Valeur::chaine(k), Valeur::Liste(bs.iter().map(|b| Valeur::Objet(objet_balise(Some(b)))).collect())])
        })
        .collect(),
    )
}

/// Liste (u32, balise).
fn cles_balises(v: Option<&Valeur>) -> Vec<(u32, Balise)> {
    v.and_then(Valeur::liste)
        .unwrap_or(&[])
        .iter()
        .filter_map(|p| {
            let t = p.liste()?;
            Some((t.first()?.u32()?, balise_valeur(t.get(1)?)?))
        })
        .collect()
}

fn valeur_cles_balises<'a>(xs: impl Iterator<Item = (u32, &'a Balise)>) -> Valeur {
    Valeur::Liste(xs.map(|(k, b)| Valeur::Tuple(vec![Valeur::U32(k), Valeur::Objet(objet_balise(Some(b)))])).collect())
}

// ------------------------------------------------------------------ niveaux

fn niveau_objet(o: &Objet) -> Niveau {
    Niveau {
        etat: o.champ(1).and_then(Valeur::u32).unwrap_or(0),
        etat_precedent: o.champ(2).and_then(Valeur::u32).unwrap_or(0),
        fichier: o.champ(3).and_then(Valeur::octets).map(texte).unwrap_or_default(),
        index: o.champ(4).and_then(Valeur::u32).unwrap_or(0),
        file: o.champ(6).and_then(Valeur::liste).unwrap_or(&[]).iter().filter_map(balise_valeur).collect(),
        courante: o.champ(8).and_then(balise_valeur),
    }
}

fn objet_niveau(n: &Niveau) -> Objet {
    let mut o = Objet::nouveau("curseur");
    o.champs = vec![
        (1, Valeur::U32(n.etat)),
        (2, Valeur::U32(n.etat_precedent)),
        (3, Valeur::chaine(&n.fichier)),
        (4, Valeur::U32(n.index)),
        (6, Valeur::Liste(n.file.iter().map(|b| Valeur::Objet(objet_balise(Some(b)))).collect())),
        (8, Valeur::Objet(objet_balise(n.courante.as_ref()))),
    ];
    o
}

// ------------------------------------------------------------------ partie ↔ racine

impl Partie {
    pub fn depuis_objet(r: &Objet) -> R<Partie> {
        if r.genre != "partie" {
            return Err(format!("racine {} au lieu de partie", r.genre));
        }
        let mut pile: Vec<Niveau> = r.champ(4).and_then(Valeur::liste).unwrap_or(&[]).iter().filter_map(|v| v.objet().map(niveau_objet)).collect();
        if let Some(c) = r.champ(3).and_then(Valeur::objet) {
            pile.push(niveau_objet(c));
        }
        let mut en = Enregistreur {
            couches: table_balises(r.champ(26)).into_iter().collect(),
            textes: table_balises(r.champ(24)).into_iter().collect(),
            couches_message: chaines(r.champ(64)),
            ..Default::default()
        };
        if r.champ(28).and_then(Valeur::u32).unwrap_or(0) != 0 {
            en.musique = r.champ(29).and_then(balise_valeur);
        }
        for p in r.champ(53).and_then(Valeur::liste).unwrap_or(&[]) {
            if let Some(t) = p.liste()
                && let (Some(k), Some(b)) = (t.first().and_then(Valeur::octets), t.get(1).and_then(balise_valeur))
            {
                en.canaux.insert(texte(k), b);
            }
        }
        en.boutons_fenetre = cles_balises(r.champ(83)).into_iter().collect();
        for (c, _) in GESTIONNAIRES_BALISES {
            if let Some(b) = r.champ(*c).and_then(balise_valeur) {
                en.gestionnaires.insert(*c, b);
            }
        }
        // Champ 51 (script d'appui droit) : gardé dans `reste`, remplacé seulement si une
        // balise `rclick file=…` a été vue.
        let roles = r
            .champ(65)
            .and_then(Valeur::objet)
            .and_then(|o| o.champ(1))
            .and_then(Valeur::liste)
            .unwrap_or(&[])
            .iter()
            .filter_map(|p| {
                let t = p.liste()?;
                Some((t.first()?.u32()?, t.get(1)?.liste()?.iter().filter_map(Valeur::u32).collect()))
            })
            .collect();
        let gestionnaires = EVENEMENTS
            .iter()
            .filter_map(|(c, n)| {
                let f = r.champ(*c).and_then(Valeur::octets).map(texte)?;
                (!f.is_empty()).then(|| (n.to_string(), f))
            })
            .collect();
        let variables = r
            .champ(30)
            .and_then(Valeur::objet)
            .and_then(|o| o.champ(2))
            .and_then(Valeur::liste)
            .unwrap_or(&[])
            .iter()
            .filter_map(|p| {
                let t = p.liste()?;
                Some((texte(t.first()?.octets()?), t.get(1)?.octets()?.to_vec()))
            })
            .collect();
        Ok(Partie {
            pile,
            enregistreur: en,
            message_courant: r.champ(11).and_then(Valeur::octets).map(texte).unwrap_or_default(),
            pile_messages: chaines(r.champ(12)),
            sur_appui: cles_balises(r.champ(56)),
            roles,
            gestionnaires,
            variables,
            reste: r.clone(),
        })
    }

    pub fn vers_objet(&self) -> Objet {
        let mut r = self.reste.clone();
        let en = &self.enregistreur;
        let (courant, dessous) = match self.pile.split_last() {
            Some((c, d)) => (objet_niveau(c), d.iter().map(|n| Valeur::Objet(objet_niveau(n))).collect()),
            None => (objet_niveau(&Niveau::default()), Vec::new()),
        };
        r.poser(3, Valeur::Objet(courant));
        r.poser(4, Valeur::Liste(dessous));
        r.poser(11, Valeur::chaine(&self.message_courant));
        r.poser(12, liste_chaines(&self.pile_messages));
        r.poser(24, valeur_table_balises(en.textes.iter()));
        r.poser(26, valeur_table_balises(en.couches.iter()));
        let mut messages: Vec<String> = en.couches_message.iter().chain(en.textes.keys()).cloned().collect();
        messages.sort();
        messages.dedup();
        r.poser(64, liste_chaines(&messages));
        r.poser(28, Valeur::U8(en.musique.is_some() as u8));
        r.poser(29, Valeur::Objet(objet_balise(en.musique.as_ref())));
        // Canaux : les 12 de l'original toujours présents, rangés comme des chaînes.
        let mut canaux: std::collections::BTreeMap<String, Option<&Balise>> = (1..=CANAUX).map(|i| (i.to_string(), None)).collect();
        for (k, b) in &en.canaux {
            canaux.insert(k.clone(), Some(b));
        }
        r.poser(
            53,
            Valeur::Liste(canaux.iter().map(|(k, b)| Valeur::Tuple(vec![Valeur::chaine(k), Valeur::Objet(objet_balise(*b))])).collect()),
        );
        r.poser(83, valeur_cles_balises(en.boutons_fenetre.iter().map(|(k, b)| (*k, b))));
        for (c, _) in GESTIONNAIRES_BALISES {
            r.poser(*c, Valeur::Objet(objet_balise(en.gestionnaires.get(c))));
        }
        if let Some(f) = &en.rclick {
            r.poser(51, Valeur::chaine(f));
        }
        let mut sur_appui = self.sur_appui.clone();
        sur_appui.sort_by_key(|(k, _)| *k);
        r.poser(56, valeur_cles_balises(sur_appui.iter().map(|(k, b)| (*k, b))));
        let mut roles_o = Objet::nouveau("roles");
        let mut roles = self.roles.clone();
        roles.sort_by_key(|(k, _)| *k);
        roles_o.champs = vec![(
            1,
            Valeur::Liste(
                roles.iter().map(|(k, ts)| Valeur::Tuple(vec![Valeur::U32(*k), Valeur::Liste(ts.iter().map(|t| Valeur::U32(*t)).collect())])).collect(),
            ),
        )];
        r.poser(65, Valeur::Objet(roles_o));
        for (c, n) in EVENEMENTS {
            let f = self.gestionnaires.iter().find(|(e, _)| e == n).map(|(_, f)| f.as_str()).unwrap_or("");
            r.poser(*c, Valeur::chaine(f));
        }
        let mut vars = match r.champ(30).and_then(Valeur::objet) {
            Some(o) if o.genre == "variables" => o.clone(),
            _ => objet_vide("variables"),
        };
        vars.poser(
            2,
            Valeur::Liste(self.variables.iter().map(|(k, v)| Valeur::Tuple(vec![Valeur::chaine(k), Valeur::Chaine(v.clone())])).collect()),
        );
        r.poser(30, Valeur::Objet(vars));
        r
    }

    pub fn lire(octets: &[u8]) -> R<Partie> {
        Partie::depuis_objet(&crate::archive::lire_attendu(octets, Genre::Partie)?)
    }

    pub fn ecrire(&self) -> R<Vec<u8>> {
        crate::archive::ecrire(Genre::Partie, &self.vers_objet())
    }

    /// Balises à exécuter pour refaire l'écran et les réglages, dans l'ordre : rôles et
    /// touches, gestionnaires, couches (parents avant enfants), textes (chaque couche de
    /// message encadrée de `chgmsg`), sons.
    pub fn balises_a_rejouer(&self) -> Vec<Balise> {
        let b = |nom: &str, p: Vec<(String, String)>| Balise { nom: nom.into(), params: p, ligne: 0 };
        let mut o = Vec::new();
        for (r, ts) in &self.roles {
            let keys = ts.iter().map(u32::to_string).collect::<Vec<_>>().join(",");
            o.push(b("keyconfig", vec![("keys".into(), keys), ("role".into(), r.to_string())]));
        }
        o.extend(self.sur_appui.iter().map(|(_, x)| x.clone()));
        let en = &self.enregistreur;
        o.extend(en.boutons_fenetre.values().cloned());
        o.extend(en.gestionnaires.values().cloned());
        if let Some(f) = &en.rclick {
            o.push(b("rclick", vec![("file".into(), f.clone())]));
        }
        for bs in en.couches.values() {
            o.extend(bs.iter().cloned());
        }
        for (id, bs) in &en.textes {
            o.push(b("chgmsg", vec![("id".into(), id.clone())]));
            o.extend(bs.iter().cloned());
            o.push(b("/chgmsg", vec![]));
        }
        o.extend(en.musique.iter().cloned());
        o.extend(en.canaux.values().cloned());
        o
    }
}

#[cfg(test)]
mod essais {
    use super::*;

    fn bal(nom: &str, p: &[(&str, &str)], ligne: u32) -> Balise {
        Balise { nom: nom.into(), params: p.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(), ligne }
    }

    #[test]
    fn aller_retour() {
        let mut p = Partie::default();
        p.pile = vec![
            Niveau { fichier: "a.asb".into(), index: 11, courante: Some(bal("calllua", &[("function", "f")], 28)), ..Default::default() },
            Niveau { fichier: "b.asb".into(), index: 3, etat_precedent: 1, file: vec![bal("wait", &[("time", "0")], 0)], ..Default::default() },
        ];
        p.enregistreur.noter(&bal("lyc", &[("id", "1.0"), ("file", "x")], 0), "");
        p.enregistreur.noter(&bal("chgmsg", &[("id", "m")], 0), "");
        p.enregistreur.noter(&bal("print", &[("data", "é")], 0), "m");
        p.enregistreur.noter(&bal("splay", &[("file", "s")], 0), "");
        p.enregistreur.noter(&bal("seplay", &[("id", "3"), ("loop", "1")], 0), "");
        p.message_courant = "m".into();
        p.pile_messages = vec!["".into()];
        p.sur_appui = vec![(27, bal("setonpush", &[("key", "27")], 0))];
        p.roles = vec![(0, vec![1, 124])];
        p.gestionnaires = vec![("onLoad".into(), "restore".into())];
        p.variables = vec![("scr".into(), vec![1, 0, 0, 0, 1, 0, 0, 0, 5, 0, 0, 0, 0, 0, 0, 0])];
        let f = p.ecrire().unwrap();
        let q = Partie::lire(&f).unwrap();
        let mut attendu = p.clone();
        attendu.reste = q.reste.clone();
        assert_eq!(q, attendu);
        assert_eq!(q.ecrire().unwrap(), f);
        let r = q.balises_a_rejouer();
        assert!(r.iter().any(|b| b.nom == "keyconfig" && b.param("keys") == Some("1,124")));
        assert!(r.iter().any(|b| b.nom == "print"));
    }

    #[test]
    fn rangs() {
        let s = stella_donnees::script::lire_iet("*a\n[x]\n[y]\n*b\n[z]\n");
        let pos_z = s.instructions.iter().position(|i| matches!(i, Instruction::Balise(b) if b.nom == "z")).unwrap();
        assert_eq!(index_artemis(&s, pos_z), 2);
        assert_eq!(position_depuis_index(&s, 2), pos_z);
    }
}
