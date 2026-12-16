//! `libmain.so` de l'app Android : point d'entrée `SDL_main` appelé par `SDLActivity`
//! (classe `org.github.stella.port.StellaActivity`).
//!
//! Le démarrage est `stella_plateforme::lancer_arguments`, le même que celui du binaire
//! `stella-fenetre` du Mac. Ce qui est propre à Android : les sorties standard et d'erreur
//! partent dans le journal (`logcat`, étiquette `Stella`) ; le choix des fichiers (dossier
//! du jeu, sauvegardes, options du joueur) est fait côté Java.

use std::ffi::{CStr, c_char, c_int};

const ETIQUETTE: &CStr = c"Stella";

#[link(name = "log")]
unsafe extern "C" {
    fn __android_log_write(prio: c_int, tag: *const c_char, text: *const c_char) -> c_int;
}

unsafe extern "C" {
    fn pipe(fds: *mut c_int) -> c_int;
    fn dup2(old: c_int, new: c_int) -> c_int;
}

const ANDROID_LOG_INFO: c_int = 4;

fn journal(ligne: &str) {
    let c = std::ffi::CString::new(ligne.replace('\0', " ")).unwrap_or_default();
    unsafe { __android_log_write(ANDROID_LOG_INFO, ETIQUETTE.as_ptr(), c.as_ptr()) };
}

/// Redirige les descripteurs 1 et 2 vers un tube lu par un fil qui écrit chaque ligne
/// dans le journal d'Android.
fn sorties_vers_journal() {
    static FAIT: std::sync::Once = std::sync::Once::new();
    FAIT.call_once(|| {
        let mut fds = [0 as c_int; 2];
        if unsafe { pipe(fds.as_mut_ptr()) } != 0 {
            return;
        }
        unsafe {
            dup2(fds[1], 1);
            dup2(fds[1], 2);
        }
        let lecture = fds[0];
        let _ = std::thread::Builder::new().name("journal".into()).spawn(move || {
            use std::io::{BufRead, BufReader};
            use std::os::fd::FromRawFd;
            let f = unsafe { std::fs::File::from_raw_fd(lecture) };
            for ligne in BufReader::new(f).split(b'\n').map_while(Result::ok) {
                journal(&String::from_utf8_lossy(&ligne));
            }
        });
    });
}

/// Appelé par SDL sur son fil, avec les arguments de `StellaActivity.getArguments`.
///
/// # Safety
/// `argv` contient `argc` chaînes C valides (fournies par SDL).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn SDL_main(argc: c_int, argv: *mut *mut c_char) -> c_int {
    sorties_vers_journal();
    let mut args = Vec::new();
    for i in 0..argc.max(0) as usize {
        let p = unsafe { *argv.add(i) };
        if !p.is_null() {
            args.push(unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned());
        }
    }
    // argv[0] est le nom de la bibliothèque.
    if !args.is_empty() {
        args.remove(0);
    }
    match std::panic::catch_unwind(|| stella_plateforme::lancer_arguments(&args)) {
        Ok(Ok(())) => 0,
        Ok(Err(e)) => {
            eprintln!("{e}");
            1
        }
        Err(_) => {
            eprintln!("stella : panique (voir plus haut)");
            2
        }
    }
}
