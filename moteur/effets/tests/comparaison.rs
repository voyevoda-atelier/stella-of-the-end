//! Vérification par le calcul : chaque effet est exécuté par le GPU (wgpu, hors écran, limites
//! « downlevel ») sur des images synthétiques, puis comparé pixel par pixel à la référence
//! processeur (`stella_effets::reference`, écrite d'après les HLSL du jeu).
//!
//! `STELLA_EFFETS_IMAGES=<dossier>` : écrit aussi, par effet, l'entrée, la sortie GPU et la
//! référence en PNG pour les regarder.

use stella_effets::catalogue::{poids_gauss, Constantes, Effet, TOUS};
use stella_effets::gpu::{Effets, Uniforme};
use stella_effets::reference::{self, Entrees, ImageF};

const TL: u32 = 64;
const TH: u32 = 48;
const L: u32 = 96;
const H: u32 = 72;

/// Image principale : dégradés, disque opaque, bords nets, alpha variable, zone transparente.
fn image_fore() -> Vec<u8> {
    let mut v = Vec::new();
    for y in 0..TH {
        for x in 0..TL {
            let (fx, fy) = (x as f32 / (TL - 1) as f32, y as f32 / (TH - 1) as f32);
            let d = ((fx - 0.5).powi(2) + (fy - 0.5).powi(2)).sqrt();
            let mut r = (fx * 255.0) as u8;
            let mut g = (fy * 255.0) as u8;
            let mut b = (((x / 8 + y / 8) % 2) * 200 + 30) as u8;
            let mut a = 255u8;
            if d < 0.2 {
                (r, g, b) = (250, 240, 60);
            }
            if x < 6 {
                a = 0; // bord transparent (couleur conservée en alpha non prémultiplié)
            } else if y > 40 {
                a = (x * 4) as u8;
            }
            if (x + y) % 17 == 0 {
                (r, g, b) = (255, 255, 255);
            }
            v.extend_from_slice(&[r, g, b, a]);
        }
    }
    v
}

/// Texture utilisateur : bandes colorées, alpha en dégradé vertical.
fn image_user() -> Vec<u8> {
    let mut v = Vec::new();
    for y in 0..TH {
        for x in 0..TL {
            let c = match (x / 11) % 3 {
                0 => [230, 40, 40],
                1 => [40, 200, 90],
                _ => [60, 80, 240],
            };
            v.extend_from_slice(&[c[0], c[1], c[2], (y * 255 / (TH - 1)) as u8]);
        }
    }
    v
}

fn premultiplier(v: &[u8]) -> Vec<u8> {
    v.chunks_exact(4)
        .flat_map(|p| {
            let a = p[3] as f32 / 255.0;
            [(p[0] as f32 * a).round() as u8, (p[1] as f32 * a).round() as u8, (p[2] as f32 * a).round() as u8, p[3]]
        })
        .collect()
}

/// Constantes d'essai : valeurs que le jeu passe réellement quand il y en a (scripts Lua).
fn cas() -> Vec<(Effet, Constantes, &'static str)> {
    let mut v = Vec::new();
    let c = |x: &[f32]| {
        let mut k = [0.0; 16];
        k[..x.len()].copy_from_slice(x);
        k
    };
    let mut gauss = |effet, n: f64, pas: f32| {
        let mut k = [0.0; 16];
        k[..8].copy_from_slice(&poids_gauss(n));
        k[8] = pas;
        v.push((effet, k, "flou"));
    };
    gauss(Effet::BlurH, 4.0, 1.0 / 64.0);
    gauss(Effet::BlurV, 12.0, 1.0 / 48.0);
    for e in TOUS {
        let k = match e {
            Effet::BlurH | Effet::BlurV => continue,
            // fg style=cadd scolor=0xffffff (01_stella_08_2) ; et une teinte partielle.
            Effet::Cadd => {
                v.push((e, c(&[1.0, 1.0, 1.0]), "blanc (jeu)"));
                c(&[0.2, -0.1, 0.05])
            }
            Effet::Cmul => c(&[0.94, 0.78, 0.57]),
            Effet::Rgb => c(&[-1.0, 0.2, 0.0]),
            Effet::Sepia => c(&[0.94, 0.78, 0.57]),
            // init.shader_sepia2 = {0.0, 0.89, 0.84} (list_windows.tbl)
            Effet::Sepia2 => c(&[0.0, 0.89, 0.84]),
            Effet::Mosaic => c(&[7.3, 16.0 / 9.0]),
            Effet::Raster => c(&[37.0, 1440.0, 0.02]),
            // sig_240 au plus fort : size = 10 / 10, fade = 1 ; centre de l'écran.
            Effet::Radial => {
                v.push((e, c(&[0.5, 0.5, 0.4, 0.5]), "fondu 0,5"));
                c(&[0.5, 0.5, 1.0, 1.0])
            }
            Effet::Uzumaki => c(&[1.0 / 1920.0, 1.0 / 1080.0, 0.1, 2.0]),
            Effet::Add | Effet::Screen | Effet::Compbr | Effet::Compbrc | Effet::Compdk | Effet::Compdkc => c(&[1.0]),
            Effet::Mul => c(&[0.7]),
            _ => [0.0; 16],
        };
        v.push((e, k, ""));
    }
    v
}

struct Gpu {
    device: wgpu::Device,
    queue: wgpu::Queue,
}

fn gpu() -> Option<Gpu> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adaptateur = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default())).ok()?;
    eprintln!("adaptateur : {:?} ({:?})", adaptateur.get_info().name, adaptateur.get_info().backend);
    // Limites « downlevel » : ce que garantit un appareil Vulkan modeste (Android).
    let (device, queue) = pollster::block_on(adaptateur.request_device(&wgpu::DeviceDescriptor {
        label: Some("essais"),
        required_limits: wgpu::Limits::downlevel_defaults(),
        ..Default::default()
    }))
    .ok()?;
    Some(Gpu { device, queue })
}

fn texture(g: &Gpu, octets: &[u8]) -> wgpu::TextureView {
    let t = g.device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d { width: TL, height: TH, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    g.queue.write_texture(
        t.as_image_copy(),
        octets,
        wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(TL * 4), rows_per_image: None },
        wgpu::Extent3d { width: TL, height: TH, depth_or_array_layers: 1 },
    );
    t.create_view(&Default::default())
}

/// Rend un effet dans une cible L × H (remplacement, sans mélange) et relit les octets.
fn rendre(g: &Gpu, fx: &mut Effets, fore: &wgpu::TextureView, user: &wgpu::TextureView, u: Uniforme) -> Vec<u8> {
    let cible = g.device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d { width: L, height: H, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    let vue = cible.create_view(&Default::default());
    let tampon = g.device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: 256,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    g.queue.write_buffer(&tampon, 0, bytemuck::bytes_of(&u));
    let ech = stella_effets::gpu::echantillonneur(&g.device);
    let gu = fx.groupe_uniformes(&g.device, &tampon);
    let gf = fx.groupe_texture(&g.device, fore, &ech);
    let gs = fx.groupe_texture(&g.device, user, &ech);
    let pipeline = fx.pipeline(&g.device, wgpu::TextureFormat::Rgba8Unorm, None).clone();
    let ligne = (L * 4).div_ceil(256) * 256;
    let lecture = g.device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: (ligne * H) as u64,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut enc = g.device.create_command_encoder(&Default::default());
    {
        let mut p = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: None,
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &vue,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        p.set_pipeline(&pipeline);
        p.set_bind_group(0, &gu, &[0]);
        p.set_bind_group(1, &gf, &[]);
        p.set_bind_group(2, &gs, &[]);
        p.draw(0..4, 0..1);
    }
    enc.copy_texture_to_buffer(
        cible.as_image_copy(),
        wgpu::TexelCopyBufferInfo { buffer: &lecture, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(ligne), rows_per_image: None } },
        wgpu::Extent3d { width: L, height: H, depth_or_array_layers: 1 },
    );
    g.queue.submit([enc.finish()]);
    let tranche = lecture.slice(..);
    tranche.map_async(wgpu::MapMode::Read, |_| {});
    g.device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    let d = tranche.get_mapped_range().unwrap();
    let mut v = Vec::with_capacity((L * H * 4) as usize);
    for y in 0..H {
        let o = (y * ligne) as usize;
        v.extend_from_slice(&d[o..o + (L * 4) as usize]);
    }
    v
}

fn ecrire_png(chemin: &std::path::Path, l: u32, h: u32, octets: &[u8]) {
    let f = std::fs::File::create(chemin).unwrap();
    let mut e = png::Encoder::new(std::io::BufWriter::new(f), l, h);
    e.set_color(png::ColorType::Rgba);
    e.set_depth(png::BitDepth::Eight);
    e.write_header().unwrap().write_image_data(octets).unwrap();
}

/// Écart en 1/255 : maximum sur tous les pixels, maximum sur les pixels stables, nombre
/// de valeurs stables au-delà de 1/255, nombre de pixels instables.
fn comparer(gpu: &[u8], attendu: &[[f64; 4]], instable: &[bool]) -> (f64, f64, usize, usize) {
    let (mut max, mut max_stable) = (0.0f64, 0.0f64);
    let mut n = 0;
    for (i, p) in attendu.iter().enumerate() {
        for c in 0..4 {
            let e = (gpu[i * 4 + c] as f64 - p[c] * 255.0).abs();
            max = max.max(e);
            if !instable[i] {
                max_stable = max_stable.max(e);
                if e > 1.0 {
                    n += 1;
                }
            }
        }
    }
    (max, max_stable, n, instable.iter().filter(|x| **x).count())
}

/// Pixel « instable » : la référence y change de plus de 2/255 quand on déplace le point
/// d'échantillonnage d'un 256e de texel (précision du filtrage bilinéaire des GPU) ou qu'on
/// arrondit l'entrée : seuils (`blend2`), division par un alpha presque nul (entrée
/// prémultipliée en 8 bits). L'écart n'y dit rien de la formule.
/// En entrée prémultipliée, un texel filtré d'alpha < 8/255 compte aussi comme instable : la
/// couleur y est divisée par l'alpha, ce qui multiplie par plus de 32 l'imprécision du
/// filtrage 8 bits du GPU (constaté : jusqu'à 3,6/255 sur `blend`, qui rend visibles ces
/// pixels presque transparents).
fn instabilite(e: &Entrees, x: usize, y: usize) -> bool {
    let (u, v) = ((x as f64 + 0.5) / L as f64, (y as f64 + 0.5) / H as f64);
    if e.premul && e.fore.echantillon(u, v)[3] < 8.0 / 255.0 {
        return true;
    }
    let borne = |f: [f64; 4]| {
        let a = f[3].clamp(0.0, 1.0);
        [f[0].clamp(0.0, 1.0) * a, f[1].clamp(0.0, 1.0) * a, f[2].clamp(0.0, 1.0) * a, a]
    };
    let c = borne(reference::shader(e, u, v));
    let d = 1.0 / (256.0 * TL as f64);
    [(d, 0.0), (-d, 0.0), (0.0, d), (0.0, -d)].iter().any(|(du, dv)| {
        let o = borne(reference::shader(e, u + du, v + dv));
        (0..4).any(|i| (o[i] - c[i]).abs() * 255.0 > 2.0)
    })
}

#[test]
fn effets_gpu_contre_reference() {
    let Some(g) = gpu() else {
        eprintln!("pas de GPU : essai sauté");
        return;
    };
    let dossier = std::env::var("STELLA_EFFETS_IMAGES").ok().map(std::path::PathBuf::from);
    if let Some(d) = &dossier {
        std::fs::create_dir_all(d).unwrap();
    }
    let mut fx = Effets::nouveau(&g.device, None);
    let (f8, u8_) = (image_fore(), image_user());
    let (fp, up) = (premultiplier(&f8), premultiplier(&u8_));
    let (tf, tu, tfp, tup) = (texture(&g, &f8), texture(&g, &u8_), texture(&g, &fp), texture(&g, &up));
    let im = |o: &[u8]| ImageF::depuis_rgba8(TL as usize, TH as usize, o);
    let (rf, ru, rfp, rup) = (im(&f8), im(&u8_), im(&fp), im(&up));
    let mut pire: f64 = 0.0;
    let mut planche: Vec<Vec<u8>> = Vec::new();
    println!("{:<9} {:<12} | non prémultiplié : max, max stable, >1/255, instables | prémultiplié : idem", "effet", "constantes");
    for (effet, k, note) in cas() {
        let alpha = 0.8;
        let mut ligne = format!("{:<9} {:<12}", effet.nom(), note);
        for premul in [false, true] {
            let (tfore, tuser, rfore, ruser) = if premul { (&tfp, &tup, &rfp, &rup) } else { (&tf, &tu, &rf, &ru) };
            let u = Uniforme::plein_ecran().effet(effet, alpha, premul, premul, &k);
            let sortie = rendre(&g, &mut fx, tfore, tuser, u);
            let e = Entrees { effet, fore: rfore, premul, user: ruser, premul_user: premul, alpha: alpha as f64, k };
            let attendu: Vec<[f64; 4]> =
                (0..H as usize).flat_map(|y| (0..L as usize).map(move |x| (x, y))).map(|(x, y)| reference::pixel(&e, x, y, L as usize, H as usize)).collect();
            let instable: Vec<bool> = (0..H as usize).flat_map(|y| (0..L as usize).map(move |x| (x, y))).map(|(x, y)| instabilite(&e, x, y)).collect();
            let (max, max_stable, n, ni) = comparer(&sortie, &attendu, &instable);
            if std::env::var("STELLA_EFFETS_DETAIL").ok().as_deref() == Some(effet.nom()) {
                for (i, p) in attendu.iter().enumerate() {
                    let ecart = (0..4).map(|c| (sortie[i * 4 + c] as f64 - p[c] * 255.0).abs()).fold(0.0, f64::max);
                    if ecart > 1.0 {
                        let (x, y) = (i % L as usize, i / L as usize);
                        let brut = rfore.echantillon((x as f64 + 0.5) / L as f64, (y as f64 + 0.5) / H as f64);
                        println!("  premul={premul} ({x},{y}) gpu {:?} réf {:?} texture {:?}", &sortie[i * 4..i * 4 + 4], p.map(|c| (c * 255.0 * 100.0).round() / 100.0), brut.map(|c| (c * 255.0 * 100.0).round() / 100.0));
                    }
                }
            }
            pire = pire.max(max_stable);
            ligne += &format!(" {:>6.2} {:>5.2} {:>6} {:>5}", max, max_stable, n, ni);
            if let Some(d) = &dossier {
                let suffixe = format!("{}{}{}", effet.nom(), if note.is_empty() { String::new() } else { format!("-{}", note.split(' ').next().unwrap()) }, if premul { "-premul" } else { "" });
                ecrire_png(&d.join(format!("{suffixe}-gpu.png")), L, H, &sortie);
                let r: Vec<u8> = attendu.iter().flat_map(|p| p.map(|c| (c * 255.0).round() as u8)).collect();
                ecrire_png(&d.join(format!("{suffixe}-ref.png")), L, H, &r);
                planche.push(sortie.clone());
                planche.push(r);
            }
        }
        println!("{ligne}");
    }
    if let Some(d) = &dossier {
        ecrire_png(&d.join("entree-fore.png"), TL, TH, &f8);
        ecrire_png(&d.join("entree-user.png"), TL, TH, &u8_);
        // Planche : une ligne par cas, colonnes GPU / référence (droit) puis GPU / référence
        // (prémultiplié), posées sur un damier.
        let (nl, nc) = (planche.len() / 4, 4usize);
        let (pl, ph) = (nc * (L as usize + 4), nl * (H as usize + 4));
        let mut img = vec![0u8; pl * ph * 4];
        for (k, im) in planche.iter().enumerate() {
            let (lg, col) = (k / 4, k % 4);
            for y in 0..H as usize {
                for x in 0..L as usize {
                    let fond = if (x / 8 + y / 8) % 2 == 0 { 0.35 } else { 0.65 };
                    let p = &im[(y * L as usize + x) * 4..][..4];
                    let a = p[3] as f64 / 255.0;
                    let o = ((lg * (H as usize + 4) + y) * pl + col * (L as usize + 4) + x) * 4;
                    for c in 0..3 {
                        img[o + c] = ((p[c] as f64 / 255.0 + fond * (1.0 - a)) * 255.0).round().min(255.0) as u8;
                    }
                    img[o + 3] = 255;
                }
            }
        }
        ecrire_png(&d.join("planche.png"), pl as u32, ph as u32, &img);
    }
    println!("écart maximal (pixels stables) : {pire:.2} / 255");
    assert!(pire <= 1.5, "écart maximal {pire} / 255");
}
