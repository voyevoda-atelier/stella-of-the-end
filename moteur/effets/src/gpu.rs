//! Pipelines wgpu des effets. Pensé pour se greffer sur `stella_rendu::gpu` :
//! - groupe 0 : `Uniforme` (même début que `Dessin`, puis l'effet), décalage dynamique ;
//! - groupe 1 : texture de la couche (ou du groupe intermédiaire) + échantillonneur,
//!   **même disposition** que `disp_texture` du rendu (liaisons 0 et 1) ;
//! - groupe 2 : `textureUser`, même disposition (texture blanche s'il n'y en a pas).
//!
//! Limites « downlevel » : 176 octets d'uniformes, trois groupes, deux textures, aucune
//! fonction facultative ; testé sur Metal, pensé pour Vulkan (Android).

use crate::catalogue::{Constantes, Effet};

/// Uniformes d'un dessin avec effet (doit suivre `struct Effet` de `effets.wgsl`).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Uniforme {
    pub m0: [f32; 4],
    pub m1: [f32; 4],
    pub rect: [f32; 4],
    pub uv: [f32; 4],
    pub ctrl: [f32; 4],
    pub p: [f32; 16],
}

impl Uniforme {
    /// `alpha` : alpha cumulé de la couche (0-1) ; `premul` : la texture de la couche est en
    /// alpha prémultiplié (textures intermédiaires du rendu) ; `premul_user` : idem pour
    /// `textureUser`.
    pub fn effet(mut self, effet: Effet, alpha: f32, premul: bool, premul_user: bool, constantes: &Constantes) -> Self {
        self.ctrl = [effet.numero() as f32, alpha, premul as u32 as f32, premul_user as u32 as f32];
        self.p = *constantes;
        self
    }

    /// Rectangle plein écran (coordonnées normalisées), texture entière.
    pub fn plein_ecran() -> Self {
        Uniforme {
            m0: [1.0, 0.0, 0.0, 1.0],
            m1: [0.0; 4],
            rect: [-1.0, 1.0, 2.0, -2.0],
            uv: [0.0, 0.0, 1.0, 1.0],
            ..Default::default()
        }
    }
}

pub const TAILLE_UNIFORME: u64 = std::mem::size_of::<Uniforme>() as u64;

/// Dispositions et pipelines (un par format de cible et mélange).
pub struct Effets {
    pub disp_uniformes: wgpu::BindGroupLayout,
    pub disp_texture: wgpu::BindGroupLayout,
    module: wgpu::ShaderModule,
    disposition: wgpu::PipelineLayout,
    pipelines: std::collections::HashMap<(wgpu::TextureFormat, Option<Melange>), wgpu::RenderPipeline>,
}

/// Mélange à la sortie. `Normal` : alpha prémultiplié (celui du rendu) ; `None` dans
/// `pipeline` : remplacement (pour les essais).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Melange {
    Normal,
}

/// Disposition texture + échantillonneur identique à celle du rendu (`disp_texture`).
pub fn disposition_texture(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("effets : texture"),
        entries: &[
            wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 1,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                count: None,
            },
        ],
    })
}

/// Échantillonneur de l'original (Direct3D 11 : `MIN_MAG_MIP_LINEAR`, bords collés).
pub fn echantillonneur(device: &wgpu::Device) -> wgpu::Sampler {
    device.create_sampler(&wgpu::SamplerDescriptor {
        label: Some("effets : linéaire"),
        address_mode_u: wgpu::AddressMode::ClampToEdge,
        address_mode_v: wgpu::AddressMode::ClampToEdge,
        mag_filter: wgpu::FilterMode::Linear,
        min_filter: wgpu::FilterMode::Linear,
        ..Default::default()
    })
}

pub const SOURCE: &str = include_str!("effets.wgsl");

impl Effets {
    /// `disp_texture` : la disposition texture du rendu, à réutiliser pour que ses groupes
    /// de liaison servent tels quels ; `None` pour en créer une identique.
    pub fn nouveau(device: &wgpu::Device, disp_texture: Option<&wgpu::BindGroupLayout>) -> Effets {
        let disp_uniformes = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("effets : uniformes"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: true,
                    min_binding_size: wgpu::BufferSize::new(TAILLE_UNIFORME),
                },
                count: None,
            }],
        });
        let disp_texture = disp_texture.cloned().unwrap_or_else(|| disposition_texture(device));
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("effets"),
            source: wgpu::ShaderSource::Wgsl(SOURCE.into()),
        });
        let disposition = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("effets"),
            bind_group_layouts: &[Some(&disp_uniformes), Some(&disp_texture), Some(&disp_texture)],
            immediate_size: 0,
        });
        Effets { disp_uniformes, disp_texture, module, disposition, pipelines: Default::default() }
    }

    /// Pipeline pour une cible de `format` ; `melange = None` : la sortie remplace la cible.
    /// Pipeline déjà créé par `pipeline` (pour les passes, qui n'ont qu'un accès partagé).
    /// Nombre de pipelines déjà créés (mesures).
    pub fn nombre_pipelines(&self) -> usize {
        self.pipelines.len()
    }

    pub fn pipeline_pret(&self, format: wgpu::TextureFormat, melange: Option<Melange>) -> &wgpu::RenderPipeline {
        &self.pipelines[&(format, melange)]
    }

    pub fn pipeline(&mut self, device: &wgpu::Device, format: wgpu::TextureFormat, melange: Option<Melange>) -> &wgpu::RenderPipeline {
        let (module, disposition) = (&self.module, &self.disposition);
        self.pipelines.entry((format, melange)).or_insert_with(|| {
            let blend = melange.map(|Melange::Normal| wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING);
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("effets"),
                layout: Some(disposition),
                vertex: wgpu::VertexState { module, entry_point: Some("vs_effet"), compilation_options: Default::default(), buffers: &[] },
                primitive: wgpu::PrimitiveState { topology: wgpu::PrimitiveTopology::TriangleStrip, ..Default::default() },
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                fragment: Some(wgpu::FragmentState {
                    module,
                    entry_point: Some("fs_effet"),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState { format, blend, write_mask: wgpu::ColorWrites::ALL })],
                }),
                multiview_mask: None,
                cache: None,
            })
        })
    }

    /// Groupe d'uniformes sur `tampon` (une `Uniforme` par pas de 256 octets).
    pub fn groupe_uniformes(&self, device: &wgpu::Device, tampon: &wgpu::Buffer) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("effets : uniformes"),
            layout: &self.disp_uniformes,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding { buffer: tampon, offset: 0, size: wgpu::BufferSize::new(TAILLE_UNIFORME) }),
            }],
        })
    }

    /// Groupe texture + échantillonneur (groupes 1 et 2).
    pub fn groupe_texture(&self, device: &wgpu::Device, vue: &wgpu::TextureView, ech: &wgpu::Sampler) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("effets : texture"),
            layout: &self.disp_texture,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(vue) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(ech) },
            ],
        })
    }
}

/// Vérifie que le WGSL passe la validation de naga sous les limites « downlevel »
/// (sans appareil) : sert aux essais et au démarrage.
pub fn valider() -> Result<(), String> {
    let module = wgpu::naga::front::wgsl::parse_str(SOURCE).map_err(|e| e.emit_to_string(SOURCE))?;
    wgpu::naga::valid::Validator::new(wgpu::naga::valid::ValidationFlags::all(), wgpu::naga::valid::Capabilities::empty())
        .validate(&module)
        .map_err(|e| e.emit_to_string(SOURCE))?;
    Ok(())
}

