#!/bin/sh
# Builds the Android app (arm64-v8a, debug signature) of the rewritten Artemis
# engine for Stella of The End.
#
#   android/compiler.sh [--sans-gradle] [--hors-ligne]
#
# Steps:
#   1. SDL 3 (libSDL3.so) from the official source archive, with the NDK's
#      CMake toolchain; its Java glue (org.libsdl.app) is compiled by Gradle.
#   2. The engine (libmain.so, crate android/rust) with cargo-ndk.
#   3. The launcher icon from the player's game (STELLA_JEU), if it is set.
#   4. The APK with Gradle.
#   5. A check that no path of the build machine is left.
#
# Cargo and Gradle fetch their dependencies the first time. --hors-ligne
# makes both work offline, once their caches hold what they need.
#
# Needs: NDK (ANDROID_NDK_HOME), Android SDK (ANDROID_HOME), JDK 17, CMake,
# ninja, rustup target aarch64-linux-android, cargo-ndk; for the icon, python3
# with numpy, and ffmpeg.
#
# Third-party sources go to android/sources-tierces/ (ignored by git):
#   SDL3-3.4.22.tar.gz  https://github.com/libsdl-org/SDL/releases/download/release-3.4.22/SDL3-3.4.22.tar.gz
#   SHA-256 60311d7eb782ba4db8dcf29c01c25e04071973a464a31dd96016dcdbe3ec9427
set -eu

ici=$(cd "$(dirname "$0")" && pwd)
SDL_VERSION=3.4.22
SDL_SHA256=60311d7eb782ba4db8dcf29c01c25e04071973a464a31dd96016dcdbe3ec9427
API=30
ABI=arm64-v8a

gradle=1
hors_ligne=
while [ $# -gt 0 ]; do
    case $1 in
        --sans-gradle) gradle=0; shift ;;
        --hors-ligne) hors_ligne=--offline; shift ;;
        *) echo "option inconnue : $1" >&2; exit 2 ;;
    esac
done

: "${ANDROID_NDK_HOME:?ANDROID_NDK_HOME non défini}"
: "${ANDROID_HOME:?ANDROID_HOME non défini}"
# The Android target is installed in rustup's toolchain, not in Homebrew's
# rustc: rustup's proxies (and cargo-ndk) come first.
for d in /opt/homebrew/opt/rustup/bin "$HOME/.cargo/bin"; do
    [ -d "$d" ] && PATH=$d:$PATH
done
export PATH
export CARGO_BUILD_JOBS=${CARGO_BUILD_JOBS:-3}
[ -f "$ici/local.properties" ] || echo "sdk.dir=$ANDROID_HOME" > "$ici/local.properties"

# 1. SDL 3 -------------------------------------------------------------------
tiers=$ici/sources-tierces
archive=$tiers/SDL3-$SDL_VERSION.tar.gz
sdl=$tiers/SDL3-$SDL_VERSION
mkdir -p "$tiers"
if [ ! -f "$archive" ]; then
    echo "SDL : archive absente ($archive) ; la mettre là (release officielle) :" >&2
    echo "  https://github.com/libsdl-org/SDL/releases/download/release-$SDL_VERSION/SDL3-$SDL_VERSION.tar.gz" >&2
    exit 1
fi
somme=$(shasum -a 256 "$archive" | cut -d' ' -f1)
if [ "$somme" != "$SDL_SHA256" ]; then
    echo "SDL : empreinte inattendue ($somme)" >&2
    exit 1
fi
[ -d "$sdl" ] || tar xzf "$archive" -C "$tiers"
ln -sfn "$sdl" "$tiers/SDL3"

jni=$ici/app/src/main/jniLibs/$ABI
mkdir -p "$jni"
# No path of the build machine in the libraries (file names of asserts and
# panics, line tables): the user's home, the project and the source trees are
# replaced by neutral names. For clang the last matching map wins, for rustc
# too: general first, specific last.
racine=$(cd "$ici/.." && pwd -P)
maison=$(cd "$HOME" && pwd -P)
cargo_maison=${CARGO_HOME:-$HOME/.cargo}
carte_c="-ffile-prefix-map=$maison=/home/user -ffile-prefix-map=$sdl=SDL3-$SDL_VERSION -ffile-prefix-map=$(cd "$sdl" && pwd -P)=SDL3-$SDL_VERSION"
carte_rust="--remap-path-prefix=$maison=/home/user --remap-path-prefix=$racine=/stella --remap-path-prefix=$cargo_maison/registry/src=/cargo/registry/src"
construction_sdl=$ici/build/sdl3-$ABI-neutre
if [ ! -f "$construction_sdl/libSDL3.so" ]; then
    cmake -S "$sdl" -B "$construction_sdl" -G Ninja \
        -DCMAKE_TOOLCHAIN_FILE="$ANDROID_NDK_HOME/build/cmake/android.toolchain.cmake" \
        -DANDROID_ABI=$ABI -DANDROID_PLATFORM=android-$API \
        -DCMAKE_BUILD_TYPE=Release \
        -DCMAKE_C_FLAGS="$carte_c" -DCMAKE_CXX_FLAGS="$carte_c" \
        -DSDL_SHARED=ON -DSDL_STATIC=OFF -DSDL_TESTS=OFF -DSDL_EXAMPLES=OFF \
        -DSDL_INSTALL=OFF
    cmake --build "$construction_sdl"
fi
cp "$construction_sdl/libSDL3.so" "$jni/libSDL3.so"

# Notices shipped in the APK (assets/licences/): SDL (zlib), Lua 5.1 (MIT),
# the Theora and Ogg decoders (BSD 3-clause, Xiph.Org) and this project's
# licences.
licences=$ici/app/src/main/assets/licences
mkdir -p "$licences"
cp "$sdl/LICENSE.txt" "$licences/SDL3-LICENSE.txt"
cp "$ici/../licences/lua-5.1.txt" "$ici/../licences/theora_nrp.txt" "$ici/../licences/ogg_nrp.txt" \
    "$ici/../licences/crates.md" "$ici/../LICENSE-MIT" "$ici/../LICENSE-APACHE" "$licences/"

# 2. Engine (libmain.so) -----------------------------------------------------
# sdl3-sys finds no pkg-config file when cross-compiling and links -lSDL3:
# the search path is the folder of the libSDL3.so built above. The C code
# built by crates (Lua 5.1 of mlua) gets the same path maps as SDL.
(
    cd "$ici/rust"
    CFLAGS_aarch64_linux_android="$carte_c" \
    RUSTFLAGS="-L native=$construction_sdl $carte_rust ${RUSTFLAGS:-}" \
        cargo ndk -t $ABI -P $API -o "$ici/app/src/main/jniLibs" build --release $hors_ligne
)
[ -f "$jni/libmain.so" ] || { echo "libmain.so absente" >&2; exit 1; }

# 3. Launcher icon -----------------------------------------------------------
# Made from the player's game copy (STELLA_JEU: folder with the .pfs archives)
# by outils/icones.py (the game's own icon redone at full size, with the logo),
# into app/src/icone/res (ignored by git: no game image in the repository).
# Without a game copy, an icon made earlier stays; with none, the neutral icon
# of src/main is used.
icone=$ici/app/src/icone/res
if [ -n "${STELLA_JEU:-}" ] && [ -f "$STELLA_JEU/Stella_of_The_End.pfs" ]; then
    rm -rf "$ici/build/icone"
    python3 -I "$ici/../outils/icones.py" "$STELLA_JEU" "$ici/build/icone" >/dev/null
    rm -rf "$icone"
    mkdir -p "$(dirname "$icone")"
    cp -R "$ici/build/icone/res" "$icone"
    echo "icône : tirée du jeu"
elif [ -d "$icone" ]; then
    echo "icône : celle déjà tirée du jeu (STELLA_JEU absent)"
else
    echo "icône : neutre (STELLA_JEU absent)"
fi

# 4. APK ---------------------------------------------------------------------
if [ $gradle = 1 ]; then
    "$ici/gradlew" -p "$ici" --console=plain $hors_ligne assembleDebug
    ls -l "$ici/app/build/outputs/apk/debug/"*.apk
fi

# 5. No path of the build machine left ---------------------------------------
utilisateur=$(basename "$maison")
for f in "$jni/libmain.so" "$jni/libSDL3.so"; do
    if strings -a "$f" | grep -q -e "$maison" -e "$utilisateur"; then
        echo "chemin de la machine resté dans $f :" >&2
        strings -a "$f" | grep -e "$maison" -e "$utilisateur" | head -5 >&2
        exit 1
    fi
done
if [ $gradle = 1 ]; then
    for apk in "$ici/app/build/outputs/apk/debug/"*.apk; do
        if unzip -p "$apk" | strings -a | grep -q -e "$maison" -e "$utilisateur"; then
            echo "chemin de la machine resté dans $apk" >&2
            exit 1
        fi
    done
fi
echo "aucun chemin de la machine dans les bibliothèques ni dans l'APK"
