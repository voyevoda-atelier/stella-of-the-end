# Getting started

From "I have this repository and I bought the game" to "the game runs".
There is **no ready-made APK**: you build it once (see
[building.md](building.md)).

## What you need

- **Stella of The End** bought on Steam and installed on a Windows PC (or
  copied from such an installation). The engine needs the files of the
  **Steam edition for Windows**; see [the-game.md](the-game.md).
- That PC with Steam, to make the proof of purchase once (step 2).
- For Android: a phone or tablet with Android 11 or later, a 64-bit ARM
  processor (`arm64-v8a`), **Vulkan**, and about 3.7 GB free (4.4 GB with
  the 1080p movies).
- A computer to build the app and copy the files (a USB cable and `adb`
  make the copy easier).

## 1. Collect the game files

Steam installs the game in
`C:\Program Files (x86)\Steam\steamapps\common\Stella of The End` (about
5.2 GB). What the engine reads in it:

```text
Stella_of_The_End.exe              read, never run
steam_api64.dll                    read, never run
artemissteam_achievements64.dll    read, never run
Stella_of_The_End.pfs              the game's data (two archives)
Stella_of_The_End.pfs.000
movie/mb/                          the four full-screen movies, 720p MP4
```

Not needed: `movie/*.dat` (the Windows movies, which phones cannot decode),
`movie/sd/`, `iarsys64.dll`, `readme.txt`, `getenv.bat`. On a Mac, simply
point the engine at the installed folder.

The engine never changes these files. It needs them exactly as the Steam
edition installs them.

## 2. Proof of purchase

On Windows, the game asks Steam at every start whether the account that is
signed in owns it, and closes if it does not. This engine does not connect
to Steam. It asks instead for a **proof of purchase signed by Steam**, made
once on your PC:

1. On the Windows PC where the game is installed, open Steam and sign in
   (online) to the account that owns Stella of The End.
2. From this repository, run:

   ```bat
   powershell -ExecutionPolicy Bypass -File outils\steam-ticket.ps1
   ```

   It finds the game through Steam; otherwise add
   `-GameFolder "<the folder that holds Stella_of_The_End.exe>"`.
3. It writes `steam-ticket.bin` on your desktop. Copy that file into the
   game folder: `/sdcard/StellaOfTheEnd/` on the phone, the game folder you
   give the engine on a Mac.

**What it is.** The script loads the `steam_api64.dll` of your copy of the
game and asks your Steam client for an authentication ticket, as the game
does. Steam returns an ownership ticket that it signs with its own key. It
holds the game's Steam number (AppID 2510770), your licence for it, the
date it was made and the date it expires, your Steam account ID and your IP
address. The engine checks Steam's signature, the AppID and the licence.
Nothing in the game folder is changed, and nothing is sent anywhere: the
app has no Internet access. The script works on Windows for x64 and for
ARM, and needs nothing beyond Windows itself.

**How long.** Steam makes the ticket valid for 21 days: start the game
with it within that time. Once the engine has accepted it, it keeps a copy
in the app's private storage (on a Mac,
`~/Library/Application Support/Stella of The End/`) and no longer looks at
the date. You can then delete `steam-ticket.bin` from the game folder. After
uninstalling the app or clearing its data, make a new one.

**It is personal.** The file holds your Steam account ID and your IP
address: do not share it and do not post it.

Steam achievements are not recorded: the engine never talks to Steam.

## 3. Optional: 1080p movies

The Windows game plays its opening movie and end credits in 1080p from
`movie/*.dat`, in a format (WMV3) that phones cannot decode. The game also
ships 720p versions for phones in `movie/mb/`, and the engine plays those by
default. To keep 1080p, convert your own copy once (needs Rust, and
`ffmpeg` and `ffprobe` with libx264; about 9 minutes on a recent Mac and 700 MB
for the four movies):

```sh
outils/films-1080p.sh "/path/to/the game folder" "/path/to/a new folder"
```

It reads `movie/*.dat` and writes `op01.mp4`, `staffroll.mp4`,
`staffroll_cn.mp4` and `staffroll_en.mp4` (H.264 and AAC) to the new
folder, checking that each has every frame of its source and that sound
and picture start and end together. The game folder is not touched.

The engine looks for a movie in `movie/hd/` first, then in `movie/mb/`: on
the phone, copy the converted files to `/sdcard/StellaOfTheEnd/movie/hd/`;
on a Mac, give their folder with the environment variable
`STELLA_FILMS_HD`. A converted movie that cannot be read is replaced by the
720p one.

## 4. Optional: the launcher icon

The repository holds no picture of the game, so the app has a neutral icon
unless you build the game's own icon from your copy. Set `STELLA_JEU`
before building the APK (needs Python 3 with numpy, and ffmpeg):

```sh
STELLA_JEU="/path/to/the game folder" android/compiler.sh
```

`outils/icones.py` rebuilds the game's icon at full size from the layers of
the title screen, with the logo, into `android/app/src/icone/` (ignored by
git). It is never stored in the repository: keep it to yourself.

## 5. On a Mac

Build the engine ([building.md](building.md#macos)), then:

```sh
moteur/target/release/stella --jeu "/path/to/the game folder" --fenetre --sauvegardes "/path/to/a saves folder"
```

The game starts as on Windows: the first time, with its language screen.
Without `--sauvegardes`, saves go to a temporary folder. The proof of
purchase is read from the game folder; `--ticket <file>` reads it from
elsewhere. The movies need
`ffmpeg` and `ffprobe` on the `PATH`.

### Controls

The game's own mouse and keyboard controls, as on Windows: a click or Enter
advances, a right click opens the menu, the mouse wheel opens the backlog,
Ctrl held skips. Alt+Enter switches between a window and full screen.

## 6. On Android

1. Build the APK ([building.md](building.md#android)):
   `android/app/build/outputs/apk/debug/app-debug.apk`.
2. On the phone, create the folder `StellaOfTheEnd` at the top of the
   internal storage (`/sdcard/StellaOfTheEnd/`) and copy the files listed
   above into it, keeping `movie/mb/` as a subfolder. With `adb`, from the
   game folder:

   ```sh
   adb shell mkdir -p /sdcard/StellaOfTheEnd/movie
   adb push Stella_of_The_End.exe Stella_of_The_End.pfs Stella_of_The_End.pfs.000 \
       steam_api64.dll artemissteam_achievements64.dll /sdcard/StellaOfTheEnd/
   adb push movie/mb /sdcard/StellaOfTheEnd/movie/
   adb push "/path/to/steam-ticket.bin" /sdcard/StellaOfTheEnd/
   ```

   and, if you made them, the 1080p movies:

   ```sh
   adb shell mkdir -p /sdcard/StellaOfTheEnd/movie/hd
   adb push "/path/to/the new folder/." /sdcard/StellaOfTheEnd/movie/hd/
   ```

3. Install the APK (`adb install app-debug.apk`, or open it on the phone).
4. Open **Stella of The End**. The first time, Android's "All files access"
   page opens: allow the app, then go back; the game starts. If you refuse,
   the app shows a message with **Open settings**. If files or the proof of
   purchase are missing, it says which, with **Try again**.

The app reads the files where they are and never changes them. Its saves
go to `/sdcard/StellaOfTheEnd/save/`, so they survive uninstalling the app
and are easy to copy.

### Touch controls

The picture keeps the game's 16:9 shape, with black bands around it. The
gestures are this port's own:

| Gesture | Does |
|---|---|
| Tap | a click: next line while reading, a button in the menus |
| Hold half a second, or tap with two fingers | a right click: menu while reading, close in the menus |
| Three fingers held | skip, as long as they stay |
| Vertical swipe | the mouse wheel: backlog, next line |
| Horizontal drag | drag (the sliders of the settings) |
| Android's Back gesture | a right click; it also skips a movie already seen |

The app follows the device's orientation and respects the rotation lock.
Folding, unfolding and rotating do not restart the game. See
[android.md](android.md) for the details.

### Options

A text file `/sdcard/StellaOfTheEnd/options.txt` can hold engine options,
separated by spaces or lines. The first line of
`Android/data/org.github.stella.port/files/data-path.txt`, if it exists,
replaces `/sdcard/StellaOfTheEnd` as the game folder.

## 7. Continue a Windows game

The engine writes and reads saves in the format of the Windows game. On
Windows, the saves are in the `savedata` folder of the game's installation
folder (`saveNNNN.dat` for each slot, `saveg.dat` and `system.dat` for
progress and settings, and the slots' thumbnails). **Work on a copy**: copy
the contents of `savedata` into the port's save folder (the
`--sauvegardes` folder on a Mac, `/sdcard/StellaOfTheEnd/save/` on the
phone, with the app closed), then load from the game's LOAD screen.

## Troubleshooting

| What you see | Why, and what to do |
|---|---|
| "The game's files were not found in /sdcard/StellaOfTheEnd" | The files listed under "Missing" are not directly in that folder (often one folder too deep). Move them, then tap **Try again**. |
| The "All files access" page opens at every start | The permission was not granted: allow the app on that page. |
| "No proof of purchase was found" | `steam-ticket.bin` is not in the game folder: make it on your PC ([step 2](#2-proof-of-purchase)) and copy it there. |
| "steam-ticket.bin has expired" | It is more than 21 days old and was never accepted: make a new one and copy it. |
| "steam-ticket.bin was changed or was not signed by Steam", "is for another Steam app" | The file is damaged, or is not the one made for this game: make a new one. |
| "The game could not start" and a file name | The engine needs the original files of the Steam edition for Windows, as Steam installs them: copy that file again. |
| The app closes right after the start, without a message | It needs Vulkan and a 64-bit ARM processor; the log says more (`adb logcat -s Stella`). |
| A movie is skipped | It is not in `movie/mb/` (or `movie/hd/`): the game goes on without it. |
| `sdl3` not found when building on a Mac | Install SDL 3 and pkg-config (`brew install sdl3 pkg-config`). |

The engine's log goes to `logcat` with the tag `Stella`
(`adb logcat -s Stella`) on Android, and to the terminal on a Mac.
