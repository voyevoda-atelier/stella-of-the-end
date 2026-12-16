# File formats

The formats of Artemis (revision 3137) as found in Stella of The End.
Integers are little-endian unless said otherwise. Each format has a Rust
reader in `moteur/`; several also have a short Python prototype in
`outils/`, written first to understand them.

| Format | Rust | Python prototype |
|---|---|---|
| `pf8` archives | `moteur/donnees/src/pf8.rs` | `outils/pf8.py` |
| `.asb` compiled tag scripts | `moteur/donnees/src/script.rs` | `outils/asb.py` |
| `.ast` scenes, `.tbl` tables | run by the embedded Lua | `outils/ast_lua.py`, `outils/parcours/lua_table.py` |
| `.rft` picture fonts | `moteur/effets/src/rft.rs` | |
| Saves (`BOWS`, `BOWG`, `BOWX`) | `moteur/sauvegarde/src/archive.rs` | `outils/sauvegarde/bow.py` |
| Pluto | `moteur/sauvegarde/src/pluto.rs` | `outils/sauvegarde/pluto.py` |
| Steam ownership ticket | `moteur/hote/src/ticket.rs` | |

## Archives (`.pfs`, "pf8")

The game's data is in `Stella_of_The_End.pfs` and
`Stella_of_The_End.pfs.000` (a third would be `.pfs.001`), which hold
different files (1,267 and 5,205).

```text
"pf8"                     3 bytes
index size                u32
index:
  entry count             u32
  per entry:              name length (u32), name (UTF-8, "\" as separator),
                          u32 0, offset (u32, from the start of the file), size (u32)
  then a table of offsets that a reader does not need
```

Each file's bytes are masked by XOR with the **SHA-1 of the index** (20
bytes, repeated from the first byte of each file). The key is therefore in
the archive itself: nothing is taken from the executable. Names are
compared without case, as the engine does.

`outils/pf8.py <archive> [folder]` lists or extracts an archive;
`stella-donnees liste|extraire` does the same for both archives at once.

## Tag scripts (`.iet`, `.asb`)

`.iet` is text: `*label` lines, `[tag attr="value" …]`, `//` comments,
`[lua] … [/lua]` blocks run when the file loads, and `[if estimate="…"] …
[/if]`. Only `system/first.iet` is text in this game.

`.asb` is the same language compiled:

```text
"ASB\0"                   4 bytes
u8                        0 in every file seen
u32 n                     number of entries (labels and tags)
n entries:
  u32 type
  type 1: string          label name (without "*")
  type 0: string          tag name
          u32             line number in the original .iet
          u32 k           attribute count
          k × (string key, string value)
string = u32 length (without the final zero), UTF-8 bytes, then one 0 byte
```

Positional attributes are stored under the keys `"0"`, `"1"`…; values
stay raw strings, and those starting with `$` are expressions evaluated
when the tag runs. The line number matters: the Lua filter only applies to
tags whose line is 0 or more, that is to tags read from a file (tags made
by Lua get −1). A label does not stop execution: the scripts use runs of
labels as trampolines (jumping to the tenth of ten identical tags runs the
tag ten times).

## Scenes (`.ast`) and tables (`.tbl`)

Plain Lua 5.1 table literals, loaded by the game's Lua with `e:include`.
A scene is a list of blocks; a block holds commands (each a table whose
first element is the command's name) and, for a line of text, the text in
each language (`ja`, `en`, `cn`) and the voice. `.tbl` files are the
layout tables of the screens, one set per platform and language
(`list_windows_en.tbl`…).

`outils/ast_lua.py` reads these literals without a Lua interpreter;
`outils/inventaire_effets.py` uses it to count the effects the scenes ask
for, and `outils/parcours/inventaire.py` to list every command, tag and
file the game uses against what the engine handles.

## `system.ini` and `script.ini`

`system.ini` has one section per platform: `[WINDOWS]` gives `WIDTH=1920`,
`HEIGHT=1080`, `CHARSET=UTF-8`, `BOOT=system/first.iet`,
`SAVEPATH=savedata` and window options. `script.ini` holds keys without a
section, read by the game's Lua. Syntax: `[SECTION]`, `KEY = value`,
comments after `;`, keys compared without case.

## Picture fonts (`.rft`)

```text
0   "rft0" | "rft1" | "rft2" | "rft3"
4   table of 8-byte entries: u32 offset, u32 length,
    one entry per character of the ranges below, laid end to end
…   data: for "rft3", entry 0 is a settings text "[FONT] KEY = value"
    (CRLF); every other non-empty entry is a PNG picture
```

Character ranges (inclusive): `rft3` with UTF-8, U+0000, U+0021–007E,
U+0080–D7FF, U+E000–FFFF; `rft3` with another character set, 0x0000 then
the Shift-JIS ranges of `rft1`; `rft1` and `rft2`, Shift-JIS 0x21–7E,
0xA1–DF, 0x8140–9FFC, 0xE040–EAA4, 0xF040–F9FC; `rft0`, the same with
0x8141 instead of 0x8140. Settings read by the engine: strike-out and
underline size and position, `COLOR_32` (0: greyscale pictures used as
coverage and coloured like the text; 1: colour pictures drawn as they are)
and `CHARSET`. A face is looked up as `<face>_<size>.rft`. In Stella of The
End the two files hold only the ten full-width digits.

## Layer videos (`.ogv`)

Ogg Theora. For any Theora file `<name>.<ext>`, a file `<name>_m.<ext>`
next to it, if present, is a transparency mask: alpha = its raw
brightness. Colours: BT.601, full range, chroma taken from the nearest
sample. Empty packets are repeated frames (ffmpeg skips them, which shifts
the frame numbers).

## Full-screen movies

| Folder | Format | For |
|---|---|---|
| `movie/*.dat` | WMV3 video and WMA sound, 1920×1080 | Windows |
| `movie/mb/*.mp4` | H.264 and AAC, 1280×720 | phones |
| `movie/sd/` | AV1, 1280×720 | another platform |

The Windows original shows them with BT.601 limited range. The phone
versions are tagged BT.709.

## Saves (`BOWS`, `BOWG`, `BOWX`)

```text
"BOW" + a letter          4 bytes: S a game slot, G global data (saveg.dat),
                          X system variables (system.dat)
version                   u32 (1003)
uncompressed size         u32
zlib stream (level 9) of:
  data                    the objects' fields, one after the other
  directory               u32 n, then n × (u32 start of the object, u32 k,
                          k × (u32 field id, u32 position))
  directory position      u32
```

Strings are a u32 length followed by the bytes, without a final zero;
lists are a u32 count followed by the items. An object has no header: it
starts where its first field starts, and its fields are found through the
directory. Objects are listed in the order they are closed (the root last,
at 0); the pairs of an object follow the order of a hash table of the
original. That order changes nothing for reading; this engine writes it
the same way. The
type of each field is not in the file: it comes from the original's writing
code, and is described in `moteur/sauvegarde/src/archive.rs` and
`partie.rs`.

A game slot holds, in order: the current text layer, the macro stack, the
script position and the whole return stack, the right-click script, the
key callbacks with their attributes, the names of the event functions, the
text layers and the layers as **lists of tags to replay** (`lyc` with the
file name, `lyprop` with all current properties, `lyevent`, `anime`…), the
music (`splay` with its file, gain, loop and buffer), then the game's
variables. `saveg.dat` holds the global variables, `system.dat` the system
variables (volumes, settings).

## Pluto

The game's Lua tables are saved with Pluto (Lua 5.1 persistence), as
written by the 64-bit Windows executable:

```text
value     u32 first time, u32 reference
          nil = (0, 0); a value already written = (0, reference)
first time, then u32 type:
  1 boolean   u32
  3 number    f64
  4 string    u64 length, bytes
  5 table     u32 0 (no __persist), metatable (a value), key/value pairs, nil
```

References are numbered from 1 in writing order. Shared tables and cycles
are references, and so are equal numbers, strings and booleans (each value
is written once). A table is registered before its pairs; pairs follow
`lua_next` order.

## Steam ownership ticket

`steam-ticket.bin`, the proof of purchase, is what Steam's
`GetAuthSessionTicket` returns for the game, as written by
`outils/steam-ticket.ps1`. The layout below follows `parseAppTicket` of
[node-steam-appticket](https://github.com/DoctorMcKay/node-steam-appticket)
(MIT); the reader in `ticket.rs` is this project's own code.

```text
session part (present in a session ticket)
  u32 20, u64 token, u64 Steam account ID, u32 token date
  u32 24, then a 24-byte session header (includes the IP address)
  u32 length of what follows
ownership ticket (the signed bytes; its length L counts its own field)
  u32 L, u32 version, u64 Steam account ID, u32 AppID,
  u32 external IP, u32 internal IP, u32 flags,
  u32 date made, u32 date of expiry (Unix seconds),
  u16 n, n × u32 licence (package) IDs,
  u16 m, m × (u32 AppID, u16 k, k × u32) for additional content,
  u16 reserved
signature: 128 bytes, RSA PKCS #1 v1.5 with SHA-1 over the L bytes above
```

The signature is checked with Steam's public "System" key (1024 bits,
exponent 17). Steam signs the ticket for 21 days. The engine accepts it if
the signature is Steam's, the AppID is the `steam_appid` of the game's
`script.ini` and at least one licence is listed, and, the first time, if it
has not expired; it then keeps a copy, for which the date no longer counts.
It keeps nothing else from the ticket and never prints the account ID or
the addresses.

