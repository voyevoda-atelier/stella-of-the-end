//! Pilote : fait tourner le moteur image par image sans fenêtre, observe le jeu par de
//! petites fonctions Lua ajoutées à côté des scripts d'origine (aucun fichier du jeu
//! modifié), simule clics et touches, et relève tout ce qui sort de l'ordinaire.

use mlua::{Function, Table, Value};
use std::collections::{BTreeMap, VecDeque};
use std::path::{Path, PathBuf};
use stella_hote::{Config, Moteur, Sortie};

/// Code Lua chargé à côté des scripts du jeu : crochet sur `tags.text` (un événement par
/// bloc de texte joué) et lecture des boutons de l'écran courant (`btn`, adv/button.lua).
const CROCHETS: &str = r#"
__parcours = __parcours or { ev = {} }
function __parcours_crochet()
  if type(tags) == "table" and type(tags.text) == "function" and tags.text ~= __parcours.fn then
    local orig = tags.text
    __parcours.fn = function(e, p)
      local ip = (type(scr) == "table" and type(scr.ip) == "table") and scr.ip or {}
      local ex = (type(flg) == "table" and flg.exskip) and 1 or 0
      __parcours.ev[#__parcours.ev + 1] = { tostring(ip.file), tostring(ip.block), ex }
      return orig(e, p)
    end
    tags.text = __parcours.fn
  end
  -- Succès Steam : le jeu n'a pas d'écran de succès, il les envoie par steam.exec("unlock", nom).
  if type(steam) == "table" and type(steam.exec) == "function" and steam.exec ~= __parcours.steam then
    local orig = steam.exec
    __parcours.succes = __parcours.succes or {}
    __parcours.steam = function(m, nm, ...)
      if m == "unlock" and nm then __parcours.succes[tostring(nm)] = true end
      return orig(m, nm, ...)
    end
    steam.exec = __parcours.steam
  end
end
function __parcours_succes()
  local n, t = 0, {}
  for k in pairs(__parcours.succes or {}) do n = n + 1; t[#t + 1] = k end
  table.sort(t)
  local total = 0
  if type(csv) == "table" and type(csv.achievements) == "table" then
    for _ in pairs(csv.achievements) do total = total + 1 end
  end
  return n .. "/" .. total .. " : " .. table.concat(t, " ")
end
function __parcours_vider()
  local ev = __parcours.ev
  __parcours.ev = {}
  return ev
end
function __parcours_etat()
  local f, b = "", ""
  if type(scr) == "table" and type(scr.ip) == "table" then
    f = tostring(scr.ip.file or "")
    b = tostring(scr.ip.block or "")
  end
  local g = (type(btn) == "table" and btn.name) and tostring(btn.name) or ""
  local est = (type(scr) == "table" and type(scr.est) == "table") and #scr.est or 0
  return f, b, g, est
end
function __parcours_boutons()
  local out = {}
  if type(btn) ~= "table" or not btn.name or type(btn[btn.name]) ~= "table" then return out end
  local n = btn.name
  local p = btn[n].p
  if type(p) ~= "table" then return out end
  for k, v in pairs(p) do
    if type(k) == "string" and type(v) == "table" and v.id then
      local ok, id = pcall(getBtnID, k)
      local dis = (type(btn[n].dis) == "table" and btn[n].dis[k]) and 1 or 0
      out[#out + 1] = { k, tostring(v.p1 or ""), tostring(ok and id or ""), dis, tostring(v.p2 or ""), tostring(v.exec or "") }
    end
  end
  return out
end
"#;

/// Un bloc de texte joué (crochet sur `tags.text`).
#[derive(Debug, Clone)]
pub struct EvTexte {
    pub fichier: String,
    pub bloc: String,
    pub exskip: bool,
    pub image: u64,
    /// Texte passé à `print` jusqu'au bloc suivant.
    pub imprime: String,
}

#[derive(Debug, Clone)]
pub struct Bouton {
    pub cle: String,
    pub action: String,
    pub couche: String,
    pub desactive: bool,
    pub p2: String,
    pub exec: String,
}

pub struct Pilote {
    pub m: Moteur,
    crochet: Function,
    vider: Function,
    etat_lua: Function,
    boutons_lua: Function,
    pub dt: f64,
    pub image: u64,
    pub textes: Vec<EvTexte>,
    /// Dernières lignes de trace (pour l'état complet d'un blocage).
    pub dernieres: VecDeque<String>,
    pub fichier_trace: Option<std::io::BufWriter<std::fs::File>>,
    pub scene: String,
    pub bloc: String,
    pub groupe: String,
    pub est: i64,
    /// Temps (ms de jeu) du dernier progrès : bloc de texte, changement de scène ou d'écran.
    pub dernier_progres: f64,
    clic_attente: u32,
    pub clics: u64,
    pub position_clic: (f64, f64),
    pub clic_apres: u32,
    /// Boutons dont le centre était couvert par une autre couche cliquable (voir `cliquer_bouton`).
    pub points_deplaces: Vec<String>,
    /// Fichiers demandés par la scène (couches, sons, vidéos) déjà contrôlés.
    controles: BTreeMap<String, bool>,
    /// Fichiers introuvables vus dans l'état de la scène : (chemin, première image, scène).
    pub fichiers_absents: Vec<(String, u64, String)>,
}

pub fn nouvelle_config(jeu: &Path, sauvegardes: &Path) -> Config {
    Config {
        achat: stella_hote::ticket::Achat::pour(jeu),
        dossier_jeu: jeu.to_path_buf(),
        dossier_sauvegarde: sauvegardes.to_path_buf(),
        plateforme: "windows".into(),
        section_ini: "WINDOWS".into(),
    }
}

fn texte(v: &Value) -> String {
    match v {
        Value::String(s) => String::from_utf8_lossy(&s.as_bytes()).into_owned(),
        Value::Integer(i) => i.to_string(),
        Value::Number(n) => n.to_string(),
        Value::Boolean(b) => b.to_string(),
        _ => String::new(),
    }
}

/// Mémoire résidente du processus (kio), lue par `ps` (macOS et Linux).
pub fn memoire_kio() -> u64 {
    let pid = std::process::id().to_string();
    std::process::Command::new("ps")
        .args(["-o", "rss=", "-p", &pid])
        .output()
        .ok()
        .and_then(|o| String::from_utf8_lossy(&o.stdout).trim().parse().ok())
        .unwrap_or(0)
}

impl Pilote {
    pub fn nouveau(jeu: &Path, sauvegardes: &Path, trace: Option<PathBuf>) -> Result<Pilote, String> {
        let m = Moteur::nouveau(nouvelle_config(jeu, sauvegardes))?;
        m.lua.load(CROCHETS).set_name("parcours").exec().map_err(|e| e.to_string())?;
        let g = m.lua.globals();
        let f = |n: &str| g.get::<Function>(n).map_err(|e| e.to_string());
        let (crochet, vider, etat_lua, boutons_lua) = (f("__parcours_crochet")?, f("__parcours_vider")?, f("__parcours_etat")?, f("__parcours_boutons")?);
        {
            let mut e = m.etat.borrow_mut();
            e.journal.garder = true;
            e.journal.bavard = false;
        }
        let fichier_trace = match trace {
            Some(p) => Some(std::io::BufWriter::new(std::fs::File::create(&p).map_err(|e| format!("{}: {e}", p.display()))?)),
            None => None,
        };
        let (l, h) = {
            let e = m.etat.borrow();
            (e.scene.largeur as f64, e.scene.hauteur as f64)
        };
        Ok(Pilote {
            m,
            crochet,
            vider,
            etat_lua,
            boutons_lua,
            dt: 1000.0 / 60.0,
            image: 0,
            textes: Vec::new(),
            dernieres: VecDeque::new(),
            fichier_trace,
            scene: String::new(),
            bloc: String::new(),
            groupe: String::new(),
            est: 0,
            dernier_progres: 0.0,
            clic_attente: 0,
            clics: 0,
            position_clic: (l / 2.0, h / 2.0),
            clic_apres: 3,
            points_deplaces: Vec::new(),
            controles: BTreeMap::new(),
            fichiers_absents: Vec::new(),
        })
    }

    pub fn temps(&self) -> f64 {
        self.m.etat.borrow().temps
    }

    pub fn statut(&self) -> i64 {
        self.m.etat.borrow().statut_script()
    }

    /// Une image : moteur, crochets, événements, contrôle des fichiers. Renvoie la sortie
    /// demandée par le jeu, s'il y en a une.
    pub fn pas(&mut self) -> Result<Option<Sortie>, String> {
        self.image += 1;
        self.m.image(self.dt).map_err(|e| format!("image {} : {e}", self.image))?;
        if let Err(e) = self.crochet.call::<()>(()) {
            return Err(format!("crochet Lua : {e}"));
        }
        // Blocs de texte joués (avant la trace : dans une image, `tags.text` précède le `print` de son bloc).
        let ev: Table = self.vider.call(()).map_err(|e| e.to_string())?;
        for x in ev.sequence_values::<Table>().flatten() {
            let fichier = texte(&x.get::<Value>(1).unwrap_or(Value::Nil));
            let bloc = texte(&x.get::<Value>(2).unwrap_or(Value::Nil));
            let exskip = texte(&x.get::<Value>(3).unwrap_or(Value::Nil)) == "1";
            self.textes.push(EvTexte { fichier, bloc, exskip, image: self.image, imprime: String::new() });
            self.dernier_progres = self.temps();
        }
        // Trace : lignes `print`, mémoire des dernières lignes.
        let lignes = std::mem::take(&mut self.m.etat.borrow_mut().journal.trace);
        for l in lignes {
            if let Some(i) = l.find("] print [") {
                let reste = &l[i + 9..];
                if let Some(j) = reste.find("] ")
                    && let Some(t) = self.textes.last_mut()
                {
                    t.imprime.push_str(&reste[j + 2..]);
                }
            }
            if let Some(f) = self.fichier_trace.as_mut() {
                use std::io::Write;
                let _ = writeln!(f, "{l}");
            }
            if self.dernieres.len() >= 40 {
                self.dernieres.pop_front();
            }
            self.dernieres.push_back(l);
        }
        // Scène, bloc, écran.
        let (f, b, g, est): (Value, Value, Value, Value) = self.etat_lua.call(()).map_err(|e| e.to_string())?;
        let (f, b, g) = (texte(&f), texte(&b), texte(&g));
        let est = texte(&est).parse().unwrap_or(0);
        if f != self.scene || g != self.groupe {
            self.dernier_progres = self.temps();
        }
        self.scene = f;
        self.bloc = b;
        self.groupe = g;
        self.est = est;
        self.controler_fichiers();
        Ok(self.m.sortie())
    }

    /// Fichiers des couches, sons et vidéos de la scène : présents dans le jeu ?
    fn controler_fichiers(&mut self) {
        let e = self.m.etat.borrow();
        let mut a_voir: Vec<String> = Vec::new();
        for c in e.scene.couches.values() {
            if let Some(f) = &c.fichier
                && !self.controles.contains_key(f)
            {
                a_voir.push(f.clone());
            }
        }
        for s in e.scene.sons.values() {
            if !self.controles.contains_key(&s.fichier) {
                a_voir.push(s.fichier.clone());
            }
        }
        for v in e.scene.videos.values().chain(e.scene.video.iter()) {
            if !self.controles.contains_key(&v.fichier) {
                a_voir.push(v.fichier.clone());
            }
        }
        let mut resultats = Vec::new();
        for f in a_voir {
            // Une image introuvable est rangée vide par le moteur (natives::image).
            let ok = !f.is_empty() && e.vfs.existe(&f);
            resultats.push((f, ok));
        }
        drop(e);
        for (f, ok) in resultats {
            if !ok && !self.controles.contains_key(&f) {
                let nom = if f.is_empty() { "<image introuvable : nom vide>".to_string() } else { f.clone() };
                self.fichiers_absents.push((nom, self.image, self.scene.clone()));
            }
            self.controles.insert(f, ok);
        }
    }

    /// Clic gauche simulé à une position.
    pub fn cliquer(&mut self, x: f64, y: f64) {
        self.m.cliquer(x, y);
        self.clics += 1;
    }

    /// Le jeu attend un clic (`[@]`, statut 1) : clique après `clic_apres` images.
    pub fn avancer_texte(&mut self) -> bool {
        if self.statut() == 1 {
            self.clic_attente += 1;
            if self.clic_attente > self.clic_apres {
                self.clic_attente = 0;
                let (x, y) = self.position_clic;
                self.cliquer(x, y);
                return true;
            }
        } else {
            self.clic_attente = 0;
        }
        false
    }

    pub fn boutons(&self) -> Vec<Bouton> {
        let t: Table = match self.boutons_lua.call(()) {
            Ok(t) => t,
            Err(_) => return Vec::new(),
        };
        let mut v: Vec<Bouton> = t
            .sequence_values::<Table>()
            .flatten()
            .map(|x| Bouton {
                cle: texte(&x.get::<Value>(1).unwrap_or(Value::Nil)),
                action: texte(&x.get::<Value>(2).unwrap_or(Value::Nil)),
                couche: texte(&x.get::<Value>(3).unwrap_or(Value::Nil)),
                desactive: texte(&x.get::<Value>(4).unwrap_or(Value::Nil)) == "1",
                p2: texte(&x.get::<Value>(5).unwrap_or(Value::Nil)),
                exec: texte(&x.get::<Value>(6).unwrap_or(Value::Nil)),
            })
            .collect();
        v.sort_by(|a, b| a.couche.cmp(&b.couche));
        v
    }

    /// Rectangle cliquable d'un bouton (couche du bouton ou une de ses filles).
    pub fn rectangle_bouton(&self, b: &Bouton) -> Option<[f64; 4]> {
        let base = b.couche.trim_end_matches('.');
        self.m
            .couches_cliquables()
            .into_iter()
            .find(|(id, _, _)| id == base || id.starts_with(&format!("{base}.")))
            .map(|(_, r, _)| r)
    }

    /// Une couche dont l'identifiant est `id` ou commence par `id.` existe-t-elle ?
    pub fn couche_existe(&self, id: &str) -> bool {
        let e = self.m.etat.borrow();
        let pre = format!("{id}.");
        e.scene.couches.keys().any(|k| k == id || k.starts_with(&pre))
    }

    /// Zone cliquable du bouton de clé `cle` de l'écran courant, s'il y en a une.
    pub fn rectangle_bouton_nomme(&self, cle: &str) -> Option<[f64; 4]> {
        let b = self.boutons().into_iter().find(|b| b.cle == cle)?;
        self.rectangle_bouton(&b)
    }

    /// Clique le bouton de l'écran courant dont la clé ou l'action vaut `nom`.
    pub fn cliquer_bouton(&mut self, nom: &str) -> Result<Bouton, String> {
        let bs = self.boutons();
        let b = bs
            .iter()
            .find(|b| b.cle == nom || b.action == nom)
            .cloned()
            .ok_or_else(|| format!("bouton {nom} absent de l'écran {} ({})", self.groupe, bs.iter().map(|b| b.cle.as_str()).collect::<Vec<_>>().join(" ")))?;
        let [x, y, w, h] = self.rectangle_bouton(&b).ok_or_else(|| {
            let ids: Vec<String> = self.m.couches_cliquables().into_iter().map(|(id, _, _)| id).collect();
            format!("bouton {nom} ({}) sans zone cliquable ; couches cliquables : {}", b.couche, ids.join(" "))
        })?;
        // Point visé : le centre si le test d'atteinte du moteur (alpha, seuil, découpe) y
        // retient bien ce bouton, sinon le point le plus proche du centre qui le retient ;
        // le décalage est noté dans `points_deplaces`.
        let base = b.couche.trim_end_matches('.').to_string();
        let a_lui = |id: Option<String>| id.is_some_and(|id| id == base || id.starts_with(&format!("{base}.")));
        let (cx, cy) = (x + w / 2.0, y + h / 2.0);
        let mut point = (cx, cy);
        if !a_lui(self.m.couche_au_point(cx, cy)) {
            let mut meilleur: Option<(f64, f64, f64)> = None;
            for i in 1..24 {
                for j in 1..24 {
                    let (px, py) = (x + w * i as f64 / 24.0, y + h * j as f64 / 24.0);
                    let d = (px - cx).powi(2) + (py - cy).powi(2);
                    if meilleur.is_none_or(|(_, _, m)| d < m) && a_lui(self.m.couche_au_point(px, py)) {
                        meilleur = Some((px, py, d));
                    }
                }
            }
            match meilleur {
                Some((px, py, _)) => point = (px, py),
                None => return Err(format!("bouton {nom} ({base}) : aucun point de son rectangle ne l'atteint")),
            }
            self.points_deplaces.push(format!("{} ({}) : centre ({cx:.0},{cy:.0}) non retenu, clic en ({:.0},{:.0})", b.cle, base, point.0, point.1));
        }
        self.cliquer(point.0, point.1);
        Ok(b)
    }

    /// Touche (code Windows) : 2 bouton droit, 13 Entrée, 27 Échap.
    pub fn touche(&mut self, k: i64) {
        self.m.appuyer(k);
    }

    pub fn lua(&self, code: &str) -> Result<(), String> {
        self.m.lua.load(code).set_name("parcours").exec().map_err(|e| e.to_string())
    }

    pub fn evaluer(&self, expr: &str) -> String {
        self.m.evaluer(expr)
    }

    /// Manques du journal : (catégorie, nom) -> (nombre, première circonstance).
    pub fn manques(&self) -> BTreeMap<(String, String), (u64, String)> {
        self.m.etat.borrow().journal.manques.iter().map(|(k, (c, n))| (k.clone(), (*n, c.clone()))).collect()
    }

    /// État complet, pour un blocage.
    pub fn etat_complet(&self) -> String {
        let e = self.m.etat.borrow();
        let mut o = String::new();
        o.push_str(&format!("image {}, {:.0} ms de jeu, statut {}, attente {:?}\n", self.image, e.temps, e.statut_script(), e.attente));
        o.push_str(&format!("scène {:?}, bloc {:?}, écran {:?}, estag {}, lieu {}\n", self.scene, self.bloc, self.groupe, self.est, e.lieu));
        o.push_str("pile :\n");
        for c in &e.pile {
            let ins = c.pc.checked_sub(1).and_then(|i| c.script.instructions.get(i)).map(|i| format!("{i:?}")).unwrap_or_default();
            o.push_str(&format!("  {}@{} (dernière : {})\n", c.fichier, c.pc, ins.chars().take(160).collect::<String>()));
        }
        o.push_str(&format!("file : {:?}\n", e.file.iter().map(|b| format!("{} {:?}", b.nom, b.params)).collect::<Vec<_>>()));
        o.push_str(&format!(
            "transition {}, vidéo plein écran {}, sons {:?}, tweens {}\n",
            e.scene.transition.is_some(),
            e.scene.video.as_ref().map(|v| v.fichier.clone()).unwrap_or_default(),
            e.scene.sons.keys().collect::<Vec<_>>(),
            e.scene.tweens.len()
        ));
        o.push_str("dernières lignes de trace :\n");
        for l in &self.dernieres {
            o.push_str("  ");
            o.push_str(l);
            o.push('\n');
        }
        o
    }

    /// Mesures de mémoire et de taille de l'état.
    pub fn mesures(&self) -> serde_json::Value {
        let e = self.m.etat.borrow();
        let lua_kio = self.m.lua.used_memory() / 1024;
        serde_json::json!({
            "rss_kio": memoire_kio(),
            "lua_kio": lua_kio,
            "couches": e.scene.couches.len(),
            "tweens": e.scene.tweens.len(),
            "sons": e.scene.sons.len(),
            "videos": e.scene.videos.len(),
            "messages": e.scene.messages.len(),
            "scripts": e.scripts.len(),
            "pile": e.pile.len(),
            "file": e.file.len(),
        })
    }
}
