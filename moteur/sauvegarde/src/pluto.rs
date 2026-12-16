//! Format Pluto (persistance de Lua 5.1) tel que l'écrit l'exécutable Windows 64 bits du
//! jeu : les scripts y rangent leurs tables (`scr`, `log`, `btn`, `g.script`, `g.system`,
//! `g.config`) par `pluto.persist({}, table)`, puis dans une variable de sauvegarde.
//!
//! ```text
//! valeur      u32 première_fois, u32 référence
//!             nil = (0, 0) ; renvoi à une valeur déjà écrite = (0, référence)
//! première fois, puis u32 type :
//!   1 booléen   u32
//!   3 nombre    f64
//!   4 chaîne    u64 longueur, octets
//!   5 table     u32 0 (pas de __persist), métatable (valeur), paires clé/valeur, nil
//! ```
//!
//! Les références sont numérotées à partir de 1 dans l'ordre d'écriture. Les tables
//! partagées et les cycles sont des renvois ; les nombres, chaînes et booléens égaux aussi
//! (une seule écriture par valeur). Une table est enregistrée avant ses paires. Les paires
//! sont dans l'ordre de `lua_next`. Fonctions, données natives et fils ne sont pas pris en
//! charge (les tables du jeu n'en contiennent pas) : ils sont remplacés par nil et signalés.

use mlua::{Lua, Table, Value};
use std::collections::HashMap;

pub type R<T> = Result<T, String>;

/// Arbre d'une valeur Pluto, tel qu'écrit (références comprises).
#[derive(Debug, Clone, PartialEq)]
pub enum Pluto {
    Nil,
    Renvoi(u32),
    Booleen(u32, u32),
    Nombre(u32, f64),
    Chaine(u32, Vec<u8>),
    Table { reference: u32, meta: Box<Pluto>, paires: Vec<(Pluto, Pluto)> },
}

struct Lecteur<'a> {
    d: &'a [u8],
    p: usize,
}

impl Lecteur<'_> {
    fn morceau(&mut self, n: usize) -> R<&[u8]> {
        let b = self.d.get(self.p..self.p.checked_add(n).ok_or("taille invalide")?).ok_or_else(|| format!("pluto : données tronquées à {}", self.p))?;
        self.p += n;
        Ok(b)
    }
    fn u32(&mut self) -> R<u32> {
        Ok(u32::from_le_bytes(self.morceau(4)?.try_into().unwrap()))
    }
    fn valeur(&mut self, prof: usize) -> R<Pluto> {
        if prof > 200 {
            return Err("pluto : imbrication trop profonde".into());
        }
        let prem = self.u32()?;
        let reference = self.u32()?;
        if prem == 0 {
            return Ok(if reference == 0 { Pluto::Nil } else { Pluto::Renvoi(reference) });
        }
        Ok(match self.u32()? {
            1 => Pluto::Booleen(reference, self.u32()?),
            3 => Pluto::Nombre(reference, f64::from_le_bytes(self.morceau(8)?.try_into().unwrap())),
            4 => {
                let n = u64::from_le_bytes(self.morceau(8)?.try_into().unwrap());
                let n = usize::try_from(n).map_err(|_| "pluto : chaîne trop longue")?;
                Pluto::Chaine(reference, self.morceau(n)?.to_vec())
            }
            5 => {
                if self.u32()? != 0 {
                    return Err("pluto : table à __persist non prise en charge".into());
                }
                let meta = Box::new(self.valeur(prof + 1)?);
                let mut paires = Vec::new();
                loop {
                    let k = self.valeur(prof + 1)?;
                    if k == Pluto::Nil {
                        break;
                    }
                    let v = self.valeur(prof + 1)?;
                    paires.push((k, v));
                }
                Pluto::Table { reference, meta, paires }
            }
            t => return Err(format!("pluto : type {t} non pris en charge à {}", self.p - 4)),
        })
    }
}

/// Lit une valeur Pluto entière (rien ne doit rester).
pub fn lire(d: &[u8]) -> R<Pluto> {
    let mut l = Lecteur { d, p: 0 };
    let v = l.valeur(0)?;
    if l.p != d.len() {
        return Err(format!("pluto : {} octets après la valeur", d.len() - l.p));
    }
    Ok(v)
}

/// Vrai si `d` est une table Pluto complète (reconnaît les variables persistées).
pub fn est_pluto(d: &[u8]) -> bool {
    d.len() >= 16 && d[..8] == [1, 0, 0, 0, 1, 0, 0, 0] && matches!(lire(d), Ok(Pluto::Table { .. }))
}

fn ecrire_dans(v: &Pluto, o: &mut Vec<u8>) {
    let tete = |o: &mut Vec<u8>, a: u32, b: u32| {
        o.extend(a.to_le_bytes());
        o.extend(b.to_le_bytes());
    };
    match v {
        Pluto::Nil => tete(o, 0, 0),
        Pluto::Renvoi(r) => tete(o, 0, *r),
        Pluto::Booleen(r, b) => {
            tete(o, 1, *r);
            tete(o, 1, *b);
        }
        Pluto::Nombre(r, n) => {
            tete(o, 1, *r);
            o.extend(3u32.to_le_bytes());
            o.extend(n.to_le_bytes());
        }
        Pluto::Chaine(r, s) => {
            tete(o, 1, *r);
            o.extend(4u32.to_le_bytes());
            o.extend((s.len() as u64).to_le_bytes());
            o.extend(s);
        }
        Pluto::Table { reference, meta, paires } => {
            tete(o, 1, *reference);
            tete(o, 5, 0);
            ecrire_dans(meta, o);
            for (k, x) in paires {
                ecrire_dans(k, o);
                ecrire_dans(x, o);
            }
            tete(o, 0, 0);
        }
    }
}

pub fn ecrire(v: &Pluto) -> Vec<u8> {
    let mut o = Vec::new();
    ecrire_dans(v, &mut o);
    o
}

// ------------------------------------------------------------------ pont avec Lua

/// `pluto.unpersist` : recrée la valeur dans `lua`.
pub fn vers_lua(lua: &Lua, d: &[u8]) -> mlua::Result<Value> {
    let arbre = lire(d).map_err(mlua::Error::RuntimeError)?;
    let mut refs: HashMap<u32, Value> = HashMap::new();
    construire(lua, &arbre, &mut refs)
}

fn construire(lua: &Lua, v: &Pluto, refs: &mut HashMap<u32, Value>) -> mlua::Result<Value> {
    let x = match v {
        Pluto::Nil => return Ok(Value::Nil),
        Pluto::Renvoi(r) => {
            return refs.get(r).cloned().ok_or_else(|| mlua::Error::RuntimeError(format!("pluto : renvoi {r} inconnu")));
        }
        Pluto::Booleen(r, b) => (*r, Value::Boolean(*b != 0)),
        Pluto::Nombre(r, n) => (*r, Value::Number(*n)),
        Pluto::Chaine(r, s) => (*r, Value::String(lua.create_string(s)?)),
        Pluto::Table { reference, meta, paires } => {
            let t = lua.create_table()?;
            refs.insert(*reference, Value::Table(t.clone()));
            if let Value::Table(m) = construire(lua, meta, refs)? {
                t.set_metatable(Some(m))?;
            }
            for (k, x) in paires {
                let k = construire(lua, k, refs)?;
                let x = construire(lua, x, refs)?;
                if !k.is_nil() {
                    t.raw_set(k, x)?;
                }
            }
            return Ok(Value::Table(t));
        }
    };
    refs.insert(x.0, x.1.clone());
    Ok(x.1)
}

#[derive(PartialEq, Eq, Hash)]
enum Cle {
    Table(usize),
    Chaine(Vec<u8>),
    Nombre(u64),
    Booleen(bool),
}

struct Persisteur<'a> {
    refs: HashMap<Cle, u32>,
    ignores: &'a mut Vec<String>,
}

impl Persisteur<'_> {
    fn reference(&mut self, c: Cle) -> Result<u32, u32> {
        if let Some(r) = self.refs.get(&c) {
            return Err(*r);
        }
        let r = self.refs.len() as u32 + 1;
        self.refs.insert(c, r);
        Ok(r)
    }

    fn valeur(&mut self, v: &Value) -> mlua::Result<Pluto> {
        Ok(match v {
            Value::Nil => Pluto::Nil,
            Value::Boolean(b) => match self.reference(Cle::Booleen(*b)) {
                Ok(r) => Pluto::Booleen(r, *b as u32),
                Err(r) => Pluto::Renvoi(r),
            },
            Value::Integer(_) | Value::Number(_) => {
                let n = match v {
                    Value::Integer(i) => *i as f64,
                    Value::Number(n) => *n,
                    _ => unreachable!(),
                };
                // 0 et -0 sont la même clé pour Lua.
                let bits = if n == 0.0 { 0 } else { n.to_bits() };
                match self.reference(Cle::Nombre(bits)) {
                    Ok(r) => Pluto::Nombre(r, n),
                    Err(r) => Pluto::Renvoi(r),
                }
            }
            Value::String(s) => {
                let b = s.as_bytes().to_vec();
                match self.reference(Cle::Chaine(b.clone())) {
                    Ok(r) => Pluto::Chaine(r, b),
                    Err(r) => Pluto::Renvoi(r),
                }
            }
            Value::Table(t) => match self.reference(Cle::Table(t.to_pointer() as usize)) {
                Err(r) => Pluto::Renvoi(r),
                Ok(reference) => self.table(t, reference)?,
            },
            autre => {
                self.ignores.push(autre.type_name().to_string());
                Pluto::Nil
            }
        })
    }

    fn table(&mut self, t: &Table, reference: u32) -> mlua::Result<Pluto> {
        let meta = match t.metatable() {
            Some(m) => self.valeur(&Value::Table(m))?,
            None => Pluto::Nil,
        };
        let mut paires = Vec::new();
        for p in t.clone().pairs::<Value, Value>() {
            let (k, x) = p?;
            if matches!(k, Value::Function(_) | Value::UserData(_) | Value::LightUserData(_) | Value::Thread(_))
                || matches!(x, Value::Function(_) | Value::UserData(_) | Value::LightUserData(_) | Value::Thread(_))
            {
                self.ignores.push(format!("paire {} → {}", k.type_name(), x.type_name()));
                continue;
            }
            let k = self.valeur(&k)?;
            let x = self.valeur(&x)?;
            paires.push((k, x));
        }
        Ok(Pluto::Table { reference, meta: Box::new(meta), paires })
    }
}

/// `pluto.persist` : écrit la valeur. `ignores` reçoit ce qui n'a pas pu l'être.
pub fn depuis_lua(v: &Value, ignores: &mut Vec<String>) -> mlua::Result<Vec<u8>> {
    let mut p = Persisteur { refs: HashMap::new(), ignores };
    Ok(ecrire(&p.valeur(v)?))
}

// ------------------------------------------------------------------ enveloppe texte

/// En-tête de l'enveloppe texte d'une valeur Pluto dans une variable du moteur.
///
/// Les variables du moteur réécrit sont du texte ; une valeur Pluto (binaire) y est donc
/// rangée en base64 derrière cet en-tête. L'enveloppe est retirée à l'écriture d'un fichier
/// et remise à la lecture : les fichiers contiennent le Pluto de l'original.
pub const ENVELOPPE: &str = "PLU1:";

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub fn base64(d: &[u8]) -> String {
    let mut o = String::with_capacity(d.len().div_ceil(3) * 4);
    for c in d.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            o.push(if i <= c.len() { B64[(n >> (18 - 6 * i) & 63) as usize] as char } else { '=' });
        }
    }
    o
}

pub fn debase64(t: &[u8]) -> Option<Vec<u8>> {
    if t.len() % 4 != 0 {
        return None;
    }
    let mut o = Vec::with_capacity(t.len() / 4 * 3);
    let val = |c: u8| B64.iter().position(|&b| b == c).map(|p| p as u32);
    for c in t.chunks(4) {
        let mut n = 0u32;
        let mut k = 0;
        for &b in c {
            if b == b'=' {
                n <<= 6;
            } else {
                n = n << 6 | val(b)?;
                k += 1;
            }
        }
        if k < 2 {
            return None;
        }
        let b = [(n >> 16) as u8, (n >> 8) as u8, n as u8];
        o.extend(&b[..k - 1]);
    }
    Some(o)
}

pub fn envelopper(d: &[u8]) -> String {
    format!("{ENVELOPPE}{}", base64(d))
}

pub fn desenvelopper(t: &str) -> Option<Vec<u8>> {
    debase64(t.strip_prefix(ENVELOPPE)?.trim_end().as_bytes())
}

/// Valeur d'une variable du moteur → octets d'un fichier (enveloppe retirée).
pub fn variable_vers_fichier(v: &str) -> Vec<u8> {
    desenvelopper(v).unwrap_or_else(|| v.as_bytes().to_vec())
}

/// Octets d'un fichier → valeur d'une variable du moteur (Pluto enveloppé, texte sinon).
pub fn variable_depuis_fichier(d: &[u8]) -> String {
    if est_pluto(d) { envelopper(d) } else { String::from_utf8_lossy(d).into_owned() }
}

#[cfg(test)]
mod essais {
    use super::*;

    #[test]
    fn aller_retour_lua_avec_partage() {
        let lua = Lua::new();
        let t: Table = lua
            .load("local p = {x=1} local t = {a=1, b='x', c={true, false, 2.5, 'x'}, p1=p, p2=p} t.moi = t return t")
            .eval()
            .unwrap();
        let mut ign = Vec::new();
        let d = depuis_lua(&Value::Table(t), &mut ign).unwrap();
        assert!(ign.is_empty());
        assert!(est_pluto(&d));
        // Réécriture de l'arbre : octets identiques.
        assert_eq!(ecrire(&lire(&d).unwrap()), d);
        let v = vers_lua(&lua, &d).unwrap();
        lua.globals().set("r", v).unwrap();
        let ok: bool = lua
            .load("return r.a == 1 and r.b == 'x' and r.c[1] == true and r.c[2] == false and r.c[3] == 2.5 and r.c[4] == 'x' and r.moi == r and r.p1 == r.p2 and r.p1.x == 1")
            .eval()
            .unwrap();
        assert!(ok);
    }

    #[test]
    fn enveloppe() {
        for n in 0..10 {
            let d: Vec<u8> = (0..n).map(|i| (i * 37) as u8).collect();
            assert_eq!(desenvelopper(&envelopper(&d)).unwrap(), d);
        }
        assert_eq!(variable_vers_fichier("0"), b"0");
        assert_eq!(variable_depuis_fichier(b"abc"), "abc");
    }
}
