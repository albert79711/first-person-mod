# First-Person Mod

The title's hidden first-person view, with a small live camera/FOV menu, on **F3 by default**.

This is a small, separate mod extracted from the translation layer's F7 first-person hook, so it
can be worked on on its own. It is **one DLL**. It asks the title for the view through the camera
component's **requested-mode** field, so the title runs its own view transition; that is what also
avoids the water splash the old direct mode write caused.

**Works with:** the Xbox version of the title, **1.0.2.1** only. No title files are included; you
need your own copy.

## Install

This targets **larp (CNF)** as the mod loader. Put `first-person.dll` in any `mods` folder larp
reads:

- `<larp root>\mods`
- `<larp root>\bin\mods`
- `%LOCALAPPDATA%\larp\mods`

larp loads every DLL there, so this sits beside other mods; the old `winmm.dll` slot holds only
one mod.

**Legacy hosts:** the same DLL still works renamed to `winmm.dll` beside `larp.exe` or
`darner.exe`, or put in Darner's `mods` folder. Those setups are legacy; the larp `mods` folder is
the normal way.

## Use

1. **Start the title and load your save.**
2. **Press the toggle key (F3 by default).** The view moves to the character's eyes. Press it
   again to go back.
3. **Hold the toggle key for about half a second** to open the camera menu over the title.

The view is the title's own hidden one: on foot and in a car, with the title's field of view. It is
**not** a new camera, and it is limited to what the title already does.

**About the water splash:** the old build wrote the camera's current view mode directly and could
play a water-splash sound on the way out. This build uses the title's requested-mode path instead;
in testing it toggled in and out without the splash. See [`docs/exploration.md`](docs/exploration.md)
for the evidence.

### Menu

| Key | What it does |
|---|---|
| **Toggle key tap** (F3) | first person on / off, or closes the menu if it is open |
| **Toggle key hold** (F3) | open the camera menu |
| **Esc** | close the menu |
| **Up / Down** | choose a row |
| **Left / Right** | change the row: first person, FOV multiplier (0.05 a step), or dump |
| **Enter** | the row's action: toggle first person, reset FOV to x1.00, or dump |

The menu has three rows:

- **First person** — ON/OFF.
- **Field of view** — the first-person FOV multiplier, `x1.00` to `x2.00`.
- **Camera dump** — writes the camera component's view fields and nearby bytes to the log.

Under them is a live panel with the current mode, previous mode, override, requested mode, phase,
camera component, final FOV and whether the FOV hook is installed. The menu is an overlay, not a
pause: the title keeps running behind it, which is what the live panel is for.

At `x1.00` (the default) the FOV hook returns every angle unchanged, so the view is exactly the
title's own. Above it, the multiplier is applied while the camera is actually in first person;
third person keeps the title's angle.

## Settings

The mod writes `first-person.ini` beside the DLL on first run, with every option and a comment.
An option missing from an older file is added; the lines already there are left alone.

```ini
; key: the key that toggles the first-person view (tap) and opens the camera menu (hold).
key=F3

; fov: first-person field-of-view multiplier, 1.00 to 2.00.
fov=1.00
```

| Option | What it does |
|---|---|
| `key` | The toggle key. Default `F3`. A name — `F1`…`F24`, `A`…`Z`, `0`…`9`, `Insert`, `Delete`, `Home`, `End`, `PgUp`, `PgDn`, `Space`, and similar — or a virtual-key code such as `0x78`. Change it if another mod wants the same key. Up/Down/Left/Right/Enter/Escape are reserved for the menu. |
| `fov` | The first-person FOV multiplier, `1.00`–`2.00`. The menu writes this line; editing it by hand is fine too. |

The key is read at load, so restart the title after editing it. The mod hides the configured key
from the title, and the menu's keys are hidden while the menu is open.

## With larp's F7

larp still has its own first-person option and F7 key. This mod does not hook larp's selector, so
both can be installed, but use one switch at a time: turning this mod's view off asks the title for
third person, which will also end a view larp's F7 had turned on.

## Removing the mod

Delete `first-person.dll` from the `mods` folder (or the legacy `winmm.dll` beside the runtime's
exe). If the view was on, it may stay on until the title is restarted; switching it off with the
toggle key first asks the title for third person.

## Known issues

- **The title's hidden view, not a new one.** It has the title's limits: on foot and driving, and
  the title's field of view.
- **The overlay is drawn with GDI.** It is invisible only where exclusive fullscreen is used; the
  runtimes' normal borderless mode is fine.
- **The toggle key is hidden from the title only where the runtime reads the keyboard through its
  exe's imports.** That covers larp and Darner as they are today. If another input path is added,
  the key may also reach the title.
- **Another mod's hook on the same camera call.** Kerosene's first-person module uses the same call
  site; if it has already redirected it, this mod says so in its log and the requested-mode path
  stays off.

## Log

`first-person.log` is written beside the DLL, and is **cleared at the start of every run** so a log
only holds the run it belongs to. It says whether the title was found, whether the camera and FOV
hooks were placed, the configured key, every switch, every camera transition, component dumps,
menu actions, and the final-FOV lines.

## Source

The source is in `source\`; build it with `cargo build --release` there. On Linux,
`cargo xwin build --release --target x86_64-pc-windows-msvc` works too. The output
`first_person.dll` is the mod; it is shipped here as `first-person.dll`.

Camera/FOV research is written up in [`docs/exploration.md`](docs/exploration.md). The reference
implementations it draws on:

- [VI-FirstPerson](https://github.com/erfet/VI-FirstPerson) (MIT): requested-mode switching,
  final-frame FOV hook and guard.
- the `first_person_native` plugin (MIT): the original camera-field offsets and RVAs.
- [Kerosene](https://github.com/ACDevkit/Kerosene) (MIT): another runtime's first-person module,
  used to cross-check the state machine.

The hook mechanism is ported from Darner (`callhook`, by TrustNo1 and Darner's contributors). The
first-person view logic follows larp's `first_person` implementation, extended with the
requested-mode path and the menu.

The mod is GPL-3.0-or-later (see `LICENSE`).
