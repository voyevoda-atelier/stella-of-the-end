Third-party licences
====================

This repository is source only. It contains no third-party code except the
Gradle wrapper (android/gradlew, android/gradle/wrapper/), under the Apache
License 2.0 (https://www.apache.org/licenses/LICENSE-2.0).

A build links the following. Their sources are fetched by the builder (see
docs/building.md); nothing of them is stored here.

  sdl3.txt                 SDL 3.4.22 (zlib licence). Shared library
                           libSDL3.so in the Android app; system or Homebrew
                           library on a Mac.
  lua-5.1.txt              Lua 5.1.5 (MIT licence), compiled into the engine
                           through the crates mlua and lua-src.
  theora_nrp.txt           theora_nrp 0.3.0 and ogg_nrp 0.3.0 (BSD 3-clause,
  ogg_nrp.txt              Xiph.Org Foundation): Rust ports of the libtheora
                           decoder and of libogg, for the layer videos.
  crates.md                A list of the Rust crates and their licences (MIT,
                           Apache-2.0, Zlib, BSD, ISC, Unicode-3.0, Unlicense,
                           in various combinations).

The Android build (android/compiler.sh) copies these notices, the list of
crates and this project's own licence files into the APK, under
assets/licences/.

No font, image, sound or other file of the game is part of this repository
or of anything it builds: the engine reads them from the player's copy.
