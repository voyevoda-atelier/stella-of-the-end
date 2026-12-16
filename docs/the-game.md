# The game

**Stella of The End** is a kinetic novel (a story without choices) by
**Key**, a brand of VISUAL ARTS. VNDB: [v29443](https://vndb.org/v29443),
about ten hours long.

## Editions

From VNDB (checked on 16 December 2026):

| Release | Date | Platform | Languages | Engine |
|---|---|---|---|---|
| First release | 30 September 2022 | Windows | Japanese | Siglus |
| Mobile release | 21 April 2023 | Android, iOS | Japanese | Artemis |
| **Steam release** ([r102262](https://vndb.org/r102262)) | 26 September 2023 | Windows | Japanese, English, Simplified Chinese | Artemis |
| Mobile release, with English since 2024 ([r140529](https://vndb.org/r140529)) | 29 August 2024 (Android), 10 September 2024 (iOS) | Android, iOS | Japanese, English, Simplified Chinese | Artemis |
| Switch release | 5 December 2024 | Nintendo Switch | Japanese, English, Simplified Chinese | Luca System |

The official app for Android and iOS has been in English since 2024: on a
phone, it is the simple way to play.

This engine is written for the **Steam release for Windows**
([store page](https://store.steampowered.com/app/2510770/)). The Japanese
Windows release of 2022 runs on another engine (Siglus) and does not work
with it; neither do the files of the mobile app. Every line
of it is there in Japanese, English and Chinese: 9,424 lines, 4,533 of
them voiced. The game is drawn at 1920×1080.

## The files the engine reads

| File | What it is |
|---|---|
| `Stella_of_The_End.pfs`, `Stella_of_The_End.pfs.000` | the two archives: scripts, pictures, sounds, voices, animations, fonts, shaders (1,267 and 5,205 files) |
| `Stella_of_The_End.exe`, `steam_api64.dll`, `artemissteam_achievements64.dll` | read, never run: the engine checks that they are the original files of the Steam edition, as the game does |
| `steam-ticket.bin` | the proof of purchase, signed by Steam, that the player makes once on the PC ([getting-started.md](getting-started.md#2-proof-of-purchase)) |
| `movie/mb/*.mp4` | the four full-screen movies in 720p (H.264), made by the publisher for phones |
| `movie/hd/*.mp4` | optional: the same movies in 1080p, converted by the player from `movie/*.dat` ([getting-started.md](getting-started.md#3-optional-1080p-movies)) |

The archives hold the same game for every platform the engine supports:
a section per platform in `system.ini`, layout tables per platform and
language, shaders for Direct3D and for OpenGL ES. This engine uses the
Windows profile (see [decisions.md](decisions.md#d2-the-windows-profile-of-the-game)).

Not read: `movie/*.dat` (the Windows movies, WMV3 and WMA, which the
conversion tool reads), `movie/sd/` (AV1, for another platform),
`iarsys64.dll` (window functions of the Windows version).

## Saves

The Windows game writes its saves in the `savedata` folder of its
installation: one file per slot (`saveNNNN.dat`, with thumbnails), plus
`saveg.dat` (progress) and `system.dat` (settings). This engine writes the
same files in the same format, in its own save folder
(`/sdcard/StellaOfTheEnd/save/` on Android, the `--sauvegardes` folder on
a Mac). A Windows save copied there loads.

The game has 160 slots on 20 pages, automatic slots, a quick save and a
quick load. It has no choices and no achievements screen. Its title screen
also offers a chapter list and extras (a gallery and a music room), which
open once the story has been read.

## Good to know

- On Windows the game asks Steam at every start whether the account owns
  it. This engine never connects to Steam: it asks once for a proof of
  purchase signed by Steam, made on the PC with the player's Steam client,
  and keeps it. Steam achievements are not recorded.
- The text is shown in the language chosen on the game's first screen.
