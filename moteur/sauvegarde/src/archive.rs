//! Fichiers de sauvegarde d'Artemis (Rev.3137) : conteneurs `BOWS` (partie), `BOWG`
//! (données globales, `saveg.dat`) et `BOWX` (variables système, `system.dat`).
//!
//! ```text
//! « BOW » + lettre (S, G, X)        4 octets
//! version                           u32 (1003)
//! taille décompressée               u32
//! flux zlib (niveau 9) de :
//!   données                         champs des objets, à la suite
//!   répertoire                      u32 n, puis n × (u32 début de l'objet, u32 k,
//!                                   k × (u32 identifiant du champ, u32 position))
//!   position du répertoire          u32
//! ```
//!
//! Les entiers sont petit-boutistes ; une chaîne est un u32 longueur suivi des octets ; une
//! liste est un u32 nombre suivi des éléments. Un objet n'a pas d'en-tête : il commence là
//! où son premier champ commence, et ses champs sont retrouvés par le répertoire. Les
//! objets y sont rangés dans l'ordre où ils se ferment (la racine en dernier, début 0) ;
//! les paires d'un objet dans l'ordre d'une table de hachage de l'original (voir
//! [`ordre_repertoire`]). Cet ordre ne change rien à la lecture ; il est reproduit pour
//! que nos fichiers soient ceux que l'original écrirait.
//!
//! La forme de chaque objet (type de chaque champ) n'est pas dans le fichier : elle vient
//! des fonctions d'écriture de l'exécutable et est décrite par [`schema`].

use std::collections::HashMap;
use std::io::{Read, Write};
use std::sync::OnceLock;

pub type R<T> = Result<T, String>;

/// Genre de fichier, d'après la lettre de la signature.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Genre {
    /// `BOWS` : une partie (`saveNNNN.dat`).
    Partie,
    /// `BOWG` : données globales (`saveg.dat`).
    Global,
    /// `BOWX` : variables système (`system.dat`).
    Systeme,
}

impl Genre {
    pub fn signature(self) -> &'static [u8; 4] {
        match self {
            Genre::Partie => b"BOWS",
            Genre::Global => b"BOWG",
            Genre::Systeme => b"BOWX",
        }
    }
    /// Nom du schéma de la racine.
    pub fn racine(self) -> &'static str {
        match self {
            Genre::Partie => "partie",
            Genre::Global => "global",
            Genre::Systeme => "systeme",
        }
    }
    fn depuis(sig: &[u8]) -> Option<Genre> {
        [Genre::Partie, Genre::Global, Genre::Systeme].into_iter().find(|g| g.signature() == sig)
    }
}

/// Version écrite par l'original (`s.savedataversion`).
pub const VERSION: u32 = 1003;

/// Taille décompressée au-delà de laquelle un fichier est tenu pour abîmé (les parties
/// de l'original font quelques dizaines de Ko).
pub const TAILLE_MAX: usize = 64 << 20;

/// Imbrication d'objets au-delà de laquelle un fichier est tenu pour abîmé (l'original
/// n'en a que quelques niveaux).
const PROFONDEUR_MAX: usize = 64;

// ------------------------------------------------------------------ conteneur

/// Ouvre un conteneur : genre, version, contenu décompressé.
pub fn lire_conteneur(octets: &[u8]) -> R<(Genre, u32, Vec<u8>)> {
    if octets.len() < 12 {
        return Err("fichier trop court".into());
    }
    let genre = Genre::depuis(&octets[..4]).ok_or_else(|| format!("signature inconnue {:?}", &octets[..4]))?;
    let version = u32::from_le_bytes(octets[4..8].try_into().unwrap());
    let taille = u32::from_le_bytes(octets[8..12].try_into().unwrap()) as usize;
    if taille > TAILLE_MAX {
        return Err(format!("taille décompressée annoncée {taille} : fichier abîmé"));
    }
    let mut z = flate2::read::ZlibDecoder::new(&octets[12..]);
    let mut brut = Vec::with_capacity(taille);
    // Jamais plus que la taille annoncée (+1 pour voir qu'elle est dépassée).
    (&mut z).take(taille as u64 + 1).read_to_end(&mut brut).map_err(|e| format!("flux zlib : {e}"))?;
    if brut.len() > taille {
        return Err(format!("contenu décompressé plus long que les {taille} octets annoncés"));
    }
    if z.total_in() as usize != octets.len() - 12 {
        return Err("octets après le flux zlib".into());
    }
    if brut.len() != taille {
        return Err(format!("taille décompressée {} au lieu de {taille}", brut.len()));
    }
    Ok((genre, version, brut))
}

/// Ferme un conteneur (zlib niveau 9, comme l'original).
pub fn ecrire_conteneur(genre: Genre, version: u32, brut: &[u8]) -> Vec<u8> {
    let mut o = Vec::with_capacity(brut.len() / 4 + 64);
    o.extend(genre.signature());
    o.extend(version.to_le_bytes());
    o.extend((brut.len() as u32).to_le_bytes());
    let mut z = flate2::write::ZlibEncoder::new(o, flate2::Compression::new(9));
    z.write_all(brut).expect("écriture en mémoire");
    z.finish().expect("écriture en mémoire")
}

/// Un objet du répertoire : début, puis paires (champ, position) dans l'ordre du fichier.
pub type Entree = (u32, Vec<(u32, u32)>);

fn u32_a(d: &[u8], p: usize) -> R<u32> {
    d.get(p..p + 4).map(|b| u32::from_le_bytes(b.try_into().unwrap())).ok_or_else(|| format!("lecture hors données à {p}"))
}

/// Sépare données et répertoire.
pub fn lire_repertoire(brut: &[u8]) -> R<(&[u8], Vec<Entree>)> {
    if brut.len() < 8 {
        return Err("contenu trop court".into());
    }
    let pos = u32_a(brut, brut.len() - 4)? as usize;
    if pos > brut.len() - 8 {
        return Err("position du répertoire invalide".into());
    }
    let mut q = pos;
    let mut u = || -> R<u32> {
        let v = u32_a(brut, q)?;
        q += 4;
        Ok(v)
    };
    let n = u()? as usize;
    let mut reps = Vec::with_capacity(n.min(1 << 16));
    for _ in 0..n {
        let debut = u()?;
        let k = u()? as usize;
        let mut paires = Vec::with_capacity(k.min(1 << 10));
        for _ in 0..k {
            paires.push((u()?, u()?));
        }
        reps.push((debut, paires));
    }
    if q != brut.len() - 4 {
        return Err(format!("répertoire : {} octets en trop", brut.len() as isize - 4 - q as isize));
    }
    Ok((&brut[..pos], reps))
}

// ------------------------------------------------------------------ ordre des paires

/// Nombres de seaux de la table de hachage de l'original (boost::unordered).
const PREMIERS: [usize; 30] = [
    5, 11, 17, 29, 37, 53, 67, 79, 97, 131, 193, 257, 389, 521, 769, 1031, 1543, 2053, 3079, 6151, 12289, 24593, 49157,
    98317, 196613, 393241, 786433, 1572869, 3145739, 6291469,
];

fn premier(n: usize) -> usize {
    *PREMIERS.iter().find(|&&p| p >= n).unwrap_or(&PREMIERS[PREMIERS.len() - 1])
}

/// Insertion d'une clé : en tête de son groupe si le seau est occupé, sinon en tête de liste.
fn ajouter(lst: &mut Vec<u32>, nb: usize, k: u32) {
    let b = k as usize % nb;
    let i = lst.iter().position(|&x| x as usize % nb == b).unwrap_or(0);
    lst.insert(i, k);
}

/// Rehachage : le premier de chaque seau garde l'ordre de parcours, les suivants passent en
/// tête de leur groupe.
fn rehacher(lst: &[u32], nb: usize) -> Vec<u32> {
    let mut out: Vec<u32> = Vec::with_capacity(lst.len());
    for &k in lst {
        let b = k as usize % nb;
        match out.iter().position(|&x| x as usize % nb == b) {
            Some(i) => out.insert(i, k),
            None => out.push(k),
        }
    }
    out
}

/// Ordre des paires du répertoire d'un objet dont les champs ont été posés dans l'ordre
/// `champs` (hachage identité ; table recopiée avant l'écriture). Les objets démarrent à
/// 11 seaux, la racine à 5 (puis 17) : vérifié sur les 340 objets de trois fichiers de
/// l'original.
pub fn ordre_repertoire(champs: &[u32], racine: bool) -> Vec<u32> {
    let mut nb = if racine { 5 } else { 11 };
    let mut lst: Vec<u32> = Vec::new();
    for &k in champs {
        if lst.contains(&k) {
            continue;
        }
        let n = lst.len() + 1;
        if n > nb {
            nb = if nb == 5 { 17 } else { premier(n.max(lst.len() + (lst.len() >> 1)) + 1) };
            lst = rehacher(&lst, nb);
        }
        ajouter(&mut lst, nb, k);
    }
    let nbc = premier(lst.len() + 1);
    let mut copie = Vec::with_capacity(lst.len());
    for k in lst {
        ajouter(&mut copie, nbc, k);
    }
    copie
}

// ------------------------------------------------------------------ schémas

#[derive(Debug, Clone, PartialEq)]
pub enum Type {
    U8,
    U32,
    I32,
    Chaine,
    /// Objet d'un schéma donné, ou reconnu à ses identifiants de champs (`None`).
    Objet(Option<&'static str>),
    Liste(Box<Type>),
    Tuple(Vec<Type>),
}

fn l(t: Type) -> Type {
    Type::Liste(Box::new(t))
}
fn t2(a: Type, b: Type) -> Type {
    Type::Tuple(vec![a, b])
}
fn o(n: &'static str) -> Type {
    Type::Objet(Some(n))
}
const S: Type = Type::Chaine;
const OBJ: Type = Type::Objet(None);

pub type Schema = Vec<(u32, Type)>;

/// Schémas des objets, établis d'après les fonctions d'écriture de l'exécutable. Les champs
/// sont dans l'ordre où l'original les écrit.
pub fn schemas() -> &'static [(&'static str, Schema)] {
    static S_: OnceLock<Vec<(&'static str, Schema)>> = OnceLock::new();
    S_.get_or_init(|| {
        use Type::*;
        let tw = || l(o("tween_texte"));
        let mut police: Schema = vec![(35, U32)];
        police.extend([3, 4, 5, 6, 10, 7, 8].map(|i| (i, U32)));
        police.push((9, U8));
        police.extend([11, 12, 13, 14].map(|i| (i, U32)));
        police.push((15, U8));
        police.extend([16, 17, 18, 19].map(|i| (i, U32)));
        police.extend([(1, S), (2, S)]);
        police.extend([20, 37, 38, 21, 39, 40, 22, 23, 24, 33, 34, 25, 26, 27, 28, 29].map(|i| (i, U32)));
        police.extend([(30, U8), (31, U8), (36, U32)]);
        vec![
            // Balise : ligne, nom, paramètres.
            ("balise", vec![(2, I32), (3, S), (4, l(t2(S, S)))]),
            ("police", police),
            (
                "tween_texte",
                vec![(10, U32), (5, U32), (8, U8), (4, U32), (3, U32), (7, U32), (6, U32), (9, U8), (2, U32), (1, U8)],
            ),
            // Position de lecture d'un niveau de la pile.
            ("curseur", vec![(1, U32), (2, U32), (3, S), (4, U32), (6, l(OBJ)), (8, OBJ)]),
            ("marque", vec![(1, U8), (2, S)]),
            ("objet9", vec![(1, U8), (2, U8), (3, U8), (4, S), (5, S), (6, U32), (7, U32), (8, U32), (9, U32)]),
            ("variables", vec![(1, l(U8)), (2, l(t2(S, S))), (3, l(OBJ))]),
            ("roles", vec![(1, l(t2(U32, l(U32))))]),
            (
                "couches_texte",
                vec![(7, l(OBJ)), (1, l(l(OBJ))), (2, l(l(OBJ))), (3, tw()), (4, tw()), (5, tw()), (6, tw())],
            ),
            (
                "partie",
                vec![
                    (1, U8),
                    (72, U8),
                    (19, l(t2(S, o("marque")))),
                    (2, U8),
                    (73, U8),
                    (74, U8),
                    (36, l(S)),
                    (71, U8),
                    (3, o("curseur")),
                    (4, l(o("curseur"))),
                    (6, U8),
                    (51, S),
                    (7, U8),
                    (8, U32),
                    (5, U32),
                    (9, U32),
                    (39, U32),
                    (57, U8),
                    (58, U8),
                    (35, l(S)),
                    (68, U8),
                    (81, S),
                    (82, U32),
                    (11, S),
                    (12, l(S)),
                    (63, o("police")),
                    (13, l(t2(S, tw()))),
                    (14, l(t2(S, tw()))),
                    (59, l(t2(S, tw()))),
                    (60, l(t2(S, tw()))),
                    (15, U8),
                    (16, l(S)),
                    (62, S),
                    (52, U8),
                    (61, U8),
                    (17, U8),
                    (37, l(S)),
                    (20, l(t2(S, OBJ))),
                    (18, l(t2(S, OBJ))),
                    (79, U32),
                    (56, l(t2(U32, OBJ))),
                    (78, l(t2(U32, OBJ))),
                    (40, OBJ),
                    (41, OBJ),
                    (42, OBJ),
                    (43, OBJ),
                    (44, OBJ),
                    (45, OBJ),
                    (46, OBJ),
                    (47, OBJ),
                    (48, OBJ),
                    (49, OBJ),
                    (83, l(t2(U32, OBJ))),
                    (77, OBJ),
                    (33, OBJ),
                    (34, S),
                    (38, S),
                    (50, S),
                    (69, S),
                    (70, S),
                    (84, S),
                    (80, S),
                    (24, l(t2(S, l(OBJ)))),
                    (25, l(t2(S, l(OBJ)))),
                    (66, l(t2(S, OBJ))),
                    (67, l(t2(S, OBJ))),
                    (75, l(t2(S, OBJ))),
                    (76, l(t2(S, OBJ))),
                    (26, l(t2(S, l(OBJ)))),
                    (53, l(t2(S, OBJ))),
                    (28, U8),
                    (29, OBJ),
                    (65, OBJ),
                    (30, OBJ),
                    (64, l(S)),
                    (31, o("couches_texte")),
                ],
            ),
            ("global", vec![(1, l(t2(S, l(U32)))), (2, l(t2(S, S)))]),
            ("systeme", vec![(1, l(t2(S, S)))]),
        ]
    })
}

pub fn schema(nom: &str) -> Option<&'static Schema> {
    schemas().iter().find(|(n, _)| *n == nom).map(|(_, s)| s)
}

fn nom_statique(nom: &str) -> Option<&'static str> {
    schemas().iter().find(|(n, _)| *n == nom).map(|(n, _)| *n)
}

/// Schéma d'un objet sans type annoncé, reconnu à son jeu d'identifiants.
pub fn type_par_champs(ids: &[u32]) -> Option<&'static str> {
    let mut a: Vec<u32> = ids.to_vec();
    a.sort_unstable();
    a.dedup();
    schemas().iter().filter(|(n, _)| !matches!(*n, "partie" | "global" | "systeme")).find_map(|(n, s)| {
        let mut b: Vec<u32> = s.iter().map(|(c, _)| *c).collect();
        b.sort_unstable();
        (a == b).then_some(*n)
    })
}

// ------------------------------------------------------------------ valeurs

#[derive(Debug, Clone, PartialEq)]
pub enum Valeur {
    U8(u8),
    U32(u32),
    I32(i32),
    /// Octets tels quels (UTF-8 dans les fichiers de ce jeu, sans garantie).
    Chaine(Vec<u8>),
    Objet(Objet),
    Liste(Vec<Valeur>),
    Tuple(Vec<Valeur>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Objet {
    pub genre: &'static str,
    /// Champs dans l'ordre des positions (celui de l'écriture).
    pub champs: Vec<(u32, Valeur)>,
}

impl Objet {
    pub fn nouveau(genre: &str) -> Objet {
        Objet { genre: nom_statique(genre).unwrap_or("?"), champs: Vec::new() }
    }
    pub fn champ(&self, c: u32) -> Option<&Valeur> {
        self.champs.iter().find(|(k, _)| *k == c).map(|(_, v)| v)
    }
    pub fn champ_mut(&mut self, c: u32) -> Option<&mut Valeur> {
        self.champs.iter_mut().find(|(k, _)| *k == c).map(|(_, v)| v)
    }
    /// Remplace un champ existant, ou l'ajoute à la fin.
    pub fn poser(&mut self, c: u32, v: Valeur) {
        match self.champ_mut(c) {
            Some(x) => *x = v,
            None => self.champs.push((c, v)),
        }
    }
}

impl Valeur {
    pub fn u32(&self) -> Option<u32> {
        match self {
            Valeur::U32(v) => Some(*v),
            Valeur::U8(v) => Some(*v as u32),
            Valeur::I32(v) => Some(*v as u32),
            _ => None,
        }
    }
    pub fn octets(&self) -> Option<&[u8]> {
        match self {
            Valeur::Chaine(b) => Some(b),
            _ => None,
        }
    }
    pub fn texte(&self) -> Option<String> {
        self.octets().map(|b| String::from_utf8_lossy(b).into_owned())
    }
    pub fn liste(&self) -> Option<&[Valeur]> {
        match self {
            Valeur::Liste(v) | Valeur::Tuple(v) => Some(v),
            _ => None,
        }
    }
    pub fn objet(&self) -> Option<&Objet> {
        match self {
            Valeur::Objet(o) => Some(o),
            _ => None,
        }
    }
    pub fn chaine(s: &str) -> Valeur {
        Valeur::Chaine(s.as_bytes().to_vec())
    }
}

/// Valeur nulle d'un type (champ absent de notre modèle).
pub fn defaut(t: &Type) -> Valeur {
    match t {
        Type::U8 => Valeur::U8(0),
        Type::U32 => Valeur::U32(0),
        Type::I32 => Valeur::I32(0),
        Type::Chaine => Valeur::Chaine(Vec::new()),
        Type::Objet(n) => Valeur::Objet(objet_vide(n.unwrap_or("balise"))),
        Type::Liste(_) => Valeur::Liste(Vec::new()),
        Type::Tuple(ts) => Valeur::Tuple(ts.iter().map(defaut).collect()),
    }
}

/// Objet dont tous les champs ont la valeur nulle, dans l'ordre d'écriture de l'original.
pub fn objet_vide(genre: &str) -> Objet {
    let mut o = Objet::nouveau(genre);
    if let Some(s) = schema(genre) {
        o.champs = s.iter().map(|(c, t)| (*c, defaut(t))).collect();
    }
    o
}

// ------------------------------------------------------------------ lecture

struct Lecteur<'a> {
    d: &'a [u8],
    reps: Vec<Entree>,
    pris: Vec<bool>,
    par_debut: HashMap<u32, Vec<usize>>,
    profondeur: usize,
}

impl Lecteur<'_> {
    /// L'objet qui commence à `pos` : le dernier fermé avant le parent (indice < `borne`).
    fn objet_a(&mut self, pos: usize, borne: usize) -> R<usize> {
        let i = self
            .par_debut
            .get(&(pos as u32))
            .and_then(|v| v.iter().copied().filter(|&i| i < borne && !self.pris[i]).max())
            .ok_or_else(|| format!("aucun objet à la position {pos}"))?;
        self.pris[i] = true;
        Ok(i)
    }

    fn lire_objet(&mut self, i: usize, genre: Option<&'static str>) -> R<(Objet, usize)> {
        let (debut, mut paires) = self.reps[i].clone();
        let genre = match genre {
            Some(g) => g,
            None => {
                let ids: Vec<u32> = paires.iter().map(|(c, _)| *c).collect();
                type_par_champs(&ids).ok_or_else(|| format!("objet à {debut} : champs inconnus {ids:?}"))?
            }
        };
        let sch = schema(genre).ok_or_else(|| format!("schéma {genre} absent"))?;
        paires.sort_by_key(|&(_, p)| p);
        let mut champs = Vec::with_capacity(paires.len());
        let mut fin = debut as usize;
        for (c, p) in paires {
            let t = sch.iter().find(|(k, _)| *k == c).map(|(_, t)| t).ok_or_else(|| format!("objet {genre}@{debut} : champ {c} hors schéma"))?;
            if p as usize != fin {
                return Err(format!("objet {genre}@{debut} : champ {c} à {p}, attendu {fin}"));
            }
            let (v, f) = self.lire_valeur(t, fin, i)?;
            fin = f;
            champs.push((c, v));
        }
        Ok((Objet { genre, champs }, fin))
    }

    fn lire_valeur(&mut self, t: &Type, p: usize, borne: usize) -> R<(Valeur, usize)> {
        let d = self.d;
        Ok(match t {
            Type::U8 => (Valeur::U8(*d.get(p).ok_or("lecture hors données")?), p + 1),
            Type::U32 => (Valeur::U32(u32_a(d, p)?), p + 4),
            Type::I32 => (Valeur::I32(u32_a(d, p)? as i32), p + 4),
            Type::Chaine => {
                let n = u32_a(d, p)? as usize;
                let b = d.get(p + 4..p + 4 + n).ok_or_else(|| format!("chaîne tronquée à {p}"))?;
                (Valeur::Chaine(b.to_vec()), p + 4 + n)
            }
            Type::Objet(g) => {
                let i = self.objet_a(p, borne)?;
                self.profondeur += 1;
                if self.profondeur > PROFONDEUR_MAX {
                    return Err(format!("objets imbriqués sur plus de {PROFONDEUR_MAX} niveaux à {p}"));
                }
                let r = self.lire_objet(i, *g);
                self.profondeur -= 1;
                let (o, f) = r?;
                (Valeur::Objet(o), f)
            }
            Type::Liste(e) => {
                let n = u32_a(d, p)? as usize;
                if n > d.len() {
                    return Err(format!("liste de {n} éléments à {p}"));
                }
                let mut q = p + 4;
                let mut v = Vec::with_capacity(n.min(1 << 12));
                for _ in 0..n {
                    let (x, f) = self.lire_valeur(e, q, borne)?;
                    v.push(x);
                    q = f;
                }
                (Valeur::Liste(v), q)
            }
            Type::Tuple(ts) => {
                let mut q = p;
                let mut v = Vec::with_capacity(ts.len());
                for e in ts {
                    let (x, f) = self.lire_valeur(e, q, borne)?;
                    v.push(x);
                    q = f;
                }
                (Valeur::Tuple(v), q)
            }
        })
    }
}

/// Lit le contenu décompressé entier et vérifie que tout y a été lu.
pub fn lire_brut(genre: Genre, brut: &[u8]) -> R<Objet> {
    let (donnees, reps) = lire_repertoire(brut)?;
    if reps.is_empty() || reps[reps.len() - 1].0 != 0 {
        return Err("racine absente".into());
    }
    let mut par_debut: HashMap<u32, Vec<usize>> = HashMap::new();
    for (i, (deb, _)) in reps.iter().enumerate() {
        par_debut.entry(*deb).or_default().push(i);
    }
    let n = reps.len();
    let mut lec = Lecteur { d: donnees, reps, pris: vec![false; n], par_debut, profondeur: 0 };
    lec.pris[n - 1] = true;
    let (racine, fin) = lec.lire_objet(n - 1, nom_statique(genre.racine()))?;
    if fin != donnees.len() {
        return Err(format!("données : {} octets non lus", donnees.len() - fin));
    }
    let restants = lec.pris.iter().filter(|p| !**p).count();
    if restants > 0 {
        return Err(format!("{restants} objets non lus"));
    }
    Ok(racine)
}

/// Lit un fichier entier : genre, version, racine.
pub fn lire(octets: &[u8]) -> R<(Genre, u32, Objet)> {
    let (genre, version, brut) = lire_conteneur(octets)?;
    Ok((genre, version, lire_brut(genre, &brut)?))
}

/// Lit un fichier du genre attendu et de la seule version connue (une autre version peut
/// avoir une autre disposition : elle est refusée plutôt que mal lue).
pub fn lire_attendu(octets: &[u8], attendu: Genre) -> R<Objet> {
    let (genre, version, brut) = lire_conteneur(octets)?;
    if genre != attendu {
        return Err(format!(
            "fichier {} au lieu de {}",
            String::from_utf8_lossy(genre.signature()),
            String::from_utf8_lossy(attendu.signature())
        ));
    }
    if version != VERSION {
        return Err(format!("version {version} inconnue ({VERSION} attendue)"));
    }
    lire_brut(genre, &brut)
}

// ------------------------------------------------------------------ écriture

#[derive(Default)]
struct Ecrivain {
    d: Vec<u8>,
    pile: Vec<(u32, Vec<(u32, u32)>)>,
    reps: Vec<Entree>,
}

impl Ecrivain {
    fn objet(&mut self, o: &Objet) -> R<()> {
        let sch = schema(o.genre).ok_or_else(|| format!("schéma {} absent", o.genre))?;
        self.pile.push((self.d.len() as u32, Vec::new()));
        for (c, v) in &o.champs {
            let t = sch.iter().find(|(k, _)| k == c).map(|(_, t)| t).ok_or_else(|| format!("{} : champ {c} hors schéma", o.genre))?;
            let pos = self.d.len() as u32;
            self.pile.last_mut().unwrap().1.push((*c, pos));
            self.valeur(v, t)?;
        }
        let (debut, champs) = self.pile.pop().unwrap();
        let ids: Vec<u32> = champs.iter().map(|(c, _)| *c).collect();
        let ordre = ordre_repertoire(&ids, self.pile.is_empty());
        let paires = ordre.into_iter().map(|c| (c, champs.iter().rev().find(|(k, _)| *k == c).unwrap().1)).collect();
        self.reps.push((debut, paires));
        Ok(())
    }

    fn valeur(&mut self, v: &Valeur, t: &Type) -> R<()> {
        match (v, t) {
            (Valeur::U8(x), Type::U8) => self.d.push(*x),
            (Valeur::U32(x), Type::U32) => self.d.extend(x.to_le_bytes()),
            (Valeur::I32(x), Type::I32) => self.d.extend(x.to_le_bytes()),
            (Valeur::Chaine(b), Type::Chaine) => {
                self.d.extend((b.len() as u32).to_le_bytes());
                self.d.extend(b);
            }
            (Valeur::Objet(o), Type::Objet(g)) => {
                if let Some(g) = g
                    && *g != o.genre
                {
                    return Err(format!("objet {} à la place de {g}", o.genre));
                }
                self.objet(o)?;
            }
            (Valeur::Liste(xs), Type::Liste(e)) => {
                self.d.extend((xs.len() as u32).to_le_bytes());
                for x in xs {
                    self.valeur(x, e)?;
                }
            }
            (Valeur::Tuple(xs), Type::Tuple(ts)) if xs.len() == ts.len() => {
                for (x, e) in xs.iter().zip(ts) {
                    self.valeur(x, e)?;
                }
            }
            _ => return Err(format!("valeur {v:?} pour le type {t:?}")),
        }
        Ok(())
    }

    fn terminer(mut self) -> Vec<u8> {
        let pos = self.d.len() as u32;
        self.d.extend((self.reps.len() as u32).to_le_bytes());
        for (debut, paires) in &self.reps {
            self.d.extend(debut.to_le_bytes());
            self.d.extend((paires.len() as u32).to_le_bytes());
            for (c, p) in paires {
                self.d.extend(c.to_le_bytes());
                self.d.extend(p.to_le_bytes());
            }
        }
        self.d.extend(pos.to_le_bytes());
        self.d
    }
}

/// Contenu décompressé d'une racine.
pub fn ecrire_brut(racine: &Objet) -> R<Vec<u8>> {
    let mut e = Ecrivain::default();
    e.objet(racine)?;
    Ok(e.terminer())
}

/// Fichier complet.
pub fn ecrire(genre: Genre, racine: &Objet) -> R<Vec<u8>> {
    Ok(ecrire_conteneur(genre, VERSION, &ecrire_brut(racine)?))
}

#[cfg(test)]
mod essais {
    use super::*;

    #[test]
    fn ordre_petits_objets() {
        // Moins de champs que de seaux : chaque clé dans son seau, ordre des seaux de la copie.
        assert_eq!(ordre_repertoire(&[2, 3, 4], false), vec![2, 3, 4]);
        assert_eq!(ordre_repertoire(&[1, 2], false), vec![1, 2]);
        // Seau commun (k mod 5) dans la copie : 1 et 6 regroupés (valeurs du prototype Python).
        assert_eq!(ordre_repertoire(&[1, 6, 2], false), vec![1, 6, 2]);
    }

    #[test]
    fn aller_retour_synthetique() {
        let balise = |nom: &str| {
            let mut b = Objet::nouveau("balise");
            b.champs = vec![
                (2, Valeur::I32(-1)),
                (3, Valeur::chaine(nom)),
                (4, Valeur::Liste(vec![Valeur::Tuple(vec![Valeur::chaine("id"), Valeur::chaine("1")])])),
            ];
            b
        };
        let mut r = objet_vide("partie");
        r.poser(29, Valeur::Objet(balise("splay")));
        r.poser(56, Valeur::Liste(vec![Valeur::Tuple(vec![Valeur::U32(27), Valeur::Objet(balise("x"))])]));
        let f = ecrire(Genre::Partie, &r).unwrap();
        let (g, v, r2) = lire(&f).unwrap();
        assert_eq!((g, v), (Genre::Partie, VERSION));
        assert_eq!(r, r2);
        assert_eq!(ecrire(Genre::Partie, &r2).unwrap(), f);
    }

    #[test]
    fn global_et_systeme() {
        let mut g = objet_vide("global");
        g.poser(1, Valeur::Liste(vec![Valeur::Tuple(vec![Valeur::chaine("a.iet"), Valeur::Liste(vec![Valeur::U32(0)])])]));
        g.poser(2, Valeur::Liste(vec![Valeur::Tuple(vec![Valeur::chaine("g.x"), Valeur::chaine("1")])]));
        let f = ecrire(Genre::Global, &g).unwrap();
        assert_eq!(lire(&f).unwrap().2, g);
        let s = objet_vide("systeme");
        let f = ecrire(Genre::Systeme, &s).unwrap();
        assert_eq!(lire(&f).unwrap().2, s);
    }
}
