# Building

The engine is a Cargo workspace in `moteur/`; the Android app is in
`android/`. Everything was built on macOS (Apple silicon). Nothing of the
game is needed to build; the game is only read at run time, and by the
tests that look for it.

## macOS

Needs a recent stable Rust (edition 2024), and from Homebrew `sdl3` and
`pkg-config` (the crate `sdl3-sys` finds SDL 3 through pkg-config). The
full-screen movies are decoded by `ffmpeg` and `ffprobe` at run time.

```sh
cd moteur
cargo build --release -p stella-appli
```

The engine is `moteur/target/release/stella` (see
[getting-started.md](getting-started.md#5-on-a-mac)). Cargo fetches the
crates the first time; later builds work offline.

### Tests

```sh
cd moteur
cargo test --workspace --release
```

Without the game, the tests use made-up data only. With the game, more
tests run on the player's files, read-only:

| Variable | Folder | Adds |
|---|---|---|
| `STELLA_JEU` | the installed game | archives, scripts, fonts, `.rft` files, the script loop on the real boot scripts |
| `STELLA_SAUVEGARDES` | a copy of the Windows `savedata` folder | contents of the Windows save files read and written back byte for byte, Pluto data read by Lua |
| `STELLA_TICKET` | your `steam-ticket.bin` (a file) | Steam's signature checked on your real proof of purchase; with `STELLA_JEU`, the game started with it |

The proof of purchase is tested with tickets made up and signed with a key
made for the tests. Without `STELLA_TICKET`, the game is still started once,
to check that it refuses to start without a proof of purchase. Nothing of
the ticket is printed.

### Automatic run and visual review

`stella-parcours` plays the whole game without a window, then each scene on
its own, then the menus, and checks that every English line is read once,
in order. Its exit code is 0 when everything passes; it is the regression
check of the project. It takes a few minutes.

```sh
cargo run --release -p stella-parcours -- --jeu "<game folder>" --sortie "<report folder>"
```

Like the game, they need the proof of purchase: `steam-ticket.bin` in the
game folder, or the file given by `STELLA_TICKET`. The accepted copy goes
to the user's data folder, or to the folder given by `STELLA_DONNEES`.

`stella-revue` (crate `stella-appli`) renders every story scene to
pictures and checks each frame for missing files and text outside its
window. Both write reports that name the game's files and blocks, and the
pictures are the game's: keep their output outside the repository.

### Other tools

| Command | Does |
|---|---|
| `stella-donnees liste\|empreintes\|extraire\|script <game folder> …` | lists or extracts the archives, prints the SHA-256 of each file, prints a tag script |
| `stella-sauvegarde json\|pluto\|verifier\|partie <file.dat>` | shows a save file, or reads it and writes it back to check it (never modifies it) |
| `stella-son inventaire --jeu <game folder>` | decodes every sound of the archives and checks their lengths and loop joins |
| `stella-films-1080p` | converts the Windows movies of your copy (used by `outils/films-1080p.sh`) |
| `stella-ecart <a.png> <b.png>` | compares two pictures (a frame of this engine and a screenshot of the original) |

Each prints its usage (in French) when run without arguments. Python
prototypes of the file readers are in `outils/` (see
[file-formats.md](file-formats.md)).

## Android

Needs:

- the Android SDK (`ANDROID_HOME`) with platform 35, and the NDK
  (`ANDROID_NDK_HOME`; built with NDK 29);
- JDK 17, CMake and ninja;
- Rust with the Android target and cargo-ndk:

  ```sh
  rustup target add aarch64-linux-android
  cargo install cargo-ndk
  ```

- the SDL 3.4.22 source archive, downloaded from the SDL releases and put
  in `android/sources-tierces/` (ignored by git):

  ```text
  https://github.com/libsdl-org/SDL/releases/download/release-3.4.22/SDL3-3.4.22.tar.gz
  SHA-256 60311d7eb782ba4db8dcf29c01c25e04071973a464a31dd96016dcdbe3ec9427
  ```

Then:

```sh
android/compiler.sh                # online: Cargo and Gradle fetch what they need
android/compiler.sh --hors-ligne   # offline, once their caches are filled
```

The script:

1. builds `libSDL3.so` with the NDK's CMake toolchain (its Java part is
   compiled by Gradle from the same source tree);
2. builds the engine as `libmain.so` (crate `android/rust`) with cargo-ndk;
3. builds the launcher icon from your game if `STELLA_JEU` is set
   ([getting-started.md](getting-started.md#4-optional-the-launcher-icon));
4. builds the APK with Gradle:
   `android/app/build/outputs/apk/debug/app-debug.apk`;
5. checks that no path of the build machine is left in the libraries or
   the APK (build paths are remapped to neutral names).

The APK is signed with the usual debug key (`~/.android/debug.keystore`),
for `arm64-v8a` only, and needs Android 11 or later and Vulkan. It ships the
notices of SDL, Lua and the Theora and Ogg decoders, a list of the Rust
crates and their licences, and this project's licences in
`assets/licences/`.

`compiler.sh` uses `shasum` and `strings` as found on macOS; other systems
may need small changes.
