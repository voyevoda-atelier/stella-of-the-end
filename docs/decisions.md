# Decision log

The significant choices of this port, with their context, the options
considered, the reason and the consequences. Only choices recorded in the
project's notes are listed. "Decided by" says who settled it:

- **the author**: the person who runs this project (Voyevoda);
- **we**: a choice made while working, within the author's standing rules
  (a complete port, no emulation on the phone, nothing of the game in the
  repository).

All dates are in December 2026.

| # | Decision | Date |
|---|---|---|
| [D1](#d1-a-new-engine-in-rust-under-the-games-own-lua) | A new engine in Rust under the game's own Lua | 15 Dec |
| [D2](#d2-the-windows-profile-of-the-game) | The Windows profile of the game | 15 Dec |
| [D3](#d3-steam) | Steam | 15 Dec |
| [D4](#d4-full-screen-movies-720p-or-the-players-own-1080p) | Full-screen movies: 720p, or the player's own 1080p | 15 Dec |
| [D5](#d5-movie-colours-as-on-windows) | Movie colours as on Windows | 15 Dec |
| [D6](#d6-layer-videos-decoded-in-rust) | Layer videos decoded in Rust | 15 Dec |
| [D7](#d7-saves-in-the-original-format) | Saves in the original format | 15 Dec |
| [D8](#d8-video-frames-chosen-by-the-current-time) | Video frames chosen by the current time | 15 Dec |
| [D9](#d9-layer-properties-take-effect-at-once) | Layer properties take effect at once | 15 Dec |
| [D10](#d10-inputs-during-a-callback-are-kept) | Inputs during a callback are kept | 15 Dec |
| [D11](#d11-touch-controls-of-our-own) | Touch controls of our own | 15 Dec |
| [D12](#d12-sound-decoding-cut-at-the-end-only) | Sound decoding cut at the end only | 15 Dec |
| [D13](#d13-the-window-and-drawing-of-ghostpia) | The window and drawing of ghostpia | 15 Dec |
| [D14](#d14-an-icon-built-from-the-players-copy) | An icon built from the player's copy | 15 Dec |
| [D15](#d15-licence-source-only) | Licence, source only | 15 Dec |

## D1. A new engine in Rust under the game's own Lua

- **Context:** the Steam release is a Windows game on Artemis. Its whole
  interface and story logic is readable Lua; what is platform-specific is
  the native core. Two free Artemis runtimes exist, in C++ under the
  GPL-3.0: artemis-compat, a general runtime for Android, HarmonyOS and
  iOS, and artemis-macos, built on it for the Mac. They were written for
  other games and another revision of the engine.
- **Options:**
  - **A**, rewrite the native core in Rust (Lua 5.1 embedded, wgpu, SDL 3)
    and run the game's Lua unchanged;
  - **B**, start from one of the existing GPL-3.0 runtimes;
  - running the Windows game through a compatibility layer on the phone
    was excluded by the author's standing rule (no emulation: it costs too
    much energy).
- **Choice:** A, confirmed by the author knowing that the free runtimes
  exist; trying one of them was proposed and declined.
- **Consequences:** behaviour is rebuilt from the scripts and the
  executable, part by part, with the original's screenshots as reference.
  The GPL-3.0 runtimes were consulted as a reference for behaviour; none of
  their code is copied, so this code can stay under MIT or Apache-2.0.
- **Decided by:** the author.

## D2. The Windows profile of the game

- **Context:** the archives hold the game for every platform: a section
  per platform in `system.ini`, layout tables per platform, shaders for
  Direct3D and OpenGL ES. The Android tables expect 1280×720 pictures that
  the Steam edition does not contain, and they open an in-app purchase
  after the first part of the story.
- **Choice:** tell the game it runs on Windows: 1920×1080, the Windows
  tables, no in-app purchase. The full-screen movies are the phone versions (or
  the player's 1080p conversion, [D4](#d4-full-screen-movies-720p-or-the-players-own-1080p)),
  and the effects are rewritten for wgpu from the game's shader sources.
  On Android the game is also told that it runs on a Windows touch screen,
  so that it uses its own interface for Windows tablets.
- **Decided by:** we.

## D3. Steam

- **Context:** on Windows, the game checks the CRC of its executable and
  Steam DLLs, then asks Steam whether the account owns it, and closes
  otherwise. There is no Steam client for this engine to use on a phone.
- **Options:**
  - answer the game's Steam check without any proof (rejected: it would
    skip a purchase check);
  - sign in to Steam from the app (needs Internet access and the player's
    Steam account in an unofficial app);
  - a proof of purchase made once on the player's PC, with the player's
    own Steam client and the game's own `steam_api64.dll`.
- **Choice:** the third. `outils/steam-ticket.ps1` asks the Steam client for
  an ownership ticket that Steam signs; the engine checks Steam's
  signature, the AppID and the licence, and the date the first time (21
  days), then keeps a copy. The game's Steam check is answered from that
  proof only. The CRC check of the original files stays. Achievements are
  not recorded. No file of the game is modified.
- **Consequences:** a player needs the PC and Steam once; the ticket holds
  the player's Steam account ID and IP address, so it must stay private.
- **Decided by:** the author.

## D4. Full-screen movies: 720p, or the player's own 1080p

- **Context:** the Windows movies (opening and end credits) are WMV3 in
  1080p, which Android's MediaCodec does not decode. The game also ships
  the same movies in 720p H.264 for phones.
- **Options:** decode WMV3 in the engine; play the 720p versions; convert
  the player's own 1080p movies once, outside the game folder.
- **Choice:** the 720p versions by default, and a tool
  (`outils/films-1080p.sh`) that converts the player's copy to H.264 and
  AAC in a separate folder; the engine prefers those when present and
  falls back to 720p when one cannot be read.
- **Decided by:** the author.

## D5. Movie colours as on Windows

- **Context:** the Windows original shows its movies with BT.601 limited
  range. The phone versions are tagged BT.709; honouring the tag gives
  them an orange tint compared with the original.
- **Choice:** always BT.601 limited range, whatever the tag says.
- **Decided by:** we.

## D6. Layer videos decoded in Rust

- **Context:** 110 Theora files play inside the game's screens, some with
  transparency masks. A first version copied them out and decoded them with
  ffmpeg.
- **Choice:** decode them inside the engine with `theora_nrp` (a Rust port
  of libtheora's decoder, BSD 3-clause), read straight from the archives,
  with the original's colour conversion.
- **Reason:** no temporary copies and no ffmpeg on the phone; the decoded
  planes are identical to ffmpeg's on all 110 files.
- **Decided by:** we.

## D7. Saves in the original format

- **Context:** the game saves through the engine's `save` and `load`
  tags; the engine must rebuild the screen itself on loading. Our own
  format would have been enough.
- **Choice:** write and read the original's files (`BOWS`, `BOWG`,
  `BOWX`, with Pluto for the Lua tables), recording the screen as a list of
  tags to replay, as the original does.
- **Consequences:** a save of the Windows game loads in this engine; the
  contents of the three files of a Windows game are read and written back
  byte for byte (before compression).
  A few fields that only matter to the original (cached font data, line
  breaking rules, text animations in progress) are not kept when this
  engine writes a slot.
- **Decided by:** we.

## D8. Video frames chosen by the current time

- **Context:** the original starts a layer video at its first rendering
  and shows the frame that was asked for at the previous rendering, about
  half a frame ahead at 30 frames per second.
- **Options:** reproduce that rule, or show the frame for the current
  time.
- **Choice:** the frame for the current time. The original's rule was
  tried on 250 screenshots: 7 changed, in both directions, and the instant
  of a screenshot is only known to within a frame. It stays available in
  the code.
- **Decided by:** we.

## D9. Layer properties take effect at once

- **Context:** in the original, a property set on a layer goes to the copy
  being prepared and appears at the next commit (the end of a transition).
  This engine applies properties to what is drawn at once.
- **Options:** keep that, or hold properties until the next commit.
- **Choice:** keep it. A deferred model was tried: it reproduces a
  500 ms fade in scene 13_3, but it also changes 109 of 12,924 frames
  sampled in scene 12_2.
- **Consequences:** in scene 13_3, one change of colour appears at once
  instead of fading in over 500 ms.
- **Decided by:** we.

## D10. Inputs during a callback are kept

- **Context:** the original reads key callbacks only while the script
  waits; a press that arrives while a callback runs seems to be lost (no
  queue for it was found).
- **Choice:** keep such presses and handle them when the script waits
  again, so that a tap is never lost on a phone.
- **Decided by:** we.

## D11. Touch controls of our own

- **Context:** Artemis has touch codes of its own (long press for auto
  mode, double tap for a right click, quick swipes), and the game's tables
  use them. Our other ports use Android's Back as a right click.
- **Choice:** a mapping of our own by default: tap = click, long press or
  two fingers = right click, three fingers held = skip, vertical swipe =
  mouse wheel, horizontal drag = drag, Back = right click. The Artemis
  codes remain available (`--gestes artemis`).
- **Decided by:** we.

## D12. Sound decoding cut at the end only

- **Context:** `lewton` distributes Vorbis frames between packets
  differently from libvorbis. Trimming the start of a sound as libvorbis
  does made the sound jump where `X_a` hands over to its loop `X_b`.
- **Choice:** decode with `lewton` and cut only the end, at the last
  granule position. All 4,846 sounds of the game decode with their exact
  length.
- **Decided by:** we.

## D13. The window and drawing of ghostpia

- **Context:** the author's earlier port, ghostpia, has a window loop on
  SDL 3 and drawing on wgpu for Mac (Metal) and Android (Vulkan).
- **Choice:** start from its window code, so that the Mac and Android
  share one loop, one renderer and one sound output.
- **Decided by:** we.

## D14. An icon built from the player's copy

- **Context:** the repository holds no picture of the game; a neutral
  icon is poor in a launcher.
- **Options:** four proposals, all cropped and scaled from the player's
  own files (title screen layers, logo, game pictures).
- **Choice:** the game's own icon (from the executable), rebuilt at full
  size from the layers of the title screen, with the logo.
  `outils/icones.py` makes it from the player's copy at build time; it is
  never stored in the repository.
- **Decided by:** the author.

## D15. Licence, source only

- **Choice:** the code and documentation are under MIT or Apache-2.0, at
  the reader's option. The project is published as source only, with no
  APK and no file of the game; builds are signed with a debug key.
- **Decided by:** we.
