//! État de scène du moteur Artemis réécrit, sans rien d'affichage : arbre de couches et
//! leurs propriétés, animations, transition en cours, couches de message, sons et vidéo
//! demandés. Le rendu (wgpu) lit cet état ; l'hôte des scripts le modifie par les
//! balises natives. Tout l'état se sérialise (JSON) pour les sauvegardes et les journaux.

pub mod anime;
pub mod couche;
pub mod tween;

pub use anime::Anime;
pub use couche::{Couche, comparer_ids};
pub use tween::Tween;

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// Transition d'écran (`trans`) : de l'image figée au début vers l'arbre courant.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Transition {
    /// 0 immédiate, 1 fondu, 2 fondu par image de règle.
    pub genre: u8,
    pub duree: f64,
    pub regle: Option<String>,
    pub vague: f64,
    pub ecoule: f64,
    /// Arbre affiché au début de la transition.
    pub avant: BTreeMap<String, Couche>,
    /// Couches de `avant` supprimées ou recréées, et leurs vidéos, qui vont au bout du fondu.
    #[serde(default)]
    pub sortantes: Sortantes,
}

/// Couches encore à l'écran mais déjà supprimées ou recréées par le script.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Sortantes {
    pub couches: BTreeSet<String>,
    pub videos: BTreeMap<String, Video>,
}

/// Effet d'apparition ou de disparition des caractères (`scetween`).
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct EffetTexte {
    pub param: String,
    /// Écart de départ (la valeur part de `valeur + diff`).
    pub diff: f64,
    pub duree: f64,
    /// Décalage entre deux caractères successifs (ms).
    pub delai: f64,
    pub courbe: String,
}

/// Un caractère placé dans une couche de message.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Glyphe {
    pub c: char,
    /// Abscisse dans la ligne (sans l'alignement), en pixels.
    pub x: f32,
    /// Avance du caractère (pixels), pour la largeur de ligne.
    pub avance: f32,
    pub ligne: u32,
    /// Indice du style dans `Message::styles`.
    pub style: usize,
    /// Instant (temps de scène) où son apparition commence.
    pub debut: f64,
}

/// Couche de message : caractères écrits depuis le dernier effacement (`rp`) et réglages.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Message {
    /// Texte brut reçu (journal).
    pub texte: String,
    /// Réglages de police en vigueur (`font`), bruts.
    pub police: BTreeMap<String, String>,
    /// Réglages empilés par `font` (repris par `/font`).
    pub pile: Vec<BTreeMap<String, String>>,
    /// Styles des caractères écrits.
    pub styles: Vec<BTreeMap<String, String>>,
    pub glyphes: Vec<Glyphe>,
    /// Curseur : abscisse et ligne.
    pub x: f32,
    pub ligne: u32,
    /// Instant où le prochain caractère pourra commencer à apparaître.
    pub prochain: f64,
    /// Effets par type (`in`, `out`, `show`, `hide`).
    pub effets: BTreeMap<String, Vec<EffetTexte>>,
    /// Caractères des mots qu'on ne coupe pas (`wordparts`).
    pub mots: String,
    /// Icône d'attente qui suit le texte (`glyph layer homing left top`).
    pub icone: Option<(String, f32, f32)>,
    /// Propriétés de la couche de texte quand `lydel` l'a supprimée : `chgmsg` les lui rend en
    /// la recréant. Constaté sur l'historique (`ui/backlog.lua`) : `lyprop alpha=0`, `lydel`,
    /// puis écriture ; la couche « active » reste cachée dans l'original.
    #[serde(default)]
    pub proprietes_couche: BTreeMap<String, String>,
    /// `indent` : paires ouvrant/fermant (`pair`, vide = coupé) et retrait en cours (px),
    /// pris par les lignes coupées automatiquement jusqu'au caractère fermant.
    #[serde(default)]
    pub retrait_paires: String,
    #[serde(default)]
    pub retrait: f32,
}

impl Message {
    /// Fin de l'apparition du dernier caractère.
    pub fn fin(&self) -> f64 {
        let d = self.effets.get("in").map(|v| v.iter().map(|e| e.duree).fold(0.0, f64::max)).unwrap_or(0.0);
        self.glyphes.iter().map(|g| g.debut + d).fold(f64::MIN, f64::max)
    }

    /// Termine tout de suite l'apparition des caractères (clic pendant l'écriture).
    pub fn completer(&mut self, temps: f64) {
        let d = self.effets.get("in").map(|v| v.iter().map(|e| e.duree).fold(0.0, f64::max)).unwrap_or(0.0);
        for g in &mut self.glyphes {
            if g.debut + d > temps {
                g.debut = temps - d;
            }
        }
        self.prochain = temps;
    }
}

/// Son demandé (`splay`…), par piste.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Son {
    pub fichier: String,
    pub boucle: bool,
    /// Gain 0..1000 comme dans les balises, s'il est donné.
    pub gain: Option<f64>,
    pub debut: f64,
    /// Fondu demandé : (gain visé, durée, début).
    pub fondu: Option<(f64, f64, f64)>,
    /// Durée connue (ms), si le lecteur l'a mesurée ; sinon la fin n'est pas signalée.
    pub duree: Option<f64>,
    /// Durée du fondu d'entrée (`time` de `splay`, `seplay`, `sxfade`), ms.
    #[serde(default)]
    pub entree: f64,
    /// Panoramique demandé -1000..1000 : (visé, durée, début).
    #[serde(default)]
    pub pan: Option<(f64, f64, f64)>,
    /// Fondu de sortie suivi de l'arrêt (`sstop`, `sestop` avec `time`, ancienne musique
    /// d'un `sxfade`) : (durée, début). La piste disparaît à la fin du fondu.
    #[serde(default)]
    pub sortie: Option<(f64, f64)>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Video {
    pub fichier: String,
    pub couche: Option<String>,
    pub boucle: bool,
    pub passable: bool,
    pub debut: f64,
    pub duree: Option<f64>,
    /// Vidéo de couche arrivée au bout (sa dernière image reste affichée).
    #[serde(default)]
    pub finie: bool,
}

/// Ce que la scène signale à l'hôte en avançant.
#[derive(Debug, Clone, PartialEq)]
pub enum Evenement {
    /// Fin d'un tween muni d'une balise de fin.
    FinTween { couche: String, fin: Vec<(String, String)> },
    FinTransition,
    FinSon(String),
    FinVideo(String),
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Scene {
    pub largeur: u32,
    pub hauteur: u32,
    /// Temps de la scène, en millisecondes.
    pub temps: f64,
    pub couches: BTreeMap<String, Couche>,
    pub tweens: Vec<Tween>,
    /// Suite de tweens en cours de déclaration (`tweenset`…`/tweenset`).
    pub suite_ouverte: Option<(u64, usize)>,
    pub prochaine_suite: u64,
    pub transition: Option<Transition>,
    /// Arbre affiché : couches et images du dernier `flip` ou de la dernière transition, avec les
    /// propriétés de la dernière image montrée (`suivre_affichage`).
    pub valide: BTreeMap<String, Couche>,
    /// Couches de `valide` supprimées ou recréées depuis : elles gardent leurs propriétés à
    /// l'écran jusqu'à la validation (l'ancien nœud n'est plus celui que les balises modifient).
    #[serde(default)]
    pub sortantes: Sortantes,
    pub messages: BTreeMap<String, Message>,
    pub message_courant: Option<String>,
    pub sons: BTreeMap<String, Son>,
    /// Vidéo plein écran (`video` sans `id`).
    pub video: Option<Video>,
    /// Vidéos qui servent d'image à une couche, par identifiant de couche.
    pub videos: BTreeMap<String, Video>,
    /// Animations image par image, par identifiant de couche.
    pub animes: BTreeMap<String, Anime>,
    /// Shaders chargés par `[lyshader id file]` : nom → fichier.
    #[serde(default)]
    pub shaders: BTreeMap<String, String>,
    /// Nombre de `flip` et de transitions, pour que le rendu sache quand rafraîchir.
    pub version: u64,
}

fn texte_nombre(v: f64) -> String {
    if v.fract() == 0.0 && v.abs() < 1e15 { format!("{}", v as i64) } else { format!("{v}") }
}

impl Scene {
    pub fn nouvelle(largeur: u32, hauteur: u32) -> Scene {
        Scene { largeur, hauteur, ..Default::default() }
    }

    /// La couche `id` va être supprimée ou recréée : si elle est à l'écran, l'ancienne y reste,
    /// vidéo comprise, jusqu'à la validation.
    fn detacher(&mut self, id: &str) {
        let video = self.videos.remove(id);
        if self.valide.contains_key(id)
            && self.sortantes.couches.insert(id.to_string())
            && let Some(v) = video
        {
            self.sortantes.videos.insert(id.to_string(), v);
        }
    }

    /// Crée ou remplace une couche (`lyc`). Les parents manquants sont créés vides.
    pub fn creer_couche(&mut self, id: &str, fichier: Option<String>, proprietes: &[(String, String)]) {
        let mut p = couche::parent(id);
        while let Some(pa) = p {
            self.couches.entry(pa.to_string()).or_insert_with(|| Couche { implicite: true, ..Default::default() });
            p = couche::parent(pa);
        }
        // Les enfants d'une couche recréée restent ; seule la couche elle-même change.
        // La nouvelle n'a pas la vidéo de l'ancienne.
        if self.couches.contains_key(id) {
            self.detacher(id);
        }
        let mut c = Couche { fichier, ..Default::default() };
        for (k, v) in proprietes {
            c.proprietes.insert(k.clone(), v.clone());
        }
        self.couches.insert(id.to_string(), c);
    }

    pub fn existe(&self, id: &str) -> bool {
        self.couches.contains_key(id)
    }

    /// Modifie des propriétés (`lyprop`). Renvoie faux si la couche n'existe pas.
    pub fn modifier(&mut self, id: &str, proprietes: &[(String, String)]) -> bool {
        match self.couches.get_mut(id) {
            Some(c) => {
                for (k, v) in proprietes {
                    c.proprietes.insert(k.clone(), v.clone());
                }
                true
            }
            None => false,
        }
    }

    /// Supprime une couche et ses descendants (`lydel`), avec leurs tweens.
    pub fn supprimer(&mut self, id: &str) -> usize {
        let a: Vec<String> = self.couches.keys().filter(|k| couche::est_dans(k, id)).cloned().collect();
        for k in &a {
            self.detacher(k);
            if let Some(c) = self.couches.remove(k)
                && let Some(m) = self.messages.get_mut(k)
            {
                m.proprietes_couche = c.proprietes;
            }
        }
        self.tweens.retain(|t| !couche::est_dans(&t.couche, id));
        self.videos.retain(|k, _| !couche::est_dans(k, id));
        self.animes.retain(|k, _| !couche::est_dans(k, id));
        a.len()
    }

    /// Couches dans l'ordre d'affichage (parent avant enfants).
    pub fn ordre(&self) -> Vec<&String> {
        let mut v: Vec<&String> = self.couches.keys().collect();
        v.sort_by(|a, b| comparer_ids(a, b));
        v
    }

    pub fn ajouter_tween(&mut self, mut t: Tween) {
        if let Some((sid, rang)) = self.suite_ouverte.as_mut() {
            t.suite = Some((*sid, *rang));
            *rang += 1;
        }
        // Un tween remplace celui en cours sur la même propriété de la même couche (hors suite
        // en cours de déclaration) : sinon le plus long des deux la reprend quand l'autre finit.
        let suite = t.suite.map(|(s, _)| s);
        self.tweens.retain(|a| {
            a.couche != t.couche || a.propriete != t.propriete || (suite.is_some() && a.suite.map(|(s, _)| s) == suite)
        });
        // Valeur de départ posée tout de suite, délai compris.
        if let Some(c) = self.couches.get_mut(&t.couche)
            && t.suite.map(|(_, r)| r == 0).unwrap_or(true)
        {
            c.proprietes.insert(t.propriete.clone(), texte_nombre(t.de));
        }
        self.tweens.push(t);
    }

    pub fn ouvrir_suite(&mut self) {
        self.suite_ouverte = Some((self.prochaine_suite, 0));
        self.prochaine_suite += 1;
    }

    pub fn fermer_suite(&mut self) {
        self.suite_ouverte = None;
    }

    /// Retire les tweens d'une couche sans les finir.
    pub fn retirer_tweens(&mut self, id: &str, propriete: Option<&str>) {
        self.tweens.retain(|t| !(t.couche == id && propriete.map(|p| p == t.propriete).unwrap_or(true)));
    }

    /// `lytweendel` : chaque tween de la couche va à sa valeur finale, se termine, et sa
    /// fin s'exécute (suppression de la couche, rappel). Relu dans l'exécutable (Rev.3137).
    pub fn finir_tweens(&mut self, id: &str, propriete: Option<&str>) -> Vec<Evenement> {
        let (finis, restants): (Vec<Tween>, Vec<Tween>) = std::mem::take(&mut self.tweens)
            .into_iter()
            .partition(|t| t.couche == id && propriete.map(|p| p == t.propriete).unwrap_or(true));
        self.tweens = restants;
        let mut ev = Vec::new();
        for t in finis {
            if let Some(c) = self.couches.get_mut(&t.couche) {
                c.proprietes.insert(t.propriete.clone(), texte_nombre(t.valeur_finale()));
            }
            if t.supprimer {
                self.supprimer(&t.couche);
            }
            if let Some(f) = t.fin {
                ev.push(Evenement::FinTween { couche: t.couche, fin: f });
            }
        }
        ev
    }

    /// Des tweens finis restent-ils à attendre (hors boucles infinies) ?
    pub fn tweens_actifs(&self) -> bool {
        self.tweens.iter().any(|t| t.boucle >= 0)
    }

    /// Arbre affiché : chaque couche a deux jeux d'enfants (affiché, en préparation)
    /// validés par `flip` ou `trans` (exécutable, Rev.3137). Les ajouts, suppressions et
    /// changements d'image attendent donc la validation ; les propriétés d'une couche
    /// affichée sont prises telles quelles (hypothèse : non prouvé, voir la spécification).
    pub fn affichage(&self) -> BTreeMap<String, Couche> {
        self.valide
            .iter()
            .map(|(id, v)| {
                let c = match self.couches.get(id).filter(|_| !self.sortantes.couches.contains(id)) {
                    Some(c) => Couche { fichier: v.fichier.clone(), implicite: v.implicite, proprietes: c.proprietes.clone() },
                    None => v.clone(),
                };
                (id.clone(), c)
            })
            .collect()
    }

    /// Retient ce qui est à l'écran : les propriétés des couches affichées (tweens compris).
    /// L'image sortante d'une transition et une couche supprimée avant le `flip` restent ainsi
    /// où elles étaient, au lieu de revenir à leur place du dernier `flip`.
    fn suivre_affichage(&mut self) {
        for (id, v) in &mut self.valide {
            if let Some(c) = self.couches.get(id)
                && !self.sortantes.couches.contains(id)
                && c.proprietes != v.proprietes
            {
                v.proprietes = c.proprietes.clone();
            }
        }
    }

    pub fn flip(&mut self) {
        self.valide = self.couches.clone();
        self.sortantes = Sortantes::default();
        self.version += 1;
    }

    pub fn commencer_transition(&mut self, genre: u8, duree: f64, regle: Option<String>, vague: f64) {
        let avant = std::mem::take(&mut self.valide);
        if genre == 0 || duree <= 0.0 {
            self.transition = None;
            self.flip();
            return;
        }
        self.transition = Some(Transition { genre, duree, regle, vague, ecoule: 0.0, avant, sortantes: std::mem::take(&mut self.sortantes) });
        self.valide = self.couches.clone();
        self.version += 1;
    }

    /// Termine la transition en cours (clic qui la passe).
    pub fn finir_transition(&mut self) -> bool {
        self.transition.take().is_some()
    }

    /// Avance le temps de `dt` millisecondes.
    pub fn avancer(&mut self, dt: f64) -> Vec<Evenement> {
        let mut ev = Vec::new();
        let temps0 = self.temps;
        self.temps += dt;
        // Rang actif de chaque suite : le plus petit rang non fini.
        let mut actifs: BTreeMap<u64, usize> = BTreeMap::new();
        for t in &self.tweens {
            if let Some((s, r)) = t.suite {
                let e = actifs.entry(s).or_insert(r);
                *e = (*e).min(r);
            }
        }
        let mut fini = Vec::new();
        for (i, t) in self.tweens.iter_mut().enumerate() {
            if let Some((s, r)) = t.suite
                && actifs.get(&s) != Some(&r)
            {
                continue;
            }
            t.ecoule += dt;
            if let Some(v) = t.valeur()
                && let Some(c) = self.couches.get_mut(&t.couche)
            {
                c.proprietes.insert(t.propriete.clone(), texte_nombre(v));
            }
            if t.fini() {
                fini.push(i);
            }
        }
        // Avant les suppressions de fin (`delete`) : la couche reste à sa valeur finale à l'écran.
        self.suivre_affichage();
        for &i in fini.iter().rev() {
            let t = self.tweens.remove(i);
            if t.supprimer {
                self.supprimer(&t.couche);
            }
            if let Some(f) = t.fin {
                ev.push(Evenement::FinTween { couche: t.couche, fin: f });
            }
        }
        let temps = self.temps;
        for (id, a) in &mut self.animes {
            a.avancer(temps);
            if let (Some(im), Some(c)) = (a.image(), self.couches.get_mut(id)) {
                if let Some(f) = &im.fichier {
                    c.fichier = Some(f.clone());
                }
                c.proprietes.insert("clip".into(), im.clip.clone());
            }
        }
        let finies: Vec<String> = self
            .videos
            .iter()
            .filter(|(_, v)| !v.boucle && !v.finie && v.duree.map(|d| temps0 + dt - v.debut >= d).unwrap_or(false))
            .map(|(k, _)| k.clone())
            .collect();
        for k in finies {
            if let Some(v) = self.videos.get_mut(&k) {
                v.finie = true;
            }
            ev.push(Evenement::FinVideo(k));
        }
        if let Some(tr) = self.transition.as_mut() {
            tr.ecoule += dt;
            if tr.ecoule >= tr.duree {
                self.transition = None;
                ev.push(Evenement::FinTransition);
            }
        }
        let temps = self.temps;
        let finis: Vec<String> = self
            .sons
            .iter()
            .filter(|(_, s)| !s.boucle && s.duree.map(|d| temps - s.debut >= d).unwrap_or(false))
            .map(|(k, _)| k.clone())
            .collect();
        for k in finis {
            self.sons.remove(&k);
            ev.push(Evenement::FinSon(k));
        }
        // Fondus de sortie terminés : arrêt sans événement de fin.
        self.sons.retain(|_, s| s.sortie.map(|(d, t0)| temps - t0 < d).unwrap_or(true));
        if let Some(v) = &self.video
            && !v.boucle
            && v.duree.map(|d| temps - v.debut >= d).unwrap_or(false)
        {
            let f = v.fichier.clone();
            self.video = None;
            ev.push(Evenement::FinVideo(f));
        }
        ev
    }

    /// Ajoute du texte à la couche de message courante.
    pub fn imprimer(&mut self, texte: &str) {
        let id = self.message_courant.clone().unwrap_or_default();
        self.messages.entry(id).or_default().texte.push_str(texte);
    }

    pub fn vers_json(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }

    pub fn depuis_json(t: &str) -> Option<Scene> {
        serde_json::from_str(t).ok()
    }
}

#[cfg(test)]
mod essais {
    use super::*;

    fn p(v: &[(&str, &str)]) -> Vec<(String, String)> {
        v.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect()
    }

    #[test]
    fn couches_et_suite() {
        let mut s = Scene::nouvelle(1920, 1080);
        s.creer_couche("1.80.mw", Some("a.png".into()), &p(&[("left", "10")]));
        assert!(s.existe("1") && s.existe("1.80") && s.couches["1"].implicite);
        s.ouvrir_suite();
        for (de, vers) in [(0.0, 100.0), (100.0, 0.0)] {
            s.ajouter_tween(Tween {
                couche: "1.80.mw".into(),
                propriete: "left".into(),
                de,
                vers,
                duree: 100.0,
                delai: 0.0,
                courbe: "none".into(),
                boucle: 0,
                yoyo: false,
                supprimer: false,
                fin: None,
                ecoule: 0.0,
                suite: None,
                pause: 0.0,
            });
        }
        s.fermer_suite();
        s.avancer(50.0);
        assert_eq!(s.couches["1.80.mw"].proprietes["left"], "50");
        s.avancer(50.0);
        s.avancer(50.0);
        assert_eq!(s.couches["1.80.mw"].proprietes["left"], "50");
        s.avancer(60.0);
        assert!(!s.tweens_actifs());
        assert_eq!(s.couches["1.80.mw"].proprietes["left"], "0");
        assert_eq!(s.supprimer("1.80"), 2);
        let j = s.vers_json();
        assert_eq!(Scene::depuis_json(&j).unwrap().couches.len(), 1);
    }

    #[test]
    fn transition() {
        let mut s = Scene::nouvelle(10, 10);
        s.creer_couche("1", None, &[]);
        s.commencer_transition(1, 100.0, None, 0.0);
        assert!(s.transition.is_some());
        let ev = s.avancer(120.0);
        assert_eq!(ev, vec![Evenement::FinTransition]);
    }

    fn zoom(de: f64, vers: f64, supprimer: bool) -> Tween {
        Tween {
            couche: "1".into(),
            propriete: "left".into(),
            de,
            vers,
            duree: 100.0,
            delai: 0.0,
            courbe: "none".into(),
            boucle: 0,
            yoyo: false,
            supprimer,
            fin: None,
            ecoule: 0.0,
            suite: None,
            pause: 0.0,
        }
    }

    /// L'image sortante d'un fondu revenait à sa position de
    /// départ. Elle reste à la dernière position montrée, couche gardée, recréée ou supprimée.
    #[test]
    fn fondu_garde_la_position() {
        for cas in 0..3 {
            let mut s = Scene::nouvelle(10, 10);
            s.creer_couche("1", Some("a.png".into()), &p(&[("left", "0")]));
            s.flip();
            s.ajouter_tween(zoom(0.0, 50.0, false));
            s.avancer(60.0);
            assert_eq!(s.affichage()["1"].proprietes["left"], "30");
            match cas {
                1 => s.creer_couche("1", Some("b.png".into()), &p(&[("left", "7")])),
                2 => assert_eq!(s.supprimer("1"), 1),
                _ => {}
            }
            assert_eq!(s.affichage()["1"].proprietes["left"], "30", "cas {cas}, avant la validation");
            assert_eq!(s.affichage()["1"].fichier.as_deref(), Some("a.png"));
            s.commencer_transition(1, 100.0, None, 0.0);
            assert_eq!(s.transition.as_ref().unwrap().avant["1"].proprietes["left"], "30", "cas {cas}");
        }
    }

    #[test]
    fn tween_remplace() {
        let mut s = Scene::nouvelle(10, 10);
        s.creer_couche("1", None, &[]);
        s.ajouter_tween(Tween { duree: 500.0, ..zoom(0.0, 50.0, false) });
        s.avancer(100.0);
        s.ajouter_tween(zoom(10.0, 20.0, false));
        s.avancer(120.0);
        assert!(s.tweens.is_empty());
        assert_eq!(s.couches["1"].proprietes["left"], "20");
    }

    /// La brume (vidéo de couche) d'une image qui sort s'estompe avec elle.
    #[test]
    fn video_sortante_gardee_pendant_le_fondu() {
        let video = |f: &str, debut: f64| Video {
            fichier: f.into(),
            couche: Some("1".into()),
            boucle: true,
            passable: true,
            debut,
            duree: None,
            finie: false,
        };
        let mut s = Scene::nouvelle(10, 10);
        s.creer_couche("1", None, &[]);
        s.videos.insert("1".into(), video("brume.ogv", 0.0));
        s.flip();
        s.supprimer("1");
        s.creer_couche("1", None, &[]);
        s.videos.insert("1".into(), video("neige.ogv", 5.0));
        assert_eq!(s.sortantes.videos["1"].fichier, "brume.ogv");
        s.commencer_transition(1, 100.0, None, 0.0);
        assert!(s.sortantes.couches.is_empty() && s.sortantes.videos.is_empty());
        assert_eq!(s.transition.as_ref().unwrap().sortantes.videos["1"].fichier, "brume.ogv");
        assert_eq!(s.videos["1"].fichier, "neige.ogv");
        s.avancer(120.0);
        assert!(s.transition.is_none());
    }

    /// Tween à `delete` : jusqu'au `flip`, la couche supprimée reste à sa valeur finale.
    #[test]
    fn couche_supprimee_en_fin_de_tween() {
        let mut s = Scene::nouvelle(10, 10);
        s.creer_couche("1", None, &p(&[("left", "0")]));
        s.flip();
        s.ajouter_tween(zoom(0.0, 50.0, true));
        s.avancer(120.0);
        assert!(!s.existe("1"));
        assert_eq!(s.affichage()["1"].proprietes["left"], "50");
        s.flip();
        assert!(s.affichage().is_empty());
    }

    /// Point 6 de la relecture : `lytweendel` pose la valeur finale et exécute la fin.
    #[test]
    fn lytweendel_finit() {
        let mut s = Scene::nouvelle(1920, 1080);
        s.creer_couche("5", None, &[]);
        s.ajouter_tween(Tween {
            couche: "5".into(),
            propriete: "alpha".into(),
            de: 0.0,
            vers: 200.0,
            duree: 1000.0,
            delai: 0.0,
            courbe: "none".into(),
            boucle: 0,
            yoyo: false,
            supprimer: false,
            fin: Some(p(&[("handler", "calllua"), ("function", "f")])),
            ecoule: 0.0,
            suite: None,
            pause: 0.0,
        });
        s.avancer(100.0);
        let ev = s.finir_tweens("5", None);
        assert_eq!(s.couches["5"].proprietes["alpha"], "200");
        assert!(s.tweens.is_empty());
        assert!(matches!(&ev[..], [Evenement::FinTween { .. }]));
    }
}
