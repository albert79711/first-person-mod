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
| **Backspace** | in **Camera modes**: go back to the main rows |
| **Up / Down** | choose a row |
| **Left / Right** | change the row: first person, FOV multiplier (0.05 a step), head follow, head forward/up (0.02 m a step), head probe, or dump. In **Camera modes**: switch page on the **Mode** row, change the chosen value on the others (5° for limits, 0.05 for the FOV delta, 0.02 m for offsets and shoulder swing, 10% for horizon leniency, 1° for the FOV fallback) |
| **Page Up / Page Down** | in **Camera modes**: switch page from any row |
| **Enter** | the row's action: toggle first person, reset FOV to x1.00, toggle head follow, reset forward/up to defaults, open **Camera modes**, toggle the probe, or dump. In **Camera modes**: reset the chosen value, switch page on the **Mode** row, or reset the page on **Reset this mode** |

The menu has eight rows:

- **First person** — ON/OFF.
- **Field of view** — the base first-person FOV multiplier, `x1.00` to `x2.00`. Each camera page
  can add its own delta.
- **Head follow** — ON/OFF. When on, the first-person camera position is anchored to the head at
  the configured forward/upward offset. Turning it on starts from the title's current position and
  lerps to the target, so it does not snap. Off by default; the offsets and rate are in the ini.
- **Head forward** — the forward part of that offset, adjusted in the menu or the ini.
- **Head up** — the upward part of that offset, adjusted in the menu or the ini.
- **Camera modes** — opens the per-context camera pages (below).
- **Head probe** — opt-in, read-only, one compact line every four seconds: head position, camera
  position/forward/pitch/FOV, and the final rendered frame with any override. Off by default.
- **Camera dump** — writes the camera component's view fields and nearby bytes to the log.

**Camera modes** is a page per context, like `protagonist-swap`'s morph screen. A **Mode** row at
the top names the page; Left/Right on it, or Page Up/Page Down anywhere, switches between
**On foot** and **Vehicle**. Up/Down chooses a value row, Left/Right changes it, Enter resets it,
and Backspace goes back to the main rows. Each page ends with **Reset this mode**.

Each page has:

- **Look down** / **Look up** — the wanted look limits in degrees. The title's own are `80.0` and
  `85.0` on foot, `28.6` and `45.8` in a vehicle.
- **FOV delta** — added to the base **Field of view** for this view. The row shows the delta and
  the effective multiplier.
- **Forward delta**, **Up delta** — added to the base head offsets for this view, in metres. The
  row shows the delta and the effective offset.
- **Horizon leniency** — how much of the title's own camera position **Head follow** keeps near
  the horizon, `0%`–`100%`. At `100%` the camera is the title's own when level, then blends to the
  strict head anchor as the view pitches about 35° away; `0%` is strict head follow everywhere.
  This is the setting that brings back the title's native lateral/over-shoulder movement without
  a constant sideways shift.
- **Shoulder swing** — the eye radius in front of the neck, `0.00`–`0.50` m. As the view turns
  away from the body, **Head follow** carries the eye around the neck's vertical axis, so a look
  over the shoulder moves the camera sideways (and slightly back) instead of only raising it.
  It is exactly zero when looking along the body, so a centred view stays centred; it is our own
  offset, so it also works on top of `100%` horizon leniency. `0.00` turns it off.
- **FOV fallback** (vehicle page only) — used only if the ped's vehicle component cannot be read.
  Default `50°`: the title is about 43° in a vehicle and 54° on foot.

Deltas are additive: zero means “use the base”, and **Reset this mode** returns the look limits to
the title's own values and every delta on the page to zero. This keeps one base configuration and
lets a view carry only its difference. The look limits are absolute instead, because the title's
own pitch range differs per view.

The on-foot/vehicle page is chosen from the seat the title records in the local ped's vehicle
component. The raw FOV is only the fallback, so aiming or a transitional FOV cannot switch pages.

The offsets, leniency and shoulder swing are applied by **Head follow**; with it off, the title's
own camera position is used (and its native lateral/over-shoulder movement can return). Horizon
leniency lets that native position through near level and fades to the head anchor as the view
pitches away, so a constant sideways offset is not needed. Shoulder swing supplies the sideways
eye movement itself when the title only raises its camera for a look over the shoulder.

Changing a limit scales the whole pitch range (`p' = p * wanted / title`), so straight ahead stays
straight ahead and the title's old plateau maps to the new limit. Enter on a value row resets it;
Enter on **Reset this mode** resets the page. The scaling is applied to the final rendered camera
frame, like the position and FOV hooks.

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

; probe: a compact head/camera line in the log, for reporting a problem (read-only).
;        off by default; on, off. The menu's Head probe row writes this.
probe=off

; head_follow: anchor the first-person camera position to the head every frame.
;              off, on. Off by default; the menu can toggle it.
head_follow=off

; head_forward: metres in front of the head the corrected camera sits.
head_forward=0.18

; head_up: metres above the head the corrected camera sits.
head_up=0.09

; head_rate: how quickly the correction reaches its offset, per second.
head_rate=8.0

; look_foot_down / look_foot_up: the wanted on-foot look limits, in degrees. The title's own
;                  limits are 80 and 85; changing these scales the whole range so straight
;                  ahead stays straight ahead.
look_foot_down=80.0
look_foot_up=85.0

; look_vehicle_down / look_vehicle_up: the same for a vehicle (the title's own limits are 28.6
;                  down and 45.8 up).
look_vehicle_down=28.6
look_vehicle_up=45.8

; look_vehicle_fov: the raw-FOV fallback used only if the ped's vehicle component cannot
;                  be read, in degrees. The vehicle view is near 43, on foot near 54.
look_vehicle_fov=50.0

; Per-view deltas, added to the base values above. Zero uses the base. The menu edits these on
; the Camera modes pages.
fov_foot_delta=0.00
fov_vehicle_delta=0.00
head_forward_foot_delta=0.00
head_forward_vehicle_delta=0.00
head_up_foot_delta=0.00
head_up_vehicle_delta=0.00

; head_leniency_foot / head_leniency_vehicle: 0 to 1. Near the horizon, this much of the title's
;                  own camera position is kept instead of the strict head anchor; it fades to
;                  strict as the view pitches away. 0 is strict.
head_leniency_foot=0.0
head_leniency_vehicle=0.0

; head_swing_foot / head_swing_vehicle: metres in front of the neck the eye sits. Head follow
;                  swings this point around the neck as the view turns away from the body, so a
;                  look over the shoulder moves the eye sideways instead of only up. 0 is off.
head_swing_foot=0.0
head_swing_vehicle=0.0
```

| Option | What it does |
|---|---|
| `key` | The toggle key. Default `F3`. A name — `F1`…`F24`, `A`…`Z`, `0`…`9`, `Insert`, `Delete`, `Home`, `End`, `PgUp`, `PgDn`, `Space`, and similar — or a virtual-key code such as `0x78`. Change it if another mod wants the same key. Up/Down/Left/Right/Enter/Escape are reserved for the menu. |
| `fov` | The first-person FOV multiplier, `1.00`–`2.00`. The menu writes this line; editing it by hand is fine too. |
| `probe` | `on`/`off`. The opt-in compact head/camera line, off by default. The menu's **Head probe** row writes this line. |
| `head_follow` | `on`/`off`. Anchor the first-person camera position to the head at the configured offset. The menu's **Head follow** row writes this line. |
| `head_forward` | Metres in front of the head for the corrected camera when looking down, `0.00`–`0.50`. Default `0.18`. |
| `head_up` | Metres above the head for the corrected camera when level, `-0.20`–`0.50`. Default `0.09`. The correction halves this at full downward pitch as the forward offset takes over. |
| `head_rate` | Correction lerp rate per second, `0.5`–`40.0`. Default `8.0`. |
| `look_foot_down` | Wanted on-foot look-down limit in degrees, `5.0`–`89.0`. Default `80.0` (the title's own). |
| `look_foot_up` | Wanted on-foot look-up limit in degrees, `5.0`–`89.0`. Default `85.0`. |
| `look_vehicle_down` | Wanted vehicle look-down limit in degrees, `5.0`–`89.0`. Default `28.6`. |
| `look_vehicle_up` | Wanted vehicle look-up limit in degrees, `5.0`–`89.0`. Default `45.8`. |
| `look_vehicle_fov` | Raw-FOV fallback when the ped's vehicle component cannot be read, `30.0`–`52.0`. Default `50.0`. |
| `fov_foot_delta`, `fov_vehicle_delta` | Added to `fov` on that view, `-0.50`–`0.50`. Default `0.00`. |
| `head_forward_foot_delta`, `head_forward_vehicle_delta` | Added to `head_forward` on that view, `-0.50`–`0.50` m. Default `0.00`. |
| `head_up_foot_delta`, `head_up_vehicle_delta` | Added to `head_up` on that view, `-0.50`–`0.50` m. Default `0.00`. |
| `head_leniency_foot`, `head_leniency_vehicle` | How much of the title's own position head follow keeps near the horizon, `0.0`–`1.0`. Default `0.0` (strict). |
| `head_swing_foot`, `head_swing_vehicle` | Eye radius in front of the neck for the look-over-shoulder swing, `0.0`–`0.5` m. Default `0.0` (off). |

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
  the title's field of view. The camera normally follows the title's own eye state, not the head
  bone; **Head follow** is the optional head-anchored position, useful for the idle animation that
  drops the eye offset and exposes the neck cut. It replaces the position row of the final rendered
  camera frame, so the offset affects what is drawn rather than only the script-visible copy.
  Rotation is not corrected yet. See `docs/exploration.md` section 5.
- **The vehicle view stops looking down early.** On foot the title reaches about 80° down; in a
  vehicle it stops at about 28.6°. The **Camera modes** sub-screen can stretch that range per
  context (`p' = p * wanted / title`), so straight ahead stays ahead and the old plateau becomes
  the new limit. The context comes from the local ped's vehicle component (the seat the title
  records); the raw FOV is only a fallback. The scale changes the rendered view, not the title's
  gameplay camera, so aiming/firing past the old plateau still follows the title's direction.
  Section 5.10 has the measurements.
- **Head offsets and leniency belong to Head follow.** With it off, the title's own camera
  position is used: its native lateral/over-shoulder movement can return, and in a vehicle its own
  look-around can raise the camera well above the head. The forward/up offsets, their per-view
  deltas and **Horizon leniency** only act while **Head follow** is on. Leniency keeps the native
  position near level and hands over to the strict head anchor as the view pitches away.
- **FOV deltas are first-person only.** The base `fov` and a view's delta scale the view while the
  title is actually in first person; third person keeps the title's angle.
- **The overlay is drawn with GDI.** It is invisible only where exclusive fullscreen is used; the
  runtimes' normal borderless mode is fine.
- **The toggle key is hidden from the title only where the runtime reads the keyboard through its
  exe's imports.** That covers larp and Darner as they are today. If another input path is added,
  the key may also reach the title.
- **Another mod's hook on the same camera call.** Kerosene's first-person module uses the same call
  site; if it has already redirected it, this mod says so in its log and the requested-mode path
  stays off.

## Log

`first-person.log` is written beside the DLL, is **cleared at the start of every run**, and is
capped at 20,000 lines so a forgotten debug option cannot fill the disk. It records the startup
and hook lines, the configured key, every switch and camera transition, look-mode changes (on foot
or vehicle, with the raw FOV and whether the seat or the FOV fallback decided), menu actions and
head-follow events. The opt-in **Head probe** adds one compact line every four seconds with the
head and camera positions, the camera forward/pitch/FOV and the final rendered frame; it is off
unless `probe=on` or the menu row is enabled.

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
requested-mode path and the menu. The vehicle-seat read follows larp's `vehicle` module
(GPL-3.0-or-later).

The mod is GPL-3.0-or-later (see `LICENSE`).
