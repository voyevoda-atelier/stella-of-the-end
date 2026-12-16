//! Exemple de branchement, dans l'ordre que suivrait `stella_rendu::gpu` :
//!
//! 1. passe « groupe » : les couches enfants sont dessinées dans une texture intermédiaire
//!    effacée en transparent, en alpha prémultiplié (ici une seule image, par l'effet
//!    `reset`, qui équivaut au dessin normal d'une couche) ;
//! 2. passe « parent » : la texture intermédiaire est posée sur la cible avec l'effet de la
//!    couche groupe (`premul = true`), mélange `Normal` (prémultiplié), comme le reste.
//!
//! `cargo run -p stella-effets --example groupe -- <sortie.png> [effet] [constantes…]`
//! (par défaut : `sepia2 0.0 0.89 0.84`, la teinte des souvenirs du jeu).

use stella_effets::catalogue::{constantes, Effet};
use stella_effets::gpu::{echantillonneur, Effets, Melange, Uniforme};

const L: u32 = 320;
const H: u32 = 180;

fn cible(device: &wgpu::Device, usage: wgpu::TextureUsages) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d { width: L, height: H, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage,
        view_formats: &[],
        texture_binding_view_dimension: None,
    })
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let sortie = args.first().cloned().unwrap_or_else(|| "groupe.png".into());
    let effet = args.get(1).and_then(|n| Effet::depuis_nom(n)).unwrap_or(Effet::Sepia2);
    let valeurs: Vec<String> = if args.len() > 2 { args[2..].to_vec() } else { vec!["0.0".into(), "0.89".into(), "0.84".into()] };
    let noms: Vec<&str> = effet.constantes().iter().map(|(n, _)| *n).collect();
    let k = constantes(effet, &noms.join(","), &|n| noms.iter().position(|x| *x == n).and_then(|i| valeurs.get(i).cloned()));

    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adaptateur = pollster::block_on(instance.request_adapter(&Default::default())).expect("adaptateur");
    let (device, queue) = pollster::block_on(adaptateur.request_device(&wgpu::DeviceDescriptor {
        required_limits: wgpu::Limits::downlevel_defaults(),
        ..Default::default()
    }))
    .expect("appareil");
    let mut fx = Effets::nouveau(&device, None);
    let ech = echantillonneur(&device);

    // Image synthétique (non prémultipliée, comme un PNG du jeu) : ciel en dégradé, disque.
    let mut px = Vec::new();
    for y in 0..H {
        for x in 0..L {
            let d = ((x as f32 - 200.0).powi(2) + (y as f32 - 80.0).powi(2)).sqrt();
            let c = if d < 40.0 { [250, 230, 150, 255] } else { [(40 + y / 2) as u8, (90 + y / 3) as u8, 200, 255] };
            px.extend_from_slice(&c);
        }
    }
    let image = cible(&device, wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST);
    queue.write_texture(
        image.as_image_copy(),
        &px,
        wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(L * 4), rows_per_image: None },
        image.size(),
    );
    let intermediaire = cible(&device, wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING);
    let finale = cible(&device, wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC);

    // Deux uniformes, au pas de 256 octets (décalage dynamique, comme le rendu).
    let u_enfant = Uniforme::plein_ecran().effet(Effet::Reset, 1.0, false, false, &[0.0; 16]);
    let u_groupe = Uniforme::plein_ecran().effet(effet, 1.0, true, true, &k);
    let tampon = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: 512,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    queue.write_buffer(&tampon, 0, bytemuck::bytes_of(&u_enfant));
    queue.write_buffer(&tampon, 256, bytemuck::bytes_of(&u_groupe));
    let gu = fx.groupe_uniformes(&device, &tampon);
    let g_image = fx.groupe_texture(&device, &image.create_view(&Default::default()), &ech);
    let g_inter = fx.groupe_texture(&device, &intermediaire.create_view(&Default::default()), &ech);
    let pipeline = fx.pipeline(&device, wgpu::TextureFormat::Rgba8Unorm, Some(Melange::Normal)).clone();

    let mut enc = device.create_command_encoder(&Default::default());
    for (vue, fond, offset, groupe) in [
        (intermediaire.create_view(&Default::default()), wgpu::Color::TRANSPARENT, 0u32, &g_image),
        (finale.create_view(&Default::default()), wgpu::Color::BLACK, 256, &g_inter),
    ] {
        let mut p = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: None,
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &vue,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(fond), store: wgpu::StoreOp::Store },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        p.set_pipeline(&pipeline);
        p.set_bind_group(0, &gu, &[offset]);
        p.set_bind_group(1, groupe, &[]);
        p.set_bind_group(2, groupe, &[]); // pas de textureUser : n'importe quelle texture
        p.draw(0..4, 0..1);
    }
    let ligne = (L * 4).div_ceil(256) * 256;
    let lecture = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: (ligne * H) as u64,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    enc.copy_texture_to_buffer(
        finale.as_image_copy(),
        wgpu::TexelCopyBufferInfo { buffer: &lecture, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(ligne), rows_per_image: None } },
        finale.size(),
    );
    queue.submit([enc.finish()]);
    lecture.slice(..).map_async(wgpu::MapMode::Read, |_| {});
    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    let d = lecture.slice(..).get_mapped_range().unwrap();
    let mut img = Vec::new();
    for y in 0..H {
        img.extend_from_slice(&d[(y * ligne) as usize..(y * ligne + L * 4) as usize]);
    }
    let f = std::fs::File::create(&sortie).unwrap();
    let mut e = png::Encoder::new(std::io::BufWriter::new(f), L, H);
    e.set_color(png::ColorType::Rgba);
    e.write_header().unwrap().write_image_data(&img).unwrap();
    println!("{} : effet {} {:?} → {sortie}", adaptateur.get_info().name, effet.nom(), &k[..4]);
}
