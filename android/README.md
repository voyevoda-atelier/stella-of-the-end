# Stella of The End for Android

Android app (`org.github.stella.port`, arm64, Android 11 or later) of the rewritten Artemis engine. It runs the
player's own copy of the Windows game (Steam edition); no game file is part of this
repository or of the APK.

## Player's files

Copy the installed game folder (the `.exe`, the `.pfs` archives, the two Steam DLLs and the
`movie` folder) to `/sdcard/StellaOfTheEnd/`, with the proof of purchase `steam-ticket.bin`
made on the PC by `outils/steam-ticket.ps1`. Nothing in it is modified. Once accepted, the
engine keeps the proof of purchase in the app's private storage. On first launch the
app asks for access to all files, which it needs to read that folder; the player grants it.
Saves go to `/sdcard/StellaOfTheEnd/save/`. Optional engine options: `options.txt` in the
same folder. The full guide is [docs/getting-started.md](../docs/getting-started.md).

## Building

```sh
android/compiler.sh                # first time: Cargo and Gradle fetch their dependencies
android/compiler.sh --hors-ligne   # later builds, offline
```

It builds SDL 3 from its official source archive (expected in `android/sources-tierces/`,
checked against the SHA-256 noted in the script), the engine (`libmain.so`, crate
`android/rust`, entry `stella_plateforme::lancer_arguments`) with cargo-ndk, then the APK with
Gradle. Needs the Android SDK and NDK, JDK 17, CMake, ninja, cargo-ndk and the
`aarch64-linux-android` Rust target. Debug signature: the usual `~/.android/debug.keystore`.
Details: [docs/building.md](../docs/building.md).

## Third-party software in the APK

| Component | Licence | Notice shipped in the APK |
|---|---|---|
| SDL 3.4.22 | zlib | `assets/licences/SDL3-LICENSE.txt` |
| Lua 5.1.5 (through `mlua`) | MIT | `assets/licences/lua-5.1.txt` |
| `theora_nrp`, `ogg_nrp` (ports of libtheora and libogg) | BSD 3-clause (Xiph.Org) | `assets/licences/theora_nrp.txt`, `assets/licences/ogg_nrp.txt` |
| Other Rust crates | MIT, Apache-2.0, Zlib, BSD… | a list of the crates and their licences, `assets/licences/crates.md` |

The Gradle wrapper (`gradle/wrapper/`) is under the Apache License 2.0.

## Launcher icon

The icon is the game's own (the executable's icon redone at full size, with the logo),
made at build time from your copy of the game: set `STELLA_JEU` to the folder holding
`Stella_of_The_End.pfs` and `Stella_of_The_End.pfs.000` before running `compiler.sh`.
`outils/icones.py` crops and scales the game's images into an adaptive icon (background,
foreground, monochrome) in `android/app/src/icone/res`, which git ignores: the repository
holds no image from the game. Without a game copy, Android's neutral default picture is
used.
