//! Image du jeu (1920×1080, rendue par `stella-rendu`) recopiée dans la fenêtre : centrée,
//! sans déformation, bandes noires autour ([`stella_tactile::Cadrage`]).

use std::collections::HashMap;
use stella_rendu::image::Image;
use stella_tactile::Cadrage;

const COPIE: &str = r#"
@group(0) @binding(0) var image: texture_2d<f32>;
@group(0) @binding(1) var ech: sampler;

struct Sommet {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

// Triangle qui couvre la zone d'affichage (réduite au rectangle de l'image par le viewport).
@vertex
fn vs(@builtin(vertex_index) i: u32) -> Sommet {
    let uv = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    var s: Sommet;
    s.position = vec4<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 0.0, 1.0);
    s.uv = uv;
    return s;
}

@fragment
fn fs(s: Sommet) -> @location(0) vec4<f32> {
    return vec4<f32>(textureSample(image, ech, s.uv).rgb, 1.0);
}
"#;

pub struct Affichage {
    pub largeur: u32,
    pub hauteur: u32,
    /// Image du jeu, cible du rendu de la scène.
    pub vue: wgpu::TextureView,
    disposition: wgpu::BindGroupLayout,
    groupe: wgpu::BindGroup,
    pipelines: HashMap<wgpu::TextureFormat, wgpu::RenderPipeline>,
}

impl Affichage {
    pub fn new(device: &wgpu::Device, largeur: u32, hauteur: u32) -> Affichage {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("image du jeu"),
            size: wgpu::Extent3d { width: largeur, height: hauteur, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: stella_rendu::gpu::FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let vue = texture.create_view(&Default::default());
        let ech = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("copie"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let disposition = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("copie"),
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
        });
        let groupe = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("copie"),
            layout: &disposition,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&vue) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&ech) },
            ],
        });
        Affichage { largeur, hauteur, vue, disposition, groupe, pipelines: HashMap::new() }
    }

    /// Crée d'avance le pipeline de copie vers une surface au format `format` (un par
    /// format, gardé : une surface refaite au même format n'en crée pas d'autre).
    pub fn prechauffer(&mut self, device: &wgpu::Device, format: wgpu::TextureFormat) {
        self.pipeline(device, format);
    }

    fn pipeline(&mut self, device: &wgpu::Device, format: wgpu::TextureFormat) -> &wgpu::RenderPipeline {
        let d = &self.disposition;
        self.pipelines.entry(format).or_insert_with(|| {
            let module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("copie"), source: wgpu::ShaderSource::Wgsl(COPIE.into()) });
            let disposition = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("copie"), bind_group_layouts: &[Some(d)], immediate_size: 0 });
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("copie"),
                layout: Some(&disposition),
                vertex: wgpu::VertexState { module: &module, entry_point: Some("vs"), compilation_options: Default::default(), buffers: &[] },
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some("fs"),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState { format, blend: None, write_mask: wgpu::ColorWrites::ALL })],
                }),
                multiview_mask: None,
                cache: None,
            })
        })
    }

    /// Recopie l'image du jeu dans `cible` (la texture de la surface) : fond noir, image
    /// dans le rectangle du cadrage.
    pub fn copier(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, cible: &wgpu::TextureView, format: wgpu::TextureFormat, cadrage: &Cadrage) {
        self.pipeline(device, format);
        let pipeline = &self.pipelines[&format];
        let mut enc = device.create_command_encoder(&Default::default());
        {
            let mut passe = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("copie"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: cible,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            let [x, y, l, h] = cadrage.rect.map(|v| v as f32);
            passe.set_viewport(x, y, l, h, 0.0, 1.0);
            passe.set_pipeline(pipeline);
            passe.set_bind_group(0, &self.groupe, &[]);
            passe.draw(0..3, 0..1);
        }
        queue.submit([enc.finish()]);
    }

    /// Image de la fenêtre telle qu'elle est présentée (bandes noires comprises), rendue
    /// hors écran à la taille du cadrage et relue : captures des essais.
    pub fn capturer(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, cadrage: &Cadrage) -> Result<Image, String> {
        let [l, h] = cadrage.fenetre;
        let format = stella_rendu::gpu::FORMAT;
        let t = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("capture"),
            size: wgpu::Extent3d { width: l, height: h, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let vue = t.create_view(&Default::default());
        self.copier(device, queue, &vue, format, cadrage);
        let ligne = (l * 4).div_ceil(256) * 256;
        let tampon = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("capture"),
            size: (ligne * h) as u64,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut enc = device.create_command_encoder(&Default::default());
        enc.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo { texture: &t, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            wgpu::TexelCopyBufferInfo { buffer: &tampon, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(ligne), rows_per_image: Some(h) } },
            wgpu::Extent3d { width: l, height: h, depth_or_array_layers: 1 },
        );
        queue.submit([enc.finish()]);
        let tranche = tampon.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        tranche.map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        device.poll(wgpu::PollType::wait_indefinitely()).map_err(|e| format!("attente du GPU : {e}"))?;
        match rx.try_recv() {
            Ok(Ok(())) => {}
            _ => return Err("capture : lecture impossible".into()),
        }
        let d = tranche.get_mapped_range().map_err(|e| format!("capture : {e:?}"))?;
        let mut pixels = Vec::with_capacity((l * h * 4) as usize);
        for y in 0..h as usize {
            let debut = y * ligne as usize;
            pixels.extend_from_slice(&d[debut..debut + (l * 4) as usize]);
        }
        drop(d);
        tampon.unmap();
        Ok(Image { largeur: l, hauteur: h, pixels })
    }
}
