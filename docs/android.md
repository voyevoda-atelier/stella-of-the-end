# The Android app

The app (`org.github.stella.port`, Android 11 or later) is a thin Java
shell around the engine.
The engine itself is the same Rust code as on the Mac, built as
`libmain.so` and started by SDL 3.

## Start-up

`StartActivity` is the launcher entry. It makes sure the app may read the
game's files and that they are there, then hands over to `StellaActivity`
(SDL), which starts the engine.

- The game's files stay where the player copied them, so the app asks for
  "All files access". The first time, Android's settings page opens by
  itself; back from it, the game starts if access was granted, otherwise a
  message with **Open settings** and **Quit** is shown.
- It checks for `Stella_of_The_End.exe`, the two `.pfs` archives, the
  two Steam DLLs (case is not significant) and the proof of purchase
  `steam-ticket.bin` (in the game folder, or the copy the engine kept). If
  some are missing, it says which, with **Try again**; the app is not
  closed.
- The engine then checks the files and the proof of purchase itself. If it
  refuses them, it shows why in a message box (an expired or damaged
  `steam-ticket.bin`, a file that is not the Steam edition's) and closes when
  the player taps OK.
- SDL starts the engine's main function as soon as its surface is ready,
  with no way to hold it back: asking for access in a plain activity first
  keeps the engine from looking for files it may not read yet.

Game folder, first found: the intent extra `data`; the first line of
`data-path.txt` in the app's external files folder
(`Android/data/org.github.stella.port/files/`); `/sdcard/StellaOfTheEnd`.
Saves go to its `save/` folder. Engine options can be put in
`options.txt` in the game folder. The accepted proof of purchase is kept in
the app's private storage (`getFilesDir()`, passed to the engine with
`--donnees`); it is lost when the app is uninstalled or its data cleared.

The app has no Internet permission: its only permission is "All files
access".

## Picture

The game draws at 1920×1080. The engine renders the game's picture with
wgpu on Vulkan, then copies it to the window at the largest size that
keeps 16:9, centred, with black bands around it. Nothing is drawn when the
picture has not changed since the last frame (waiting for a tap, text fully
shown): the GPU and the screen stay idle. The engine runs at 60 frames per
second at most.

The app follows the device orientation and the user's rotation lock
(`fullUser`). Folding, unfolding and rotating change the size of the
surface without restarting the activity; the picture is placed again.

## Touch

The original engine has touch support of its own, and the game's Lua has
branches for touch screens. On Android the engine tells the game that it
runs on a Windows touch screen (`s.windowstouch` = 1), so that the game
uses the interface it has for Windows tablets, with the Windows profile of
the game (see [decisions.md](decisions.md#d2-the-windows-profile-of-the-game)).

Fingers are turned into the engine's key codes by the crate
`stella-tactile`. A short tap is preceded by one frame where only the
pointer moves, so that buttons see the pointer arrive, as with a mouse.

| Gesture | Key sent | Effect in the game |
|---|---|---|
| Tap | left button, on release | next line; a button in the menus |
| Hold 0.5 s | right button | menu while reading; close in the menus |
| Two fingers | right button, on release | the same |
| Three fingers held | the skip key, held | skip as long as they stay |
| Vertical swipe | mouse wheel, one notch every 48 dp | backlog / next line |
| Horizontal drag | left button held from the starting point | drag (sliders) |
| Back | right button | menu while reading; close in the menus; skips a movie already seen |

Fingers and held keys are forgotten when the app goes to the background,
so that nothing stays held on return. The engine also knows the touch
codes of Artemis itself (long press for auto mode, double tap, quick
swipes); the option `--gestes artemis` in `options.txt` selects them
instead.

## Sound and movies

SDL 3 opens the sound output (AAudio on recent Android). The game's sounds
are Ogg Vorbis, decoded in Rust (`lewton`) and mixed by the engine. In the
background, the sound device is paused and the mixer stops; on return it
goes on. A lost output (headphones unplugged) is opened again on the
default device.

The animations inside the game's screens are Theora, decoded in Rust
(`theora_nrp`). The full-screen movies are MP4 (H.264 and AAC), decoded by
Android's MediaCodec through the NDK. A full-screen movie starts only once
100 ms of its sound are decoded, so that it never starts silent. A movie
that cannot be read, or that stalls, is replaced by the 720p version, or
skipped, and the game goes on.

## Memory

Pictures are decoded on worker threads; when a new text block starts, the
pictures of that block and of the next two are decoded ahead of time. When
Android reports low memory, the engine drops the textures it keeps and
loads them again when they are needed.

## Log

The engine's messages go to `logcat` with the tag `Stella`:

```sh
adb logcat -s Stella
```
