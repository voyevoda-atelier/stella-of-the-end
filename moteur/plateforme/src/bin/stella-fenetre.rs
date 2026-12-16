//! Le jeu dans une fenêtre du Mac (même boucle que l'app Android) : voir
//! `stella_plateforme::lancer_arguments`.

use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match stella_plateforme::lancer_arguments(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}
