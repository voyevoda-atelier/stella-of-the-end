//! Mélangeur : voix nommées (une par piste de l'état de scène), gains, fondus, panoramique,
//! boucles sans coupure, rééchantillonnage vers la fréquence de sortie. Il rend du PCM
//! stéréo flottant ; la sortie SDL3 ou le rendu hors ligne le consomment. Rien ici n'ouvre
//! de périphérique.
//!
//! Le temps du mélangeur est celui des trames qu'il a rendues : un fondu de 500 ms dure
//! exactement `0,5 × fréquence` trames, quelle que soit la sortie.

use crate::courbe;
use crate::decodage::{Flux, Pcm};
use crate::entree::EntreeAudio;
use std::collections::BTreeMap;

/// Fréquence de sortie par défaut (celle des fichiers du jeu).
pub const FREQUENCE: u32 = 48_000;

/// Trames traitées d'un coup : les gains varient linéairement à l'intérieur d'un bloc.
const BLOC: usize = 64;

// ------------------------------------------------------------------------------ sources

/// Un fichier décodé : en mémoire, ou au fil de la lecture.
pub enum Morceau {
    Memoire { pcm: Pcm, pos: u64 },
    Flux(Box<Flux>),
    /// PCM poussé de l'extérieur (son d'une vidéo).
    Externe(EntreeAudio),
}

impl Morceau {
    pub fn canaux(&self) -> usize {
        match self {
            Morceau::Memoire { pcm, .. } => pcm.canaux,
            Morceau::Flux(f) => f.canaux,
            Morceau::Externe(e) => e.canaux,
        }
    }

    /// Longueur totale en trames.
    pub fn longueur(&self) -> Result<u64, String> {
        match self {
            Morceau::Memoire { pcm, .. } => Ok(pcm.trames()),
            Morceau::Flux(f) => f.longueur(),
            Morceau::Externe(_) => Ok(0),
        }
    }

    pub fn frequence(&self) -> u32 {
        match self {
            Morceau::Memoire { pcm, .. } => pcm.frequence,
            Morceau::Flux(f) => f.frequence,
            Morceau::Externe(e) => e.frequence,
        }
    }

    /// Ajoute au plus `n` trames (canaux d'origine) à `sortie`.
    fn lire(&mut self, sortie: &mut Vec<f32>, n: usize) -> Result<usize, String> {
        match self {
            Morceau::Memoire { pcm, pos } => {
                let c = pcm.canaux;
                let total = pcm.trames();
                let k = (total.saturating_sub(*pos) as usize).min(n);
                let d = *pos as usize * c;
                sortie.extend_from_slice(&pcm.echantillons[d..d + k * c]);
                *pos += k as u64;
                Ok(k)
            }
            Morceau::Flux(f) => f.lire(sortie, n),
            Morceau::Externe(e) => Ok(e.tirer(sortie, n)),
        }
    }

    fn rembobiner(&mut self) -> Result<(), String> {
        match self {
            Morceau::Memoire { pos, .. } => {
                *pos = 0;
                Ok(())
            }
            Morceau::Flux(f) => f.rembobiner(),
            Morceau::Externe(_) => Ok(()),
        }
    }
}

/// Ce que joue une voix : un fichier, ou une introduction `X_a` suivie de `X_b`, seule
/// partie qui boucle (comportement du décodeur Vorbis d'Artemis).
pub struct Source {
    intro: Morceau,
    suite: Option<Morceau>,
    dans_suite: bool,
    pub boucle: bool,
    fini: bool,
    tmp: Vec<f32>,
}

impl Source {
    pub fn nouvelle(intro: Morceau, suite: Option<Morceau>, boucle: bool) -> Result<Source, String> {
        if let Some(s) = &suite
            && s.frequence() != intro.frequence()
        {
            return Err(format!("fréquences différentes entre _a ({}) et _b ({})", intro.frequence(), s.frequence()));
        }
        Ok(Source { intro, suite, dans_suite: false, boucle, fini: false, tmp: Vec::new() })
    }

    pub fn frequence(&self) -> u32 {
        self.intro.frequence()
    }

    /// Ajoute au plus `n` trames stéréo à `sortie`. Moins que demandé : fin de la source.
    pub fn lire_stereo(&mut self, sortie: &mut Vec<[f32; 2]>, n: usize) -> Result<usize, String> {
        let mut fait = 0;
        let mut vides = 0;
        while fait < n && !self.fini {
            let m = if self.dans_suite { self.suite.as_mut().expect("suite") } else { &mut self.intro };
            let c = m.canaux();
            self.tmp.clear();
            let k = m.lire(&mut self.tmp, n - fait)?;
            match c {
                1 => sortie.extend(self.tmp.iter().map(|&x| [x, x])),
                _ => sortie.extend(self.tmp.chunks_exact(c).map(|t| [t[0], t[1]])),
            }
            fait += k;
            if k > 0 {
                vides = 0;
                continue;
            }
            vides += 1;
            let a_suite = !self.dans_suite && self.suite.is_some();
            if vides > 2 {
                // Fichier vide en boucle : rien à rendre.
                self.fini = true;
            } else if a_suite {
                self.dans_suite = true;
            } else if self.boucle {
                let m = if self.dans_suite { self.suite.as_mut().expect("suite") } else { &mut self.intro };
                m.rembobiner()?;
            } else {
                self.fini = true;
            }
        }
        Ok(fait)
    }

    /// Avance de `n` trames depuis le début de la source (reprise en cours de lecture). Une
    /// source qui boucle ne décode que le reste de `n` modulo la partie qui boucle : une
    /// musique retrouvée après un long saut ne coûte pas plus qu'un tour.
    pub fn sauter(&mut self, mut n: u64) -> Result<(), String> {
        if self.boucle {
            let la = self.intro.longueur()?;
            match &self.suite {
                Some(b) => {
                    let lb = b.longueur()?;
                    if n > la && lb > 0 {
                        n = la + (n - la) % lb;
                    }
                }
                None if la > 0 => n %= la,
                None => {}
            }
        }
        let mut v = Vec::new();
        while n > 0 {
            v.clear();
            let k = self.lire_stereo(&mut v, n.min(1 << 15) as usize)?;
            if k == 0 {
                break;
            }
            n -= k as u64;
        }
        Ok(())
    }
}

// ------------------------------------------------------------------------ rééchantillonnage

/// Rééchantillonnage par interpolation cubique (Catmull-Rom), source stéréo.
struct Reechantillonneur {
    /// Trames de source par trame de sortie.
    pas: f64,
    /// Position de lecture dans `bloc` (la trame 0 du bloc précède la position 1).
    pos: f64,
    bloc: Vec<[f32; 2]>,
    /// Indice dans `bloc` de la fin des trames réelles, une fois la source finie.
    fin: Option<usize>,
}

impl Reechantillonneur {
    fn nouveau(source: u32, sortie: u32) -> Reechantillonneur {
        Reechantillonneur { pas: source as f64 / sortie as f64, pos: 1.0, bloc: vec![[0.0; 2]], fin: None }
    }

    fn produire(&mut self, src: &mut Source, sortie: &mut Vec<[f32; 2]>, n: usize) -> Result<usize, String> {
        let mut fait = 0;
        while fait < n {
            let i = self.pos as usize;
            while self.fin.is_none() && i + 2 >= self.bloc.len() {
                if src.lire_stereo(&mut self.bloc, 1024)? < 1024 {
                    self.fin = Some(self.bloc.len());
                    self.bloc.extend([[0.0; 2]; 3]);
                }
            }
            if let Some(f) = self.fin
                && i >= f
            {
                break;
            }
            let t = (self.pos - i as f64) as f32;
            let x = |j: usize| self.bloc.get(j).copied().unwrap_or([0.0; 2]);
            let (a, b, c, d) = (x(i - 1), x(i), x(i + 1), x(i + 2));
            let mut y = [0.0f32; 2];
            for k in 0..2 {
                let c1 = 0.5 * (c[k] - a[k]);
                let c2 = a[k] - 2.5 * b[k] + 2.0 * c[k] - 0.5 * d[k];
                let c3 = 0.5 * (d[k] - a[k]) + 1.5 * (b[k] - c[k]);
                y[k] = ((c3 * t + c2) * t + c1) * t + b[k];
            }
            sortie.push(y);
            fait += 1;
            self.pos += self.pas;
            // Garder une trame avant la position courante.
            let i = self.pos as usize;
            if i > 4096 {
                let k = i - 1;
                self.bloc.drain(..k);
                self.pos -= k as f64;
                if let Some(f) = self.fin.as_mut() {
                    *f -= k;
                }
            }
        }
        Ok(fait)
    }
}

// ------------------------------------------------------------------------------- voix

/// Valeur entière qui va linéairement de `de` à `vers` (`TTween<int>` d'Artemis).
#[derive(Debug, Clone, Copy)]
struct Tween {
    de: f64,
    vers: f64,
    duree: u64,
    ecoule: u64,
}

impl Tween {
    fn fixe(v: i32) -> Tween {
        Tween { de: v as f64, vers: v as f64, duree: 0, ecoule: 0 }
    }

    fn vers(de: i32, vers: i32, duree: u64) -> Tween {
        Tween { de: de as f64, vers: vers as f64, duree, ecoule: 0 }
    }

    fn valeur(&self) -> i32 {
        if self.ecoule >= self.duree {
            self.vers as i32
        } else {
            (self.de + (self.vers - self.de) * self.ecoule as f64 / self.duree as f64) as i32
        }
    }

    fn fini(&self) -> bool {
        self.ecoule >= self.duree
    }

    fn avancer(&mut self, n: u64) {
        self.ecoule = (self.ecoule + n).min(self.duree);
    }
}

/// Groupe de volume : la musique suit `s.bgmvol`, les effets et les voix `s.sevol`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Groupe {
    Musique,
    Effet,
    /// Son des vidéos : `s.videovol`.
    Video,
}

/// Volumes du jeu lus à chaque image dans les variables du moteur.
#[derive(Debug, Clone, PartialEq)]
pub struct Reglages {
    /// `s.bgmvol` (0..1000).
    pub musique: i32,
    /// `s.sevol` (0..1000).
    pub effets: i32,
    /// `s.videovol` (0..1000).
    pub video: i32,
    /// `s.segain.<canal>` présents.
    pub canaux: BTreeMap<String, i32>,
}

impl Default for Reglages {
    fn default() -> Self {
        Reglages { musique: 1000, effets: 1000, video: 1000, canaux: BTreeMap::new() }
    }
}

impl Reglages {
    /// Lit `s.bgmvol`, `s.sevol` et `s.segain.<n>` par une fonction de lecture des variables
    /// (absentes : 1000, comme après le `[reset]` d'Artemis).
    pub fn depuis(lire: impl Fn(&str) -> Option<String>, canaux: impl IntoIterator<Item = String>) -> Reglages {
        let n = |v: Option<String>| v.and_then(|t| t.trim().parse::<f64>().ok()).map(|x| x as i32);
        let mut r = Reglages {
            musique: n(lire("s.bgmvol")).unwrap_or(1000),
            effets: n(lire("s.sevol")).unwrap_or(1000),
            video: n(lire("s.videovol")).unwrap_or(1000),
            canaux: BTreeMap::new(),
        };
        for c in canaux {
            if let Some(v) = n(lire(&format!("s.segain.{c}"))) {
                r.canaux.insert(c, v);
            }
        }
        r
    }
}

/// Une lecture demandée.
pub struct Lecture {
    pub source: Source,
    pub groupe: Groupe,
    /// Canal d'effet (`id` de `seplay`), pour `s.segain.<canal>`.
    pub canal: Option<String>,
    /// `gain` de la balise, s'il est donné.
    pub gain: Option<i32>,
    pub pan: i32,
    /// Durée du fondu d'entrée (`time`), ms.
    pub entree_ms: f64,
    /// Temps déjà écoulé depuis le début (reprise), ms : la source doit déjà être avancée.
    pub ecoule_ms: f64,
}

pub enum Commande {
    Jouer { piste: String, lecture: Box<Lecture> },
    /// Arrêt, avec fondu de sortie si la durée est positive.
    Arreter { piste: String, duree_ms: f64 },
    /// Fondu enchaîné : la musique courante change de nom avant que la nouvelle arrive.
    Renommer { de: String, vers: String },
    Gain { piste: String, gain: i32, duree_ms: f64 },
    Pan { piste: String, pan: i32, duree_ms: f64 },
}

struct Voix {
    source: Source,
    reech: Option<Reechantillonneur>,
    groupe: Groupe,
    canal: Option<String>,
    /// Facteurs du volume : -1 (fondu), 0 (`gain`), 1 (`s.segain`).
    fondu: Option<Tween>,
    gain: Option<Tween>,
    segain: Option<i32>,
    arret_apres_fondu: bool,
    pan: Tween,
    finie: bool,
    tmp: Vec<[f32; 2]>,
}

impl Voix {
    fn amplitudes(&self, r: &Reglages) -> [f32; 2] {
        let maitre = match self.groupe {
            Groupe::Musique => r.musique,
            Groupe::Effet => r.effets,
            Groupe::Video => r.video,
        };
        let mut f = [0i32; 3];
        let mut n = 0;
        for x in [self.fondu.map(|t| t.valeur()), self.gain.map(|t| t.valeur()), self.segain].into_iter().flatten() {
            f[n] = x;
            n += 1;
        }
        let a = courbe::amplitude(courbe::volume(maitre, &f[..n]));
        let (g, d) = courbe::balance(self.pan.valeur());
        [a * g, a * d]
    }

    fn avancer_tweens(&mut self, n: u64) {
        if let Some(t) = self.fondu.as_mut() {
            t.avancer(n);
        }
        if let Some(t) = self.gain.as_mut() {
            t.avancer(n);
        }
        self.pan.avancer(n);
        if self.arret_apres_fondu && self.fondu.map(|t| t.fini()).unwrap_or(true) {
            self.finie = true;
        }
    }

    /// Ajoute `n` trames de cette voix à `sortie` (stéréo entrelacé).
    fn mixer(&mut self, sortie: &mut [f32], frequence: u32, r: &Reglages) -> Result<(), String> {
        let n = sortie.len() / 2;
        let mut fait = 0;
        if let (Groupe::Effet, Some(c)) = (self.groupe, &self.canal)
            && let Some(&v) = r.canaux.get(c)
        {
            self.segain = Some(v);
        }
        while fait < n && !self.finie {
            let k = BLOC.min(n - fait);
            self.tmp.clear();
            let lu = match self.reech.as_mut() {
                Some(rs) => rs.produire(&mut self.source, &mut self.tmp, k)?,
                None => {
                    debug_assert_eq!(self.source.frequence(), frequence);
                    self.source.lire_stereo(&mut self.tmp, k)?
                }
            };
            let a0 = self.amplitudes(r);
            self.avancer_tweens(lu as u64);
            let a1 = self.amplitudes(r);
            for (j, x) in self.tmp.iter().enumerate() {
                let t = (j + 1) as f32 / lu as f32;
                let o = 2 * (fait + j);
                sortie[o] += x[0] * (a0[0] + (a1[0] - a0[0]) * t);
                sortie[o + 1] += x[1] * (a0[1] + (a1[1] - a0[1]) * t);
            }
            fait += lu;
            if lu < k {
                self.finie = true;
            }
        }
        Ok(())
    }
}

pub struct Melangeur {
    pub frequence: u32,
    voix: BTreeMap<String, Voix>,
    pub reglages: Reglages,
    en_pause: bool,
    /// Trames rendues depuis la création (silence de pause compris).
    pub trames: u64,
    /// Pistes arrivées au bout ou arrêtées, dans l'ordre (diagnostic, essais).
    pub finies: Vec<(String, u64)>,
    pub erreurs: Vec<String>,
}

impl Melangeur {
    pub fn nouveau(frequence: u32) -> Melangeur {
        Melangeur { frequence, voix: BTreeMap::new(), reglages: Reglages::default(), en_pause: false, trames: 0, finies: Vec::new(), erreurs: Vec::new() }
    }

    fn ms(&self, ms: f64) -> u64 {
        (ms.max(0.0) * self.frequence as f64 / 1000.0).round() as u64
    }

    /// Pistes en cours.
    pub fn pistes(&self) -> Vec<String> {
        self.voix.keys().cloned().collect()
    }

    pub fn joue(&self, piste: &str) -> bool {
        self.voix.contains_key(piste)
    }

    /// Volume courant (0..1000, avant la courbe) d'une piste, pour les essais.
    pub fn volume(&self, piste: &str) -> Option<i32> {
        let v = self.voix.get(piste)?;
        let maitre = match v.groupe {
            Groupe::Musique => self.reglages.musique,
            Groupe::Effet => self.reglages.effets,
            Groupe::Video => self.reglages.video,
        };
        let f: Vec<i32> = [v.fondu.map(|t| t.valeur()), v.gain.map(|t| t.valeur()), v.segain].into_iter().flatten().collect();
        Some(courbe::volume(maitre, &f))
    }

    /// Joue une entrée PCM extérieure (son de vidéo) sur la piste `piste`.
    pub fn jouer_entree(&mut self, piste: &str, e: EntreeAudio) {
        match Source::nouvelle(Morceau::Externe(e), None, false) {
            Ok(source) => self.appliquer(Commande::Jouer {
                piste: piste.to_string(),
                lecture: Box::new(Lecture { source, groupe: Groupe::Video, canal: None, gain: None, pan: 0, entree_ms: 0.0, ecoule_ms: 0.0 }),
            }),
            Err(x) => self.erreurs.push(x),
        }
    }

    pub fn regler(&mut self, r: Reglages) {
        self.reglages = r;
    }

    pub fn pause(&mut self, oui: bool) {
        self.en_pause = oui;
    }

    pub fn en_pause(&self) -> bool {
        self.en_pause
    }

    pub fn appliquer(&mut self, c: Commande) {
        match c {
            Commande::Jouer { piste, lecture } => {
                self.voix.remove(&piste);
                let l = *lecture;
                let f = l.source.frequence();
                let entree = self.ms(l.entree_ms);
                let ecoule = self.ms(l.ecoule_ms);
                let fondu = (entree > 0).then(|| Tween { ecoule: ecoule.min(entree), ..Tween::vers(0, 1000, entree) });
                let v = Voix {
                    reech: (f != self.frequence).then(|| Reechantillonneur::nouveau(f, self.frequence)),
                    source: l.source,
                    groupe: l.groupe,
                    canal: l.canal,
                    fondu,
                    gain: l.gain.map(Tween::fixe),
                    segain: None,
                    arret_apres_fondu: false,
                    pan: Tween::fixe(l.pan.clamp(-1000, 1000)),
                    finie: false,
                    tmp: Vec::with_capacity(BLOC),
                };
                self.voix.insert(piste, v);
            }
            Commande::Arreter { piste, duree_ms } => {
                let d = self.ms(duree_ms);
                if d == 0 {
                    if self.voix.remove(&piste).is_some() {
                        self.finies.push((piste, self.trames));
                    }
                } else if let Some(v) = self.voix.get_mut(&piste) {
                    let de = v.fondu.map(|t| t.valeur()).unwrap_or(1000);
                    v.fondu = Some(Tween::vers(de, 0, d));
                    v.arret_apres_fondu = true;
                }
            }
            Commande::Renommer { de, vers } => {
                if let Some(v) = self.voix.remove(&de) {
                    self.voix.insert(vers, v);
                }
            }
            Commande::Gain { piste, gain, duree_ms } => {
                let d = self.ms(duree_ms);
                if let Some(v) = self.voix.get_mut(&piste) {
                    let de = v.gain.map(|t| t.valeur()).unwrap_or(1000);
                    v.gain = Some(if d == 0 { Tween::fixe(gain) } else { Tween::vers(de, gain, d) });
                }
            }
            Commande::Pan { piste, pan, duree_ms } => {
                let d = self.ms(duree_ms);
                if let Some(v) = self.voix.get_mut(&piste) {
                    let p = pan.clamp(-1000, 1000);
                    v.pan = if d == 0 { Tween::fixe(p) } else { Tween::vers(v.pan.valeur(), p, d) };
                }
            }
        }
    }

    /// Rend des trames stéréo entrelacées dans `sortie` (remplacée).
    pub fn produire(&mut self, sortie: &mut [f32]) {
        sortie.fill(0.0);
        let n = (sortie.len() / 2) as u64;
        if !self.en_pause {
            let mut finies = Vec::new();
            for (k, v) in self.voix.iter_mut() {
                if let Err(e) = v.mixer(sortie, self.frequence, &self.reglages) {
                    self.erreurs.push(format!("{k} : {e}"));
                    v.finie = true;
                }
                if v.finie {
                    finies.push(k.clone());
                }
            }
            for k in finies {
                self.voix.remove(&k);
                self.finies.push((k, self.trames + n));
            }
        }
        self.trames += n;
    }
}

#[cfg(test)]
mod essais {
    use super::*;
    use std::sync::Arc;

    fn pcm(v: Vec<f32>, canaux: usize, frequence: u32) -> Morceau {
        Morceau::Memoire { pcm: Pcm { canaux, frequence, echantillons: Arc::new(v) }, pos: 0 }
    }

    fn lecture(source: Source) -> Box<Lecture> {
        Box::new(Lecture { source, groupe: Groupe::Effet, canal: None, gain: None, pan: 0, entree_ms: 0.0, ecoule_ms: 0.0 })
    }

    #[test]
    fn intro_puis_boucle_sans_coupure() {
        // _a : 0..10, _b : 100..105 en boucle.
        let a: Vec<f32> = (0..10).map(|x| x as f32).collect();
        let b: Vec<f32> = (100..105).map(|x| x as f32).collect();
        let mut s = Source::nouvelle(pcm(a, 1, 10), Some(pcm(b, 1, 10)), true).unwrap();
        let mut v = Vec::new();
        assert_eq!(s.lire_stereo(&mut v, 22).unwrap(), 22);
        let g: Vec<f32> = v.iter().map(|x| x[0]).collect();
        let attendu: Vec<f32> = (0..10).chain(100..105).chain(100..105).chain(100..102).map(|x| x as f32).collect();
        assert_eq!(g, attendu);
    }

    #[test]
    fn fin_sans_boucle_et_duree_exacte() {
        let mut m = Melangeur::nouveau(10);
        let s = Source::nouvelle(pcm(vec![0.5; 25], 1, 10), None, false).unwrap();
        m.appliquer(Commande::Jouer { piste: "se.1".into(), lecture: lecture(s) });
        let mut o = vec![0.0; 2 * 40];
        m.produire(&mut o);
        assert!(o[..50].iter().all(|&x| x == 0.5));
        assert!(o[50..].iter().all(|&x| x == 0.0));
        assert!(!m.joue("se.1"));
    }

    #[test]
    fn fondu_de_sortie_lineaire() {
        let mut m = Melangeur::nouveau(1000);
        let s = Source::nouvelle(pcm(vec![1.0; 5000], 1, 1000), None, true).unwrap();
        m.appliquer(Commande::Jouer { piste: "bgm".into(), lecture: lecture(s) });
        m.appliquer(Commande::Arreter { piste: "bgm".into(), duree_ms: 1000.0 });
        let mut o = vec![0.0; 2 * 1200];
        m.produire(&mut o);
        // À mi-parcours (trame 500) : volume 500, amplitude 0,5.
        assert!((o[2 * 500] - 0.5).abs() < 0.01, "{}", o[2 * 500]);
        assert!(o[2 * 1100] == 0.0 && !m.joue("bgm"));
    }

    #[test]
    fn fondu_enchaine_et_panoramique() {
        // sxfade time=1000 : l'ancienne (1,0 à gauche) s'éteint, la nouvelle (1,0) entre.
        let mut m = Melangeur::nouveau(1000);
        let a = Source::nouvelle(pcm(vec![1.0; 5000], 1, 1000), None, true).unwrap();
        m.appliquer(Commande::Jouer { piste: "bgm".into(), lecture: lecture(a) });
        m.appliquer(Commande::Pan { piste: "bgm".into(), pan: -1000, duree_ms: 0.0 });
        m.appliquer(Commande::Renommer { de: "bgm".into(), vers: "bgm.ancienne".into() });
        m.appliquer(Commande::Arreter { piste: "bgm.ancienne".into(), duree_ms: 1000.0 });
        let b = Source::nouvelle(pcm(vec![1.0; 5000], 1, 1000), None, true).unwrap();
        let mut l = lecture(b);
        l.entree_ms = 1000.0;
        m.appliquer(Commande::Jouer { piste: "bgm".into(), lecture: l });
        let mut o = vec![0.0; 2 * 1200];
        m.produire(&mut o);
        // Trame 250 : ancienne à 0,75 à gauche seulement, nouvelle à 0,25 des deux côtés.
        assert!((o[500] - 1.0).abs() < 0.01 && (o[501] - 0.25).abs() < 0.01, "{} {}", o[500], o[501]);
        assert!((o[2 * 1100] - 1.0).abs() < 1e-6 && (o[2 * 1100 + 1] - 1.0).abs() < 1e-6);
        assert_eq!(m.pistes(), vec!["bgm".to_string()]);
    }

    #[test]
    fn entree_video_au_volume_des_videos() {
        let mut m = Melangeur::nouveau(48_000);
        let e = EntreeAudio::nouvelle(2, 24_000);
        m.jouer_entree("video", e.clone());
        let mut r = Reglages::default();
        r.video = 500;
        m.regler(r);
        // 0,1 s de 1,0 poussés à 24 kHz, puis fermeture.
        e.pousser(&vec![1.0; 2 * 2400]);
        let mut o = vec![0.0; 2 * 2000];
        m.produire(&mut o);
        // Volume 500 → amplitude 0,5 (rééchantillonné de 24 à 48 kHz).
        assert!((o[2 * 1000] - 0.5).abs() < 1e-3, "{}", o[2000]);
        // Tampon vide mais entrée ouverte : silence, la piste reste.
        let mut o = vec![1.0; 2 * 4000];
        m.produire(&mut o);
        assert!(m.joue("video") && o[2 * 3990] == 0.0 && e.manques() > 0);
        e.fermer();
        let mut o = vec![0.0; 2 * 2000];
        m.produire(&mut o);
        assert!(!m.joue("video"));
    }

    #[test]
    fn segain_et_maitre() {
        let mut m = Melangeur::nouveau(100);
        let s = Source::nouvelle(pcm(vec![1.0; 1000], 2, 100), None, false).unwrap();
        let mut l = lecture(s);
        l.canal = Some("3".into());
        l.gain = Some(500);
        m.appliquer(Commande::Jouer { piste: "se.3".into(), lecture: l });
        let mut r = Reglages::default();
        r.effets = 800;
        r.canaux.insert("3".into(), 950);
        m.regler(r);
        let mut o = vec![0.0; 20];
        m.produire(&mut o);
        assert_eq!(m.volume("se.3"), Some(380));
        assert!((o[0] - 0.38).abs() < 1e-3);
    }

    #[test]
    fn reechantillonnage_d_un_sinus() {
        // 44,1 kHz → 48 kHz : un sinus de 1 kHz reste un sinus de 1 kHz, à faible distorsion.
        let n = 44100;
        let v: Vec<f32> = (0..n).map(|i| (2.0 * std::f32::consts::PI * 1000.0 * i as f32 / 44100.0).sin() * 0.5).collect();
        let mut m = Melangeur::nouveau(48000);
        let s = Source::nouvelle(pcm(v, 1, 44100), None, false).unwrap();
        m.appliquer(Commande::Jouer { piste: "se.1".into(), lecture: lecture(s) });
        let mut o = vec![0.0; 2 * 50000];
        m.produire(&mut o);
        let g: Vec<f32> = o.iter().step_by(2).copied().collect();
        // Durée : 1 s exactement (à une trame près).
        let fin = g.iter().rposition(|x| x.abs() > 1e-6).unwrap();
        assert!((47990..=48001).contains(&fin), "{fin}");
        // Écart à un sinus parfait sur une seconde intérieure.
        let mut err = 0.0f64;
        let mut sig = 0.0f64;
        for (i, &y) in g.iter().enumerate().take(40000).skip(1000) {
            let x = (2.0 * std::f64::consts::PI * 1000.0 * i as f64 / 48000.0).sin() * 0.5;
            err += (y as f64 - x).powi(2);
            sig += x * x;
        }
        let rsb = 10.0 * (sig / err).log10();
        assert!(rsb > 60.0, "rapport signal sur bruit {rsb:.1} dB");
    }
}
