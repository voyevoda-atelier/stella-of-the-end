//! Scripts à balises d'Artemis : `.iet` (texte) et `.asb` (même langage compilé),
//! ramenés à une même représentation.
//!
//! Format `.asb` (lu dans les fichiers, entiers u32 petit-boutistes) :
//!
//! ```text
//! "ASB\0"  puis un octet 0
//! nombre d'instructions                 u32
//! par instruction : type (u32)
//!   type 1, étiquette : nom (chaîne)
//!   type 0, balise    : nom (chaîne), ligne d'origine (u32), nombre de paramètres (u32),
//!                       puis par paramètre clé (chaîne) et valeur (chaîne)
//! chaîne = longueur (u32), octets UTF-8, un octet 0 final non compté
//! ```
//!
//! Les mots sans valeur (`[loading off logo]`) deviennent des paramètres de clés "0",
//! "1"… dans l'ordre, ce que lisent les balises Lua (`p["0"]`).
//!
//! Le texte `.iet` connaît en plus les commentaires `//`, les blocs `[lua]…[/lua]` (code
//! Lua exécuté quand l'interprète l'atteint) et le texte libre hors balise.

use std::collections::HashMap;
use std::fmt;

#[derive(Debug, Clone, PartialEq)]
pub struct Balise {
    pub nom: String,
    pub params: Vec<(String, String)>,
    pub ligne: u32,
}

impl Balise {
    pub fn param(&self, cle: &str) -> Option<&str> {
        self.params.iter().find(|(k, _)| k == cle).map(|(_, v)| v.as_str())
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Instruction {
    Etiquette(String),
    Balise(Balise),
    /// Bloc `[lua]…[/lua]` d'un `.iet`.
    Lua { code: String, ligne: u32 },
    /// Texte libre hors balise d'un `.iet`.
    Texte { texte: String, ligne: u32 },
}

#[derive(Debug, Clone, Default)]
pub struct Script {
    pub instructions: Vec<Instruction>,
    /// Étiquette → indice de l'instruction `Etiquette`.
    pub etiquettes: HashMap<String, usize>,
}

#[derive(Debug)]
pub struct ErreurScript(pub String);

impl fmt::Display for ErreurScript {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for ErreurScript {}

impl Script {
    fn indexer(instructions: Vec<Instruction>) -> Script {
        let mut etiquettes = HashMap::new();
        for (i, ins) in instructions.iter().enumerate() {
            if let Instruction::Etiquette(n) = ins {
                // La première étiquette d'un nom l'emporte.
                etiquettes.entry(n.clone()).or_insert(i);
            }
        }
        Script { instructions, etiquettes }
    }

    /// Lit un script selon son extension (`.asb` ou texte `.iet`).
    pub fn lire(nom: &str, d: &[u8]) -> Result<Script, ErreurScript> {
        if d.starts_with(b"ASB\0") || nom.to_lowercase().ends_with(".asb") {
            lire_asb(d)
        } else {
            let t = String::from_utf8_lossy(d);
            Ok(lire_iet(&t))
        }
    }
}

// ---------------------------------------------------------------------------------------
// .asb

struct Curseur<'a> {
    d: &'a [u8],
    p: usize,
}

impl Curseur<'_> {
    fn u32(&mut self) -> Result<u32, ErreurScript> {
        let b = self
            .d
            .get(self.p..self.p + 4)
            .ok_or_else(|| ErreurScript(format!("asb tronqué à {}", self.p)))?;
        self.p += 4;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
    fn chaine(&mut self) -> Result<String, ErreurScript> {
        let l = self.u32()? as usize;
        let b = self
            .d
            .get(self.p..self.p + l + 1)
            .ok_or_else(|| ErreurScript(format!("chaîne asb tronquée à {}", self.p)))?;
        if b[l] != 0 {
            return Err(ErreurScript(format!("chaîne asb sans 0 final à {}", self.p)));
        }
        self.p += l + 1;
        String::from_utf8(b[..l].to_vec()).map_err(|_| ErreurScript("chaîne asb non UTF-8".into()))
    }
}

pub fn lire_asb(d: &[u8]) -> Result<Script, ErreurScript> {
    if d.len() < 9 || &d[..4] != b"ASB\0" {
        return Err(ErreurScript("signature ASB absente".into()));
    }
    let mut c = Curseur { d, p: 5 };
    let n = c.u32()?;
    let mut v = Vec::with_capacity(n as usize);
    for _ in 0..n {
        match c.u32()? {
            1 => v.push(Instruction::Etiquette(c.chaine()?)),
            0 => {
                let nom = c.chaine()?;
                let ligne = c.u32()?;
                let k = c.u32()?;
                let mut params = Vec::with_capacity(k as usize);
                for _ in 0..k {
                    let cle = c.chaine()?;
                    let val = c.chaine()?;
                    params.push((cle, val));
                }
                v.push(Instruction::Balise(Balise { nom, params, ligne }));
            }
            t => return Err(ErreurScript(format!("type d'instruction asb inconnu {t} à {}", c.p - 4))),
        }
    }
    if c.p != d.len() {
        return Err(ErreurScript(format!("{} octets en trop après l'asb", d.len() - c.p)));
    }
    Ok(Script::indexer(v))
}

/// Réécrit un `.asb` (sert à vérifier la lecture : aller-retour identique à l'octet).
pub fn ecrire_asb(s: &Script) -> Option<Vec<u8>> {
    fn ch(o: &mut Vec<u8>, s: &str) {
        o.extend((s.len() as u32).to_le_bytes());
        o.extend(s.as_bytes());
        o.push(0);
    }
    let mut o = b"ASB\0\0".to_vec();
    o.extend((s.instructions.len() as u32).to_le_bytes());
    for i in &s.instructions {
        match i {
            Instruction::Etiquette(n) => {
                o.extend(1u32.to_le_bytes());
                ch(&mut o, n);
            }
            Instruction::Balise(b) => {
                o.extend(0u32.to_le_bytes());
                ch(&mut o, &b.nom);
                o.extend(b.ligne.to_le_bytes());
                o.extend((b.params.len() as u32).to_le_bytes());
                for (k, v) in &b.params {
                    ch(&mut o, k);
                    ch(&mut o, v);
                }
            }
            _ => return None,
        }
    }
    Some(o)
}

// ---------------------------------------------------------------------------------------
// .iet

/// Découpe le contenu d'une balise (`nom a="b" c=d mot`).
pub fn lire_balise(contenu: &str, ligne: u32) -> Balise {
    let ch: Vec<char> = contenu.chars().collect();
    let mut i = 0;
    let mut jetons: Vec<(String, Option<String>)> = Vec::new();
    let espace = |c: char| c.is_whitespace();
    while i < ch.len() {
        while i < ch.len() && espace(ch[i]) {
            i += 1;
        }
        if i >= ch.len() {
            break;
        }
        // clé ou mot
        let mut mot = String::new();
        if ch[i] == '"' || ch[i] == '\'' {
            let q = ch[i];
            i += 1;
            while i < ch.len() && ch[i] != q {
                mot.push(ch[i]);
                i += 1;
            }
            i += 1;
            jetons.push((mot, None));
            continue;
        }
        while i < ch.len() && !espace(ch[i]) && ch[i] != '=' {
            mot.push(ch[i]);
            i += 1;
        }
        let mut j = i;
        while j < ch.len() && espace(ch[j]) {
            j += 1;
        }
        if j < ch.len() && ch[j] == '=' {
            i = j + 1;
            while i < ch.len() && espace(ch[i]) {
                i += 1;
            }
            let mut val = String::new();
            if i < ch.len() && (ch[i] == '"' || ch[i] == '\'') {
                let q = ch[i];
                i += 1;
                while i < ch.len() && ch[i] != q {
                    val.push(ch[i]);
                    i += 1;
                }
                i += 1;
            } else {
                while i < ch.len() && !espace(ch[i]) {
                    val.push(ch[i]);
                    i += 1;
                }
            }
            jetons.push((mot, Some(val)));
        } else {
            jetons.push((mot, None));
        }
    }
    let mut it = jetons.into_iter();
    let nom = it.next().map(|(n, _)| n).unwrap_or_default();
    let mut params = Vec::new();
    let mut rang = 0;
    for (k, v) in it {
        match v {
            Some(v) => params.push((k, v)),
            None => {
                params.push((rang.to_string(), k));
                rang += 1;
            }
        }
    }
    Balise { nom, params, ligne }
}

pub fn lire_iet(texte: &str) -> Script {
    let texte = texte.strip_prefix('\u{feff}').unwrap_or(texte).replace("\r\n", "\n");
    let mut v = Vec::new();
    let lignes: Vec<&str> = texte.split('\n').collect();
    let mut n = 0;
    while n < lignes.len() {
        let ligne = lignes[n];
        let no = (n + 1) as u32;
        n += 1;
        let t = ligne.trim_start();
        if t.starts_with("//") || t.is_empty() {
            continue;
        }
        if let Some(e) = t.strip_prefix('*') {
            let nom: String = e.chars().take_while(|c| !c.is_whitespace() && *c != '|').collect();
            v.push(Instruction::Etiquette(nom));
            continue;
        }
        // Bloc Lua : tout jusqu'à [/lua].
        if t.trim_end() == "[lua]" {
            let mut code = String::new();
            while n < lignes.len() && lignes[n].trim() != "[/lua]" {
                code.push_str(lignes[n]);
                code.push('\n');
                n += 1;
            }
            n += 1;
            v.push(Instruction::Lua { code, ligne: no });
            continue;
        }
        // Balises et texte d'une ligne.
        let ch: Vec<char> = t.chars().collect();
        let mut i = 0;
        let mut texte = String::new();
        while i < ch.len() {
            if ch[i] == '/' && ch.get(i + 1) == Some(&'/') {
                break;
            }
            if ch[i] == '[' {
                if !texte.trim().is_empty() {
                    v.push(Instruction::Texte { texte: texte.trim().to_string(), ligne: no });
                }
                texte.clear();
                let mut j = i + 1;
                let mut q: Option<char> = None;
                while j < ch.len() {
                    match q {
                        Some(c) if ch[j] == c => q = None,
                        Some(_) => {}
                        None if ch[j] == '"' || ch[j] == '\'' => q = Some(ch[j]),
                        None if ch[j] == ']' => break,
                        None => {}
                    }
                    j += 1;
                }
                let contenu: String = ch[i + 1..j.min(ch.len())].iter().collect();
                v.push(Instruction::Balise(lire_balise(&contenu, no)));
                i = j + 1;
                continue;
            }
            texte.push(ch[i]);
            i += 1;
        }
        if !texte.trim().is_empty() {
            v.push(Instruction::Texte { texte: texte.trim().to_string(), ligne: no });
        }
    }
    Script::indexer(v)
}

/// Une ligne JSON par instruction (même sortie que `outils/asb.py`, pour comparer).
pub fn vers_json(s: &Script) -> String {
    fn j(s: &str) -> String {
        let mut o = String::from("\"");
        for c in s.chars() {
            match c {
                '"' => o.push_str("\\\""),
                '\\' => o.push_str("\\\\"),
                '\n' => o.push_str("\\n"),
                '\r' => o.push_str("\\r"),
                '\t' => o.push_str("\\t"),
                c if (c as u32) < 0x20 => o.push_str(&format!("\\u{:04x}", c as u32)),
                c => o.push(c),
            }
        }
        o.push('"');
        o
    }
    let mut o = String::new();
    for i in &s.instructions {
        match i {
            Instruction::Etiquette(n) => o.push_str(&format!("[\"*\",{}]\n", j(n))),
            Instruction::Balise(b) => {
                let p: Vec<String> = b.params.iter().map(|(k, v)| format!("[{},{}]", j(k), j(v))).collect();
                o.push_str(&format!("[{},{},[{}]]\n", j(&b.nom), b.ligne, p.join(",")));
            }
            Instruction::Lua { code, ligne } => o.push_str(&format!("[\"lua\",{},{}]\n", ligne, j(code))),
            Instruction::Texte { texte, ligne } => o.push_str(&format!("[\"texte\",{},{}]\n", ligne, j(texte))),
        }
    }
    o
}

#[cfg(test)]
mod essais {
    use super::*;

    #[test]
    fn iet() {
        let s = lire_iet(
            "// commentaire\n*top\n[lua]\nfunction f(e) end\n[/lua]\n[calllua function=\"f\"][wt]\n[loading off logo]\t// fin\n[if estimate=\"$t.load != 0\"][load file=\"$t.load\"][/if]\n",
        );
        assert_eq!(s.etiquettes["top"], 0);
        assert!(matches!(&s.instructions[1], Instruction::Lua { code, .. } if code.contains("function f")));
        let Instruction::Balise(b) = &s.instructions[2] else { panic!() };
        assert_eq!((b.nom.as_str(), b.param("function")), ("calllua", Some("f")));
        let Instruction::Balise(b) = &s.instructions[4] else { panic!() };
        assert_eq!(b.params, vec![("0".into(), "off".into()), ("1".into(), "logo".into())]);
        let Instruction::Balise(b) = &s.instructions[5] else { panic!() };
        assert_eq!(b.param("estimate"), Some("$t.load != 0"));
        assert_eq!(s.instructions.len(), 8);
    }

    #[test]
    fn asb_aller_retour() {
        let mut s = Script::default();
        s.instructions.push(Instruction::Etiquette("main".into()));
        s.instructions.push(Instruction::Balise(Balise {
            nom: "uitrans".into(),
            params: vec![("0".into(), "500".into())],
            ligne: 3,
        }));
        let d = ecrire_asb(&s).unwrap();
        let s2 = lire_asb(&d).unwrap();
        assert_eq!(s2.instructions, s.instructions);
        assert_eq!(s2.etiquettes["main"], 0);
        assert_eq!(ecrire_asb(&s2).unwrap(), d);
    }
}
