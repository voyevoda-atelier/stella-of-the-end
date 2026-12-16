#!/bin/sh
# Convertit les films 1080p de sa propre copie du jeu Windows pour le moteur (Mac, Android).
#
# Le jeu Windows livre ses films en WMV3 1080p (movie/<nom>.dat), que les téléphones ne savent
# pas décoder ; le profil mobile fournit des MP4 720p (movie/mb/). Cette commande refait des MP4
# 1080p (H.264 High 4.1 + AAC 48 kHz, 30 images/s, une image clé toutes les 2 s, faststart),
# sans toucher aux fichiers du jeu : elle les lit et écrit dans un dossier à part.
#
#   outils/films-1080p.sh <dossier du jeu> <dossier de sortie> [--crf 22] [--fils 3] [--psnr] [nom…]
#
# Exemples :
#   outils/films-1080p.sh ~/Jeux/Stella ~/Jeux/Stella-films-hd --psnr
#   outils/films-1080p.sh ~/Jeux/Stella ~/Jeux/Stella-films-hd op01
#
# Puis :
# - Mac : lancer le moteur avec STELLA_FILMS_HD=<dossier de sortie> ;
# - Android : copier les MP4 dans le dossier du jeu du téléphone, sous movie/hd/
#   (par exemple adb push <dossier de sortie>/. /sdcard/StellaOfTheEnd/movie/hd/).
# Le moteur prend movie/hd/<nom>.mp4 (ou STELLA_FILMS_HD) s'il existe, sinon movie/mb/<nom>.mp4.
#
# Contrôles faits pour chaque film : même nombre d'images que la source, image et son à partir
# de 0, son fini au même instant que dans la source (à un bloc AAC près) ; --psnr mesure en plus
# l'écart à la source image par image. Avec les réglages par défaut (CRF 22, preset medium),
# compter environ 700 Mo pour les quatre films et 9 min d'encodage sur 3 cœurs d'un Mac récent
# (autant en plus avec --psnr).
#
# Il faut Rust (cargo), ffmpeg et ffprobe avec libx264 dans le PATH.
set -eu
racine=$(cd "$(dirname "$0")/.." && pwd)
exec cargo run --release --quiet --manifest-path "$racine/moteur/Cargo.toml" -p stella-video --bin stella-films-1080p -- "$@"
