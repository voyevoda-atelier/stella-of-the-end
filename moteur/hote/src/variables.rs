//! Variables du moteur, lues par `e:var(nom)` et posées par la balise `var`.
//!
//! Noms à points, rangés par préfixe : `t.` temporaires, `s.` système, `g.` globales
//! (gardées entre les parties), `save.` écrites avec une sauvegarde. Une variable absente
//! vaut "0" (les scripts comparent `e:var(…) ~= "0"`).

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Variables {
    pub valeurs: BTreeMap<String, String>,
}

impl Variables {
    pub fn lire(&self, nom: &str) -> Option<&str> {
        self.valeurs.get(nom).map(|s| s.as_str())
    }

    pub fn poser(&mut self, nom: &str, valeur: impl Into<String>) {
        self.valeurs.insert(nom.to_string(), valeur.into());
    }

    /// Supprime `nom` et tout ce qui est rangé dessous (`nom.…`).
    pub fn supprimer(&mut self, nom: &str) {
        let pre = format!("{nom}.");
        self.valeurs.retain(|k, _| k != nom && !k.starts_with(&pre));
    }

    /// Variables d'un préfixe (`g.`), pour les écrire sur disque.
    pub fn prefixe(&self, pre: &str) -> BTreeMap<String, String> {
        self.valeurs.iter().filter(|(k, _)| k.starts_with(pre)).map(|(k, v)| (k.clone(), v.clone())).collect()
    }
}

// ---------------------------------------------------------------------------------------
// Expressions de `[if estimate="…"]`

#[derive(Debug, Clone, PartialEq)]
pub enum Val {
    Nombre(f64),
    Texte(String),
}

impl Val {
    fn nombre(&self) -> f64 {
        match self {
            Val::Nombre(n) => *n,
            Val::Texte(t) => t.trim().parse().unwrap_or(0.0),
        }
    }
    fn vrai(&self) -> bool {
        match self {
            Val::Nombre(n) => *n != 0.0,
            Val::Texte(t) => !t.is_empty() && t.trim().parse::<f64>().map(|n| n != 0.0).unwrap_or(true),
        }
    }
    fn depuis_texte(t: &str) -> Val {
        match t.trim().parse::<f64>() {
            Ok(n) => Val::Nombre(n),
            Err(_) => Val::Texte(t.to_string()),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
enum Jeton {
    Val(Val),
    Op(&'static str),
}

fn decouper(e: &str, lire: &dyn Fn(&str) -> String) -> Result<Vec<Jeton>, String> {
    let c: Vec<char> = e.chars().collect();
    let mut i = 0;
    let mut v = Vec::new();
    const OPS: [&str; 18] = ["==", "!=", "<=", ">=", "&&", "||", "<", ">", "!", "+", "-", "*", "/", "%", "(", ")", "=", "^"];
    while i < c.len() {
        let ch = c[i];
        if ch.is_whitespace() {
            i += 1;
        } else if ch == '"' || ch == '\'' {
            let mut s = String::new();
            i += 1;
            while i < c.len() && c[i] != ch {
                s.push(c[i]);
                i += 1;
            }
            i += 1;
            v.push(Jeton::Val(Val::Texte(s)));
        } else if ch == '$' {
            let mut s = String::new();
            i += 1;
            while i < c.len() && (c[i].is_alphanumeric() || c[i] == '_' || c[i] == '.') {
                s.push(c[i]);
                i += 1;
            }
            v.push(Jeton::Val(Val::depuis_texte(&lire(&s))));
        } else if ch.is_ascii_digit() || (ch == '.' && c.get(i + 1).is_some_and(|d| d.is_ascii_digit())) {
            let mut s = String::new();
            while i < c.len() && (c[i].is_ascii_digit() || c[i] == '.') {
                s.push(c[i]);
                i += 1;
            }
            v.push(Jeton::Val(Val::Nombre(s.parse().map_err(|_| format!("nombre {s}"))?)));
        } else if let Some(op) = OPS.iter().find(|o| c[i..].iter().take(o.len()).collect::<String>() == **o) {
            v.push(Jeton::Op(op));
            i += op.len();
        } else {
            let mut s = String::new();
            while i < c.len() && (c[i].is_alphanumeric() || c[i] == '_' || c[i] == '.') {
                s.push(c[i]);
                i += 1;
            }
            if s.is_empty() {
                return Err(format!("caractère inattendu {ch:?}"));
            }
            v.push(Jeton::Val(Val::Texte(s)));
        }
    }
    Ok(v)
}

struct Analyse {
    j: Vec<Jeton>,
    p: usize,
}

impl Analyse {
    fn op(&mut self, ops: &[&str]) -> Option<&'static str> {
        if let Some(Jeton::Op(o)) = self.j.get(self.p)
            && ops.contains(o)
        {
            self.p += 1;
            return Some(o);
        }
        None
    }
    fn ou(&mut self) -> Result<Val, String> {
        let mut a = self.et()?;
        while self.op(&["||"]).is_some() {
            let b = self.et()?;
            a = Val::Nombre((a.vrai() || b.vrai()) as i32 as f64);
        }
        Ok(a)
    }
    fn et(&mut self) -> Result<Val, String> {
        let mut a = self.cmp()?;
        while self.op(&["&&"]).is_some() {
            let b = self.cmp()?;
            a = Val::Nombre((a.vrai() && b.vrai()) as i32 as f64);
        }
        Ok(a)
    }
    fn cmp(&mut self) -> Result<Val, String> {
        let mut a = self.somme()?;
        while let Some(o) = self.op(&["==", "!=", "<=", ">=", "<", ">", "="]) {
            let b = self.somme()?;
            let ord = match (&a, &b) {
                (Val::Texte(x), Val::Texte(y)) => x.partial_cmp(y),
                _ => a.nombre().partial_cmp(&b.nombre()),
            };
            let r = match o {
                "==" | "=" => ord == Some(std::cmp::Ordering::Equal),
                "!=" => ord != Some(std::cmp::Ordering::Equal),
                "<" => ord == Some(std::cmp::Ordering::Less),
                ">" => ord == Some(std::cmp::Ordering::Greater),
                "<=" => ord != Some(std::cmp::Ordering::Greater),
                _ => ord != Some(std::cmp::Ordering::Less),
            };
            a = Val::Nombre(r as i32 as f64);
        }
        Ok(a)
    }
    fn somme(&mut self) -> Result<Val, String> {
        let mut a = self.produit()?;
        while let Some(o) = self.op(&["+", "-"]) {
            let b = self.produit()?;
            a = match (o, &a, &b) {
                ("+", Val::Texte(x), _) => Val::Texte(format!("{x}{}", texte(&b))),
                ("+", _, _) => Val::Nombre(a.nombre() + b.nombre()),
                _ => Val::Nombre(a.nombre() - b.nombre()),
            };
        }
        Ok(a)
    }
    fn produit(&mut self) -> Result<Val, String> {
        let mut a = self.unaire()?;
        while let Some(o) = self.op(&["*", "/", "%"]) {
            let b = self.unaire()?;
            a = Val::Nombre(match o {
                "*" => a.nombre() * b.nombre(),
                "/" => a.nombre() / b.nombre(),
                _ => a.nombre() % b.nombre(),
            });
        }
        Ok(a)
    }
    fn unaire(&mut self) -> Result<Val, String> {
        if self.op(&["!"]).is_some() {
            return Ok(Val::Nombre((!self.unaire()?.vrai()) as i32 as f64));
        }
        if self.op(&["-"]).is_some() {
            return Ok(Val::Nombre(-self.unaire()?.nombre()));
        }
        if self.op(&["("]).is_some() {
            let v = self.ou()?;
            self.op(&[")"]).ok_or("parenthèse non fermée")?;
            return Ok(v);
        }
        match self.j.get(self.p).cloned() {
            Some(Jeton::Val(v)) => {
                self.p += 1;
                Ok(v)
            }
            x => Err(format!("valeur attendue, trouvé {x:?}")),
        }
    }
}

fn texte(v: &Val) -> String {
    match v {
        Val::Nombre(n) if n.fract() == 0.0 => format!("{}", *n as i64),
        Val::Nombre(n) => n.to_string(),
        Val::Texte(t) => t.clone(),
    }
}

/// Évalue une expression ; `lire` donne la valeur d'une variable (`$nom`).
pub fn evaluer(e: &str, lire: &dyn Fn(&str) -> String) -> Result<Val, String> {
    let j = decouper(e, lire)?;
    let mut a = Analyse { j, p: 0 };
    let v = a.ou()?;
    if a.p != a.j.len() {
        return Err(format!("reste après l'expression : {:?}", &a.j[a.p..]));
    }
    Ok(v)
}

pub fn evaluer_vrai(e: &str, lire: &dyn Fn(&str) -> String) -> Result<bool, String> {
    evaluer(e, lire).map(|v| v.vrai())
}

/// Valeur d'un paramètre de balise commençant par `$` (tagexec) : l'exécutable
/// compte les `$` de tête, les retire, puis évalue la chaîne autant de fois
/// ; une expression illisible donne une chaîne vide. Un nom seul
/// (`$t.tagtext`) rend la valeur brute de la variable ; sinon l'expression est calculée
/// (`$t.path+'02'`, `$t.check==0`, `$t.load != 0`).
pub fn substituer(v: &str, lire: &dyn Fn(&str) -> String) -> Result<String, String> {
    let n = v.chars().take_while(|c| *c == '$').count();
    let mut s = v[n..].to_string();
    for _ in 0..n {
        let nom_seul = !s.is_empty()
            && !s.starts_with(|c: char| c.is_ascii_digit())
            && s.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '.');
        s = if nom_seul { lire(&s) } else { valeur_dollar(&s, lire)? };
    }
    Ok(s)
}

/// Valeur « $expression » d'un paramètre (`[var name="t.cond" data="$1!=0"]`, que `cond()`
/// d'adv/system.lua fait calculer au moteur) : l'expression qui suit `$` est calculée ; les
/// noms à point nus (`t.check`) y sont des variables. Résultat sous forme de texte : une
/// comparaison rend `"1"` ou `"0"`.
pub fn valeur_dollar(v: &str, lire: &dyn Fn(&str) -> String) -> Result<String, String> {
    let ex: Vec<char> = v.strip_prefix('$').unwrap_or(v).chars().collect();
    let mut s = String::new();
    let mut guillemet: Option<char> = None;
    let mut i = 0;
    while i < ex.len() {
        let ch = ex[i];
        if let Some(q) = guillemet {
            s.push(ch);
            if ch == q {
                guillemet = None;
            }
            i += 1;
        } else if ch == '"' || ch == '\'' {
            guillemet = Some(ch);
            s.push(ch);
            i += 1;
        } else if (ch.is_alphabetic() || ch == '_') && (i == 0 || !(ex[i - 1].is_alphanumeric() || ex[i - 1] == '_' || ex[i - 1] == '$' || ex[i - 1] == '.')) {
            let debut = i;
            while i < ex.len() && (ex[i].is_alphanumeric() || ex[i] == '_' || ex[i] == '.') {
                i += 1;
            }
            let nom: String = ex[debut..i].iter().collect();
            if nom.contains('.') {
                s.push('$');
            }
            s.push_str(&nom);
        } else {
            s.push(ch);
            i += 1;
        }
    }
    evaluer(&s, lire).map(|v| texte(&v))
}

#[cfg(test)]
mod essais {
    use super::*;

    #[test]
    fn expressions() {
        let lire = |n: &str| if n == "t.load" { "0".to_string() } else { "abc".to_string() };
        assert!(!evaluer_vrai("$t.load != 0", &lire).unwrap());
        assert!(evaluer_vrai("$t.load == 0 && (1 + 2) * 3 == 9", &lire).unwrap());
        assert!(evaluer_vrai("$t.x == \"abc\"", &lire).unwrap());
        assert!(evaluer_vrai("!0 || 0", &lire).unwrap());
    }

    #[test]
    fn dollar() {
        let lire = |n: &str| match n {
            "t.check" => "0".to_string(),
            "t.path" => "ui/a".to_string(),
            _ => "0".to_string(),
        };
        assert_eq!(valeur_dollar("$1==1", &lire).unwrap(), "1");
        assert_eq!(valeur_dollar("$0!=0", &lire).unwrap(), "0");
        assert_eq!(valeur_dollar("$t.check==0", &lire).unwrap(), "1");
        assert_eq!(valeur_dollar("$t.path+'02'", &lire).unwrap(), "ui/a02");
        assert_eq!(valeur_dollar("$(2+3)*2", &lire).unwrap(), "10");
    }

    /// Une forme par emploi du jeu (first.iet:38, ui.asb:122-138, 158, 192, 224, cond()).
    #[test]
    fn substitution_des_formes_du_jeu() {
        let vars = |n: &str| match n {
            "t.path" => "image/pc/en/manual/m".to_string(),
            "t.check" => "1".to_string(),
            "t.yesno" => "1".to_string(),
            "t.exit" => "0".to_string(),
            "t.tagtext" => "007".to_string(),
            _ => "0".to_string(),
        };
        // [if estimate="$t.load != 0"] : t.load jamais posée → faux.
        assert_eq!(substituer("$t.load != 0", &vars).unwrap(), "0");
        // [lyc2 file="$t.path+'02'"] : concaténation.
        assert_eq!(substituer("$t.path+'02'", &vars).unwrap(), "image/pc/en/manual/m02");
        // Visionneuse : [jump cond="$t.check==0"] reste sur la même image tant que t.check vaut 0.
        assert_eq!(substituer("$t.check==0", &vars).unwrap(), "0");
        // Fin de relecture : [jump cond="$t.yesno==1"], écran d'informations : [jump cond="$t.exit==1"].
        assert_eq!(substituer("$t.yesno==1", &vars).unwrap(), "1");
        assert_eq!(substituer("$t.exit==1", &vars).unwrap(), "0");
        // Nom seul : valeur brute, sans conversion en nombre.
        assert_eq!(substituer("$t.tagtext", &vars).unwrap(), "007");
        // cond() : [var data="$(1==1)&&(0<2)"].
        assert_eq!(substituer("$(1==1)&&(0<2)", &vars).unwrap(), "1");
        // Sans $ : inchangé.
        assert_eq!(substituer("abc", &vars).unwrap(), "abc");
    }

    #[test]
    fn suppression() {
        let mut v = Variables::default();
        v.poser("t.ly", "1");
        v.poser("t.ly.left", "2");
        v.poser("t.lyx", "3");
        v.supprimer("t.ly");
        assert_eq!(v.valeurs.len(), 1);
    }
}
