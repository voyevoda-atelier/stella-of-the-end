//! Rendu hors écran (et dans une fenêtre, par `rendre_vers`) de l'état de scène :
//! couches dans l'ordre d'Artemis, transformations composées, transparence, modes de
//! mélange, aplats, découpes ; transitions par fondu ou par image de règle.

use crate::geometrie::{self, Affine};
use crate::image::Image;
use std::collections::HashMap;
use stella_donnees::vfs::Vfs;
use stella_scene::{Couche, Scene};

pub const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
const PAS: u64 = 256;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Dessin {
    m0: [f32; 4],
    m1: [f32; 4],
    rect: [f32; 4],
    uv: [f32; 4],
    couleur: [f32; 4],
    mode: [f32; 4],
}

struct Tex {
    groupe: wgpu::BindGroup,
    largeur: u32,
    hauteur: u32,
    texture: wgpu::Texture,
    vue: wgpu::TextureView,
}

struct Cible {
    texture: wgpu::Texture,
    vue: wgpu::TextureView,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Melange {
    Normal,
    Ajout,
    Multiplication,
    /// Second passage du mode multiplication : `Cs'(1 - αb)`, pour un fond transparent.
    MultiplicationComplement,
    Ecran,
}

/// Un appel de dessin préparé : une image, ou un groupe (`intermediate_render`) dessiné
/// d'abord dans une texture intermédiaire puis appliqué d'un bloc.
enum Appel {
    Simple { tex: Option<String>, melange: Melange, dessin: Dessin },
    /// `w3c` : `intermediate_render="1"` (mélanges calculés en W3C, pose à un seul alpha) ;
    /// sinon `"2"` (mélange matériel, alpha de la surface a² + A, pose à double alpha).
    Groupe { enfants: Vec<Appel>, melange: Melange, couleur: [f32; 4], w3c: bool },
    /// Image ou groupe posé par un shader de couche (`[lyprop shader=…]`, crate effets) : le
    /// shader remplace le dessin intégré (gris, négatif, couleur, masque ignorés).
    Effet { source: Box<Appel>, effet: stella_effets::Effet, k: stella_effets::catalogue::Constantes, user: Option<String> },
}

/// Appel numéroté : indice de ses uniformes ; pour un groupe, sa texture intermédiaire.
enum Numero {
    Simple(usize),
    Groupe(usize, usize, Vec<Numero>),
}

/// Coûts cumulés depuis la création du rendu (mesures ; remis à zéro par l'appelant).
#[derive(Clone, Copy, Debug, Default)]
pub struct Compteurs {
    /// Images installées (envoyées au GPU ou notées illisibles) ; temps de lecture et de
    /// décodage passés dans le fil de rendu (chargement direct), en ms.
    pub images: u32,
    pub ms_lecture: f64,
    pub ms_decodage: f64,
    /// Dont décodées par les fils de travail, et temps d'attente du fil de rendu pour elles.
    pub images_fils: u32,
    pub ms_attente: f64,
    /// Envois au GPU (création de texture + copie), en ms processeur.
    pub ms_envoi: f64,
    /// Pipelines créés et leur temps en ms processeur.
    pub pipelines: u32,
    pub ms_pipelines: f64,
    /// Cibles intermédiaires créées.
    pub cibles: u32,
    /// Passes de rendu ouvertes (chacune efface puis remplit une cible entière).
    pub passes: u32,
    /// Images de vidéo décodées et envoyées, et leur temps en ms processeur (ouverture
    /// comprise).
    pub images_video: u32,
    pub ms_video: f64,
}

pub struct Rendu {
    pub adaptateur: wgpu::Adapter,
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    largeur: u32,
    hauteur: u32,
    disp_dessin: wgpu::BindGroupLayout,
    disp_texture: wgpu::BindGroupLayout,
    disp_fondu: wgpu::BindGroupLayout,
    pipelines: HashMap<(Melange, wgpu::TextureFormat, bool), wgpu::RenderPipeline>,
    pipeline_fondu: HashMap<wgpu::TextureFormat, wgpu::RenderPipeline>,
    echantillonneur: wgpu::Sampler,
    uniformes: wgpu::Buffer,
    capacite: u64,
    groupe_uniformes: wgpu::BindGroup,
    blanc: Tex,
    textures: HashMap<String, Option<Tex>>,
    /// Date des fichiers du dossier de sauvegarde mis en cache (vignettes) : une partie
    /// écrasée change la date, l'image est relue.
    dates_sauvegarde: HashMap<String, Option<std::time::SystemTime>>,
    cibles: Vec<Cible>,
    polices: stella_texte::Polices,
    /// Polices d'images `<face>_<taille>.rft` (balise `gaiji`), par chemin.
    polices_rft: HashMap<String, Option<std::rc::Rc<stella_effets::rft::PoliceRft>>>,
    cles_glyphes: HashMap<String, Option<String>>,
    /// Vidéos en cours de lecture, par couche (`""` : plein écran) : fichier, image, masque.
    videos: HashMap<String, (String, crate::video::Flux, Option<crate::video::Flux>)>,
    /// Textures intermédiaires des groupes et leurs groupes de liaison.
    intermediaires: Vec<(Cible, wgpu::BindGroup)>,
    /// Shaders de couche (crate effets), leurs uniformes (même tampon, au pas de 256) et
    /// les emplacements du tampon qui portent un `Uniforme` d'effet au lieu d'un `Dessin`.
    effets: stella_effets::gpu::Effets,
    groupe_effets: wgpu::BindGroup,
    uniformes_effets: Vec<(usize, stella_effets::gpu::Uniforme)>,
    /// Fichiers d'image illisibles (signalés une fois).
    pub manques: Vec<String>,
    /// Vrai (défaut, rendu sans fenêtre reproductible) : le décodeur des films est attendu,
    /// délais compris. Faux (fenêtre) : un film plein écran qui n'a pas encore d'image ne
    /// bloque pas l'image ; il ne s'affiche, et son horloge ne part, qu'à sa première image.
    pub attente_bloquante: bool,
    /// Film plein écran en cours (mode non bloquant) : (fichier, instant de sa première image).
    film_depart: Option<(String, f64)>,
    /// Version mobile encore à essayer pour le film plein écran en attente.
    film_secours: Option<String>,
    /// Films plein écran arrivés à leur première image depuis l'appel précédent.
    demarres: Vec<String>,
    /// Faux par défaut. Vrai (fenêtre avec sortie son) : un film plein écran qui a une
    /// piste son ne démarre qu'avec un peu de son décodé d'avance (voir
    /// [`Rendu::son_pret`]), pour que le son parte avec la première image, sans trou.
    pub attendre_son: bool,
    /// Son du film plein écran en attente de départ (remis à zéro à chaque ouverture).
    son_film: SonFilm,
    /// Vidéos qui n'ont pas pu s'ouvrir ou se décoder : (fichier, raison), vidé par
    /// [`Rendu::videos_illisibles`].
    illisibles: Vec<(String, String)>,
    /// Films convertis remplacés par leur version mobile : (film, remplaçant, raison), vidé
    /// par [`Rendu::films_remplaces`].
    remplaces: Vec<(String, String, String)>,
    pub compteurs: Compteurs,
    /// Lecture et décodage des images dans des fils de travail (créé au premier besoin).
    chargeur: Option<crate::chargeur::Chargeur>,
    /// Numéro du rendu en cours, et dernier rendu où chaque image de fichier a servi.
    numero: u64,
    usage: HashMap<String, u64>,
    /// Octets (RGBA) des textures d'images de fichiers gardées, et leur borne : au-delà,
    /// les moins récemment utilisées sont oubliées (relues au besoin, à l'identique).
    octets_textures: usize,
    pub budget_textures: usize,
    /// Version des textures dont le contenu change sous le même nom : vidéos (mises à jour
    /// sur place à chaque image) et vignettes du dossier de sauvegarde (relues quand le
    /// fichier change).
    versions: HashMap<String, u64>,
    /// Empreinte de ce que contient chacune des trois cibles (appels, uniformes,
    /// textures) : un dessin identique au précédent dans la même cible est sauté.
    empreintes: [Option<Vec<u8>>; 3],
    /// Uniformes du fondu et groupe de liaison (refait si l'image de règle change).
    tampon_fondu: wgpu::Buffer,
    groupe_fondu: Option<(Option<String>, wgpu::BindGroup)>,
    /// Présentation : uniformes et groupes de liaison (cible 0), créés une fois.
    tampon_presentation: wgpu::Buffer,
    groupe_presentation: wgpu::BindGroup,
    groupe_cible0: wgpu::BindGroup,
    /// Vidéos de couche qui n'ont pu s'ouvrir : (couche, fichier), pas réessayées (un
    /// décodeur muet coûterait son délai à chaque image).
    echecs: std::collections::HashSet<(String, String)>,
}

/// Attente la plus longue du son d'un film plein écran, une fois son image 0 prête.
pub const ATTENTE_SON_MAX: std::time::Duration = std::time::Duration::from_secs(2);

/// État du son du film plein écran avant son départ.
#[derive(Default)]
struct SonFilm {
    /// Instant où l'image 0 a été prête.
    image0: Option<std::time::Instant>,
    /// Piste cédée par [`Rendu::sortir_audio`].
    cede: bool,
    /// Avance de son suffisante ([`Rendu::son_pret`]).
    pret: bool,
}

fn creer_cible(device: &wgpu::Device, l: u32, h: u32, nom: &str) -> Cible {
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some(nom),
        size: wgpu::Extent3d { width: l, height: h, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    let vue = texture.create_view(&Default::default());
    Cible { texture, vue }
}

/// Fin de la clé (§v, décodeurs) d'une vidéo de couche sortante.
const SORTANTE: &str = "\u{1}";

fn cle_sortante(id: &str) -> String {
    format!("{id}{SORTANTE}")
}

impl Rendu {
    /// Vidéos qui n'ont pas pu s'ouvrir ou se décoder depuis l'appel précédent : (fichier,
    /// raison). À passer à `Moteur::video_illisible` pour que le script n'attende pas la fin
    /// d'une vidéo plein écran qui ne s'affichera pas.
    pub fn videos_illisibles(&mut self) -> Vec<(String, String)> {
        std::mem::take(&mut self.illisibles)
    }

    /// Films convertis qui n'ont pas donné leur première image et que la version mobile
    /// remplace depuis l'appel précédent : (film, remplaçant, raison), pour le journal.
    pub fn films_remplaces(&mut self) -> Vec<(String, String, String)> {
        std::mem::take(&mut self.remplaces)
    }

    /// Films plein écran (mode non bloquant) arrivés à leur première image depuis l'appel
    /// précédent : à passer à `Moteur::video_demarree`, qui fait partir leur horloge.
    pub fn films_demarres(&mut self) -> Vec<String> {
        std::mem::take(&mut self.demarres)
    }

    /// Pistes son des vidéos ouvertes depuis l'appel précédent, par couche (`""` : plein
    /// écran) ; chacune n'est rendue qu'une fois (le son va ensuite au mélangeur).
    pub fn sortir_audio(&mut self) -> Vec<(String, crate::video::PisteAudio)> {
        let v: Vec<_> = self.videos.iter_mut().filter_map(|(id, (_, f, _))| f.audio.take().map(|p| (id.clone(), p))).collect();
        if v.iter().any(|(id, _)| id.is_empty()) {
            self.son_film.cede = true;
        }
        v
    }

    /// Le son du film plein écran a assez d'avance (dit par la boucle, qui tient le
    /// mélangeur) : le film peut démarrer.
    pub fn son_pret(&mut self) {
        self.son_film.pret = true;
    }

    /// GPU sans surface (rendu hors écran).
    pub fn nouveau(largeur: u32, hauteur: u32) -> Result<Rendu, String> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        Self::avec_instance(&instance, None, largeur, hauteur)
    }

    pub fn avec_instance(instance: &wgpu::Instance, surface: Option<&wgpu::Surface<'_>>, largeur: u32, hauteur: u32) -> Result<Rendu, String> {
        let adaptateur = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            force_fallback_adapter: false,
            compatible_surface: surface,
            apply_limit_buckets: false,
        }))
        .map_err(|e| format!("adaptateur GPU : {e}"))?;
        let mut limites = wgpu::Limits::default();
        limites.max_texture_dimension_2d = adaptateur.limits().max_texture_dimension_2d;
        let (device, queue) = pollster::block_on(adaptateur.request_device(&wgpu::DeviceDescriptor {
            label: Some("stella"),
            required_limits: limites,
            ..Default::default()
        }))
        .map_err(|e| format!("appareil GPU : {e}"))?;

        let echantillonneur = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("linéaire"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let disp_dessin = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("dessin"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: true,
                    min_binding_size: wgpu::BufferSize::new(std::mem::size_of::<Dessin>() as u64),
                },
                count: None,
            }],
        });
        let tex_entree = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let ech_entree = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
            count: None,
        };
        let disp_texture = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("texture"),
            entries: &[tex_entree(0), ech_entree(1)],
        });
        let disp_fondu = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("fondu"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
                    count: None,
                },
                tex_entree(1),
                tex_entree(2),
                tex_entree(3),
                ech_entree(4),
            ],
        });
        let capacite = 256;
        let uniformes = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("uniformes"),
            size: capacite * PAS,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let groupe_uniformes = Self::groupe_uniformes(&device, &disp_dessin, &uniformes);
        let effets = stella_effets::gpu::Effets::nouveau(&device, Some(&disp_texture));
        let groupe_effets = effets.groupe_uniformes(&device, &uniformes);
        let blanc = Self::envoyer(&device, &queue, &disp_texture, &echantillonneur, &Image { largeur: 1, hauteur: 1, pixels: vec![255; 4] });
        let cibles: Vec<Cible> = (0..3).map(|i| creer_cible(&device, largeur, hauteur, &format!("cible {i}"))).collect();
        let tampon_fondu = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("fondu"),
            size: 16,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let tampon_presentation = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("présentation"),
            size: PAS,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let groupe_presentation = Self::groupe_uniformes(&device, &disp_dessin, &tampon_presentation);
        let groupe_cible0 = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("cible 0"),
            layout: &disp_texture,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&cibles[0].vue) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&echantillonneur) },
            ],
        });
        let mut r = Rendu {
            adaptateur,
            device,
            queue,
            largeur,
            hauteur,
            disp_dessin,
            disp_texture,
            disp_fondu,
            pipelines: HashMap::new(),
            pipeline_fondu: HashMap::new(),
            echantillonneur,
            uniformes,
            capacite,
            groupe_uniformes,
            blanc,
            textures: HashMap::new(),
            dates_sauvegarde: HashMap::new(),
            cibles,
            polices: Default::default(),
            polices_rft: Default::default(),
            cles_glyphes: HashMap::new(),
            videos: HashMap::new(),
            intermediaires: Vec::new(),
            effets,
            groupe_effets,
            uniformes_effets: Vec::new(),
            manques: Vec::new(),
            compteurs: Compteurs::default(),
            chargeur: None,
            numero: 0,
            usage: HashMap::new(),
            octets_textures: 0,
            budget_textures: 384 << 20,
            versions: HashMap::new(),
            empreintes: [None, None, None],
            tampon_fondu,
            groupe_fondu: None,
            tampon_presentation,
            groupe_presentation,
            groupe_cible0,
            illisibles: Vec::new(),
            remplaces: Vec::new(),
            echecs: Default::default(),
            attente_bloquante: true,
            film_depart: None,
            film_secours: None,
            demarres: Vec::new(),
            attendre_son: false,
            son_film: SonFilm::default(),
        };
        // Pipelines créés d'avance (format des cibles) : aucun à créer en cours de jeu.
        r.prechauffer(FORMAT);
        r.compteurs = Compteurs::default();
        Ok(r)
    }

    /// Crée tous les pipelines pour des cibles au format `format` (celui de la surface de
    /// la fenêtre, par exemple), pour qu'aucun ne soit compilé pendant le jeu.
    pub fn prechauffer(&mut self, format: wgpu::TextureFormat) {
        for m in [Melange::Normal, Melange::Ajout, Melange::Multiplication, Melange::MultiplicationComplement, Melange::Ecran] {
            for w3c in [false, true] {
                self.pipeline(m, format, w3c);
            }
        }
        self.pipeline_fondu(format);
        self.effets.pipeline(&self.device, format, Some(stella_effets::gpu::Melange::Normal));
    }

    /// Fait lire et décoder à l'avance, hors du fil de rendu, des images de l'archive
    /// (celles des blocs à venir, par exemple). Sans effet sur l'image rendue.
    pub fn precharger<'a>(&mut self, vfs: &Vfs, chemins: impl IntoIterator<Item = &'a str>) {
        self.demander(vfs, chemins, false);
    }

    fn demander<'a>(&mut self, vfs: &Vfs, chemins: impl IntoIterator<Item = &'a str>, urgent: bool) {
        for c in chemins {
            let bas = c.to_ascii_lowercase();
            // Les vignettes du dossier de sauvegarde changent sous le même nom : lues ici.
            if !(bas.ends_with(".png") || bas.ends_with(".jpg")) || self.textures.contains_key(c) || vfs.chemin_sauvegarde(c).is_some() {
                continue;
            }
            let ch = self.chargeur.get_or_insert_with(|| {
                let fils = std::thread::available_parallelism().map(|n| n.get().saturating_sub(1)).unwrap_or(1).clamp(1, 3);
                crate::chargeur::Chargeur::nouveau(vfs.dossier.clone(), fils)
            });
            ch.demander(c, urgent);
        }
    }

    /// Envoie au GPU une image lue (ou note l'erreur), comme un chargement direct.
    fn installer(&mut self, chemin: &str, r: crate::chargeur::Resultat, fil: bool) {
        self.compteurs.images += 1;
        if fil {
            self.compteurs.images_fils += 1;
        } else {
            self.compteurs.ms_lecture += r.ms_lecture;
            self.compteurs.ms_decodage += r.ms_decodage;
        }
        let t = match r.image {
            Ok(im) => {
                let t0 = std::time::Instant::now();
                let t = Self::envoyer(&self.device, &self.queue, &self.disp_texture, &self.echantillonneur, &im);
                self.compteurs.ms_envoi += t0.elapsed().as_secs_f64() * 1000.0;
                self.octets_textures += im.pixels.len();
                Some(t)
            }
            Err(e) => {
                self.manques.push(format!("{chemin} : {e}"));
                None
            }
        };
        self.textures.insert(chemin.to_string(), t);
    }

    /// Oublie les images de fichiers les moins récemment utilisées tant que leurs textures
    /// dépassent le budget (jamais celles du rendu en cours, ni caractères ni vidéos).
    fn borner_textures(&mut self) {
        if self.octets_textures <= self.budget_textures {
            return;
        }
        let mut v: Vec<(u64, String)> = self.usage.iter().filter(|(_, n)| **n < self.numero).map(|(c, n)| (*n, c.clone())).collect();
        v.sort();
        for (_, c) in v {
            if self.octets_textures <= self.budget_textures {
                break;
            }
            self.oublier_texture(&c);
        }
    }

    fn groupe_uniformes(device: &wgpu::Device, disp: &wgpu::BindGroupLayout, tampon: &wgpu::Buffer) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("uniformes"),
            layout: disp,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                    buffer: tampon,
                    offset: 0,
                    size: wgpu::BufferSize::new(std::mem::size_of::<Dessin>() as u64),
                }),
            }],
        })
    }

    fn envoyer(device: &wgpu::Device, queue: &wgpu::Queue, disp: &wgpu::BindGroupLayout, ech: &wgpu::Sampler, im: &Image) -> Tex {
        let taille = wgpu::Extent3d { width: im.largeur, height: im.hauteur, depth_or_array_layers: 1 };
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: taille,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FORMAT,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        queue.write_texture(
            wgpu::TexelCopyTextureInfo { texture: &texture, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            &im.pixels,
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(im.largeur * 4), rows_per_image: Some(im.hauteur) },
            taille,
        );
        let vue = texture.create_view(&Default::default());
        let groupe = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: disp,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&vue) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(ech) },
            ],
        });
        Tex { groupe, largeur: im.largeur, hauteur: im.hauteur, texture, vue }
    }

    /// Texture d'un fichier de l'archive (gardée en cache ; `None` si illisible).
    fn texture(&mut self, vfs: &Vfs, chemin: &str) -> Option<&Tex> {
        let sauvegarde = vfs.chemin_sauvegarde(chemin);
        if let Some(p) = &sauvegarde {
            let date = std::fs::metadata(p).and_then(|m| m.modified()).ok();
            if self.dates_sauvegarde.get(chemin) != Some(&date) {
                self.oublier_texture(chemin);
                self.dates_sauvegarde.insert(chemin.to_string(), date);
                // Même nom, contenu nouveau : les empreintes des cibles doivent changer.
                *self.versions.entry(chemin.to_string()).or_insert(0) += 1;
            }
        }
        if !self.textures.contains_key(chemin) {
            // Préparée par un fil de travail (attendue si elle est en cours), sinon lue ici ;
            // une erreur d'un fil est refaite ici, pour le même message.
            let t0 = std::time::Instant::now();
            let pris = self.chargeur.as_mut().and_then(|c| c.prendre(chemin));
            self.compteurs.ms_attente += t0.elapsed().as_secs_f64() * 1000.0;
            match pris {
                Some(r) if r.image.is_ok() => self.installer(chemin, r, true),
                _ => self.installer(chemin, crate::chargeur::charger(vfs, chemin), false),
            }
        }
        if !chemin.starts_with('§') {
            match self.usage.get_mut(chemin) {
                Some(n) => *n = self.numero,
                None => {
                    self.usage.insert(chemin.to_string(), self.numero);
                }
            }
        }
        self.textures.get(chemin).and_then(|t| t.as_ref())
    }

    /// Retire une texture d'image de fichier du cache (son octet compte compris).
    fn oublier_texture(&mut self, chemin: &str) {
        self.usage.remove(chemin);
        if let Some(Some(t)) = self.textures.remove(chemin)
            && !chemin.starts_with('§')
        {
            self.octets_textures -= (t.largeur * t.hauteur * 4) as usize;
        }
    }

    /// Application en arrière-plan (`true`) ou de retour : les fils de décodage des images
    /// se taisent puis reprennent. Sans effet sur l'image rendue.
    pub fn suspendre_chargement(&mut self, oui: bool) {
        if let Some(c) = &self.chargeur {
            c.suspendre(oui);
        }
    }

    /// Octets (RGBA) des images gardées : textures d'images de fichiers, images décodées
    /// d'avance pas encore envoyées au GPU.
    pub fn octets_images(&self) -> (usize, usize) {
        (self.octets_textures, self.chargeur.as_ref().map_or(0, |c| c.octets_prets()))
    }

    /// Oublie les textures (à appeler de temps en temps pour borner la mémoire).
    pub fn vider_cache(&mut self) {
        if let Some(c) = &mut self.chargeur {
            c.vider();
        }
        self.textures.clear();
        self.dates_sauvegarde.clear();
        self.cles_glyphes.clear();
        self.usage.clear();
        self.octets_textures = 0;
        self.empreintes = [None, None, None];
    }

    /// `w3c` : cible d'un groupe `intermediate_render="1"` ; sinon écran ou groupe `"2"`.
    fn pipeline(&mut self, m: Melange, format: wgpu::TextureFormat, w3c: bool) -> &wgpu::RenderPipeline {
        let (device, dd, dt) = (&self.device, &self.disp_dessin, &self.disp_texture);
        let compteurs = &mut self.compteurs;
        self.pipelines.entry((m, format, w3c)).or_insert_with(|| {
            let t0 = std::time::Instant::now();
            let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("couches"),
                source: wgpu::ShaderSource::Wgsl(include_str!("couches.wgsl").into()),
            });
            let disposition = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("couches"),
                bind_group_layouts: &[Some(dd), Some(dt)],
                immediate_size: 0,
            });
            use wgpu::BlendFactor as F;
            let composante = |src, dst| wgpu::BlendComponent { src_factor: src, dst_factor: dst, operation: wgpu::BlendOperation::Add };
            let blend = match m {
                Melange::Normal => wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING,
                // Formules W3C en alpha prémultiplié, exactes aussi dans un groupe transparent ;
                // sur un fond opaque, mêmes couleurs qu'avant. Alpha : « par-dessus ».
                // Ajout : somme bornée (plus-lighter).
                Melange::Ajout => wgpu::BlendState { color: composante(F::One, F::One), alpha: composante(F::One, F::One) },
                // Multiplication : Cs'Cb' + Cb'(1 - αs) (fond gardé), puis Cs'(1 - αb).
                Melange::Multiplication => {
                    wgpu::BlendState { color: composante(F::Dst, F::OneMinusSrcAlpha), alpha: composante(F::Zero, F::One) }
                }
                Melange::MultiplicationComplement => {
                    wgpu::BlendState { color: composante(F::OneMinusDstAlpha, F::One), alpha: composante(F::One, F::OneMinusSrcAlpha) }
                }
                // Écran : Cs' + Cb' - Cs'Cb'.
                Melange::Ecran => wgpu::BlendState { color: composante(F::One, F::OneMinusSrc), alpha: composante(F::One, F::OneMinusSrcAlpha) },
            };
            // Écran et groupe "2" : état de mélange de l'original, alpha toujours
            // SRC_ALPHA + ONE ; le shader rend a, la surface reçoit donc a² + A (borné).
            let blend = if w3c { blend } else { wgpu::BlendState { color: blend.color, alpha: composante(F::SrcAlpha, F::One) } };
            let p = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("couches"),
                layout: Some(&disposition),
                vertex: wgpu::VertexState { module: &module, entry_point: Some("vs_main"), compilation_options: Default::default(), buffers: &[] },
                primitive: wgpu::PrimitiveState { topology: wgpu::PrimitiveTopology::TriangleStrip, ..Default::default() },
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some("fs_main"),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState { format, blend: Some(blend), write_mask: wgpu::ColorWrites::ALL })],
                }),
                multiview_mask: None,
                cache: None,
            });
            compteurs.pipelines += 1;
            compteurs.ms_pipelines += t0.elapsed().as_secs_f64() * 1000.0;
            p
        })
    }

    fn pipeline_fondu(&mut self, format: wgpu::TextureFormat) -> &wgpu::RenderPipeline {
        let (device, df) = (&self.device, &self.disp_fondu);
        self.pipeline_fondu.entry(format).or_insert_with(|| {
            let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("fondu"),
                source: wgpu::ShaderSource::Wgsl(include_str!("fondu.wgsl").into()),
            });
            let disposition =
                device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("fondu"), bind_group_layouts: &[Some(df)], immediate_size: 0 });
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("fondu"),
                layout: Some(&disposition),
                vertex: wgpu::VertexState { module: &module, entry_point: Some("vs_plein"), compilation_options: Default::default(), buffers: &[] },
                primitive: wgpu::PrimitiveState { topology: wgpu::PrimitiveTopology::TriangleStrip, ..Default::default() },
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some("fs_fondu"),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState { format, blend: None, write_mask: wgpu::ColorWrites::ALL })],
                }),
                multiview_mask: None,
                cache: None,
            })
        })
    }

    /// Prépare les appels de dessin d'un ensemble de couches.
    /// Ferme les vidéos que la scène ne montre plus (film plein écran fini ou passé, couche
    /// effacée) : sans cela leur fil de décodage, leurs décodeurs (MediaCodec sur Android) et
    /// leurs images d'avance restent jusqu'à la vidéo suivante du même emplacement.
    fn fermer_videos_finies(&mut self, scene: &Scene) {
        let sortantes = scene.transition.as_ref().map_or(&scene.sortantes, |t| &t.sortantes);
        // Une vidéo de couche qui passe du côté sortant garde son décodeur et sa texture, sous
        // une autre clé : la couche recréée peut avoir la sienne sous le même identifiant.
        for (id, v) in &sortantes.videos {
            let cle = cle_sortante(id);
            if self.videos.get(&cle).is_some_and(|(f, _, _)| f == &v.fichier)
                || scene.videos.get(id).is_some_and(|n| n == v)
                || self.videos.get(id).is_none_or(|(f, _, _)| f != &v.fichier)
            {
                continue;
            }
            if let Some(x) = self.videos.remove(id) {
                self.videos.insert(cle.clone(), x);
            }
            let (de, vers) = (format!("§v|{id}"), format!("§v|{cle}"));
            if let Some(t) = self.textures.remove(&de) {
                self.textures.insert(vers.clone(), t);
            }
            if let Some(n) = self.versions.remove(&de) {
                self.versions.insert(vers, n);
            }
            self.empreintes = [None, None, None];
        }
        let finies: Vec<String> = self
            .videos
            .iter()
            .filter(|(id, (f, _, _))| {
                let v = if id.is_empty() { scene.video.as_ref().filter(|v| v.couche.is_none()) } else {
                    match id.strip_suffix(SORTANTE) {
                        Some(id) => sortantes.videos.get(id),
                        None => scene.videos.get(id.as_str()),
                    }
                };
                v.is_none_or(|v| &v.fichier != f)
            })
            .map(|(id, _)| id.clone())
            .collect();
        for id in finies {
            self.videos.remove(&id);
            let cle = format!("§v|{id}");
            self.textures.remove(&cle);
            // Rien ne reste du film : ni texture ni version ; et comme une vidéo rouverte sous
            // le même nom repart de la version 1, aucune empreinte de cible ne doit survivre.
            if self.versions.remove(&cle).is_some() {
                self.empreintes = [None, None, None];
            }
            if id.is_empty() {
                self.film_depart = None;
            }
        }
    }

    /// `sortantes` : pour l'arbre affiché, les couches que le script a déjà remplacées.
    fn preparer(
        &mut self,
        vfs: &Vfs,
        couches: &std::collections::BTreeMap<String, Couche>,
        sortantes: Option<&stella_scene::Sortantes>,
        scene: &Scene,
    ) -> Vec<Appel> {
        self.fermer_videos_finies(scene);
        let mut ids: Vec<&String> = couches.keys().collect();
        ids.sort_by(|a, b| stella_scene::couche::comparer_ids(a, b));
        // Repère monde, alpha cumulé, visibilité cumulée, par identifiant.
        let mut monde: HashMap<&str, (Affine, f32, bool)> = HashMap::new();
        let (l, h) = (self.largeur as f32, self.hauteur as f32);
        let ecran = Affine { a: 2.0 / l, b: 0.0, c: 0.0, d: -2.0 / h, e: -1.0, f: 1.0 };
        // Groupes ouverts : (identifiant, appels du niveau du dessous, mélange, couleur).
        let mut pile: Vec<(String, Vec<Appel>, Melange, [f32; 4], bool)> = Vec::new();
        let mut appels = Vec::new();
        for id in ids {
            while let Some((g, _, _, _, _)) = pile.last() {
                if stella_scene::couche::est_dans(id, g) {
                    break;
                }
                let (g, dessous, melange, couleur, w3c) = pile.pop().unwrap();
                let enfants = std::mem::replace(&mut appels, dessous);
                let a = self.avec_effet(Appel::Groupe { enfants, melange, couleur, w3c }, &couches[&g], couches, scene, vfs);
                appels.push(a);
            }
            let c = &couches[id];
            // Parent le plus proche qui existe.
            let mut p = stella_scene::couche::parent(id);
            let base = loop {
                match p {
                    Some(x) => {
                        if let Some(v) = monde.get(x) {
                            break *v;
                        }
                        p = stella_scene::couche::parent(x);
                    }
                    None => break (Affine::IDENTITE, 1.0, true),
                }
            };
            let m = base.0.puis(&geometrie::locale(c));
            let alpha = base.1 * (c.nombre_ou("alpha", 255.0) as f32 / 255.0).clamp(0.0, 1.0);
            let visible = base.2 && c.visible();
            monde.insert(id.as_str(), (m, alpha, visible));
            if !visible || alpha <= 0.0 {
                continue;
            }
            let mut mult: [f32; 4] = c.proprietes.get("colormultiply").and_then(|v| geometrie::couleur(v)).unwrap_or([1.0; 4]);
            mult[3] = alpha;
            let mode = [
                0.0,
                if c.nombre_ou("grayscale", 0.0) != 0.0 { 1.0 } else { 0.0 },
                if c.nombre_ou("negative", 0.0) != 0.0 { 1.0 } else { 0.0 },
                0.0,
            ];
            let melange = match c.proprietes.get("layermode").map(String::as_str) {
                Some("add") => Melange::Ajout,
                Some("multiply") => Melange::Multiplication,
                Some("screen") => Melange::Ecran,
                _ => Melange::Normal,
            };
            let groupe = c.nombre_ou("intermediate_render", 0.0) != 0.0;
            let (melange, alpha) = if groupe {
                // Le mélange, l'alpha et la couleur de la couche s'appliquent au groupe entier.
                let w3c = c.nombre_ou("intermediate_render", 0.0) == 1.0;
                pile.push((id.clone(), std::mem::take(&mut appels), melange, mult, w3c));
                monde.insert(id.as_str(), (m, 1.0, visible));
                mult = [1.0; 4];
                (Melange::Normal, 1.0)
            } else {
                (melange, alpha)
            };
            let mm = ecran.puis(&m);
            let (m0, m1) = ([mm.a, mm.b, mm.c, mm.d], [mm.e, mm.f, 0.0, 0.0]);
            let n_avant = appels.len();
            let sortante = sortantes.filter(|s| s.couches.contains(id));
            let video = match sortante {
                Some(s) => s.videos.get(id).map(|v| (cle_sortante(id), v)),
                None => scene.videos.get(id).map(|v| (id.clone(), v)),
            };
            if let Some((cle, v)) = video {
                if let Some((w, h)) = self.image_video(vfs, &cle, v, scene.temps) {
                    let (rect, uv) = match geometrie::decoupe(c) {
                        Some([x, y, cw, ch]) => ([0.0, 0.0, cw, ch], [x / w, y / h, (x + cw) / w, (y + ch) / h]),
                        None => ([0.0, 0.0, w, h], [0.0, 0.0, 1.0, 1.0]),
                    };
                    appels.push(Appel::Simple { tex: Some(format!("§v|{cle}")), melange, dessin: Dessin { m0, m1, rect, uv, couleur: mult, mode } });
                }
            } else {
            let fichier = c.fichier.clone().filter(|f| {
                let f = f.to_ascii_lowercase();
                f.ends_with(".png") || f.ends_with(".jpg")
            });
            if let Some(f) = fichier {
                let Some(t) = self.texture(vfs, &f) else { continue };
                let (tw, th) = (t.largeur as f32, t.hauteur as f32);
                let (rect, uv) = match geometrie::decoupe(c) {
                    Some([x, y, w, hh]) => ([0.0, 0.0, w, hh], [x / tw, y / th, (x + w) / tw, (y + hh) / th]),
                    None => ([0.0, 0.0, tw, th], [0.0, 0.0, 1.0, 1.0]),
                };
                appels.push(Appel::Simple { tex: Some(f), melange, dessin: Dessin { m0, m1, rect, uv, couleur: mult, mode } });
            } else if c.fichier.is_none()
                && let (Some(w), Some(hh)) = (c.nombre("width"), c.nombre("height"))
            {
                let coul = c.proprietes.get("color").and_then(|v| geometrie::couleur(v)).unwrap_or([0.0, 0.0, 0.0, 1.0]);
                let couleur = [coul[0] * mult[0], coul[1] * mult[1], coul[2] * mult[2], coul[3] * alpha];
                if couleur[3] > 0.0 {
                    let mode = [1.0, mode[1], mode[2], 0.0];
                    appels.push(Appel::Simple {
                        tex: None,
                        melange,
                        dessin: Dessin { m0, m1, rect: [0.0, 0.0, w as f32, hh as f32], uv: [0.0; 4], couleur, mode },
                    });
                }
            }
            }
            if !groupe
                && n_avant < appels.len()
                && let Some(Appel::Simple { tex: Some(_), .. }) = appels.last()
            {
                let a = appels.pop().unwrap();
                let a = self.avec_effet(a, c, couches, scene, vfs);
                appels.push(a);
            }
            if let Some(msg) = scene.messages.get(id.as_str())
                && !msg.glyphes.is_empty()
            {
                self.texte(vfs, msg, scene.temps, &mm, alpha, &mut appels);
            }
        }
        while let Some((g, dessous, melange, couleur, w3c)) = pile.pop() {
            let enfants = std::mem::replace(&mut appels, dessous);
            let a = self.avec_effet(Appel::Groupe { enfants, melange, couleur, w3c }, &couches[&g], couches, scene, vfs);
            appels.push(a);
        }
        if let Some(v) = scene.video.as_ref().filter(|v| v.couche.is_none())
            && let Some((w, h)) = self.image_video(vfs, "", v, scene.temps)
        {
            // Vidéo plein écran : par-dessus tout, à la taille de l'écran.
            let s = (l / w).min(h.max(1.0).recip() * self.hauteur as f32);
            let (dw, dh) = (w * s, h * s);
            let m = ecran.puis(&Affine::translation((l - dw) / 2.0, (self.hauteur as f32 - dh) / 2.0)).puis(&Affine::echelle(s, s));
            appels.push(Appel::Simple {
                tex: Some("§v|".into()),
                melange: Melange::Normal,
                dessin: Dessin { m0: [m.a, m.b, m.c, m.d], m1: [m.e, m.f, 0.0, 0.0], rect: [0.0, 0.0, w, h], uv: [0.0, 0.0, 1.0, 1.0], couleur: [1.0; 4], mode: [0.0; 4] },
            });
        }
        appels
    }

    /// Film plein écran sans attente : ouvre le film (puis sa version mobile s'il échoue
    /// avant sa première image), le fait avancer jusqu'à l'image 0 sans bloquer. Vrai quand
    /// l'image 0 est là.
    fn preparer_film(&mut self, vfs: &Vfs, v: &stella_scene::Video, temps: f64) -> bool {
        if self.film_depart.as_ref().is_some_and(|(f, _)| f == &v.fichier) && self.videos.get("").is_some_and(|(f, _, _)| f == &v.fichier) {
            return true;
        }
        if self.videos.get("").is_none_or(|(f, _, _)| f != &v.fichier) {
            self.videos.remove("");
            self.film_depart = None;
            self.film_secours = crate::video::film_de_secours(vfs, &v.fichier);
            match crate::video::ouvrir_sans_attente(vfs, &v.fichier) {
                Ok(f) => {
                    self.videos.insert(String::new(), (v.fichier.clone(), f, None));
                    self.son_film = SonFilm::default();
                }
                Err(e) => return self.film_en_echec(vfs, v, e),
            }
        }
        let Some((_, f, _)) = self.videos.get_mut("") else { return false };
        match f.avancer(0) {
            Ok(crate::video::Avance::PasPrete) => false,
            Ok(_) => {
                // Image 0 prête. Avec une sortie son, attendre aussi le son : piste encore
                // en ouverture, pas encore cédée au mélangeur, ou cédée sans assez d'avance.
                // Borné : au-delà, le film part (son en retard plutôt que film bloqué).
                let depuis = *self.son_film.image0.get_or_insert_with(std::time::Instant::now);
                let son_attendu = f.son_attendu() || f.audio.is_some() || (self.son_film.cede && !self.son_film.pret);
                if self.attendre_son && son_attendu && depuis.elapsed() < ATTENTE_SON_MAX {
                    return false;
                }
                self.film_depart = Some((v.fichier.clone(), temps));
                self.demarres.push(v.fichier.clone());
                true
            }
            Err(e) => self.film_en_echec(vfs, v, e),
        }
    }

    /// Film plein écran sans première image : la version mobile s'il en reste une, sinon le
    /// film est déclaré illisible (le script passe à la suite).
    fn film_en_echec(&mut self, vfs: &Vfs, v: &stella_scene::Video, mut e: String) -> bool {
        self.videos.remove("");
        if let Some(s) = self.film_secours.take() {
            self.remplaces.push((v.fichier.clone(), s.clone(), e.clone()));
            match crate::video::ouvrir_sans_attente(vfs, &s) {
                Ok(f) => {
                    // Gardé sous le nom du film demandé : c'est lui que la scène connaît.
                    self.videos.insert(String::new(), (v.fichier.clone(), f, None));
                    self.son_film = SonFilm::default();
                    return false;
                }
                Err(x) => e = x,
            }
        }
        self.illisibles.push((v.fichier.clone(), e.clone()));
        if !self.manques.contains(&e) {
            self.manques.push(e);
        }
        false
    }

    /// Met la texture de la vidéo de la couche `id` à l'image du moment ; renvoie sa taille.
    fn image_video(&mut self, vfs: &Vfs, id: &str, v: &stella_scene::Video, temps: f64) -> Option<(f32, f32)> {
        let t0 = std::time::Instant::now();
        let r = self.image_video_sans_compte(vfs, id, v, temps);
        let ms = t0.elapsed().as_secs_f64() * 1000.0;
        if ms > 0.05 {
            self.compteurs.images_video += 1;
            self.compteurs.ms_video += ms;
        }
        r
    }

    fn image_video_sans_compte(&mut self, vfs: &Vfs, id: &str, v: &stella_scene::Video, temps: f64) -> Option<(f32, f32)> {
        if id.is_empty() && !self.attente_bloquante && !self.preparer_film(vfs, v, temps) {
            // Pas encore d'image : rien n'est posé, l'écran du script reste visible.
            return None;
        }
        if self.videos.get(id).is_none_or(|(f, _, _)| f != &v.fichier) {
            self.videos.remove(id);
            if self.echecs.contains(&(id.to_string(), v.fichier.clone())) {
                return None;
            }
            let ouvrir = |chemin: &str, gris: bool| crate::video::ouvrir(vfs, chemin, gris);
            // Film converti illisible avant sa première image : le MP4 mobile à la place.
            let essai = match crate::video::film_de_secours(vfs, &v.fichier) {
                Some(secours) => match crate::video::ouvrir_premiere_image(vfs, &v.fichier) {
                    Err(e) => {
                        self.remplaces.push((v.fichier.clone(), secours.clone(), e));
                        ouvrir(&secours, false)
                    }
                    r => r,
                },
                None => ouvrir(&v.fichier, false),
            };
            match essai {
                Ok(f) => {
                    // Masque de transparence `<nom>_m.ogv`, associé tout seul.
                    let m = v.fichier.strip_suffix(".ogv").map(|b| format!("{b}_m.ogv")).filter(|m| vfs.existe(m)).and_then(|m| ouvrir(&m, true).ok());
                    self.videos.insert(id.to_string(), (v.fichier.clone(), f, m));
                }
                Err(e) => {
                    if !id.is_empty() {
                        self.echecs.insert((id.to_string(), v.fichier.clone()));
                    }
                    self.illisibles.push((v.fichier.clone(), e.clone()));
                    if !self.manques.contains(&e) {
                        self.manques.push(e);
                    }
                    return None;
                }
            }
        }
        // Origine du film : sa première image en mode non bloquant, sinon la balise.
        let debut = match &self.film_depart {
            Some((f, t)) if id.is_empty() && f == &v.fichier => *t,
            _ => v.debut,
        };
        let (_, f, m) = self.videos.get_mut(id)?;
        let mut n = ((temps - debut).max(0.0) * f.cadence / 1000.0).floor() as i64;
        if v.boucle
            && let Some(t) = f.total
        {
            n %= t.max(1);
        }
        let change = match f.aller_a(n) {
            Ok(c) => c,
            Err(e) => {
                self.illisibles.push((v.fichier.clone(), e));
                false
            }
        };
        let change_m = match m.as_mut() {
            Some(m) => m.aller_a(n).unwrap_or(false),
            None => false,
        };
        let (w, h) = (f.largeur, f.hauteur);
        let cle = format!("§v|{id}");
        if change || change_m || !self.textures.contains_key(&cle) {
            let mut px = f.pixels.clone();
            if let Some(m) = m.as_ref().filter(|m| m.largeur == w && m.hauteur == h) {
                for (i, a) in m.pixels.iter().enumerate() {
                    px[i * 4 + 3] = *a;
                }
            }
            let im = Image { largeur: w, hauteur: h, pixels: px };
            match self.textures.get(&cle).and_then(|t| t.as_ref()) {
                Some(t) if t.largeur == w && t.hauteur == h => {
                    *self.versions.entry(cle.clone()).or_insert(0) += 1;
                    self.queue.write_texture(
                        wgpu::TexelCopyTextureInfo { texture: &t.texture, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
                        &im.pixels,
                        wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(w * 4), rows_per_image: Some(h) },
                        wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
                    );
                }
                _ => {
                    *self.versions.entry(cle.clone()).or_insert(0) += 1;
                    let t = Self::envoyer(&self.device, &self.queue, &self.disp_texture, &self.echantillonneur, &im);
                    self.textures.insert(cle, Some(t));
                }
            }
        }
        Some((w as f32, h as f32))
    }

    /// Caractères d'une couche de message, dans le repère `mm` de la couche.
    fn texte(&mut self, vfs: &Vfs, msg: &stella_scene::Message, temps: f64, mm: &Affine, alpha: f32, appels: &mut Vec<Appel>) {
        let effets = msg.effets.get("in").cloned().unwrap_or_default();
        // Montante de la police du texte (premier style dont la police se lit) : place les
        // images des polices .rft, qui occupent toute la hauteur de la cellule.
        let montante = |s: &mut Self, taille: f32| {
            msg.styles
                .iter()
                .filter_map(|st| st.get("face"))
                .find_map(|f| s.polices.police(f, &|p| vfs.lire(p).ok()))
                .map(|f| stella_texte::mesures(&f, taille).montante)
                .unwrap_or(taille * 0.8)
        };
        for g in &msg.glyphes {
            if g.c == ' ' || g.c == '\u{3000}' {
                continue;
            }
            let Some(style) = msg.styles.get(g.style) else { continue };
            // Effets d'apparition : chaque paramètre part de `valeur + diff`.
            let (mut a, mut dy) = (1.0f32, 0.0f32);
            for ef in &effets {
                let p = if ef.duree > 0.0 { ((temps - g.debut) / ef.duree).clamp(0.0, 1.0) } else if temps >= g.debut { 1.0 } else { 0.0 };
                let k = 1.0 - stella_scene::tween::courbe(&ef.courbe, p).unwrap_or(p) as f32;
                match ef.param.as_str() {
                    "alpha" => a *= ((255.0 + ef.diff as f32 * k) / 255.0).clamp(0.0, 1.0),
                    "top" => dy += ef.diff as f32 * k,
                    _ => {}
                }
            }
            if effets.is_empty() && temps < g.debut {
                a = 0.0;
            }
            if a <= 0.0 {
                continue;
            }
            let taille_g = style.get("size").and_then(|v| v.trim().parse::<f32>().ok()).unwrap_or(24.0);
            let m_rft = montante(self, taille_g);
            let Some(cle) = self.glyphe(vfs, style, g.c, m_rft) else { continue };
            let t = self.textures[&cle].as_ref().unwrap();
            let (tw, th) = (t.largeur as f32, t.hauteur as f32);
            let (ox, oy) = decalage_glyphe(&cle);
            let n = |k: &str| style.get(k).and_then(|v| v.trim().parse::<f32>().ok()).unwrap_or(0.0);
            // Largeur de la ligne : fin du dernier caractère moins son `kerning` (`COneBlock`).
            let lw = msg
                .glyphes
                .iter()
                .filter(|x| x.ligne == g.ligne)
                .map(|x| x.x + x.avance - msg.styles.get(x.style).map(stella_texte::ligne::kerning).unwrap_or(0.0))
                .fold(0.0, f32::max);
            let dx = match style.get("align").map(String::as_str) {
                Some("center") => ((n("width") - lw) / 2.0).max(0.0),
                Some("right") => (n("width") - lw).max(0.0),
                _ => 0.0,
            };
            // Ligne de base d'après l'exécutable : montante entière de FreeType ; pour une police
            // d'images `.rft`, montante de la police du texte.
            let montante = match style.get("face").and_then(|f| self.polices.police(f, &|p| vfs.lire(p).ok())) {
                Some(f) => stella_texte::freetype::montante(&f, taille_g) as f32,
                None => m_rft.round(),
            };
            let base = stella_texte::ligne::base(style, g.ligne, montante);
            let x = n("left") + dx + g.x + ox;
            let y = base + oy + dy;
            appels.push(Appel::Simple {
                tex: Some(cle),
                melange: Melange::Normal,
                dessin: Dessin {
                    m0: [mm.a, mm.b, mm.c, mm.d],
                    m1: [mm.e, mm.f, 0.0, 0.0],
                    rect: [x, y, tw, th],
                    uv: [0.0, 0.0, 1.0, 1.0],
                    couleur: [1.0, 1.0, 1.0, alpha * a],
                    mode: [0.0; 4],
                },
            });
        }
    }

    /// Texture d'un caractère avec son contour et son ombre ; renvoie sa clé de cache
    /// (qui contient aussi le décalage du coin par rapport à l'origine du caractère).
    /// `montante_rft` : part de la cellule au-dessus de la ligne de base, pour une police
    /// d'images `.rft` (utilisée quand `face` n'est pas un fichier de police).
    fn glyphe(&mut self, vfs: &Vfs, style: &std::collections::BTreeMap<String, String>, c: char, montante_rft: f32) -> Option<String> {
        let g = |k: &str| style.get(k).cloned().unwrap_or_default();
        let n = |k: &str| style.get(k).and_then(|v| v.trim().parse::<f32>().ok()).unwrap_or(0.0);
        let face = g("face");
        let taille = if style.contains_key("size") { n("size") } else { 24.0 };
        let (contour, ombre) = (n("outline").max(0.0).round() as i32, n("shadow").max(0.0).round() as i32);
        let base = format!("§{face}|{taille}|{c}|{}|{contour}|{}|{ombre}|{}", g("color"), g("outlinecolor"), g("shadowcolor"));
        if let Some(k) = self.cles_glyphes.get(&base) {
            return k.clone();
        }
        let police = self.polices.police(&face, &|p| vfs.lire(p).ok());
        let trace = match police {
            Some(f) => stella_texte::tracer(&f, taille, c),
            None if !face.is_empty() => {
                // Police d'images `<face>_<taille>.rft` (COLOR_32 = 0 : couverture colorée
                // comme le texte, avec contour et ombre comme les autres caractères).
                let chemin = format!("{face}_{}.rft", taille.round() as i64);
                let r = self
                    .polices_rft
                    .entry(chemin.clone())
                    .or_insert_with(|| vfs.lire(&chemin).ok().and_then(|o| stella_effets::rft::PoliceRft::lire(o).ok()).map(std::rc::Rc::new))
                    .clone();
                r.and_then(|r| r.trace(c, montante_rft))
            }
            None => None,
        };
        let res = trace.map(|tr| {
            let coul = |k: &str, d: [f32; 4]| style.get(k).and_then(|v| geometrie::couleur(v)).unwrap_or(d);
            let im = composer(&tr, contour, ombre, coul("color", [1.0; 4]), coul("outlinecolor", [0.0, 0.0, 0.0, 1.0]), coul("shadowcolor", [0.0, 0.0, 0.0, 1.0]));
            let marge = contour + 1;
            // Le caractère est tracé à `outline` pixel à droite de la plume (mesuré).
            let cle = format!("{base}|{}|{}", tr.x - marge + contour, tr.y - marge);
            let t = Self::envoyer(&self.device, &self.queue, &self.disp_texture, &self.echantillonneur, &im);
            self.textures.insert(cle.clone(), Some(t));
            cle
        });
        self.cles_glyphes.insert(base, res.clone());
        res
    }

    /// Dessine des couches dans `vue` (effacée en noir).
    /// Numérote les appels (uniformes, textures intermédiaires) et prépare les pipelines.
    fn numeroter(&mut self, appels: &[Appel], dessins: &mut Vec<Dessin>, ncibles: &mut usize, format: wgpu::TextureFormat, w3c: bool) -> Vec<Numero> {
        let mut v = Vec::new();
        for a in appels {
            match a {
                Appel::Simple { melange, dessin, .. } => {
                    self.pipeline(*melange, format, w3c);
                    self.pipeline(Melange::MultiplicationComplement, format, true);
                    v.push(Numero::Simple(dessins.len()));
                    dessins.push(*dessin);
                }
                Appel::Groupe { enfants, melange, couleur, w3c: w3c_groupe } => {
                    let sous = self.numeroter(enfants, dessins, ncibles, FORMAT, *w3c_groupe);
                    let cible = *ncibles;
                    *ncibles += 1;
                    self.pipeline(*melange, format, w3c);
                    self.pipeline(Melange::MultiplicationComplement, format, true);
                    v.push(Numero::Groupe(dessins.len(), cible, sous));
                    // Texture intermédiaire (alpha prémultiplié) posée sur tout l'écran.
                    dessins.push(Dessin {
                        m0: [1.0, 0.0, 0.0, 1.0],
                        m1: [0.0; 4],
                        rect: [-1.0, 1.0, 2.0, -2.0],
                        uv: [0.0, 0.0, 1.0, 1.0],
                        couleur: *couleur,
                        mode: [0.0, 0.0, 0.0, if *w3c_groupe { 1.0 } else { 2.0 }],
                    });
                }
                Appel::Effet { source, effet, k, .. } => {
                    let n = self.numeroter(std::slice::from_ref(source), dessins, ncibles, format, w3c).pop().unwrap();
                    let i = match &n {
                        Numero::Simple(i) | Numero::Groupe(i, _, _) => *i,
                    };
                    let t0 = std::time::Instant::now();
                    let avant = self.effets.nombre_pipelines();
                    // Même géométrie que le dessin de la source. Images du jeu : alpha droit.
                    // Groupe "2" : surface lue comme droite (double alpha, comme la pose
                    // ordinaire) ; groupe "1" : prémultipliée (un seul alpha).
                    let d = dessins[i];
                    let premul = matches!(source.as_ref(), Appel::Groupe { w3c: true, .. });
                    let u = stella_effets::gpu::Uniforme { m0: d.m0, m1: d.m1, rect: d.rect, uv: d.uv, ..Default::default() };
                    self.uniformes_effets.push((i, u.effet(*effet, d.couleur[3], premul, false, k)));
                    self.effets.pipeline(&self.device, format, Some(stella_effets::gpu::Melange::Normal));
                    if self.effets.nombre_pipelines() > avant {
                        self.compteurs.pipelines += 1;
                        self.compteurs.ms_pipelines += t0.elapsed().as_secs_f64() * 1000.0;
                    }
                    v.push(n);
                }
            }
        }
        v
    }

    /// Enveloppe `a` dans le shader de la couche `c`, s'il y en a un et qu'il est connu.
    fn avec_effet(&mut self, a: Appel, c: &Couche, couches: &std::collections::BTreeMap<String, Couche>, scene: &Scene, vfs: &Vfs) -> Appel {
        let Some(nom) = c.proprietes.get("shader").filter(|n| !n.is_empty()) else { return a };
        let Some(effet) = scene.shaders.get(nom).and_then(|f| stella_effets::Effet::depuis_fichier(f)) else {
            let x = format!("shader {nom} : inconnu ou non chargé par lyshader");
            if !self.manques.contains(&x) {
                self.manques.push(x);
            }
            return a;
        };
        let liste = c.proprietes.get("shaderconstant").cloned().unwrap_or_default();
        let k = stella_effets::catalogue::constantes(effet, &liste, &|n| c.proprietes.get(n).cloned());
        // `shadertexture="textureUser" textureUser=<couche>` : l'image de cette couche.
        let user = (effet.texture_utilisateur())
            .then(|| c.proprietes.get("textureUser").and_then(|id| couches.get(id)).and_then(|u| u.fichier.clone()))
            .flatten()
            .filter(|f| self.texture(vfs, f).is_some());
        if let Appel::Simple { melange, .. } | Appel::Groupe { melange, .. } = &a
            && *melange != Melange::Normal
        {
            let x = format!("shader {nom} sur une couche en mode de mélange non normal : posé en normal");
            if !self.manques.contains(&x) {
                self.manques.push(x);
            }
        }
        Appel::Effet { source: Box::new(a), effet, k, user }
    }

    #[allow(clippy::too_many_arguments)]
    fn passes(&mut self, enc: &mut wgpu::CommandEncoder, appels: &[Appel], numeros: &[Numero], vue: &wgpu::TextureView, format: wgpu::TextureFormat, fond: wgpu::Color, w3c: bool) {
        self.compteurs.passes += 1 + compter_groupes(appels);
        self.passes_sans_compte(enc, appels, numeros, vue, format, fond, w3c);
    }

    #[allow(clippy::too_many_arguments)]
    fn passes_sans_compte(&self, enc: &mut wgpu::CommandEncoder, appels: &[Appel], numeros: &[Numero], vue: &wgpu::TextureView, format: wgpu::TextureFormat, fond: wgpu::Color, w3c: bool) {
        for (a, n) in appels.iter().zip(numeros) {
            let a = if let Appel::Effet { source, .. } = a { source.as_ref() } else { a };
            if let (Appel::Groupe { enfants, w3c: w, .. }, Numero::Groupe(_, cible, sous)) = (a, n) {
                let v = self.intermediaires[*cible].0.vue.clone();
                self.passes_sans_compte(enc, enfants, sous, &v, FORMAT, wgpu::Color::TRANSPARENT, *w);
            }
        }
        let mut passe = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("couches"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: vue,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(fond), store: wgpu::StoreOp::Store },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        for (a, n) in appels.iter().zip(numeros) {
            let (melange, i, g) = match (a, n) {
                (Appel::Simple { tex, melange, .. }, Numero::Simple(i)) => {
                    let g = match tex {
                        Some(f) => &self.textures[f].as_ref().unwrap().groupe,
                        None => &self.blanc.groupe,
                    };
                    (*melange, *i, g)
                }
                (Appel::Groupe { melange, .. }, Numero::Groupe(i, cible, _)) => (*melange, *i, &self.intermediaires[*cible].1),
                (Appel::Effet { source, user, .. }, n) => {
                    let (i, g) = match (source.as_ref(), n) {
                        (Appel::Simple { tex: Some(f), .. }, Numero::Simple(i)) => (*i, &self.textures[f].as_ref().unwrap().groupe),
                        (Appel::Groupe { .. }, Numero::Groupe(i, cible, _)) => (*i, &self.intermediaires[*cible].1),
                        _ => continue,
                    };
                    let gu = user.as_ref().and_then(|f| self.textures.get(f)).and_then(|t| t.as_ref()).map(|t| &t.groupe).unwrap_or(g);
                    passe.set_pipeline(self.effets.pipeline_pret(format, Some(stella_effets::gpu::Melange::Normal)));
                    passe.set_bind_group(0, &self.groupe_effets, &[(i as u64 * PAS) as u32]);
                    passe.set_bind_group(1, g, &[]);
                    passe.set_bind_group(2, gu, &[]);
                    passe.draw(0..4, 0..1);
                    continue;
                }
                _ => continue,
            };
            passe.set_pipeline(&self.pipelines[&(melange, format, w3c)]);
            passe.set_bind_group(0, &self.groupe_uniformes, &[(i as u64 * PAS) as u32]);
            passe.set_bind_group(1, g, &[]);
            passe.draw(0..4, 0..1);
            // Le passage complémentaire ne sert que sur un fond transparent calculé en W3C.
            if w3c && melange == Melange::Multiplication {
                passe.set_pipeline(&self.pipelines[&(Melange::MultiplicationComplement, format, true)]);
                passe.draw(0..4, 0..1);
            }
        }
    }

    /// Dessine des couches dans `vue` (effacée en noir). `cible` : indice de la cible interne
    /// qu'est `vue`, s'il y en a une ; si ce qu'elle contient vient d'un dessin identique
    /// (mêmes appels, uniformes et textures), rien n'est redessiné.
    #[allow(clippy::too_many_arguments)]
    fn dessiner(
        &mut self,
        vfs: &Vfs,
        couches: &std::collections::BTreeMap<String, Couche>,
        sortantes: Option<&stella_scene::Sortantes>,
        scene: &Scene,
        vue: &wgpu::TextureView,
        format: wgpu::TextureFormat,
        cible: Option<usize>,
    ) {
        let appels = self.preparer(vfs, couches, sortantes, scene);
        self.uniformes_effets.clear();
        let mut dessins = Vec::new();
        let mut ncibles = 0;
        let numeros = self.numeroter(&appels, &mut dessins, &mut ncibles, format, false);
        while self.intermediaires.len() < ncibles {
            let c = creer_cible(&self.device, self.largeur, self.hauteur, "intermédiaire");
            self.compteurs.cibles += 1;
            let g = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout: &self.disp_texture,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&c.vue) },
                    wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&self.echantillonneur) },
                ],
            });
            self.intermediaires.push((c, g));
        }
        let n = dessins.len().max(1) as u64;
        if n > self.capacite {
            self.capacite = n.next_power_of_two();
            self.uniformes = self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("uniformes"),
                size: self.capacite * PAS,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            self.groupe_uniformes = Self::groupe_uniformes(&self.device, &self.disp_dessin, &self.uniformes);
            self.groupe_effets = self.effets.groupe_uniformes(&self.device, &self.uniformes);
        }
        let mut octets = vec![0u8; (n * PAS) as usize];
        for (i, d) in dessins.iter().enumerate() {
            let o = i * PAS as usize;
            octets[o..o + std::mem::size_of::<Dessin>()].copy_from_slice(bytemuck::bytes_of(d));
        }
        for (i, u) in &self.uniformes_effets {
            let o = i * PAS as usize;
            octets[o..o + stella_effets::gpu::TAILLE_UNIFORME as usize].copy_from_slice(bytemuck::bytes_of(u));
        }
        if let Some(i) = cible {
            let mut e = octets.clone();
            e.extend_from_slice(format!("{format:?}").as_bytes());
            structure(&appels, &self.versions, &mut e);
            if self.empreintes[i].as_ref() == Some(&e) {
                return;
            }
            self.empreintes[i] = Some(e);
        }
        self.queue.write_buffer(&self.uniformes, 0, &octets);
        let mut enc = self.device.create_command_encoder(&Default::default());
        self.passes(&mut enc, &appels, &numeros, vue, format, wgpu::Color::BLACK, false);
        self.queue.submit([enc.finish()]);
    }

    /// Rend l'état de scène dans `vue` : couches courantes, mêlées à l'image d'avant
    /// pendant une transition.
    pub fn rendre_vers(&mut self, vfs: &Vfs, scene: &Scene, vue: &wgpu::TextureView, format: wgpu::TextureFormat) {
        self.rendre_dans(vfs, scene, vue, format, None);
    }

    /// Images de fichiers des couches visibles (pour les faire décoder en parallèle).
    fn fichiers_visibles<'a>(couches: &'a std::collections::BTreeMap<String, Couche>, sortie: &mut Vec<&'a str>) {
        let mut visible: HashMap<&str, bool> = HashMap::new();
        for (id, c) in couches {
            let mut p = stella_scene::couche::parent(id);
            let base = loop {
                match p {
                    Some(x) => {
                        if let Some(v) = visible.get(x) {
                            break *v;
                        }
                        p = stella_scene::couche::parent(x);
                    }
                    None => break true,
                }
            };
            let v = base && c.visible() && c.nombre_ou("alpha", 255.0) > 0.0;
            visible.insert(id.as_str(), v);
            if v && let Some(f) = c.fichier.as_deref() {
                sortie.push(f);
            }
        }
    }

    /// `cible` : `Some(0)` si `vue` est la cible 0 (présentation, `rendre_image`).
    fn rendre_dans(&mut self, vfs: &Vfs, scene: &Scene, vue: &wgpu::TextureView, format: wgpu::TextureFormat, cible: Option<usize>) {
        self.numero += 1;
        // Images revenues des fils : deux envois au GPU d'avance par image, au plus.
        for _ in 0..2 {
            let Some((c, r)) = self.chargeur.as_mut().and_then(|c| c.prendre_un_pret()) else { break };
            if !self.textures.contains_key(&c) {
                self.installer(&c, r, true);
                self.usage.insert(c, self.numero - 1);
            }
        }
        // Images nouvelles de ce rendu : décodées en parallèle plutôt qu'une à une.
        let affiche = scene.transition.is_none().then(|| scene.affichage());
        let mut fichiers = Vec::new();
        match (&scene.transition, &affiche) {
            (Some(tr), _) => {
                Self::fichiers_visibles(&tr.avant, &mut fichiers);
                Self::fichiers_visibles(&scene.couches, &mut fichiers);
                fichiers.extend(tr.regle.as_deref().filter(|_| tr.genre == 2));
            }
            (None, Some(a)) => Self::fichiers_visibles(a, &mut fichiers),
            _ => {}
        }
        let nouveaux: Vec<String> = fichiers.iter().filter(|f| !self.textures.contains_key(**f)).map(|f| f.to_string()).collect();
        if nouveaux.len() > 1 {
            self.demander(vfs, nouveaux.iter().map(String::as_str), true);
        }
        match affiche {
            Some(a) => self.dessiner(vfs, &a, Some(&scene.sortantes), scene, vue, format, cible),
            None => self.rendre_transition(vfs, scene, vue, format, cible),
        }
        self.borner_textures();
    }

    fn rendre_transition(&mut self, vfs: &Vfs, scene: &Scene, vue: &wgpu::TextureView, format: wgpu::TextureFormat, cible: Option<usize>) {
        let Some(tr) = &scene.transition else { return };
        let (va, vb) = (self.cibles[1].vue.clone(), self.cibles[2].vue.clone());
        self.dessiner(vfs, &tr.avant, Some(&tr.sortantes), scene, &va, FORMAT, Some(1));
        self.dessiner(vfs, &scene.couches, None, scene, &vb, FORMAT, Some(2));
        // Le fondu écrit la cible : son contenu ne correspond plus à aucune empreinte.
        if let Some(i) = cible {
            self.empreintes[i] = None;
        }
        let avancement = if tr.duree > 0.0 { (tr.ecoule / tr.duree).clamp(0.0, 1.0) } else { 1.0 } as f32;
        let cle_regle = tr.regle.clone().filter(|_| tr.genre == 2);
        let regle = match cle_regle.as_deref() {
            Some(r) => self.texture(vfs, r).map(|t| t.vue.clone()),
            None => None,
        };
        let parametres = [avancement, if regle.is_some() { 1.0 } else { 0.0 }, (tr.vague as f32).max(0.0), 0.0];
        self.queue.write_buffer(&self.tampon_fondu, 0, bytemuck::cast_slice(&parametres));
        // Groupe de liaison gardé tant que l'image de règle (ou son absence) ne change pas.
        let cle_groupe = regle.as_ref().and(cle_regle);
        if self.groupe_fondu.as_ref().is_none_or(|(k, _)| *k != cle_groupe) {
            let vue_regle = regle.unwrap_or_else(|| self.blanc.vue.clone());
            let groupe = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("fondu"),
                layout: &self.disp_fondu,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: self.tampon_fondu.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&va) },
                    wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(&vb) },
                    wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(&vue_regle) },
                    wgpu::BindGroupEntry { binding: 4, resource: wgpu::BindingResource::Sampler(&self.echantillonneur) },
                ],
            });
            self.groupe_fondu = Some((cle_groupe, groupe));
        }
        self.pipeline_fondu(format);
        self.compteurs.passes += 1;
        let mut enc = self.device.create_command_encoder(&Default::default());
        {
            let mut passe = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("fondu"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: vue,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            passe.set_pipeline(&self.pipeline_fondu[&format]);
            passe.set_bind_group(0, &self.groupe_fondu.as_ref().unwrap().1, &[]);
            passe.draw(0..4, 0..1);
        }
        self.queue.submit([enc.finish()]);
    }

    /// Rend hors écran et relit l'image (RGBA, opaque).
    /// Rend la scène hors écran puis la pose dans `vue` (surface de fenêtre de `taille`
    /// pixels), à l'échelle et centrée, bandes noires autour.
    pub fn presenter(&mut self, vfs: &Vfs, scene: &Scene, vue: &wgpu::TextureView, format: wgpu::TextureFormat, taille: [u32; 2]) {
        let image = self.cibles[0].vue.clone();
        self.rendre_dans(vfs, scene, &image, FORMAT, Some(0));
        let (l, h) = (taille[0].max(1) as f32, taille[1].max(1) as f32);
        let k = (l / self.largeur as f32).min(h / self.hauteur as f32);
        let (w, hh) = (self.largeur as f32 * k / l * 2.0, self.hauteur as f32 * k / h * 2.0);
        let d = Dessin {
            m0: [1.0, 0.0, 0.0, 1.0],
            m1: [0.0; 4],
            rect: [-w / 2.0, hh / 2.0, w, -hh],
            uv: [0.0, 0.0, 1.0, 1.0],
            couleur: [1.0; 4],
            mode: [0.0, 0.0, 0.0, 1.0],
        };
        self.queue.write_buffer(&self.tampon_presentation, 0, bytemuck::bytes_of(&d));
        self.pipeline(Melange::Normal, format, false);
        self.compteurs.passes += 1;
        let mut enc = self.device.create_command_encoder(&Default::default());
        {
            let mut passe = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("présentation"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: vue,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            passe.set_pipeline(&self.pipelines[&(Melange::Normal, format, false)]);
            passe.set_bind_group(0, &self.groupe_presentation, &[0]);
            passe.set_bind_group(1, &self.groupe_cible0, &[]);
            passe.draw(0..4, 0..1);
        }
        self.queue.submit([enc.finish()]);
    }

    pub fn rendre_image(&mut self, vfs: &Vfs, scene: &Scene) -> Result<Image, String> {
        let vue = self.cibles[0].vue.clone();
        self.rendre_dans(vfs, scene, &vue, FORMAT, Some(0));
        let t = self.cibles[0].texture.clone();
        self.lire_texture(&t)
    }

    /// Image de la présentation dans une fenêtre de `taille` pixels (essais sans fenêtre).
    pub fn rendre_presentation(&mut self, vfs: &Vfs, scene: &Scene, taille: [u32; 2]) -> Result<Image, String> {
        let t = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("présentation hors écran"),
            size: wgpu::Extent3d { width: taille[0], height: taille[1], depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let vue = t.create_view(&Default::default());
        self.presenter(vfs, scene, &vue, FORMAT, taille);
        self.lire_texture(&t)
    }

    /// Lit une texture `FORMAT` (opaque).
    pub fn lire_texture(&self, texture: &wgpu::Texture) -> Result<Image, String> {
        let (l, h) = (texture.width(), texture.height());
        let ligne = (l * 4).div_ceil(256) * 256;
        let tampon = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("lecture"),
            size: (ligne * h) as u64,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut enc = self.device.create_command_encoder(&Default::default());
        enc.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo { texture, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            wgpu::TexelCopyBufferInfo { buffer: &tampon, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(ligne), rows_per_image: Some(h) } },
            wgpu::Extent3d { width: l, height: h, depth_or_array_layers: 1 },
        );
        self.queue.submit([enc.finish()]);
        let tranche = tampon.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        tranche.map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        self.device.poll(wgpu::PollType::wait_indefinitely()).map_err(|e| format!("attente du GPU : {e}"))?;
        match rx.try_recv() {
            Ok(Ok(())) => {}
            Ok(Err(e)) => return Err(format!("lecture de l'image : {e}")),
            Err(_) => return Err("lecture de l'image : non terminée".into()),
        }
        let d = tranche.get_mapped_range().map_err(|e| format!("lecture de l'image : {e:?}"))?;
        let mut pixels = Vec::with_capacity((l * h * 4) as usize);
        for y in 0..h {
            let o = (y * ligne) as usize;
            pixels.extend_from_slice(&d[o..o + (l * 4) as usize]);
        }
        drop(d);
        tampon.unmap();
        for p in pixels.chunks_exact_mut(4) {
            p[3] = 255;
        }
        Ok(Image { largeur: l, hauteur: h, pixels })
    }
}

/// Décalage du coin d'une texture de caractère, lu à la fin de sa clé.
/// Structure d'une liste d'appels pour l'empreinte d'une cible : genres, textures (avec la
/// version des textures de vidéo), mélanges ; les nombres sont dans les uniformes.
fn structure(appels: &[Appel], versions: &HashMap<String, u64>, e: &mut Vec<u8>) {
    let tex = |e: &mut Vec<u8>, t: Option<&String>| {
        if let Some(t) = t {
            e.extend_from_slice(t.as_bytes());
            if let Some(v) = versions.get(t) {
                e.extend_from_slice(&v.to_le_bytes());
            }
        }
        e.push(0);
    };
    for a in appels {
        match a {
            Appel::Simple { tex: t, melange, .. } => {
                e.push(b'S');
                tex(e, t.as_ref());
                e.push(*melange as u8);
            }
            Appel::Groupe { enfants, melange, w3c, .. } => {
                e.extend_from_slice(&[b'G', *melange as u8, *w3c as u8]);
                structure(enfants, versions, e);
                e.push(b'g');
            }
            Appel::Effet { source, effet, user, .. } => {
                e.push(b'E');
                e.extend_from_slice(&effet.numero().to_le_bytes());
                tex(e, user.as_ref());
                structure(std::slice::from_ref(source), versions, e);
            }
        }
    }
}

/// Nombre de groupes intermédiaires (une passe chacun), à toute profondeur.
fn compter_groupes(appels: &[Appel]) -> u32 {
    appels
        .iter()
        .map(|a| match a {
            Appel::Groupe { enfants, .. } => 1 + compter_groupes(enfants),
            Appel::Effet { source, .. } => compter_groupes(std::slice::from_ref(source)),
            Appel::Simple { .. } => 0,
        })
        .sum()
}

fn decalage_glyphe(cle: &str) -> (f32, f32) {
    let mut it = cle.rsplit('|');
    let y = it.next().and_then(|v| v.parse().ok()).unwrap_or(0.0);
    let x = it.next().and_then(|v| v.parse().ok()).unwrap_or(0.0);
    (x, y)
}

/// Caractère en couleur : ombre (décalée de `ombre` pixels vers le bas à droite), contour
/// (couverture dilatée de `contour` pixels), puis remplissage. Alpha non prémultiplié.
fn composer(tr: &stella_texte::Trace, contour: i32, ombre: i32, fond: [f32; 4], c_contour: [f32; 4], c_ombre: [f32; 4]) -> Image {
    let marge = contour + 1;
    let (l, h) = (tr.largeur as i32 + 2 * marge + ombre, tr.hauteur as i32 + 2 * marge + ombre);
    let couv = |x: i32, y: i32| -> f32 {
        let (gx, gy) = (x - marge, y - marge);
        if gx < 0 || gy < 0 || gx >= tr.largeur as i32 || gy >= tr.hauteur as i32 {
            0.0
        } else {
            tr.couverture[(gy * tr.largeur as i32 + gx) as usize] as f32 / 255.0
        }
    };
    let dilate = |x: i32, y: i32| -> f32 {
        if contour == 0 {
            return couv(x, y);
        }
        let mut m = 0.0f32;
        for dy in -contour..=contour {
            for dx in -contour..=contour {
                let d = ((dx * dx + dy * dy) as f32).sqrt();
                if d <= contour as f32 + 0.5 {
                    m = m.max(couv(x + dx, y + dy));
                }
            }
        }
        m
    };
    let mut pixels = vec![0u8; (l * h * 4) as usize];
    for y in 0..h {
        for x in 0..l {
            let f = couv(x, y);
            let o = if contour > 0 { dilate(x, y) } else { 0.0 };
            let s = if ombre > 0 { if contour > 0 { dilate(x - ombre, y - ombre) } else { couv(x - ombre, y - ombre) } } else { 0.0 };
            // Superposition « par-dessus » : ombre, puis contour, puis remplissage.
            let mut rgb = [0.0f32; 3];
            let mut a = 0.0f32;
            for (cov, c) in [(s * c_ombre[3], c_ombre), (o * c_contour[3], c_contour), (f * fond[3], fond)] {
                let na = cov + a * (1.0 - cov);
                if na > 0.0 {
                    for i in 0..3 {
                        rgb[i] = (c[i] * cov + rgb[i] * a * (1.0 - cov)) / na;
                    }
                }
                a = na;
            }
            let i = ((y * l + x) * 4) as usize;
            pixels[i] = (rgb[0] * 255.0).round() as u8;
            pixels[i + 1] = (rgb[1] * 255.0).round() as u8;
            pixels[i + 2] = (rgb[2] * 255.0).round() as u8;
            pixels[i + 3] = (a * 255.0).round() as u8;
        }
    }
    Image { largeur: l as u32, hauteur: h as u32, pixels }
}
