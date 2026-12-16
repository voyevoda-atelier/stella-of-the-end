//! Reconnaissance des gestes et traduction en touches du moteur Artemis.
//!
//! Les doigts arrivent en coordonnées du jeu (voir [`crate::Cadrage`]) avec l'heure en
//! millisecondes ; le moteur lit, une fois par image, l'état produit par [`Gestes::image`] :
//! position du pointeur et touches tenues pendant cette image. Un appui bref dure une image
//! et il est précédé d'une image où seul le pointeur bouge (survol des boutons, comme une
//! souris). Deux appuis brefs sont séparés d'au moins une image sans appui.
//!
//! Correspondance par défaut ([`Correspondance::default`]) :
//!
//! | Geste | Touche | Effet dans le jeu (`advkey`) |
//! |---|---|---|
//! | appui bref | 1 au relâchement | clic (lecture : suite ; menus : bouton) |
//! | appui long (0,5 s) | 2 | clic droit : menu en lecture (`conf.rclick` = 0), fermer dans les menus |
//! | deux doigts | 2 au relâchement | idem |
//! | trois doigts tenus | 140 tenue | saut rapide tant qu'ils restent (`ctrl` du jeu) |
//! | glissement vertical | 136 (doigt vers le bas) / 137 (vers le haut), un cran tous les 48 dp | molette : historique / suite |
//! | glissement horizontal | 1 tenu depuis le point de départ | glisser (curseurs des réglages) |
//! | retour d'Android | 2 | clic droit, comme dans nos autres portages (Dohna Dohna, YOU and ME and HER, ghostpia) : menu en lecture, fermer dans les menus |
//!
//! [`Correspondance::artemis`] donne les codes propres au toucher d'Artemis (143 appui long
//! = lecture automatique, 139 double tape = clic droit, 151 à 154 glissés rapides).

use std::collections::BTreeSet;

/// Codes de touche utiles.
pub mod touches {
    pub const CLIC: i64 = 1;
    pub const CLIC_DROIT: i64 = 2;
    pub const ENTREE: i64 = 13;
    pub const ECHAP: i64 = 27;
    pub const MOLETTE_HAUT: i64 = 136;
    pub const MOLETTE_BAS: i64 = 137;
    pub const DOUBLE_TAPE: i64 = 139;
    pub const TROIS_DOIGTS: i64 = 140;
    pub const APPUI_LONG: i64 = 143;
    pub const GLISSE_HAUT: i64 = 151;
    pub const GLISSE_DROITE: i64 = 152;
    pub const GLISSE_BAS: i64 = 153;
    pub const GLISSE_GAUCHE: i64 = 154;
}
use touches::*;

/// Phase d'un contact (doigt).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Debut,
    Deplace,
    Fin,
    /// Contact annulé par le système : aucun effet.
    Annule,
}

/// Seuils, en dp (pixels indépendants de la densité) et en millisecondes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Seuils {
    /// Déplacement au-delà duquel un appui devient un glissement.
    pub tolerance_dp: f64,
    pub appui_long_ms: f64,
    /// Course d'un cran de molette.
    pub cran_molette_dp: f64,
    /// Glissé rapide (mode [`Glisse::Codes`]) : durée maximale.
    pub glisse_ms: f64,
    /// Double tape : délai et écart maximaux entre les deux appuis.
    pub double_tape_ms: f64,
    pub double_tape_dp: f64,
}

impl Default for Seuils {
    fn default() -> Seuils {
        Seuils { tolerance_dp: 10.0, appui_long_ms: 500.0, cran_molette_dp: 48.0, glisse_ms: 300.0, double_tape_ms: 300.0, double_tape_dp: 30.0 }
    }
}

/// Traitement d'un glissement selon sa direction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Glisse {
    /// Molette : un cran (136 ou 137) par course de `cran_molette_dp`.
    Molette,
    /// Clic tenu depuis le point de départ, pointeur qui suit le doigt (curseurs).
    Tenir,
    /// Glissé rapide → 151 à 154 au relâchement ; plus lent → clic tenu.
    Codes,
}

/// Touches produites par les gestes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Correspondance {
    pub appui: i64,
    pub appui_long: Option<i64>,
    pub deux_doigts: Option<i64>,
    /// Touche tenue tant que trois doigts (ou plus) sont posés.
    pub trois_doigts: Option<i64>,
    /// Second appui bref rapproché : cette touche au lieu de `appui`.
    pub double_tape: Option<i64>,
    pub vertical: Glisse,
    pub horizontal: Glisse,
    /// Doigt vers le bas / vers le haut (mode molette).
    pub molette_haut: i64,
    pub molette_bas: i64,
    pub retour: i64,
}

impl Default for Correspondance {
    fn default() -> Correspondance {
        Correspondance {
            appui: CLIC,
            appui_long: Some(CLIC_DROIT),
            deux_doigts: Some(CLIC_DROIT),
            trois_doigts: Some(TROIS_DOIGTS),
            double_tape: None,
            vertical: Glisse::Molette,
            horizontal: Glisse::Tenir,
            molette_haut: MOLETTE_HAUT,
            molette_bas: MOLETTE_BAS,
            retour: CLIC_DROIT,
        }
    }
}

impl Correspondance {
    /// Codes tactiles d'Artemis, tels que la table `advkey` du jeu les décrit : appui long
    /// 143 (lecture automatique), double tape 139 (clic droit), glissés 151 à 154 (haut :
    /// historique, droite : saut, bas : réglages, gauche : masquer ou menu). La
    /// reconnaissance des gestes du moteur d'origine (`CArtemisTouch`) n'est pas reprise.
    pub fn artemis() -> Correspondance {
        Correspondance {
            appui_long: Some(APPUI_LONG),
            double_tape: Some(DOUBLE_TAPE),
            vertical: Glisse::Codes,
            horizontal: Glisse::Codes,
            ..Default::default()
        }
    }
}

/// Entrées du moteur pour une image.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Image {
    /// Pointeur (`e:getMousePoint`), en coordonnées du jeu.
    pub souris: (f64, f64),
    /// Touches tenues pendant cette image (`e:isDown` ; les fronts se déduisent de l'image
    /// précédente).
    pub tenues: BTreeSet<i64>,
    /// Doigts posés (`e:getTouchCount`, `e:getTouchPoint`).
    pub doigts: Vec<(f64, f64)>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Etat {
    /// Posé, rien décidé.
    Pose,
    /// Molette : ordonnée du dernier cran, crans déjà émis.
    Molette { reference: f64, crans: u32 },
    /// Clic tenu ; `vu` : déjà rendu dans au moins une image.
    Tenu { vu: bool },
    /// Glissé rapide possible (mode `Codes`).
    Glisse,
    /// Sans effet jusqu'au relâchement.
    Ignore,
}

#[derive(Clone, Copy, Debug)]
struct Contact {
    id: u64,
    debut: (f64, f64),
    t0: f64,
    pos: (f64, f64),
    etat: Etat,
}

#[derive(Clone, Copy, Debug)]
struct Impulsion {
    touche: i64,
    /// Images à attendre avant l'appui.
    attente: u32,
    /// Images tenues.
    duree: u32,
}

/// Reconnaisseur de gestes (un par fenêtre).
#[derive(Clone, Debug)]
pub struct Gestes {
    pub seuils: Seuils,
    pub correspondance: Correspondance,
    /// Pixels du jeu par dp.
    jeu_par_dp: f64,
    temps: f64,
    contacts: Vec<Contact>,
    /// Plusieurs doigts posés ensemble avant toute décision : geste à plusieurs doigts,
    /// jusqu'au relâchement du dernier.
    plusieurs: bool,
    /// Nombre de doigts le plus grand du geste en cours : trois doigts (saut tenu) ne
    /// donnent pas en plus le clic droit des deux doigts au relâchement.
    doigts_max: usize,
    impulsions: Vec<Impulsion>,
    souris: (f64, f64),
    /// Position du clic tenu à rendre une fois avant de suivre le doigt.
    souris_depart: Option<(f64, f64)>,
    /// Touches et boutons tenus directement (clavier, souris du Mac).
    directes: BTreeSet<i64>,
    /// Dernier appui bref : heure et position (double tape).
    dernier_appui: Option<(f64, (f64, f64))>,
}

impl Default for Gestes {
    fn default() -> Gestes {
        Gestes::new(Seuils::default(), Correspondance::default())
    }
}

impl Gestes {
    pub fn new(seuils: Seuils, correspondance: Correspondance) -> Gestes {
        Gestes {
            seuils,
            correspondance,
            jeu_par_dp: 1.0,
            temps: 0.0,
            contacts: Vec::new(),
            plusieurs: false,
            doigts_max: 0,
            impulsions: Vec::new(),
            souris: (0.0, 0.0),
            souris_depart: None,
            directes: BTreeSet::new(),
            dernier_appui: None,
        }
    }

    /// Échelle de l'écran : `echelle` pixels de la fenêtre par pixel du jeu
    /// ([`crate::Cadrage::echelle`]), `densite` pixels de la fenêtre par dp (2,625 sur un
    /// écran de 420 dpi).
    pub fn regler(&mut self, echelle: f64, densite: f64) {
        if echelle > 0.0 && densite > 0.0 {
            self.jeu_par_dp = densite / echelle;
        }
    }

    fn jeu(&self, dp: f64) -> f64 {
        dp * self.jeu_par_dp
    }

    /// Appui bref de `touche` : une image de survol, une image tenue, et au moins une image
    /// où rien n'est appuyé avant l'appui suivant (les appuis se suivent dans l'ordre des
    /// gestes, jamais dans la même image).
    fn impulsion(&mut self, touche: i64) {
        let apres = self.impulsions.iter().map(|i| i.attente + i.duree + 1).max().unwrap_or(1);
        self.impulsions.push(Impulsion { touche, attente: apres, duree: 1 });
    }

    /// Doigts posés en ce moment.
    pub fn nombre_doigts(&self) -> usize {
        self.contacts.len()
    }

    /// Un contact `id` à la position `p` (coordonnées du jeu) à l'heure `t` (ms).
    pub fn contact(&mut self, id: u64, phase: Phase, p: (f64, f64), t: f64) {
        self.temps = self.temps.max(t);
        match phase {
            Phase::Debut => self.debut(id, p, t),
            Phase::Deplace => self.deplace(id, p, t),
            Phase::Fin => self.fin(id, p, t, false),
            Phase::Annule => self.fin(id, p, t, true),
        }
    }

    fn debut(&mut self, id: u64, p: (f64, f64), t: f64) {
        self.contacts.retain(|c| c.id != id);
        let etat = if self.contacts.is_empty() {
            self.plusieurs = false;
            self.souris = p;
            Etat::Pose
        } else if self.plusieurs || self.contacts.iter().all(|c| c.etat == Etat::Pose) {
            // Second doigt (ou troisième) avant toute décision : geste à plusieurs doigts.
            self.plusieurs = true;
            for c in &mut self.contacts {
                c.etat = Etat::Ignore;
            }
            Etat::Ignore
        } else {
            Etat::Ignore
        };
        self.contacts.push(Contact { id, debut: p, t0: t, pos: p, etat });
        self.doigts_max = if self.contacts.len() == 1 { 1 } else { self.doigts_max.max(self.contacts.len()) };
    }

    fn deplace(&mut self, id: u64, p: (f64, f64), t: f64) {
        let tolerance = self.jeu(self.seuils.tolerance_dp);
        let cran = self.jeu(self.seuils.cran_molette_dp).max(1.0);
        let corr = self.correspondance;
        let glisse_ms = self.seuils.glisse_ms;
        let Some(i) = self.contacts.iter().position(|c| c.id == id) else { return };
        let mut c = self.contacts[i];
        c.pos = p;
        let (dx, dy) = (p.0 - c.debut.0, p.1 - c.debut.1);
        let mut crans: Vec<i64> = Vec::new();
        if c.etat == Etat::Pose && !self.plusieurs && dx.hypot(dy) > tolerance {
            let mode = if dy.abs() > dx.abs() { corr.vertical } else { corr.horizontal };
            c.etat = match mode {
                Glisse::Molette => Etat::Molette { reference: c.debut.1, crans: 0 },
                Glisse::Tenir => {
                    self.souris_depart = Some(c.debut);
                    Etat::Tenu { vu: false }
                }
                Glisse::Codes => Etat::Glisse,
            };
        }
        match &mut c.etat {
            Etat::Molette { reference, crans: n } => {
                while p.1 - *reference >= cran {
                    *reference += cran;
                    *n += 1;
                    crans.push(corr.molette_haut);
                }
                while *reference - p.1 >= cran {
                    *reference -= cran;
                    *n += 1;
                    crans.push(corr.molette_bas);
                }
            }
            Etat::Tenu { .. } => self.souris = p,
            Etat::Glisse if t - c.t0 > glisse_ms => {
                // Trop lent pour un glissé : clic tenu depuis le point de départ.
                self.souris_depart = Some(c.debut);
                self.souris = p;
                c.etat = Etat::Tenu { vu: false };
            }
            _ => {}
        }
        self.contacts[i] = c;
        for k in crans {
            self.impulsion(k);
        }
    }

    fn fin(&mut self, id: u64, p: (f64, f64), t: f64, annule: bool) {
        let Some(i) = self.contacts.iter().position(|c| c.id == id) else { return };
        let mut c = self.contacts.remove(i);
        c.pos = p;
        let corr = self.correspondance;
        let dernier = self.contacts.is_empty();
        if annule {
            if dernier {
                self.plusieurs = false;
            }
            return;
        }
        match c.etat {
            Etat::Pose if !self.plusieurs => {
                self.souris = c.debut;
                let double = corr.double_tape.filter(|_| {
                    self.dernier_appui.is_some_and(|(t1, q)| {
                        t - t1 <= self.seuils.double_tape_ms && (q.0 - c.debut.0).hypot(q.1 - c.debut.1) <= self.jeu(self.seuils.double_tape_dp)
                    })
                });
                match double {
                    Some(k) => {
                        self.dernier_appui = None;
                        self.impulsion(k);
                    }
                    None => {
                        self.dernier_appui = Some((t, c.debut));
                        self.impulsion(corr.appui);
                    }
                }
            }
            Etat::Molette { reference, crans: 0 } => {
                // Glissement plus court qu'un cran : un cran quand même.
                let k = if p.1 >= reference { corr.molette_haut } else { corr.molette_bas };
                self.impulsion(k);
            }
            Etat::Tenu { vu: false } => {
                // Relâché avant d'avoir été vu : un clic bref au point de départ.
                self.souris = c.debut;
                self.souris_depart = None;
                self.impulsion(corr.appui);
            }
            Etat::Glisse => {
                let (dx, dy) = (p.0 - c.debut.0, p.1 - c.debut.1);
                let k = if dy.abs() > dx.abs() {
                    if dy < 0.0 { GLISSE_HAUT } else { GLISSE_BAS }
                } else if dx > 0.0 {
                    GLISSE_DROITE
                } else {
                    GLISSE_GAUCHE
                };
                self.impulsion(k);
            }
            _ => {}
        }
        if dernier {
            let trois = self.doigts_max >= 3 && corr.trois_doigts.is_some();
            if self.plusieurs
                && !trois
                && let Some(k) = corr.deux_doigts
            {
                self.impulsion(k);
            }
            self.plusieurs = false;
        }
    }

    /// Geste « retour » du système (bouton ou geste d'Android).
    pub fn retour(&mut self) {
        let k = self.correspondance.retour;
        self.impulsion(k);
    }

    /// Passage en arrière-plan : les doigts posés et les touches tenues sont oubliés, sans
    /// effet (leurs relâchements ne viendront peut-être pas) ; rien ne reste tenu au retour,
    /// en particulier la touche du saut à trois doigts.
    pub fn oublier_contacts(&mut self) {
        self.contacts.clear();
        self.plusieurs = false;
        self.doigts_max = 0;
        self.directes.clear();
        self.impulsions.clear();
        self.souris_depart = None;
    }

    /// Pointeur de la souris (Mac), en coordonnées du jeu.
    pub fn pointeur(&mut self, p: (f64, f64)) {
        self.souris = p;
    }

    /// Touche ou bouton tenu directement (clavier, souris).
    pub fn touche(&mut self, code: i64, bas: bool) {
        if bas {
            self.directes.insert(code);
        } else {
            self.directes.remove(&code);
        }
    }

    /// Crans de molette de la souris : positif vers le haut (historique).
    pub fn molette(&mut self, crans: i32) {
        let k = if crans > 0 { self.correspondance.molette_haut } else { self.correspondance.molette_bas };
        for _ in 0..crans.unsigned_abs().min(10) {
            self.impulsion(k);
        }
    }

    /// Vrai si une entrée reste à rendre dans les images suivantes (appui en attente,
    /// doigt posé, touche tenue) : la boucle ne doit pas s'endormir.
    pub fn actif(&self) -> bool {
        !self.impulsions.is_empty() || !self.contacts.is_empty() || !self.directes.is_empty()
    }

    /// Entrées de l'image à l'heure `t` (ms) : à appeler une fois par image, avant l'image
    /// du moteur.
    pub fn image(&mut self, t: f64) -> Image {
        self.temps = self.temps.max(t);
        let corr = self.correspondance;
        // Appui long : un seul doigt, resté sur place assez longtemps.
        let mut longs = 0;
        if !self.plusieurs {
            for c in &mut self.contacts {
                if c.etat == Etat::Pose && self.temps - c.t0 >= self.seuils.appui_long_ms {
                    c.etat = Etat::Ignore;
                    longs += 1;
                }
            }
        }
        if let Some(k) = corr.appui_long {
            for _ in 0..longs {
                self.impulsion(k);
            }
        }
        let mut tenues = self.directes.clone();
        let mut souris = self.souris;
        for c in &mut self.contacts {
            if let Etat::Tenu { vu } = &mut c.etat {
                tenues.insert(corr.appui);
                *vu = true;
            }
        }
        if let Some(d) = self.souris_depart.take() {
            souris = d;
        }
        if self.plusieurs
            && self.contacts.len() >= 3
            && let Some(k) = corr.trois_doigts
        {
            tenues.insert(k);
        }
        let mut reste = Vec::new();
        for mut i in self.impulsions.drain(..) {
            if i.attente > 0 {
                i.attente -= 1;
                reste.push(i);
            } else {
                tenues.insert(i.touche);
                if i.duree > 1 {
                    i.duree -= 1;
                    reste.push(i);
                }
            }
        }
        self.impulsions = reste;
        Image { souris, tenues, doigts: self.contacts.iter().map(|c| c.pos).collect() }
    }
}

#[cfg(test)]
mod essais {
    use super::*;

    /// Images successives à 60 images/s à partir de `t` : touches tenues de chacune.
    fn images(g: &mut Gestes, t: &mut f64, n: usize) -> Vec<Vec<i64>> {
        (0..n)
            .map(|_| {
                *t += 1000.0 / 60.0;
                g.image(*t).tenues.into_iter().collect()
            })
            .collect()
    }

    fn g() -> Gestes {
        let mut g = Gestes::default();
        // Téléphone déplié : 1,25 px de l'écran par px du jeu, 2,625 px par dp.
        g.regler(2400.0 / 1920.0, 2.625);
        g
    }

    #[test]
    fn appui_bref_un_clic_apres_une_image_de_survol() {
        let mut g = g();
        let mut t = 0.0;
        g.contact(1, Phase::Debut, (500.0, 400.0), t);
        let im = g.image(t);
        assert_eq!(im.souris, (500.0, 400.0));
        assert!(im.tenues.is_empty());
        assert_eq!(im.doigts.len(), 1);
        t += 80.0;
        g.contact(1, Phase::Deplace, (503.0, 401.0), t);
        g.contact(1, Phase::Fin, (503.0, 401.0), t);
        let v = images(&mut g, &mut t, 4);
        assert_eq!(v, vec![vec![], vec![1], vec![], vec![]]);
        assert!(!g.actif());
    }

    #[test]
    fn appui_long_clic_droit_sans_clic_au_relachement() {
        let mut g = g();
        let mut t = 0.0;
        g.contact(7, Phase::Debut, (100.0, 100.0), t);
        let v = images(&mut g, &mut t, 40);
        // 0,5 s = 30 images ; le clic droit vient une image après (survol).
        let premier = v.iter().position(|x| x == &vec![2]).unwrap();
        assert!((29..=32).contains(&premier), "{premier}");
        assert_eq!(v.iter().filter(|x| !x.is_empty()).count(), 1);
        g.contact(7, Phase::Fin, (100.0, 100.0), t);
        assert!(images(&mut g, &mut t, 5).iter().all(|x| x.is_empty()));
    }

    #[test]
    fn deux_doigts_clic_droit_au_relachement() {
        let mut g = g();
        let mut t = 0.0;
        g.contact(1, Phase::Debut, (100.0, 100.0), t);
        g.contact(2, Phase::Debut, (300.0, 120.0), t + 30.0);
        // Pas d'appui long pendant un geste à deux doigts.
        assert!(images(&mut g, &mut t, 45).iter().all(|x| x.is_empty()));
        g.contact(1, Phase::Fin, (100.0, 100.0), t);
        assert!(images(&mut g, &mut t, 3).iter().all(|x| x.is_empty()));
        g.contact(2, Phase::Fin, (300.0, 120.0), t);
        let v = images(&mut g, &mut t, 3);
        assert_eq!(v, vec![vec![], vec![2], vec![]]);
    }

    #[test]
    fn trois_doigts_tenus() {
        let mut g = g();
        let mut t = 0.0;
        for id in 1..=3 {
            g.contact(id, Phase::Debut, (100.0 * id as f64, 100.0), t);
        }
        assert!(images(&mut g, &mut t, 3).iter().all(|x| x == &vec![140]));
        for id in 1..=3 {
            g.contact(id, Phase::Fin, (100.0 * id as f64, 100.0), t);
        }
        // Au relâchement : plus de 140, et pas de clic droit (vu sur l'émulateur : le menu
        // s'ouvrait après chaque saut).
        assert_eq!(images(&mut g, &mut t, 3), vec![Vec::<i64>::new(), vec![], vec![]]);
    }

    #[test]
    fn glissement_vertical_molette() {
        let mut g = g();
        let mut t = 0.0;
        // Un cran = 48 dp = 48 × 2,625 / 1,25 ≈ 100,8 px du jeu.
        g.contact(1, Phase::Debut, (900.0, 300.0), t);
        for k in 1..=10 {
            t += 16.0;
            g.contact(1, Phase::Deplace, (900.0, 300.0 + 25.0 * k as f64), t);
        }
        g.contact(1, Phase::Fin, (900.0, 550.0), t);
        let v = images(&mut g, &mut t, 8);
        // 250 px vers le bas : deux crans « historique » (136), séparés.
        assert_eq!(v.iter().filter(|x| x == &&vec![136]).count(), 2);
        assert!(!v.iter().any(|x| x.contains(&1)));
        // Vers le haut, plus court qu'un cran : un cran 137 quand même.
        g.contact(2, Phase::Debut, (900.0, 600.0), t);
        g.contact(2, Phase::Deplace, (900.0, 560.0), t + 50.0);
        g.contact(2, Phase::Fin, (900.0, 560.0), t + 60.0);
        let v = images(&mut g, &mut t, 4);
        assert_eq!(v.iter().filter(|x| x == &&vec![137]).count(), 1);
    }

    #[test]
    fn glissement_horizontal_clic_tenu_depuis_le_depart() {
        let mut g = g();
        let t = 0.0;
        g.contact(1, Phase::Debut, (400.0, 800.0), t);
        g.image(t);
        g.contact(1, Phase::Deplace, (480.0, 805.0), t + 30.0);
        let a = g.image(t + 33.0);
        assert_eq!(a.souris, (400.0, 800.0));
        assert!(a.tenues.contains(&1));
        g.contact(1, Phase::Deplace, (700.0, 805.0), t + 60.0);
        let b = g.image(t + 66.0);
        assert_eq!(b.souris, (700.0, 805.0));
        assert!(b.tenues.contains(&1));
        g.contact(1, Phase::Fin, (700.0, 805.0), t + 80.0);
        let c = g.image(t + 99.0);
        assert!(c.tenues.is_empty());
        assert_eq!(c.souris, (700.0, 805.0));
    }

    #[test]
    fn retour_et_molette_de_la_souris() {
        let mut g = g();
        let mut t = 0.0;
        g.retour();
        assert_eq!(images(&mut g, &mut t, 3), vec![vec![], vec![2], vec![]]);
        g.molette(2);
        let v = images(&mut g, &mut t, 6);
        assert_eq!(v.iter().filter(|x| x == &&vec![136]).count(), 2);
        g.touche(2, true);
        assert_eq!(images(&mut g, &mut t, 1), vec![vec![2]]);
        g.touche(2, false);
        assert_eq!(images(&mut g, &mut t, 1), vec![Vec::<i64>::new()]);
    }

    #[test]
    fn correspondance_artemis_double_tape_et_glisses() {
        let mut g = Gestes::new(Seuils::default(), Correspondance::artemis());
        g.regler(1.0, 1.0);
        let mut t = 0.0;
        g.contact(1, Phase::Debut, (500.0, 500.0), t);
        g.contact(1, Phase::Fin, (500.0, 500.0), t + 60.0);
        g.contact(2, Phase::Debut, (505.0, 502.0), t + 200.0);
        g.contact(2, Phase::Fin, (505.0, 502.0), t + 260.0);
        let v = images(&mut g, &mut t, 4);
        assert!(v.contains(&vec![1]) && v.contains(&vec![139]));
        // Glissé rapide vers la droite : 152.
        g.contact(3, Phase::Debut, (100.0, 500.0), t);
        g.contact(3, Phase::Deplace, (300.0, 510.0), t + 80.0);
        g.contact(3, Phase::Fin, (400.0, 510.0), t + 120.0);
        let v = images(&mut g, &mut t, 3);
        assert_eq!(v, vec![vec![], vec![152], vec![]]);
        // Appui long : 143.
        g.contact(4, Phase::Debut, (100.0, 100.0), t);
        let v = images(&mut g, &mut t, 40);
        assert!(v.contains(&vec![143]));
    }

    /// Trois doigts : 140 cesse dès qu'un doigt se lève, quand un contact est annulé par le
    /// système, et au passage en arrière-plan.
    #[test]
    fn trois_doigts_relache() {
        let poser = |ge: &mut Gestes, t: f64| {
            for id in 1..=3 {
                ge.contact(id, Phase::Debut, (100.0 * id as f64, 100.0), t);
            }
        };
        // Un doigt levé.
        let (mut ge, mut t) = (g(), 0.0);
        poser(&mut ge, t);
        assert!(images(&mut ge, &mut t, 2).iter().all(|x| x == &vec![140]));
        ge.contact(2, Phase::Fin, (200.0, 100.0), t);
        assert!(images(&mut ge, &mut t, 3).iter().all(|x| !x.contains(&140)));
        // Contact annulé.
        let (mut ge, mut t) = (g(), 0.0);
        poser(&mut ge, t);
        images(&mut ge, &mut t, 2);
        ge.contact(3, Phase::Annule, (300.0, 100.0), t);
        assert!(images(&mut ge, &mut t, 3).iter().all(|x| !x.contains(&140)));
        // Arrière-plan : les trois doigts restent posés pour Gestes, aucun relâchement.
        let (mut ge, mut t) = (g(), 0.0);
        poser(&mut ge, t);
        images(&mut ge, &mut t, 2);
        ge.oublier_contacts();
        assert!(images(&mut ge, &mut t, 3).iter().all(|x| x.is_empty()));
        assert!(!ge.actif());
    }

    #[test]
    fn contact_annule_sans_effet() {
        let mut g = g();
        let mut t = 0.0;
        g.contact(1, Phase::Debut, (10.0, 10.0), t);
        g.contact(1, Phase::Annule, (10.0, 10.0), t + 20.0);
        assert!(images(&mut g, &mut t, 40).iter().all(|x| x.is_empty()));
    }
}
