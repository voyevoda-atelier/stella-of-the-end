# Stella of The End

Play **Stella of The End** (Key, 2022) on an Android phone or a Mac, using
**your own copy of the Windows game** bought on Steam.

The Steam release runs on Artemis, a commercial visual novel engine: a
native core written in C++ that runs the game's own Lua scripts. (The
Japanese Windows release of 2022 runs on another engine, Siglus, and does
not work with this project.) This project is a new
engine, written from scratch in Rust, that replaces that native core. It
reads the files of the installed game as they are (archives, scripts,
pictures, sounds, movies, fonts) and runs the game's original Lua scripts
unchanged on top of it: the script loop and its tags, the layers, effects
and transitions, the text layout, the sound, the movies, the saves and the
auto and skip modes. It loads saves made by the Windows version.

> **Unofficial fan project, not affiliated with or endorsed by Key or
> VISUAL ARTS.** This repository contains no file of the game: no script,
> text, picture, sound, movie, font or program, and no picture of the game.
> No APK and no game file is provided, and none will be sent on request.

**Platforms:** Android (arm64, Vulkan) and macOS (Apple silicon).

The game on VNDB: [v29443](https://vndb.org/v29443) (the Steam release,
with English, is [r102262](https://vndb.org/r102262)). Buy it on
[Steam](https://store.steampowered.com/app/2510770/). VNDB rates the Steam
release for all ages.

These pages say nothing about the story.

## How it works

On Windows, the game is an Artemis executable, two archives and a folder of
movies. Inside the archives are tag scripts (plain `.iet` and compiled
`.asb`), about 31,000 lines of readable Lua 5.1 that make up the game's
whole interface and story logic, 76 scene files written as Lua tables,
pictures, Ogg Vorbis sounds, Theora animations, fonts and shaders. The Lua
relies on the engine for an object `e` and for its native tags (151 in this
revision of the engine, 79 of them used by the game). This engine:

- reads the `pf8` archives directly from the player's copy (the key that
  unmasks them is in each archive);
- embeds Lua 5.1 and runs the game's scripts as they are, with the native
  tags, the object `e`, the variables, the script stack and the per-frame
  loop rewritten from the behaviour of the original executable;
- draws with wgpu (Metal on a Mac, Vulkan on Android): layers with their
  transforms, blend modes, colour tones, intermediate groups, rule
  transitions, the game's shaders rewritten in WGSL, Theora animations with
  their transparency masks;
- lays out and draws text with the game's own fonts, measured as the
  original does;
- mixes sound with the original's volume, pan, fade and loop rules;
- plays the full-screen movies (the 720p versions the game ships for
  phones, or 1080p versions made from the player's own copy);
- writes and reads saves in the original format, so that a Windows save
  loads;
- checks, as the game does, that its files are those of the Steam
  edition, and answers the game's Steam purchase check only from a proof of
  purchase signed by Steam.

How each part was worked out and checked: [docs/reconstruction.md](docs/reconstruction.md);
what was learned about the original engine:
[docs/original-engine.md](docs/original-engine.md).

## Getting started

There is no ready-made APK: you build the app once, then copy your game
files to the phone.

1. Install the game with Steam on a Windows PC.
2. Build the engine for the Mac, or the APK for Android
   ([docs/building.md](docs/building.md)). To give the app the game's own
   icon, set `STELLA_JEU` to your game folder before building the APK (the
   icon stays on your machine).
3. Optional: make 1080p versions of the four full-screen movies from your
   copy with `outils/films-1080p.sh` (otherwise the 720p versions shipped
   with the game are used).
4. Make the **proof of purchase** once on that PC: with Steam open and
   signed in, run `outils\steam-ticket.ps1`, and copy the
   `steam-ticket.bin` it writes into the game folder (below).
5. **Mac:** `moteur/target/release/stella --jeu "<game folder>" --fenetre --sauvegardes "<a saves folder>"`.
   **Android:** copy the game files to `/sdcard/StellaOfTheEnd/` (so that
   `/sdcard/StellaOfTheEnd/Stella_of_The_End.pfs` exists), install the APK,
   open it and allow "All files access".

The full guide, with the exact list of files, controls, saves and
troubleshooting: [docs/getting-started.md](docs/getting-started.md).

## How it was checked

Version 0.2 (December 2026). It corrects the fades of version 0.1, where a
moving picture jumped back to its starting position as it faded out, and
its fog or interference effect vanished at once.

- The title screen and the prologue were compared with lossless
  screenshots of the original game running on Windows.
- An automatic run plays the whole story without a window, then each scene
  on its own, then the menus: all 9,424 English lines are read in order, in
  75 scenes, and 47 menu steps pass. It is the project's regression check.
- A visual review renders every story scene (7,321 frames) and checks each
  frame for missing pictures and text outside its window.
- The contents of the three save files written by the Windows game are
  read and written back byte for byte (before compression), and a Windows save loads in this engine.
- On an Apple silicon Mac, a frame takes about 1 ms to draw at 1080p
  (1.7 ms during transitions).
- The Android app was run in the emulator: movies, sound, saving and
  loading, gestures, rotation and folding, and a quarter of an hour of auto
  mode.

## Good to know

- The engine needs the original files of the **Steam edition for
  Windows** and a **proof of purchase signed by Steam**. On Windows the
  game asks Steam at every start whether the account owns it; this engine
  never connects to Steam, so it asks once for that proof instead. It is
  made on the PC by `outils/steam-ticket.ps1` with your own Steam client:
  an ownership ticket that names the game and your licence, signed by
  Steam, to be used within 21 days; the engine then keeps a copy. It also
  holds your Steam account ID and IP address: keep it to yourself. Steam
  achievements are not recorded. Details:
  [getting-started.md](docs/getting-started.md#2-proof-of-purchase).
- The official app for Android and iOS has been in English since 2024
  ([r140529](https://vndb.org/r140529)): on a phone, it is the simple way to
  play. This project is for those who own the Steam release.
- The touch controls are this port's own; on a Mac the game is played with
  the mouse and keyboard, as on Windows.
- Builds are signed with a debug key, `arm64-v8a` only, and need Android
  11 or later and Vulkan.

## Documentation

- [Getting started](docs/getting-started.md) and [building](docs/building.md)
- [The game](docs/the-game.md): editions, the files the engine reads, saves
- [The Android app](docs/android.md)
- [The original engine](docs/original-engine.md) and its
  [file formats](docs/file-formats.md)
- [How the engine was rebuilt](docs/reconstruction.md) and the
  [decision log](docs/decisions.md)
- [Credits and licences](docs/credits.md)

The source code (identifiers and comments) and the command-line messages
are in French, as are the folder and crate names (`moteur` = engine,
`donnees` = data readers, `hote` = script host, `scene` = scene state,
`rendu` = drawing, `texte` = text, `son` = sound, `effets` = effects,
`sauvegarde` = saves, `tactile` = touch, `plateforme` = window and app
loop, `appli` = the assembled engine, `parcours` = automatic run,
`outils` = tools). The documentation is in English.

## Requests and feedback

A hobby project; issues are welcome.

- **Something does not work**: open an issue with your system or phone and
  Android version, and what you see; the log helps (`adb logcat -s Stella`
  on Android, the terminal on a Mac).
- **Another platform** (iOS, Windows, Linux builds): open an issue. The
  engine is Rust on wgpu and SDL 3, and other targets can be looked at if
  there is interest.
- **Another visual novel** you would like to play on a phone: requests are
  welcome as issues too. Whether it is feasible depends on the game's
  engine.
- **Rights holders**: to have something removed, open an issue saying what
  and why; it will be handled promptly.

Please do not post game files, links to them or keys in issues.

## Licence

This project's code and documentation are under the
[MIT licence](LICENSE-MIT) or the [Apache License 2.0](LICENSE-APACHE), at
your option; neither covers the game or anything built from its files. It
is published as source only. Third-party code (the Gradle wrapper) keeps
its licence, and the libraries a build links (SDL 3, Lua 5.1, the Theora
and Ogg decoders, Rust crates) are listed with theirs in
[docs/credits.md](docs/credits.md) and [`licences/`](licences/README.txt).

## How the work was done

A personal hobby project. Its author chose the game and the approach (a new
engine in Rust that runs the game's own scripts, rather than emulation or
an existing engine under another licence), provided the game files, agreed
to run the original for the comparison screenshots, and chose how the
full-screen movies and Steam are handled and which launcher icon to use. [About the author](https://voyevoda-atelier.github.io/blog/behind-the-atelier/).
