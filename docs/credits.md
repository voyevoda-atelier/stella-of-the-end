# Credits and licences

## The game

**Stella of The End** is by **Key**, a brand of **VISUAL ARTS**, who also
publish the Steam release and the official app for Android and iOS (in
English since 2024). All rights to the game, its story, pictures,
music, voices, sounds, movies and scripts belong to their owners. This
project contains none of them and is not affiliated with or endorsed by
any of them. Please buy the game:
<https://store.steampowered.com/app/2510770/>.

The Steam release and the mobile app run on **Artemis**, a commercial
visual novel engine whose development kit is available to studios from its
author (<https://www.ies-net.com/>); the Japanese Windows release of 2022
runs on Siglus, and the Switch release on Luca System. This project rewrites the behaviour of its
native core; none of its code is used. The game's fonts (among them Noto
Serif and Source Han Sans) are read from the player's copy, never copied.

The game saves its Lua tables with **Pluto**, a persistence library for
Lua 5.1 by Ben Sunshine-Hill. This engine reads and writes that format with
its own code; no Pluto code is included.

Two free runtimes for Artemis games, in C++ under the GPL-3.0:
[artemis-compat](https://github.com/SIRENA-Core/artemis-compat), a general
runtime for Android, HarmonyOS and iOS, and
[artemis-macos](https://github.com/Sakauma/artemis-macos), built on it for
the Mac. They showed that an Artemis game's own Lua can run on a new native
core, and were consulted as a reference for behaviour. None of their code
is copied here.

The proof of purchase is read with this project's own code. Its format was
learned from `parseAppTicket` in
[node-steam-appticket](https://github.com/DoctorMcKay/node-steam-appticket)
(MIT, Alex Corn), and Steam's public "System" key, which checks its
signature, is the one published in
[node-steam-crypto](https://github.com/DoctorMcKay/node-steam-crypto)
(MIT). Steam is a trademark of Valve Corporation; this project is not
affiliated with Valve.

## Libraries a build links

| Library | Version | Licence | How |
|---|---|---|---|
| [SDL](https://libsdl.org/) | 3.4.22 | zlib | window, input, sound output; shared library |
| [Lua](https://www.lua.org/), through [mlua](https://github.com/mlua-rs/mlua) | 5.1.5 | MIT | runs the game's scripts; compiled in |
| `theora_nrp`, `ogg_nrp` | 0.3.0 | BSD 3-clause (Xiph.Org) | Rust ports of libtheora's decoder and of libogg: layer videos |
| [wgpu](https://wgpu.rs/) and naga | see `Cargo.lock` | MIT or Apache-2.0 | drawing on Metal and Vulkan; shader checks |
| [lewton](https://github.com/RustAudio/lewton), `ogg` | see `Cargo.lock` | MIT or Apache-2.0, BSD 3-clause | Vorbis decoding |
| [ab_glyph](https://github.com/alexheretic/ab-glyph) | see `Cargo.lock` | Apache-2.0 | reading the game's fonts |
| `ndk-sys` | see `Cargo.lock` | MIT or Apache-2.0 | MediaCodec on Android |
| `num-bigint` | see `Cargo.lock` | MIT or Apache-2.0 | RSA check of the proof of purchase |
| `png`, `flate2`, `sha1`, `sha2`, `crc32fast`, `serde`, `serde_json`, `bytemuck`, `pollster`, `raw-window-handle`, `libc`, `sdl3-sys` | see `Cargo.lock` | permissive (MIT, Apache-2.0, Zlib…) | pictures, compression, checksums, JSON, bindings |

A list of the crates and their licences is in
[`licences/crates.md`](../licences/crates.md); the notices of SDL, Lua and
the Theora and Ogg decoders are in [`licences/`](../licences/README.txt)
and are copied into the APK. The archive reader, the tag script reader, the
script host, the renderer, the text layout, the mixer, the save and Pluto
code, the proof-of-purchase check and the touch handling are this
project's own code.

The Gradle wrapper (`android/gradlew`, `android/gradle/wrapper/`) is under
the Apache License 2.0.

## Tools used during the work

Not part of any build: the Rust and Python toolchains; Ghidra, to read the
original executable; ffmpeg, to check decoded sounds and movies, to convert
the player's movies and to scale the launcher icon; the Android SDK, NDK
and emulator; a Windows virtual machine with Steam, to run the original and
to try `outils/steam-ticket.ps1`.

## This project

Code and documentation: MIT licence ([LICENSE-MIT](../LICENSE-MIT)) or
Apache License 2.0 ([LICENSE-APACHE](../LICENSE-APACHE)), at your option.
Copyright (c) 2026 Voyevoda.
