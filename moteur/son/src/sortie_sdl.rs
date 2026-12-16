//! Sortie SDL3 : le fil audio de SDL tire le PCM du mélangeur partagé (même principe que
//! le moteur réécrit de ghostpia, `rendu/src/plateforme.rs`). Format demandé : flottants stéréo à la
//! fréquence du mélangeur ; SDL convertit vers le périphérique si besoin.
//!
//! Pour des essais silencieux, choisir le pilote factice avant l'ouverture
//! (`SDL_AUDIO_DRIVER=dummy`, ou [`SortieSdl::ouvrir_factice`]).

use crate::melangeur::Melangeur;
use sdl3_sys::everything::*;
use std::ffi::{CStr, c_int, c_void};
use std::sync::{Arc, Mutex};

pub struct SortieSdl {
    flux: *mut SDL_AudioStream,
    /// Adresse stable passée au rappel de SDL : la boîte ne bouge pas quand `SortieSdl` bouge.
    #[allow(clippy::redundant_allocation)]
    _partage: Box<Arc<Mutex<Melangeur>>>,
}

fn erreur(ou: &str) -> String {
    let e = unsafe { CStr::from_ptr(SDL_GetError()) }.to_string_lossy().into_owned();
    format!("SDL {ou} : {e}")
}

unsafe extern "C" fn rendre(donnees: *mut c_void, flux: *mut SDL_AudioStream, demande: c_int, _total: c_int) {
    let m = unsafe { &*(donnees as *const Arc<Mutex<Melangeur>>) };
    let n = (demande.max(0) as usize / 8).max(1) * 2;
    let mut t = vec![0f32; n];
    if let Ok(mut m) = m.lock() {
        m.produire(&mut t);
    }
    unsafe { SDL_PutAudioStreamData(flux, t.as_ptr().cast(), (n * 4) as i32) };
}

impl SortieSdl {
    /// Ouvre la sortie par défaut. Initialise le sous-système audio de SDL (compté : il est
    /// rendu à la fermeture).
    pub fn ouvrir(m: Arc<Mutex<Melangeur>>) -> Result<SortieSdl, String> {
        if !unsafe { SDL_InitSubSystem(SDL_INIT_AUDIO) } {
            return Err(erreur("audio"));
        }
        let frequence = m.lock().map(|m| m.frequence).unwrap_or(crate::melangeur::FREQUENCE);
        let spec = SDL_AudioSpec { format: SDL_AUDIO_F32, channels: 2, freq: frequence as i32 };
        let partage = Box::new(m);
        let ptr = &*partage as *const Arc<Mutex<Melangeur>> as *mut c_void;
        let flux = unsafe { SDL_OpenAudioDeviceStream(SDL_AUDIO_DEVICE_DEFAULT_PLAYBACK, &spec, Some(rendre), ptr) };
        if flux.is_null() {
            unsafe { SDL_QuitSubSystem(SDL_INIT_AUDIO) };
            return Err(erreur("ouverture du son"));
        }
        unsafe { SDL_ResumeAudioStreamDevice(flux) };
        Ok(SortieSdl { flux, _partage: partage })
    }

    /// Ouvre la sortie avec le pilote factice de SDL : le mélangeur est tiré au rythme réel
    /// mais rien n'est joué (essais).
    pub fn ouvrir_factice(m: Arc<Mutex<Melangeur>>) -> Result<SortieSdl, String> {
        unsafe { SDL_SetHint(SDL_HINT_AUDIO_DRIVER, c"dummy".as_ptr()) };
        SortieSdl::ouvrir(m)
    }

    /// Nom du pilote audio en service (`dummy`, `coreaudio`, `aaudio`…).
    pub fn pilote() -> String {
        let p = unsafe { SDL_GetCurrentAudioDriver() };
        if p.is_null() { String::new() } else { unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned() }
    }

    /// Périphérique logique de la sortie (0 si le flux n'est plus lié à aucun périphérique).
    pub fn peripherique(&self) -> u32 {
        unsafe { SDL_GetAudioStreamDevice(self.flux) }.0
    }

    /// Passage en arrière-plan : le périphérique cesse de tirer le mélangeur.
    pub fn pause(&self) {
        unsafe { SDL_PauseAudioStreamDevice(self.flux) };
    }

    /// Retour au premier plan.
    pub fn reprendre(&self) {
        unsafe { SDL_ResumeAudioStreamDevice(self.flux) };
    }
}

impl Drop for SortieSdl {
    fn drop(&mut self) {
        unsafe {
            SDL_DestroyAudioStream(self.flux);
            SDL_QuitSubSystem(SDL_INIT_AUDIO);
        }
    }
}
