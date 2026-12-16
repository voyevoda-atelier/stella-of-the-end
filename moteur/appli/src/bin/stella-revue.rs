//! Revue visuelle de l'histoire : chaque scène est lancée seule depuis le titre (comme
//! `stella-effets-scenes` et le chantier « parcours » : langue choisie, `title_start`), le
//! texte avancé par des clics, et une image est rendue hors écran à chaque changement de
//! décor, de personnage, d'effet ou de mode de texte (pas à chaque réplique), une fois la
//! transition finie et l'état stable. Les images, réduites à 480 × 270, sont rangées en
//! planches légendées (scène, bloc) ; des contrôles automatiques notent les cas suspects.
//!
//! ```text
//! stella-revue --jeu <dossier du jeu> --sortie <dossier> [--scenes a,b,…] [--langue en]
//!              [--max 160] [--mesure]
//! ```
//!
//! Contrôles : écran noir ou blanc hors fondu sans décor noir ou blanc demandé, image du
//! script (`scr.img`) absente de l'affichage, fichier introuvable (manques du rendu et de
//! l'hôte), personnage hors cadre, texte hors de sa zone, transition jamais finie, vidéo
//! figée, scène bloquée.
//!
//! `--mesure` : pas de planches ; temps processeur (préparation et envoi) et temps
//! d'attente du GPU d'une image, mesurés à chaque état capturé et pendant les transitions.
//! `--chaque-image` (avec `--mesure`) : de plus, chaque image de la scène est rendue une
//! fois, comme dans le jeu, chargements compris (`images.tsv` : images lentes ou qui
//! chargent quelque chose ; `images-resume.tsv` : centiles par scène).
//!
//! Tout ce qui sort cite des scènes et des fichiers du jeu : à garder hors des dépôts.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Instant;
use stella_hote::{Config, Moteur, Sortie};
use stella_rendu::geometrie::{Affine, locale};
use stella_rendu::image::{Image, ecrire_png};
use stella_scene::{Couche, Scene};

const BOUTONS: &str = r#"(function()
  local out = {}
  if type(btn) ~= "table" or not btn.name or type(btn[btn.name]) ~= "table" then return "" end
  local p = btn[btn.name].p
  if type(p) ~= "table" then return "" end
  for k, v in pairs(p) do
    if type(k) == "string" and type(v) == "table" and v.id then
      local ok, id = pcall(getBtnID, k)
      out[#out + 1] = tostring(ok and id or "") .. "|" .. tostring(v.p1 or "") .. "|" .. tostring(v.p2 or "")
    end
  end
  return tostring(btn.name) .. "\n" .. table.concat(out, "\n")
end)()"#;

/// Images demandées par le script (`scr.img.<genre>[n] = {idx, path, file}`).
const IMAGES_SCRIPT: &str = r#"(function()
  local o = {}
  if type(scr) ~= "table" or type(scr.img) ~= "table" then return "" end
  for genre, t in pairs(scr.img) do
    if type(t) == "table" and genre ~= "buff" then
      for k, v in pairs(t) do
        if type(v) == "table" and v.idx then
          o[#o + 1] = tostring(genre) .. "|" .. tostring(k) .. "|" .. tostring(v.idx) .. "|" .. tostring(v.file or "")
        end
      end
    end
  end
  return table.concat(o, "\n")
end)()"#;

const L: u32 = 480;
const H: u32 = 270;
const LEGENDE: u32 = 30;
const COLONNES: u32 = 4;
const RANGEES: u32 = 5;

struct Capture {
    image: u64,
    bloc: String,
    vignette: Image,
    alertes: Vec<String>,
}

#[derive(Default)]
struct Releve {
    scene: String,
    fin: String,
    images: u64,
    captures: Vec<Capture>,
    /// (bloc, genre, détail).
    alertes: Vec<(String, String, String)>,
    /// Charge maximale vue : couches visibles, shaders, vidéos, groupes intermédiaires.
    charge: (usize, usize, usize, usize),
    /// Mesures : (bloc, couches, ms processeur, ms d'attente GPU, transition).
    mesures: Vec<(String, usize, f64, f64, bool)>,
    /// `--chaque-image` : (bloc, image, ms processeur, ms GPU, transition, compteurs du rendu).
    images_mesurees: Vec<(String, u64, f64, f64, bool, stella_rendu::gpu::Compteurs)>,
    /// `--empreintes` : (bloc, image, empreinte de l'image présentée).
    empreintes: Vec<(String, u64, u64)>,
    duree: f64,
}

impl Releve {
    fn alerte(&mut self, bloc: &str, genre: &str, detail: String) {
        if !self.alertes.iter().any(|(b, g, d)| b == bloc && g == genre && *d == detail) {
            self.alertes.push((bloc.to_string(), genre.to_string(), detail));
        }
    }
}

fn boutons(m: &Moteur) -> (String, Vec<(String, String, String)>) {
    let t = m.evaluer(BOUTONS);
    let mut l = t.lines();
    let groupe = l.next().unwrap_or("").to_string();
    let v = l
        .filter_map(|x| {
            let mut p = x.splitn(3, '|');
            Some((p.next()?.to_string(), p.next()?.to_string(), p.next()?.to_string()))
        })
        .collect();
    (groupe, v)
}

fn cliquer_couche(m: &Moteur, id: &str) -> bool {
    let base = id.trim_end_matches('.');
    for (c, [x, y, w, h], _) in m.couches_cliquables() {
        if c == base || c.starts_with(&format!("{base}.")) {
            m.cliquer(x + w / 2.0, y + h / 2.0);
            return true;
        }
    }
    false
}

/// Préfixes d'identifiants : `a`, `a.b`, `a.b.c`.
fn ancetres(id: &str) -> Vec<String> {
    let mut v = Vec::new();
    let mut p = String::new();
    for m in id.split('.') {
        if !p.is_empty() {
            p.push('.');
        }
        p.push_str(m);
        v.push(p.clone());
    }
    v
}

/// Visible à l'écran : ni la couche ni un ancêtre n'est caché ou transparent.
fn visible(aff: &BTreeMap<String, Couche>, id: &str) -> bool {
    ancetres(id).iter().all(|a| match aff.get(a) {
        Some(c) => c.visible() && c.nombre_ou("alpha", 255.0) > 0.0,
        None => true,
    })
}

/// Transformation écran d'une couche (ancêtres composés).
fn transformation(aff: &BTreeMap<String, Couche>, id: &str) -> Affine {
    let mut m = Affine::translation(0.0, 0.0);
    for a in ancetres(id) {
        if let Some(c) = aff.get(&a) {
            m = m.puis(&locale(c));
        }
    }
    m
}

fn interface(id: &str) -> bool {
    id.starts_with("1.80") || id.starts_with("500.") || id == "500"
}

/// Ce qui définit un « état » à capturer : images visibles (hors interface ; les couches
/// d'animation par leur seul nom), shaders, vidéos, couche de message et sa fenêtre.
fn signature(sc: &Scene, aff: &BTreeMap<String, Couche>) -> String {
    let mut s = String::new();
    for (id, c) in aff {
        if interface(id) || !visible(aff, id) {
            continue;
        }
        if let Some(f) = &c.fichier {
            if sc.animes.contains_key(id) {
                s.push_str(&format!("{id}=anime;"));
            } else {
                s.push_str(&format!("{id}={f};"));
            }
        }
        if c.fichier.is_none() && c.nombre("width").is_some() && c.nombre("height").is_some() {
            s.push_str(&format!("{id}=aplat:{};", c.proprietes.get("color").map(String::as_str).unwrap_or("0x000000")));
        }
        if let Some(sh) = c.proprietes.get("shader").filter(|x| !x.is_empty()) {
            s.push_str(&format!("{id}:shader={sh};"));
        }
    }
    for (id, v) in &sc.videos {
        s.push_str(&format!("v:{id}={};", v.fichier));
    }
    if let Some(v) = &sc.video {
        s.push_str(&format!("v={};", v.fichier));
    }
    s.push_str(&format!("msg={};mw={}", sc.message_courant.clone().unwrap_or_default(), visible(aff, "1.80.mw") && aff.contains_key("1.80.mw")));
    s
}

fn charge(sc: &Scene, aff: &BTreeMap<String, Couche>) -> (usize, usize, usize, usize) {
    let mut n = (0, 0, 0, 0);
    for (id, c) in aff {
        if !visible(aff, id) {
            continue;
        }
        if c.fichier.is_some() {
            n.0 += 1;
        }
        if c.proprietes.get("shader").is_some_and(|x| !x.is_empty()) {
            n.1 += 1;
        }
        if c.proprietes.get("intermediate_render").is_some_and(|x| x != "0") {
            n.3 += 1;
        }
    }
    n.2 = sc.videos.len() + sc.video.is_some() as usize;
    n
}

/// Réduction 4 × 4 (moyenne) de 1920 × 1080 à 480 × 270 ; tailles quelconques : plus proche.
fn reduire(im: &Image) -> Image {
    let mut p = vec![0u8; (L * H * 4) as usize];
    let (fx, fy) = (im.largeur as f32 / L as f32, im.hauteur as f32 / H as f32);
    let k = fx.round().max(1.0) as u32;
    for y in 0..H {
        for x in 0..L {
            let (x0, y0) = ((x as f32 * fx) as u32, (y as f32 * fy) as u32);
            let mut s = [0u32; 4];
            let mut n = 0;
            for dy in 0..k {
                for dx in 0..k {
                    let (xx, yy) = (x0 + dx, y0 + dy);
                    if xx < im.largeur && yy < im.hauteur {
                        let o = ((yy * im.largeur + xx) * 4) as usize;
                        for c in 0..4 {
                            s[c] += im.pixels[o + c] as u32;
                        }
                        n += 1;
                    }
                }
            }
            let o = ((y * L + x) * 4) as usize;
            for c in 0..4 {
                p[o + c] = (s[c] / n.max(1)) as u8;
            }
        }
    }
    Image { largeur: L, hauteur: H, pixels: p }
}

/// Part des pixels presque noirs et presque blancs.
fn noir_blanc(im: &Image) -> (f64, f64) {
    let (mut n, mut b) = (0u64, 0u64);
    for p in im.pixels.chunks_exact(4) {
        let l = (p[0] as u32 * 299 + p[1] as u32 * 587 + p[2] as u32 * 114) / 1000;
        if l < 10 {
            n += 1;
        } else if l > 245 {
            b += 1;
        }
    }
    let t = (im.pixels.len() / 4) as f64;
    (n as f64 / t, b as f64 / t)
}

/// Écart moyen absolu entre deux images de même taille (0-255).
fn ecart(a: &Image, b: &Image) -> f64 {
    if a.pixels.len() != b.pixels.len() {
        return 255.0;
    }
    let s: u64 = a.pixels.iter().zip(&b.pixels).map(|(x, y)| (*x as i32 - *y as i32).unsigned_abs() as u64).sum();
    s as f64 / a.pixels.len() as f64
}

/// Contrôles sur un état stable (en plus de l'image rendue).
fn controles(m: &Moteur, sc: &Scene, aff: &BTreeMap<String, Couche>, im: &Image) -> Vec<(String, String)> {
    let mut v = Vec::new();
    let e = m.etat.borrow();
    // Écran noir ou blanc sans décor noir ou blanc demandé.
    let (n, b) = noir_blanc(im);
    let fichiers: Vec<String> = aff
        .iter()
        .filter(|(id, _)| !interface(id) && visible(aff, id))
        .filter_map(|(_, c)| match &c.fichier {
            Some(f) => Some(f.to_lowercase()),
            None if c.nombre("width").is_some() && c.nombre("height").is_some() => {
                Some(format!("aplat {}", c.proprietes.get("color").map(String::as_str).unwrap_or("0x000000")))
            }
            None => None,
        })
        .collect();
    let voulu = |mot: &str| {
        fichiers.iter().any(|f| {
            let b = f.rsplit('/').next().unwrap_or("");
            b.starts_with(mot)
                || (mot == "black" && (f == "aplat 0x000000" || f == "aplat 0x000000ff"))
                || (mot == "white" && f.starts_with("aplat 0xffffff"))
        })
    };
    if n > 0.97 && !voulu("black") && !fichiers.is_empty() {
        v.push(("noir".into(), format!("{:.1} % de pixels noirs ; images : {}", n * 100.0, fichiers.join(", "))));
    }
    if n > 0.97 && fichiers.is_empty() && sc.videos.is_empty() && sc.video.is_none() {
        v.push(("noir".into(), "aucune image visible".into()));
    }
    if b > 0.97 && !voulu("white") {
        v.push(("blanc".into(), format!("{:.1} % de pixels blancs ; images : {}", b * 100.0, fichiers.join(", "))));
    }
    // Images demandées par le script, absentes de l'affichage.
    for l in m.evaluer(IMAGES_SCRIPT).lines() {
        let p: Vec<&str> = l.split('|').collect();
        if p.len() != 4 {
            continue;
        }
        let (genre, idx, fichier) = (p[0], p[2], p[3]);
        let sous: Vec<(&String, &Couche)> = aff.iter().filter(|(id, _)| *id == idx || id.starts_with(&format!("{idx}."))).collect();
        let video = sc.videos.keys().any(|k| k == idx || k.starts_with(&format!("{idx}.")));
        let present = if fichier.is_empty() || fichier == "nil" {
            video || sous.iter().any(|(_, c)| c.fichier.is_some() || (c.nombre("width").is_some() && c.nombre("height").is_some()))
        } else {
            let f = fichier.to_lowercase();
            sous.iter().any(|(_, c)| c.fichier.as_deref().is_some_and(|x| x.to_lowercase().rsplit('/').next().unwrap_or("").starts_with(&f)))
                || sc.videos.keys().any(|k| k == idx || k.starts_with(&format!("{idx}.")))
        };
        if !present {
            v.push(("absente".into(), format!("scr.img.{genre} {idx} {fichier}")));
        } else if !sous.iter().any(|(id, _)| visible(aff, id)) {
            v.push(("cachée".into(), format!("scr.img.{genre} {idx} {fichier}")));
        }
    }
    // Personnages hors cadre (moins de 40 % de l'image dans l'écran).
    let (lw, lh) = (sc.largeur as f32, sc.hauteur as f32);
    for (id, c) in aff {
        if !id.contains(".fg.") || c.fichier.is_none() || !visible(aff, id) {
            continue;
        }
        let (w, h) = stella_hote::medias::taille_couche(&e.vfs, c);
        if w <= 0.0 || h <= 0.0 {
            continue;
        }
        let t = transformation(aff, id);
        let coins = [t.appliquer(0.0, 0.0), t.appliquer(w as f32, 0.0), t.appliquer(0.0, h as f32), t.appliquer(w as f32, h as f32)];
        let (x0, x1) = coins.iter().fold((f32::MAX, f32::MIN), |(a, b), p| (a.min(p.0), b.max(p.0)));
        let (y0, y1) = coins.iter().fold((f32::MAX, f32::MIN), |(a, b), p| (a.min(p.1), b.max(p.1)));
        let aire = (x1 - x0) * (y1 - y0);
        let dedans = ((x1.min(lw) - x0.max(0.0)).max(0.0)) * ((y1.min(lh) - y0.max(0.0)).max(0.0));
        if aire > 0.0 && dedans / aire < 0.4 {
            v.push((
                "cadre".into(),
                format!("{id} {} : {:.0} % dans l'écran, boîte {:.0},{:.0} → {:.0},{:.0}", c.fichier.as_deref().unwrap_or(""), dedans / aire * 100.0, x0, y0, x1, y1),
            ));
        }
    }
    v
}

/// Texte sorti de sa zone (`width`, `height` de la police en vigueur, ou de la couche).
fn debordement(sc: &Scene, id: &str) -> Option<String> {
    let msg = sc.messages.get(id)?;
    let g = msg.glyphes.last()?;
    let st = msg.styles.get(g.style)?;
    let n = |k: &str| st.get(k).and_then(|v| v.trim().parse::<f32>().ok());
    let couche = sc.couches.get(id);
    let w = n("width").or_else(|| couche.and_then(|c| c.nombre("width")).map(|x| x as f32));
    let h = n("height").or_else(|| couche.and_then(|c| c.nombre("height")).map(|x| x as f32));
    let largeur = msg.glyphes.iter().filter(|x| x.ligne == g.ligne).map(|x| x.x + x.avance).fold(0.0, f32::max);
    if let Some(w) = w
        && largeur > w + 2.0
    {
        return Some(format!("{id} : ligne {} de {largeur:.0} px pour {w:.0}", g.ligne));
    }
    let taille = n("size").unwrap_or(24.0);
    let ruby = n("rubysize").unwrap_or(0.0);
    let pas = taille + n("spacemiddle").unwrap_or(0.0) + if ruby > 0.0 { ruby + 5.0 } else { 0.0 };
    let bas = n("spacetop").unwrap_or(0.0) + taille * 1.25 + g.ligne as f32 * pas;
    if let Some(h) = h
        && bas > h + 2.0
    {
        return Some(format!("{id} : {} lignes, bas à {bas:.0} px pour {h:.0}", g.ligne + 1));
    }
    None
}

struct Mesureur {
    vue: wgpu::TextureView,
    /// Écran d'un téléphone pliable déplié : la présentation y met l'image à l'échelle, comme le jeu.
    ecran: wgpu::Texture,
    vue_ecran: wgpu::TextureView,
}

/// Taille d'un écran de téléphone pliable déplié (présentation mesurée par `--chaque-image`).
const ECRAN: [u32; 2] = [2400, 1800];

impl Mesureur {
    fn nouveau(r: &stella_rendu::Rendu, l: u32, h: u32) -> Mesureur {
        let t = r.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("mesure"),
            size: wgpu::Extent3d { width: l, height: h, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: stella_rendu::gpu::FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let ecran = r.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("écran"),
            size: wgpu::Extent3d { width: ECRAN[0], height: ECRAN[1], depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: stella_rendu::gpu::FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let vue_ecran = ecran.create_view(&Default::default());
        Mesureur { vue: t.create_view(&Default::default()), ecran, vue_ecran }
    }

    /// Médiane sur 5 rendus : (ms processeur jusqu'à l'envoi, ms d'attente du GPU ensuite).
    fn mesurer(&self, r: &mut stella_rendu::Rendu, vfs: &stella_hote::Etat, sc: &Scene) -> (f64, f64) {
        // Premier rendu : textures chargées hors mesure.
        r.rendre_vers(&vfs.vfs, sc, &self.vue, stella_rendu::gpu::FORMAT);
        let _ = r.device.poll(wgpu::PollType::wait_indefinitely());
        let mut v = Vec::new();
        for _ in 0..5 {
            let t0 = Instant::now();
            r.rendre_vers(&vfs.vfs, sc, &self.vue, stella_rendu::gpu::FORMAT);
            let t1 = Instant::now();
            let _ = r.device.poll(wgpu::PollType::wait_indefinitely());
            let t2 = Instant::now();
            v.push(((t1 - t0).as_secs_f64() * 1000.0, (t2 - t1).as_secs_f64() * 1000.0));
        }
        v.sort_by(|a, b| (a.0 + a.1).total_cmp(&(b.0 + b.1)));
        v[2]
    }

    /// Une image du jeu, présentée à la taille de cet écran (chargements compris) :
    /// (ms processeur, ms GPU, coûts de chargement de ce rendu).
    fn une_image(&self, r: &mut stella_rendu::Rendu, vfs: &stella_hote::Etat, sc: &Scene) -> (f64, f64, stella_rendu::gpu::Compteurs) {
        r.compteurs = Default::default();
        let t0 = Instant::now();
        r.presenter(&vfs.vfs, sc, &self.vue_ecran, stella_rendu::gpu::FORMAT, ECRAN);
        let t1 = Instant::now();
        let _ = r.device.poll(wgpu::PollType::wait_indefinitely());
        let t2 = Instant::now();
        ((t1 - t0).as_secs_f64() * 1000.0, (t2 - t1).as_secs_f64() * 1000.0, r.compteurs)
    }
}

struct Options {
    jeu: PathBuf,
    sortie: PathBuf,
    langue: String,
    max: usize,
    mesure: bool,
    chaque_image: bool,
    /// `--empreintes` : empreinte de l'image présentée, à chaque image d'une transition et
    /// toutes les 10 images sinon (pour vérifier qu'une optimisation ne change rien).
    empreintes: bool,
}

fn une_scene(o: &Options, scene: &str) -> Result<Releve, String> {
    let t0 = Instant::now();
    let mut rel = Releve { scene: scene.to_string(), ..Default::default() };
    let sv = std::env::temp_dir().join(format!("stella-revue-sv-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&sv);
    let m = Moteur::nouveau(Config { achat: stella_hote::ticket::Achat::pour(&o.jeu), dossier_jeu: o.jeu.clone(), dossier_sauvegarde: sv.clone(), plateforme: "windows".into(), section_ini: "WINDOWS".into() })?;
    let (l, h) = {
        let e = m.etat.borrow();
        (e.scene.largeur, e.scene.hauteur)
    };
    let mut rendu = stella_rendu::Rendu::nouveau(l, h)?;
    let mesureur = o.mesure.then(|| Mesureur::nouveau(&rendu, l, h));
    let dt = 1000.0 / 60.0;
    let (mut lance, mut entre, mut au_titre, mut attente, mut arret) = (false, false, 0u32, 0u32, 0u32);
    let (mut sig_courante, mut sig_capturee, mut stable) = (String::new(), String::new(), 0u64);
    let (mut n_rendu, mut n_journal) = (0usize, 0usize);
    let mut glyphes_vus: BTreeMap<String, usize> = BTreeMap::new();
    let mut transition_signalee = false;
    let mut derniere_ip = (String::new(), 0u64);
    // Vidéo : image de l'état capturé, revue 30 images plus tard.
    let mut video_a_revoir: Option<(u64, Image, String)> = None;
    let mut derniere_mesure = 0u64;
    let mut dernier_bloc = String::new();
    let fin = 'boucle: {
        for i in 0..1_500_000u64 {
            m.image(dt).map_err(|e| format!("image {i} : {e}"))?;
            if let Some(s) = m.sortie() {
                break 'boucle match s {
                    Sortie::Quitter(r) => format!("fin demandée par le jeu : {r}"),
                    Sortie::Erreur(r) => format!("erreur : {r}"),
                };
            }
            rel.images = i;
            let ip = m.evaluer("scr and scr.ip and (tostring(scr.ip.file)..'|'..tostring(scr.ip.block)..'|'..tostring(scr.ip.count))");
            let mut morceaux = ip.split('|');
            let (fichier, bloc) = (morceaux.next().unwrap_or("").to_string(), morceaux.next().unwrap_or("").to_string());
            if lance && fichier == scene && !entre {
                entre = true;
                // Manques d'avant la scène (démarrage, titre) : pas les siens.
                n_rendu = rendu.manques.len();
                n_journal = m.etat.borrow().journal.manques.len();
            }
            if entre && fichier != scene && !fichier.is_empty() && fichier != "nil" {
                break 'boucle format!("fin : scène quittée pour {fichier}");
            }
            if entre && o.chaque_image {
                // Comme le jeu (fenetre.rs) : images des blocs à venir décodées à l'avance.
                if bloc != dernier_bloc {
                    let v = m.images_a_venir(2);
                    rendu.precharger(&m.etat.borrow().vfs, v.iter().map(String::as_str));
                    dernier_bloc = bloc.clone();
                }
                let e = m.etat.borrow();
                let (cpu, gpu, k) = mesureur.as_ref().unwrap().une_image(&mut rendu, &e, &e.scene);
                rel.images_mesurees.push((bloc.clone(), i, cpu, gpu, e.scene.transition.is_some(), k));
                if o.empreintes && (e.scene.transition.is_some() || i % 10 == 0) {
                    let im = rendu.lire_texture(&mesureur.as_ref().unwrap().ecran)?;
                    let mut h = std::collections::hash_map::DefaultHasher::new();
                    std::hash::Hash::hash(&im.pixels, &mut h);
                    rel.empreintes.push((bloc.clone(), i, std::hash::Hasher::finish(&h)));
                }
            }
            if entre {
                // Blocage : position du script inchangée pendant 10 minutes de jeu.
                if derniere_ip.0 != ip {
                    derniere_ip = (ip.clone(), i);
                } else if i - derniere_ip.1 > 36_000 {
                    rel.alerte(&bloc, "bloquée", format!("script arrêté en {ip} depuis 10 min (statut {})", m.etat.borrow().statut_script()));
                    break 'boucle "bloquée".into();
                }
                // Manques nouveaux (fichiers introuvables, balises…).
                if rendu.manques.len() > n_rendu {
                    for x in rendu.manques[n_rendu..].to_vec() {
                        rel.alerte(&bloc, "rendu", x);
                    }
                    n_rendu = rendu.manques.len();
                }
                let nouveaux: Vec<String> = {
                    let e = m.etat.borrow();
                    if e.journal.manques.len() > n_journal {
                        n_journal = e.journal.manques.len();
                        e.journal.manques.iter().map(|((c, n), (d, _))| format!("{c} {n} : {d}")).collect()
                    } else {
                        Vec::new()
                    }
                };
                for x in nouveaux {
                    if !rel.alertes.iter().any(|(_, g, d)| g == "hôte" && *d == x) {
                        rel.alerte(&bloc, "hôte", x);
                    }
                }
                let e = m.etat.borrow();
                let sc = &e.scene;
                // Transition qui dépasse sa durée de plus de 3 s.
                match &sc.transition {
                    Some(t) if t.ecoule > t.duree + 3000.0 && !transition_signalee => {
                        transition_signalee = true;
                        let d = format!("type {} de {} ms, {:.0} ms écoulées", t.genre, t.duree, t.ecoule);
                        drop(e);
                        rel.alerte(&bloc, "transition", d);
                        continue;
                    }
                    None => transition_signalee = false,
                    _ => {}
                }
                // Texte hors de sa zone (à chaque nouveau caractère).
                let mut debords = Vec::new();
                for (id, msg) in &sc.messages {
                    let n = msg.glyphes.len();
                    if glyphes_vus.get(id) != Some(&n) {
                        glyphes_vus.insert(id.clone(), n);
                        if n > 0
                            && let Some(d) = debordement(sc, id)
                        {
                            debords.push(d);
                        }
                    }
                }
                let aff = sc.affichage();
                let sig = signature(sc, &aff);
                let mut introuvables = Vec::new();
                if sig != sig_courante {
                    sig_courante = sig.clone();
                    stable = i;
                    // Fichiers d'image affichés : existent-ils (même s'ils ne passent qu'en transition) ?
                    for (id, c) in &aff {
                        if let Some(f) = &c.fichier
                            && (f.is_empty() || !e.vfs.existe(f))
                        {
                            introuvables.push(format!("image {id} : « {f} »"));
                        }
                    }
                }
                // Image de règle de la transition en cours.
                if let Some(t) = &sc.transition
                    && t.genre == 2
                    && let Some(r) = &t.regle
                    && (r.is_empty() || !e.vfs.existe(r))
                {
                    introuvables.push(format!("règle de transition « {r} » (type 2, {} ms)", t.duree));
                }
                let ch = charge(sc, &aff);
                rel.charge = (rel.charge.0.max(ch.0), rel.charge.1.max(ch.1), rel.charge.2.max(ch.2), rel.charge.3.max(ch.3));
                let pret = sc.transition.is_none() && i - stable >= 20 && sig != sig_capturee;
                // Mesure : chaque état capturé, et toutes les 30 images pendant une transition.
                let mesure = o.mesure && (pret || (sc.transition.is_some() && i - derniere_mesure >= 30));
                let revoir = video_a_revoir.as_ref().is_some_and(|(j, _, s)| i >= *j && *s == sig);
                let capture = pret && !o.mesure && rel.captures.len() < o.max && fichier == scene;
                drop(e);
                for d in introuvables {
                    rel.alerte(&bloc, "fichier", d);
                }
                for d in debords {
                    rel.alerte(&bloc, "texte", d);
                }
                if mesure {
                    derniere_mesure = i;
                    let e = m.etat.borrow();
                    let (cpu, gpu) = mesureur.as_ref().unwrap().mesurer(&mut rendu, &e, &e.scene);
                    rel.mesures.push((bloc.clone(), ch.0, cpu, gpu, e.scene.transition.is_some()));
                    if pret {
                        sig_capturee = sig.clone();
                    }
                }
                if revoir {
                    let (_, avant, _) = video_a_revoir.take().unwrap();
                    let e = m.etat.borrow();
                    let im = rendu.rendre_image(&e.vfs, &e.scene)?;
                    drop(e);
                    if ecart(&avant, &im) == 0.0 {
                        rel.alerte(&bloc, "vidéo", "image identique 30 images plus tard".into());
                    }
                } else if video_a_revoir.as_ref().is_some_and(|(_, _, s)| *s != sig) {
                    video_a_revoir = None;
                }
                if capture {
                    sig_capturee = sig.clone();
                    let e = m.etat.borrow();
                    let im = rendu.rendre_image(&e.vfs, &e.scene)?;
                    let aff = e.scene.affichage();
                    let sc = e.scene.clone();
                    drop(e);
                    let ctl = controles(&m, &sc, &aff, &im);
                    let mut alertes = Vec::new();
                    for (g, d) in ctl {
                        alertes.push(g.clone());
                        rel.alerte(&bloc, &g, d);
                    }
                    if !alertes.is_empty() {
                        let d = o.sortie.join("suspects");
                        std::fs::create_dir_all(&d).map_err(|e| e.to_string())?;
                        ecrire_png(&d.join(format!("{scene}-{:03}-{bloc}.png", rel.captures.len())), &im)?;
                    }
                    if !sc.videos.is_empty() || sc.video.is_some() {
                        video_a_revoir = Some((i + 30, Image { largeur: im.largeur, hauteur: im.hauteur, pixels: im.pixels.clone() }, sig.clone()));
                    }
                    rel.captures.push(Capture { image: i, bloc: bloc.clone(), vignette: reduire(&im), alertes });
                }
                if i > 1_400_000 {
                    break 'boucle "arrêt : limite d'images".into();
                }
            }
            // Clics : langue, titre (lancement), texte en attente.
            let statut = m.etat.borrow().statut_script();
            if statut >= 3 {
                let (groupe, bs) = boutons(&m);
                if groupe == "lang"
                    && let Some((id, _, _)) = bs.iter().find(|(_, _, p2)| *p2 == o.langue)
                    && cliquer_couche(&m, id)
                {
                    continue;
                }
                if bs.iter().any(|(_, p1, _)| p1 == "start") {
                    au_titre += 1;
                    if au_titre == 60 {
                        if lance {
                            break 'boucle if entre { "fin : retour au titre".into() } else { "titre revu sans entrer dans la scène".into() };
                        }
                        lance = true;
                        let r = m.evaluer(&format!("title_start({scene:?})"));
                        if r.contains("rror") {
                            break 'boucle format!("title_start : {r}");
                        }
                    }
                    continue;
                }
                au_titre = 0;
                arret += 1;
                if arret >= 120 {
                    m.cliquer(l as f64 / 2.0, h as f64 / 2.0);
                    arret = 0;
                }
            } else {
                arret = 0;
            }
            if statut == 1 {
                attente += 1;
                if attente > 3 {
                    attente = 0;
                    m.cliquer(l as f64 / 2.0, h as f64 / 2.0);
                }
            } else {
                attente = 0;
            }
        }
        "arrêt : limite d'images".into()
    };
    rel.fin = fin;
    rel.duree = t0.elapsed().as_secs_f64();
    let _ = std::fs::remove_dir_all(&sv);
    Ok(rel)
}

/// Planches de 4 × 5 vignettes, légende sous chacune (scène, bloc, image, alertes).
fn planches(o: &Options, rel: &Releve, police: Option<&ab_glyph::FontArc>) -> Result<usize, String> {
    let d = o.sortie.join("planches");
    std::fs::create_dir_all(&d).map_err(|e| e.to_string())?;
    let par = (COLONNES * RANGEES) as usize;
    let (pl, ph) = (COLONNES * L, RANGEES * (H + LEGENDE));
    for (k, lot) in rel.captures.chunks(par).enumerate() {
        let mut im = Image { largeur: pl, hauteur: ph, pixels: vec![0; (pl * ph * 4) as usize] };
        for p in im.pixels.chunks_exact_mut(4) {
            p.copy_from_slice(&[24, 24, 24, 255]);
        }
        for (j, c) in lot.iter().enumerate() {
            let (cx, cy) = ((j as u32 % COLONNES) * L, (j as u32 / COLONNES) * (H + LEGENDE));
            for y in 0..H {
                let s = (y * L * 4) as usize;
                let o2 = (((cy + y) * pl + cx) * 4) as usize;
                im.pixels[o2..o2 + (L * 4) as usize].copy_from_slice(&c.vignette.pixels[s..s + (L * 4) as usize]);
            }
            let texte = format!("{} {} #{} i{}{}", rel.scene, c.bloc, k * par + j, c.image, if c.alertes.is_empty() { String::new() } else { format!(" [{}]", c.alertes.join(",")) });
            let coul = if c.alertes.is_empty() { [230, 230, 230] } else { [255, 90, 90] };
            if let Some(f) = police {
                ecrire_texte(&mut im, f, &texte, cx + 4, cy + H + 22, coul);
            }
        }
        ecrire_png(&d.join(format!("{}-{:02}.png", rel.scene, k + 1)), &im)?;
    }
    Ok(rel.captures.chunks(par).len())
}

fn ecrire_texte(im: &mut Image, f: &ab_glyph::FontArc, t: &str, x0: u32, base: u32, coul: [u8; 3]) {
    let mut x = x0 as f32;
    for c in t.chars() {
        if let Some(tr) = stella_texte::tracer(f, 20.0, c) {
            for yy in 0..tr.hauteur {
                for xx in 0..tr.largeur {
                    let a = tr.couverture[(yy * tr.largeur + xx) as usize] as u32;
                    let (px, py) = (x as i32 + tr.x + xx as i32, base as i32 + tr.y + yy as i32);
                    if a == 0 || px < 0 || py < 0 || px as u32 >= im.largeur || py as u32 >= im.hauteur {
                        continue;
                    }
                    let o = ((py as u32 * im.largeur + px as u32) * 4) as usize;
                    for k in 0..3 {
                        im.pixels[o + k] = ((coul[k] as u32 * a + im.pixels[o + k] as u32 * (255 - a)) / 255) as u8;
                    }
                }
            }
        }
        x += stella_texte::avance(f, 20.0, c);
        if x > (x0 + L - 10) as f32 {
            break;
        }
    }
}

fn principal() -> Result<(), String> {
    let mut a = std::env::args().skip(1);
    let mut o = Options { jeu: PathBuf::new(), sortie: PathBuf::from("revue"), langue: "en".into(), max: 400, mesure: false, chaque_image: false, empreintes: false };
    let mut scenes: Vec<String> = Vec::new();
    while let Some(x) = a.next() {
        let mut val = || a.next().ok_or(format!("valeur manquante après {x}"));
        match x.as_str() {
            "--jeu" => o.jeu = val()?.into(),
            "--sortie" => o.sortie = val()?.into(),
            "--langue" => o.langue = val()?,
            "--max" => o.max = val()?.parse().map_err(|_| "--max")?,
            "--scenes" => scenes = val()?.split(',').filter(|s| !s.is_empty()).map(str::to_string).collect(),
            "--mesure" => o.mesure = true,
            "--chaque-image" => {
                o.mesure = true;
                o.chaque_image = true;
            }
            "--empreintes" => {
                o.mesure = true;
                o.chaque_image = true;
                o.empreintes = true;
            }
            _ => return Err(format!("option inconnue {x}")),
        }
    }
    if o.jeu.as_os_str().is_empty() {
        return Err("usage : stella-revue --jeu <dossier> --sortie <dossier> [--scenes …]".into());
    }
    std::fs::create_dir_all(&o.sortie).map_err(|e| e.to_string())?;
    let vfs = stella_donnees_vfs(&o.jeu)?;
    if scenes.is_empty() {
        // Scripts de `script/` (sauf `pack`, liste d'empaquetage injouable).
        let mut v: BTreeSet<String> = BTreeSet::new();
        for (a, k) in vfs.entrees() {
            let n = vfs.archives[a].entrees[k].nom.to_lowercase();
            if let Some(b) = n.strip_prefix("script/").and_then(|x| x.strip_suffix(".ast")) {
                if b != "pack" {
                    v.insert(b.to_string());
                }
            }
        }
        scenes = v.into_iter().collect();
    }
    let police = vfs.lire("font/sourcehansans-medium.otf").ok().and_then(|o| ab_glyph::FontArc::try_from_vec(o).ok());
    let mut tsv = String::from("scène\tfin\timages\tcaptures\tcouches\tshaders\tvidéos\tgroupes\tdurée (s)\n");
    let mut alertes = String::from("scène\tbloc\tgenre\tdétail\n");
    let mut mesures = String::from("scène\tbloc\tcouches\tms processeur\tms GPU\ttransition\n");
    let mut images = String::from(
        "scène\tbloc\timage\tms processeur\tms GPU\ttransition\tfichiers\tms lecture\tms décodage\tms envoi\tpipelines\tms pipelines\tcibles\tpasses\tvidéos\tms vidéos\tdécodées par les fils\tms attente\n",
    );
    let mut empreintes = String::from("scène\tbloc\timage\tempreinte\n");
    let mut resume = String::from("scène\timages\tmédiane\tp95\tp99\tmax\t> 8,3 ms\t> 16,7 ms\tfichiers\tms lecture\tms décodage\tms envoi\tpipelines\tms pipelines\tdécodées par les fils\tms attente\n");
    for s in &scenes {
        let rel = match une_scene(&o, s) {
            Ok(r) => r,
            Err(e) => {
                eprintln!("{s} : échec : {e}");
                alertes.push_str(&format!("{s}\t\téchec\t{e}\n"));
                continue;
            }
        };
        let np = if o.mesure { 0 } else { planches(&o, &rel, police.as_ref())? };
        eprintln!("{s} : {} ; {} captures, {np} planches, {} alertes, {:.0} s", rel.fin, rel.captures.len(), rel.alertes.len(), rel.duree);
        tsv.push_str(&format!(
            "{s}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{:.0}\n",
            rel.fin,
            rel.images,
            rel.captures.len(),
            rel.charge.0,
            rel.charge.1,
            rel.charge.2,
            rel.charge.3,
            rel.duree
        ));
        for (b, g, d) in &rel.alertes {
            alertes.push_str(&format!("{s}\t{b}\t{g}\t{}\n", d.replace(['\t', '\n'], " ")));
        }
        for (b, n, c, g, t) in &rel.mesures {
            mesures.push_str(&format!("{s}\t{b}\t{n}\t{c:.2}\t{g:.2}\t{}\n", *t as u8));
        }
        if !rel.images_mesurees.is_empty() {
            let mut t: Vec<f64> = rel.images_mesurees.iter().map(|x| x.2 + x.3).collect();
            t.sort_by(f64::total_cmp);
            let c = |q: f64| t[((t.len() - 1) as f64 * q).round() as usize];
            let mut somme = stella_rendu::gpu::Compteurs::default();
            for (b, i, cpu, gpu, tr, k) in &rel.images_mesurees {
                somme.images += k.images;
                somme.ms_lecture += k.ms_lecture;
                somme.ms_decodage += k.ms_decodage;
                somme.ms_envoi += k.ms_envoi;
                somme.pipelines += k.pipelines;
                somme.ms_pipelines += k.ms_pipelines;
                somme.images_fils += k.images_fils;
                somme.ms_attente += k.ms_attente;
                if cpu + gpu > 4.0 || k.images > 0 || k.ms_attente > 0.1 || k.pipelines > 0 || k.cibles > 0 || *tr {
                    images.push_str(&format!(
                        "{s}\t{b}\t{i}\t{cpu:.2}\t{gpu:.2}\t{}\t{}\t{:.2}\t{:.2}\t{:.2}\t{}\t{:.2}\t{}\t{}\t{}\t{:.2}\t{}\t{:.2}\n",
                        *tr as u8,
                        k.images,
                        k.ms_lecture,
                        k.ms_decodage,
                        k.ms_envoi,
                        k.pipelines,
                        k.ms_pipelines,
                        k.cibles,
                        k.passes,
                        k.images_video,
                        k.ms_video,
                        k.images_fils,
                        k.ms_attente
                    ));
                }
            }
            resume.push_str(&format!(
                "{s}\t{}\t{:.2}\t{:.2}\t{:.2}\t{:.2}\t{}\t{}\t{}\t{:.1}\t{:.1}\t{:.1}\t{}\t{:.1}\t{}\t{:.1}\n",
                t.len(),
                c(0.5),
                c(0.95),
                c(0.99),
                t[t.len() - 1],
                t.iter().filter(|x| **x > 8.33).count(),
                t.iter().filter(|x| **x > 16.67).count(),
                somme.images,
                somme.ms_lecture,
                somme.ms_decodage,
                somme.ms_envoi,
                somme.pipelines,
                somme.ms_pipelines,
                somme.images_fils,
                somme.ms_attente
            ));
            std::fs::write(o.sortie.join("images.tsv"), &images).map_err(|e| e.to_string())?;
            for (b, i, h) in &rel.empreintes {
                empreintes.push_str(&format!("{s}\t{b}\t{i}\t{h:016x}\n"));
            }
            if o.empreintes {
                std::fs::write(o.sortie.join("empreintes.tsv"), &empreintes).map_err(|e| e.to_string())?;
            }
            std::fs::write(o.sortie.join("images-resume.tsv"), &resume).map_err(|e| e.to_string())?;
        }
        let suffixe = if o.mesure { "-mesure" } else { "" };
        std::fs::write(o.sortie.join(format!("scenes{suffixe}.tsv")), &tsv).map_err(|e| e.to_string())?;
        std::fs::write(o.sortie.join(format!("alertes{suffixe}.tsv")), &alertes).map_err(|e| e.to_string())?;
        if o.mesure {
            std::fs::write(o.sortie.join("mesures.tsv"), &mesures).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

fn stella_donnees_vfs(jeu: &Path) -> Result<stella_donnees::Vfs, String> {
    stella_donnees::Vfs::ouvrir(jeu).map_err(|e| format!("{}: {e}", jeu.display()))
}

fn main() -> ExitCode {
    match principal() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}
