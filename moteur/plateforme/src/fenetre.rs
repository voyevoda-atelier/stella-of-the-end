//! Fenêtre SDL3 et sa surface wgpu : Metal sur Mac (vue CAMetalLayer de SDL), Vulkan sur
//! Android (ANativeWindow donnée par SDL). Reprise de la fenêtre du moteur réécrit de
//! ghostpia (même auteur).

use sdl3_sys::everything::*;
use std::ffi::{CStr, CString};
#[allow(unused_imports)]
use std::ffi::c_void;
#[allow(unused_imports)]
use std::ptr::null_mut;

pub fn erreur_sdl(quoi: &str) -> String {
    let e = SDL_GetError();
    let e = if e.is_null() { "?".into() } else { unsafe { CStr::from_ptr(e) }.to_string_lossy().into_owned() };
    format!("{quoi} : {e}")
}

/// Fenêtre SDL3 et sa surface wgpu.
pub struct Fenetre {
    pub fenetre: *mut SDL_Window,
    #[cfg(target_os = "macos")]
    vue_metal: SDL_MetalView,
    pub instance: wgpu::Instance,
    pub surface: wgpu::Surface<'static>,
    pub config: Option<wgpu::SurfaceConfiguration>,
    /// ANativeWindow dont la surface est tirée. Android la détruit à la mise en arrière-plan
    /// et au pliage (`surfaceDestroyed`) puis en donne une autre (`surfaceCreated`) : SDL met
    /// à jour la propriété de la fenêtre, la surface est alors refaite par
    /// [`Fenetre::surface_disponible`].
    #[cfg(target_os = "android")]
    native: *mut c_void,
}

/// Surface Vulkan d'une ANativeWindow.
#[cfg(target_os = "android")]
fn surface_android(instance: &wgpu::Instance, p: *mut c_void) -> Result<wgpu::Surface<'static>, String> {
    let nw = std::ptr::NonNull::new(p).ok_or("ANativeWindow absente")?;
    let fh = raw_window_handle::AndroidNdkWindowHandle::new(nw);
    unsafe {
        instance.create_surface_unsafe(wgpu::SurfaceTargetUnsafe::RawHandle {
            raw_display_handle: Some(raw_window_handle::RawDisplayHandle::Android(raw_window_handle::AndroidDisplayHandle::new())),
            raw_window_handle: raw_window_handle::RawWindowHandle::AndroidNdk(fh),
        })
    }
    .map_err(|e| e.to_string())
}

/// ANativeWindow actuelle de la fenêtre SDL (nulle entre `surfaceDestroyed` et
/// `surfaceCreated`).
#[cfg(target_os = "android")]
fn fenetre_native(fenetre: *mut SDL_Window) -> *mut c_void {
    unsafe { SDL_GetPointerProperty(SDL_GetWindowProperties(fenetre), SDL_PROP_WINDOW_ANDROID_WINDOW_POINTER, null_mut()) }
}

impl Fenetre {
    /// Ouvre la fenêtre : plein écran sur Android, qui suit l'orientation de l'appareil en
    /// respectant le verrouillage de rotation ; redimensionnable ailleurs.
    pub fn ouvrir(titre: &str, l: i32, h: i32) -> Result<Fenetre, String> {
        unsafe {
            // Les doigts arrivent comme doigts seulement (pas de souris synthétique), le
            // retour d'Android comme une touche (AC_BACK).
            SDL_SetHint(SDL_HINT_TOUCH_MOUSE_EVENTS, c"0".as_ptr());
            SDL_SetHint(SDL_HINT_MOUSE_TOUCH_EVENTS, c"0".as_ptr());
            SDL_SetHint(SDL_HINT_ANDROID_TRAP_BACK_BUTTON, c"1".as_ptr());
            SDL_SetHint(SDL_HINT_ORIENTATIONS, c"LandscapeLeft LandscapeRight Portrait PortraitUpsideDown".as_ptr());
            if !SDL_Init(SDL_INIT_VIDEO) {
                return Err(erreur_sdl("SDL_Init"));
            }
            let mut drapeaux = SDL_WINDOW_HIGH_PIXEL_DENSITY | SDL_WINDOW_RESIZABLE;
            if cfg!(target_os = "android") {
                drapeaux |= SDL_WINDOW_FULLSCREEN | SDL_WINDOW_VULKAN;
            }
            if cfg!(target_os = "macos") {
                drapeaux |= SDL_WINDOW_METAL;
            }
            let t = CString::new(titre).unwrap_or_default();
            let fenetre = SDL_CreateWindow(t.as_ptr(), l, h, drapeaux);
            if fenetre.is_null() {
                return Err(erreur_sdl("fenêtre"));
            }
            let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
            #[cfg(target_os = "macos")]
            let (surface, vue_metal) = {
                let vue = SDL_Metal_CreateView(fenetre);
                let couche = SDL_Metal_GetLayer(vue);
                let s = instance.create_surface_unsafe(wgpu::SurfaceTargetUnsafe::CoreAnimationLayer(couche)).map_err(|e| e.to_string())?;
                (s, vue)
            };
            #[cfg(target_os = "android")]
            let native = fenetre_native(fenetre);
            #[cfg(target_os = "android")]
            let surface = surface_android(&instance, native)?;
            #[cfg(not(any(target_os = "macos", target_os = "android")))]
            let surface: wgpu::Surface<'static> = return Err("plateforme sans surface prévue".into());
            Ok(Fenetre {
                fenetre,
                #[cfg(target_os = "macos")]
                vue_metal,
                instance,
                surface,
                config: None,
                #[cfg(target_os = "android")]
                native,
            })
        }
    }

    pub fn taille_pixels(&self) -> [u32; 2] {
        let (mut l, mut h) = (0, 0);
        unsafe { SDL_GetWindowSizeInPixels(self.fenetre, &mut l, &mut h) };
        [l.max(1) as u32, h.max(1) as u32]
    }

    /// Pixels de la fenêtre par dp (densité d'Android, 2 sur un écran Retina).
    pub fn densite(&self) -> f64 {
        let d = unsafe { SDL_GetWindowDisplayScale(self.fenetre) } as f64;
        if d.is_finite() && d > 0.0 { d } else { 1.0 }
    }

    /// Vrai si une surface utilisable existe. Sur Android, refait la surface quand SDL a
    /// reçu une nouvelle ANativeWindow (retour d'arrière-plan, pliage) ; faux tant qu'il
    /// n'y en a aucune (application cachée) : ne rien dessiner alors.
    pub fn surface_disponible(&mut self) -> bool {
        #[cfg(target_os = "android")]
        {
            let p = fenetre_native(self.fenetre);
            if p.is_null() {
                return false;
            }
            if p != self.native {
                match surface_android(&self.instance, p) {
                    Ok(s) => {
                        self.surface = s;
                        self.native = p;
                        self.config = None;
                        eprintln!("surface refaite (nouvelle fenêtre native)");
                    }
                    Err(e) => {
                        eprintln!("surface : {e}");
                        return false;
                    }
                }
            }
        }
        true
    }

    /// (Re)configure la surface à la taille de la fenêtre. Sans fenêtre native, ne fait
    /// rien (`config` reste vide).
    pub fn configurer(&mut self, adaptateur: &wgpu::Adapter, device: &wgpu::Device) {
        if !self.surface_disponible() {
            self.config = None;
            return;
        }
        let [l, h] = self.taille_pixels();
        let caps = self.surface.get_capabilities(adaptateur);
        if caps.formats.is_empty() {
            eprintln!("surface : aucun format pour cet adaptateur");
            self.config = None;
            return;
        }
        // Le rendu écrit des valeurs en espace gamma : surface non sRGB, copie telle quelle.
        let format = caps.formats.iter().copied().find(|f| f.remove_srgb_suffix() == *f).unwrap_or(caps.formats[0]);
        let c = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            width: l,
            height: h,
            present_mode: wgpu::PresentMode::Fifo,
            desired_maximum_frame_latency: 2,
            alpha_mode: caps.alpha_modes[0],
            view_formats: vec![],
            color_space: wgpu::SurfaceColorSpace::Auto,
        };
        // Une fenêtre native détruite entre-temps ne doit pas faire paniquer le gestionnaire
        // d'erreurs de wgpu : l'erreur est captée et la surface reste à refaire.
        let portee = device.push_error_scope(wgpu::ErrorFilter::Validation);
        self.surface.configure(device, &c);
        if let Some(e) = pollster::block_on(portee.pop()) {
            eprintln!("surface : configuration refusée : {e}");
            self.config = None;
            return;
        }
        eprintln!("surface : {l}×{h}, {format:?}");
        self.config = Some(c);
    }

    /// Message d'erreur bloquant (boîte de dialogue du système).
    pub fn message(&self, titre: &str, texte: &str) {
        let t = CString::new(titre).unwrap_or_default();
        let m = CString::new(texte.replace('\0', " ")).unwrap_or_default();
        unsafe { SDL_ShowSimpleMessageBox(SDL_MESSAGEBOX_ERROR, t.as_ptr(), m.as_ptr(), self.fenetre) };
    }
}

impl Drop for Fenetre {
    fn drop(&mut self) {
        unsafe {
            #[cfg(target_os = "macos")]
            SDL_Metal_DestroyView(self.vue_metal);
            SDL_DestroyWindow(self.fenetre);
            SDL_Quit();
        }
    }
}
