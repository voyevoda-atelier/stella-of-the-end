# How the engine was rebuilt

The work below was done in December 2026. Each part says what was done,
how it was checked, and what it found. The choices made along the way are
in [decisions.md](decisions.md); what was learned about the original is in
[original-engine.md](original-engine.md).

## Starting point

The game was bought on Steam and installed in a Windows virtual machine,
with English as its language. The installed folder (20 files, 5.2 GB) was
copied, with SHA-256 checks of every file, and the copy was never modified
afterwards.

A first survey found Artemis, revision 3137: an unencrypted 64-bit
executable, two `pf8` archives whose key is in the archives themselves, 62
readable Lua files with branches for touch screens and phones, 76 scenes
as Lua tables, a complete English text (9,424 lines, each also in Japanese
and Chinese), Ogg Vorbis sounds, Theora animations, OpenType fonts, and
shaders in both HLSL and GLSL. The author chose to rewrite the native core
in Rust and run the game's own Lua unchanged
([D1](decisions.md#d1-a-new-engine-in-rust-under-the-games-own-lua)).

## Method

1. **Specify before writing.** The game's scripts were read to list what
   they ask of the engine (79 native tags and 38 methods of `e`), and the
   behaviour of each was written down, each statement marked as read in a
   file, read in the executable, or inferred from how
   the scripts use it. The executable was disassembled where the scripts
   were not enough: the per-frame loop, the waits, the layers, the text
   metrics, the sound, the saves. A sample of it was reviewed
   independently, and the 18 corrections found were applied. The two free
   Artemis runtimes under the GPL-3.0 (artemis-compat and artemis-macos,
   see [original-engine.md](original-engine.md#artemis)) were consulted as
   a reference for behaviour; none of their code was copied.
2. **Compare with the original.** With the author's agreement, the
   original game was run in the virtual machine and captured as lossless
   1920×1080 screenshots: language screen, warning, the whole prologue
   step by step, the opening movie, the title, every menu that can be
   opened, and loading a save. The save files it wrote were copied.
3. **One crate per part**, each with its own tests on made-up data, and
   tests on the player's files when `STELLA_JEU` is set.
4. **Run the whole game automatically**, to find what blocks or loses a
   line anywhere in the story, and keep that run as the regression check.

## Data (`donnees`)

Readers for the `pf8` archives, loose files, `system.ini` and
`script.ini`, and the tag scripts in both forms, `.iet` and `.asb`, turned
into one representation. File names are compared without case, as the
engine does. Checked: the three `.asb` files are read to their last byte;
both archives list and extract completely.

## Script host (`hote`)

Lua 5.1 is embedded through `mlua`; the game's Lua runs as shipped. The
host provides the object `e`, the variables (`s.`, `g.`, `t.`, game
variables, binary strings included), the native tags, `$` expressions, the
stack of script levels with a queue and a wait state per level, and the
per-frame loop with its states. A `pluto` library for the scripts is
written in Rust on top of the save code.

Found along the way:

- a `[var data="$expression"]` must be computed by the engine, or the
  game's conditions always come out empty;
- the game asks for `get_message_tags` before drawing special characters,
  and its Lua raises an error without it;
- shaders loaded by the game must survive a `[reset]`, since the Lua does
  not load them again;
- a click while the text is still appearing first shows the whole text,
  and only the next click moves on; the game's key filter relies on
  `getScriptWaitReason` returning a deadline only when there is one;
- skipping passes at most one wait per frame, as in the original;
- the system date is local time, with daylight saving, on both platforms.

Auto mode and skip follow the original's rules ([original-engine.md](original-engine.md#input)).
Checked by unit tests of each rule, and by the automatic run.

## Scene state (`scene`)

The state of the screen, independent of any drawing: layers with their
two copies (shown and being prepared), tweens with `loop`, `yoyo`,
`repeat` and `loopdelay`, transitions, text layers, frame animations,
sounds and videos asked for. Checked by unit tests, and against the
screenshots of the original through the renderer.

## Drawing (`rendu`)

wgpu on Metal or Vulkan: layers with transforms, clips, straight alpha,
blend modes, colour tones, intermediate groups in the two modes of the
original, alpha and rule transitions with the original's formula, text,
layer videos with masks. Pipelines are made at start-up, pictures are
decoded on worker threads and the next text blocks are prepared ahead.

Found along the way: the original's intermediate groups apply alpha twice
in their default mode (the prologue looked lighter in the centre until
this was reproduced); a transition keeps drawing the old tree live, movies
included. Version 0.1 took the old tree as it was at the last commit: at
each fade, a picture that had been moving jumped back to its starting
position, and the fog and interference movies of the old picture vanished
at once. Still screenshots did not show it; a film of the screen did.
Version 0.2 keeps the last positions shown, and the old movies, until the
end of the fade.

Checked: the title screen matches the original's screenshot (mean
difference 0.00 per channel, on a 0–255 scale), and the prologue
screenshots compared differ by less than 2.5 on average, except one taken
at a slightly different instant; at 1080p on an Apple silicon Mac a frame
takes about 1 ms (1.7 ms during transitions).

## Text (`texte`)

The game's OpenType fonts are read from the archives (`ab_glyph`). The
original's metrics were found in the executable and confirmed on the
screenshots: FreeType "cell" sizes without hinting, truncated advances, a
character cell of advance plus outline, shadow and spacing, and one line
height rule for the message window, the backlog and the dialogs. A
one-pixel drift seen in the prologue screenshots led to these rules.

## Effects (`effets`)

The shaders the game loads are rewritten in WGSL from their HLSL and GLSL
sources, with a CPU reference; the GPU result is compared with it in the
tests, and the WGSL is also translated to SPIR-V
and GLSL ES to check it. The crate also holds frame animations (`anime`,
with an `end` frame that replaces the picture shown at the same time) and
the `.rft` picture fonts. `outils/inventaire_effets.py` counted what the 76
scenes ask for: seven shaders are used.

## Sound (`son`)

Ogg Vorbis is decoded with `lewton`, cut at the last granule position of
the file only (cutting the start as libvorbis does made the loops jump),
and mixed with the original's rules: linear volume and pan, linear fades,
`X_a` then `X_b` loops, and the end of a sound signalled at the next
multiple of its buffer. Output goes through SDL 3.

Checked: all 4,846 sound files of the game decode without error, with
their lengths matching their last granule; the prologue rendered offline
by the engine is compared with a reference made directly from the files
(`stella-son-essais`); a movie's sound is checked against its decoded
track to the sample on a Mac.

## Video (`video`)

Layer videos are Theora, decoded in Rust (`theora_nrp`) inside the engine,
with the original's colour conversion and masks; the decoded planes match
ffmpeg's on all 110 Theora files. Full-screen movies are MP4, decoded by
MediaCodec on Android and by ffmpeg on a Mac, always with BT.601 limited
range as on Windows. A movie that cannot be opened, that stops before its
announced length, or whose decoder stalls, is replaced by the 720p
version, or skipped.

`stella-films-1080p` converts the player's Windows movies to H.264 and AAC
and checks each one: same number of frames as the source, picture and sound
starting at 0, sound ending with the source; the four movies came out at 44
to 46 dB PSNR against their source.

## Saves (`sauvegarde`)

The original's save files and Pluto are read and written by our own code,
and the screen is recorded as a list of tags to replay, as the original
does. Checked: the contents of the three files written by the Windows
game are read in full and written back byte for byte (before
compression); a Windows save loads; the SAVE and
LOAD screens were driven by simulated clicks (thumbnails, deletion, lock,
pages, quick save and load); damaged, truncated or oversized files never
stop the game and never replace a good file.

## Touch and window (`tactile`, `plateforme`)

One window loop for the Mac and Android, on SDL 3: events, at most 60
engine frames per second, drawing only when the picture changed, sound,
thumbnails, life cycle. The window code comes from the engine written for
ghostpia by the same author. Touch gestures become the engine's key codes;
the picture is placed at the largest 16:9 size. Inputs can be replayed from
a script of events, with screenshots of the window, which is how the
gestures were checked on a Mac and in the emulator.

## Android app

A Java start screen asks for file access and checks the files, then SDL
starts the engine. Run in the Android emulator: the 1080p movie then the
title, the 720p fallback, a missing movie, sound through AAudio at 48 kHz
with no underrun, saving, quitting, starting again and loading (thumbnail,
time and music kept), the menu and Back, the three-finger skip, the
background and back, rotating and folding during a movie and during text,
and a quarter of an hour of auto mode with stable memory. Movies start
with their sound from the first frame.

## Automatic run (`parcours`)

`stella-parcours` drives the engine without a window, frame by frame, with
small Lua probes loaded next to the game's scripts (no file of the game is
changed). It plays the story from an empty save folder to the end credits
and back to the title, then each scene on its own, then the menus (title,
load, settings changed and read again after a restart, chapters, extras,
the in-game menu, backlog, save, skip, auto mode, quit). Checked each time:
the English lines read against those of the scene files (lost, doubled,
out of order, printed differently), Lua errors, unknown tags, missing
files, waits that never end, memory.

Result: 9,424 lines out of 9,424, 75 scenes out of 75, 47 menu steps out
of 47, exit code 0. Known differences are narrow, explained exceptions
listed in its report, such as the error in the game's own Lua in one
scene; the scene file used only for packaging is not played.

## Visual review

`stella-revue` plays the 51 story scenes and renders a frame at every
change of background, character, effect or text mode: 7,321 frames on 393
contact sheets. Automatic checks look at every frame for a missing picture
or rule and for text outside its window. It found one transition rule that
is missing from the game's own data; nothing else.
