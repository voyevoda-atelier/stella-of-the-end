# The original engine

What was learned about Artemis while rebuilding it, from the game's files,
from its scripts, and from the behaviour of the original executable. The
file formats are in [file-formats.md](file-formats.md).

## Artemis

Artemis is a commercial visual novel engine for Windows, Android, iOS,
Nintendo Switch, PlayStation 4 and the web (WebAssembly). Its development
kit is given to studios on request by its author
(<https://www.ies-net.com/>); there is no public manual. The copy of
Stella of The End sold on Steam uses revision 3137 of the engine, 64-bit.

Two free runtimes for Artemis games already exist, both in C++ under the
GPL-3.0: [artemis-compat](https://github.com/SIRENA-Core/artemis-compat), a
general runtime that builds a native library for Artemis games on Android,
HarmonyOS and iOS, and
[artemis-macos](https://github.com/Sakauma/artemis-macos), built on it, a
runtime and porting kit for the Mac. They were written for
other Artemis games and another revision of the engine. This project
consulted them as a reference for behaviour and copied none of their code. A small amateur tutorial lists some tags:
[learnArtemis](https://github.com/Redroadsl/learnArtemis).

## Two layers

An Artemis game is made of two very different parts:

- a **native core** (C++): Lua 5.1 with luabind, the script interpreter,
  layers and drawing, text with FreeType, sound, video, saves, input;
- the **game's own framework**, in plain Lua 5.1: menus, message window,
  backlog, saves screens, settings, effects, the scene player. In Stella of
  The End it is 62 Lua files, about 31,000 lines, readable as shipped, with
  branches for every platform (Windows, phones, consoles, the web).

Everything a player sees is decided by the Lua; the core provides a
fixed set of services. This is what makes a rewrite possible: rewrite the
core, run the Lua as it is.

## Start-up

`system.ini` has one section per platform (screen size, character set,
boot script, save folder). On Windows the game is 1920×1080, UTF-8, and
boots `system/first.iet`. That script defines a Lua function that creates
the global `e` (the engine object), includes about 55 Lua files, asks the
engine which platform it runs on, loads the layout tables of that
platform, reads the global data and starts the title. From then on,
everything goes through a tag script (`system/script.asb`) and through
callbacks from buttons, keys and events.

## Scripts and the per-frame loop

The engine runs **tag scripts**: `[name attr="value" …]` lines and
`*labels`, as text (`.iet`) or compiled (`.asb`). Before running a tag read
from a file, the engine asks a Lua table of filters; a filter that returns
a non-zero number has taken the tag over. The game uses this to rewrite
most tags in Lua.

The 76 **scenes** are not tag scripts but Lua tables (`.ast`): blocks of
commands with the text of each line in three languages and its voice. A
Lua function of the game plays them, a command at a time, sending native
tags to the engine.

The native core keeps a **stack of script levels**. Each level has its own
position, its own queue of tags pushed from Lua (`e:enqueueTag`), its own
wait state and deadline. `call` and every callback push a fresh level;
`return` restores the level below as it was, wait included; `jump`
replaces the position and drops the queue. `return` on the last level
ends the program.

Each frame, in order: input is read; the game's `onEnterFrame` function
runs and may rewrite the keys; then the engine looks at the state of the
current level:

| State | Meaning | What happens |
|---|---|---|
| 0 | running | run the next queued tag, otherwise the next tag of the script, until one sets a wait |
| 1 | waiting, a click ends it | key callbacks, then the end-of-wait test |
| 2 | transition | a click or a skip finishes it; reading goes on at the next frame |
| 3 | stopped | only a callback moves on |
| 4 | waiting, a click does not end it | the end-of-wait test only |

A wait that ends switches back to state 0 within the same frame, so an
ended wait costs no frame; a wait set in a frame never ends in that same
frame. A Lua error inside a `calllua` tag is logged and the script goes
on.

A `$` in front of a tag value makes the engine evaluate it (variables,
string concatenation with `+`, comparisons, `&&`, `||`). Each `$` counts:
the value is evaluated that many times.

## Input

Keys have **roles**, given by the game with a `keyconfig` tag: role 0
ends a click wait, role 14 is the held skip key, and so on. The game does
not let the left button click by itself: it gives role 0 to a key code
that no device has, and sends that code from Lua when it decides that a
click happened. Touch, wheel and gestures have codes of their own.

Key callbacks are only looked at while the script waits (states 1 and 3);
layer callbacks (hover, leave, click) run at once while running or
waiting, and are queued otherwise.

**Skip** is active when skipping is allowed and either commanded (the
SKIP button) or held (a key of role 14). The held skip also passes unread
text; the commanded skip stops at unread text if asked to. While skipping,
the engine passes at most one wait per frame, and text not yet shown is
shown whole first.

**Auto mode**: once the text is shown at a click wait, the engine sets a
deadline of `s.automodewait` milliseconds (1000 by default); past it, it
also waits for the end of the sound channels listed by the game, then
moves on as with a click. In Stella of The End, the game's Lua handles
clicks during auto mode itself: a click moves to the next line, a right
click stops auto mode.

## Layers and drawing

Layers form a tree, identified by dotted names (`1.80.mw.bt` is a child
of `1.80.mw`). Each layer keeps **two
copies**: the one on screen and the one being prepared. Tags change the
copy being prepared; it becomes the one on screen when the engine
**commits**, at the end of a transition (`trans`) or with `flip`. During a
transition, the old tree keeps being drawn live, movies included, with
every layer where its tweens had brought it (not where it was at the last
commit), even when the script has already deleted or replaced the layer;
the new tree is drawn apart, and laid over it with an animated alpha (type 1) or
through a greyscale rule picture (type 2, with a `vague` softness). A rule
that cannot be read makes no transition, no commit and no wait.

Colour of a layer, in this order: negative, grey (weights 0.298912,
0.586611, 0.114478), then a colour multiplier. Blend modes include add,
screen and multiply. Groups can be drawn through an intermediate surface,
in two modes that differ in how their alpha is applied. Textures are
straight (not premultiplied) alpha, sampled linearly with clamped edges.

Effects are shaders loaded by the game (`lyshader`): 23 of them in
Stella of The End, written in HLSL for Windows and in GLSL for phones and
consoles; seven are used by the scenes (radial, blend, reset, sepia,
grey, negative, colour add). A frame animation (`anime`) is a table of
pictures by time.

**Hit test**: a point is brought into the layer's own space through the
inverse of its transform, then tested against the layer's clip or its
picture; with a `clickablethreshold` above 0, the alpha of the pixel must
reach it. A layer without a picture is never hit.

## Text

Text goes to text layers with `font` and `print` tags. FreeType is asked
for a size of type "cell" whose height is the font size (not an em size),
without hinting. The advance of a character is the integer part of
FreeType's advance; a character's cell is that advance plus twice the
outline, plus the shadow, plus the `kerning` value of the font tag (a
letter spacing: there is no pair kerning). The height of a line adds the
ruby size, the space above, the ruby's shadow and twice its outline, the
space between ruby and text, the font size, the shadow, twice the outline
and the space below. One rule explains the message window, the
backlog and the dialogs.

Small picture fonts (`.rft`) supply special characters; in Stella of The
End they hold only the full-width digits, used in the English text.

## Sound

- **Volume** = master × the product of the sound's factors (fade, gain,
  per-channel gain), each over 1000, rounded. The master is the music volume, or
  the effects volume for effects and voices. The original turns it into decibels for DirectSound,
  which comes back to a **linear** amplitude of volume/1000.
- **Pan** is a linear balance that lowers one side only. **Fades** are
  linear.
- **Loops**: if a sound `X_b` exists next to `X_a`, `X_a` plays once and
  `X_b` loops; scripts only name `X_a`. Otherwise the whole file loops.
  Music loops by default, effects do not.
- **End of a sound**: the original streams sounds through a buffer of two
  halves of `buffer` milliseconds, and signals the end at the next multiple
  of the buffer, not at the real end. The game asks for 3000 ms buffers, so
  a 1.2 s voice "ends" at 3 s. Auto mode and `wait se=` rely on that
  moment. A stopped sound signals nothing.

## Video

Animations inside the game's screens are Theora files. For any Theora
file, the engine looks for `<name>_m.<ext>` next to it and uses its
brightness as the transparency mask; 26 of the 84 animations have one.
Their colours are converted with BT.601 full range. Empty packets count as
repeated frames.

The full-screen movies are separate files: WMV3 in 1080p for Windows,
H.264 in 720p for phones, AV1 in 720p for one more platform. The Windows
original shows them with BT.601 limited range; the phone versions are
tagged BT.709, which would tint them if trusted, so the engine ignores the
tag.

## Saves

In this game, saves go through the engine's own `save` and `load` tags.
Before saving, the game stores its Lua tables in engine variables,
serialised with **Pluto** (a persistence library for Lua 5.1), and the
engine writes them with the rest. A save holds the script position and the
whole stack, the variables, and the screen **as a list of tags to replay**:
for each layer its `lyc` and the current properties, for each text layer
its `font` and `print` tags, the music and the looping sounds. Loading
replays them and resumes; the game itself only closes the menu that was
open.

The game also writes some files with Lua's own `io` library, and
thumbnails taken from the screen kept when the menu opened.

## Steam

In the Steam edition, the game's Lua checks the CRC-32 of the executable
and of the two Steam DLLs against values in `script.ini`, then calls the
Steam module (`callnative`, method `initialize`). That call is its purchase
check: Steam answers 0 for an account that owns the game, and an error code
otherwise (13 when Steam is not running, 15 when the account is not signed
in or does not own the game), and the game then shows the code and closes.

This engine does the same CRC check, and answers `initialize` from a proof
of purchase signed by Steam that the player makes on the PC
([getting-started.md](getting-started.md#2-proof-of-purchase)): 0 when
Steam's signature, the game's AppID and a licence are there, 15 otherwise.
It never connects to Steam, so achievements are neither read nor recorded.
The format of the ticket is in [file-formats.md](file-formats.md#steam-ownership-ticket).

## What the game's data lacks

A few files named by the scripts are not in the game's data: two layer
videos and one transition rule. This engine goes on without them; for the
rule, it does what the original's code does (no transition). In one
scene, the game's own Lua raises an error, which the original's code logs
before going on; this engine does the same.
