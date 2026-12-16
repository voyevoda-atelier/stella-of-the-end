//! Bibliothèque `pluto` des scripts (`pluto.persist({}, table)`, `pluto.unpersist({},
//! chaîne)`), avec le vrai format Pluto de l'original (crate `stella-sauvegarde`) : les
//! parties s'échangent avec le jeu Windows.
//!
//! Les variables du moteur étant du texte, `persist` rend le Pluto en base64 derrière
//! l'en-tête `PLU1:` ; l'enveloppe est retirée dans les fichiers de sauvegarde.
//! `unpersist` lit cette enveloppe, du Pluto brut, et l'ancien format propre `STPL1:` des
//! premières versions du moteur réécrit (lecture seule).

use mlua::{Lua, Table, Value};
use stella_sauvegarde::pluto as format;

/// Ancien format propre (lecture seule).
const ENTETE: &[u8] = b"STPL1:";

const NIL: u8 = 0;
const FAUX: u8 = 1;
const VRAI: u8 = 2;
const NOMBRE: u8 = 3;
const CHAINE: u8 = 4;
const TABLE: u8 = 5;
const RENVOI: u8 = 6;
const FIN: u8 = 0xFF;

/// Écrit une valeur. `ignores` reçoit le type de chaque valeur non écrite.
pub fn persister(v: &Value, ignores: &mut Vec<String>) -> mlua::Result<Vec<u8>> {
    Ok(format::envelopper(&format::depuis_lua(v, ignores)?).into_bytes())
}

pub fn depersister(lua: &Lua, d: &[u8]) -> mlua::Result<Value> {
    if let Some(b) = std::str::from_utf8(d).ok().and_then(format::desenvelopper) {
        return format::vers_lua(lua, &b);
    }
    if format::est_pluto(d) {
        return format::vers_lua(lua, d);
    }
    let Some(b) = d.strip_prefix(ENTETE).and_then(|t| format::debase64(t.trim_ascii_end())) else {
        return Err(mlua::Error::RuntimeError("pluto.unpersist : données d'un autre format".into()));
    };
    let mut r = &b[..];
    let mut tables = Vec::new();
    lire(lua, &mut r, &mut tables)
}

fn octet(r: &mut &[u8]) -> mlua::Result<u8> {
    let (&b, reste) = r.split_first().ok_or_else(|| mlua::Error::RuntimeError("pluto : données tronquées".into()))?;
    *r = reste;
    Ok(b)
}

fn morceau<'a>(r: &mut &'a [u8], n: usize) -> mlua::Result<&'a [u8]> {
    if r.len() < n {
        return Err(mlua::Error::RuntimeError("pluto : données tronquées".into()));
    }
    let (a, b) = r.split_at(n);
    *r = b;
    Ok(a)
}

fn lire(lua: &Lua, r: &mut &[u8], tables: &mut Vec<Table>) -> mlua::Result<Value> {
    Ok(match octet(r)? {
        NIL => Value::Nil,
        FAUX => Value::Boolean(false),
        VRAI => Value::Boolean(true),
        NOMBRE => {
            let b = morceau(r, 8)?;
            Value::Number(f64::from_le_bytes(b.try_into().unwrap()))
        }
        CHAINE => {
            let n = u32::from_le_bytes(morceau(r, 4)?.try_into().unwrap()) as usize;
            Value::String(lua.create_string(morceau(r, n)?)?)
        }
        RENVOI => {
            let n = u32::from_le_bytes(morceau(r, 4)?.try_into().unwrap()) as usize;
            Value::Table(tables.get(n).cloned().ok_or_else(|| mlua::Error::RuntimeError("pluto : renvoi invalide".into()))?)
        }
        TABLE => {
            let t = lua.create_table()?;
            tables.push(t.clone());
            loop {
                if r.first() == Some(&FIN) {
                    *r = &r[1..];
                    break;
                }
                let k = lire(lua, r, tables)?;
                let v = lire(lua, r, tables)?;
                if !k.is_nil() {
                    t.raw_set(k, v)?;
                }
            }
            Value::Table(t)
        }
        x => return Err(mlua::Error::RuntimeError(format!("pluto : marque inconnue {x}"))),
    })
}

#[cfg(test)]
mod essais {
    use super::*;

    #[test]
    fn aller_retour_avec_cycle() {
        let lua = Lua::new();
        let t: Table = lua
            .load("local t = {a=1, b='x', c={true, false, 2.5}} t.moi = t t.c.parent = t return t")
            .eval()
            .unwrap();
        let mut ign = Vec::new();
        let d = persister(&Value::Table(t), &mut ign).unwrap();
        assert!(ign.is_empty());
        assert!(d.is_ascii());
        let v = depersister(&lua, &d).unwrap();
        lua.globals().set("r", v).unwrap();
        let ok: bool = lua
            .load("return r.a == 1 and r.b == 'x' and r.c[1] == true and r.c[3] == 2.5 and r.moi == r and r.c.parent == r")
            .eval()
            .unwrap();
        assert!(ok);
    }
}
