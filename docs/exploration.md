# Exploration notes: first person, FOV, and the reflection body

Build: `game_scarlett_master.exe` 1.0.2.1 (PE timestamp `0x6AF783D4`, image size
`0x0B06D000`). All RVAs below are for that build only.

These are the findings the mod is built on.

## 1. The camera component and its view mode

The title's first-person view is a state of its own camera component; the component
then selects the title's own first-person camera (`camFirstPersonOrFreeCam`). The
component is made by a factory, so it is not a fixed global in the original path;
larp reaches it through its accessor at RVA `0x5073C20`. Its vtable is at RVA
`0x65B7D70`; slot 5 is its per-frame update at RVA `0x42240E0`.

That update calls the view-mode switch at RVA `0xAA00F0` exactly once, from the
`call rel32` at RVA `0x4224457`, with the component in `rcx`.

The component keeps:

| Offset | Meaning |
|---|---|
| `+0x98` | current view mode (`0` third person, `2` first person) |
| `+0x9C` | previous view mode |
| `+0xA4` | one-shot override (`-1` = none) |
| `+0xA8` | requested view mode |

When the effective request (override if set, else `+0xA8`) differs from `+0x98`,
`0xAA00F0` runs the title's own switch: previous/current bookkeeping, head hiding,
aim and control state. The title's normal request is `-1` (none). Going back to third
person should request `0`, wait for the switch, then restore the title's own request.

**What this mod does now:** it writes `2` straight into `+0x98` at the camera
selector's entry, every time the selector runs. That is enough to make the view
render, but it skips the request/previous/current state machine and the title's own
transition logic.

The same finding is implemented properly in:

- `VI-FirstPerson` (MIT): https://github.com/erfet/VI-FirstPerson
- the `first_person_native` plugin (MIT)
- `Kerosene` first-person module (different runtime): https://github.com/ACDevkit/Kerosene

`Kerosene` describes the same fields and the same call site and is a useful
cross-check for the state machine and for the component being replaced on a
character change, death or load.

Verified bytes for this build:

```text
0x4224457  e8 94 bc 87 fc                 call 0x140aa00f0
0xaa00f0   56 57 53 48 83 ec 20 48 89 ce  camera switch prologue
0x65b7d70  80 40 22 44 01 00 00 00 ...     component vtable (slot 5 -> 0x42240e0)
0x42240e0  56 57 55 53 48 83 ec 68 ...     component update prologue
```

### What the mod does

The mod hooks `0x4224457`, records the component in `rcx`,
and then writes `+0xA8 = 2` each frame instead of writing `+0x98`. On release it
requests `0`, waits for `+0x98` to become `0`, then restores the old `+0xA8` value
(usually `-1`). If the splash changes, the current direct `+0x98` write is the
cause.

The same build holds the toggle key (F3 by default) for about half a second to
open a small GDI overlay (the same layered-window pattern as `protagonist-swap`):
first person on/off, the FOV multiplier, a camera-field dump action, and a live
panel with the component, `mode/prev/override/request`, phase and final FOV. A
tap of the key still toggles the view. The overlay never touches the title's
renderer.

## 2. Field of view

The frame's vertical FOV in degrees is stored by this instruction:

```text
RVA 0x53afac5: c5 fa 11 41 50              vmovss [rcx+0x50], xmm0
```

`rcx` is the destination camera frame. The title copies several frames per tick;
the final rendered frame is one of them. The final angle is read by the tiny
getter at RVA `0x53D3CD0`:

```text
0x53d3cd0: c5 fa 10 05 b8 92 c5 04          vmovss xmm0, [rip+0x4c592b8]
0x53d3cd8: c3                              ret
```

That resolves to the global at RVA `0xA02CF90` (in `.data`; runtime float).

The usable hook is the store: scale `xmm0` before `vmovss`. A field of view has to
be scaled through the tangent, not linearly:

```text
out = 2 * atan(tan(fov / 2) * multiplier)
```

The external projects use `1.0` to `3.0` (`VI-FirstPerson`) or `0.5` to `2.0`
(the `first_person_native` plugin) and report the title's own first-person view
as about `54°` vertical, about `84°` horizontal at 16:9.

**The feedback trap:** the store is used for every copied frame, and the title
eases the camera from frame to frame. Widening every copy makes the next tick
start from the widened result, so the view walks away from itself. `VI-FirstPerson`
only widens when `rcx` is the final frame (`finalFov - 0x50`) and keeps a short
age-tagged list of outputs to recognise its own value coming back. The
`first_person_native` plugin
also holds a `raw_ceiling` (75° by default) so an angle wider than any natural
camera is passed through.

**What not to change:** larp's `Viewports` record has a `perspective` field at
`+0x6D0` in the frame record (RVA `0xA94BBB0`, stride `0x730`). That is a copy
taken after the camera has already made the frame. Changing it only changes the
frame-generation metadata, not the projection the title renders with, and can make
DLSS/FSR frame generation reject the frame. The source of the projection is the
frame FOV store above.

### What the mod does

The store hook is in `first-person-mod`'s `fov.rs`, with the final-frame check and
a recent-output guard. The multiplier applies only while the camera is actually
in first person, and the menu changes it in 0.05 steps (`x1.00` by default, so
every angle is returned unchanged until asked for). Still to check on foot, while
aiming, in a car, and with frame generation on.

Measured on this build: third person `49.6°` vertical, first person `54.0°`
vertical (`84.3°` horizontal at 16:9); `x1.35` gives `69.1°` vertical (about
`101.5°` horizontal).

## 3. The water splash on exit

What is known:

- The first-person view is a mode of the title's camera component. Exiting it is a
  mode transition (`+0x98: 2 -> 0`), not a camera teardown.
- The current mod changes `+0x98` itself, bypassing the requested-mode path that
  the title normally uses for its own first-person moments (phone in a car, firing,
  and the camera switch logic).
- No plain `splash` audio event name was found in the executable. The only matching
  string is the texture `xg:/xbs_splash.png`; a real audio event may be hashed or
  live in data not present here.

Two working hypotheses:

1. **The direct `+0x98` write is the cause.** The title sees the current mode change
   without the request/previous-mode bookkeeping, and an audio/water state reacts
   to the mode edge. The requested-mode experiment in section 1 should remove or
   change it.
2. **It is the title's own transition sound.** The first-person mode is the one the
   title uses for its hidden phone/car view, and leaving it may play the title's
   ordinary camera/water-surface transition. In that case the proper path will not
   remove it, and the next step is to find the audio event triggered by the mode
   branch.

**Result (2026-12-09): hypothesis 1.** The requested-mode build toggled first
person on and off with no splash; the normal direct-write build still plays it.
The bypassed `+A8` request/state machine was the cause, not the title's normal
transition audio. The splash is fixed by using the requested-mode path.

Suggested checks, in order:

1. Record the mode, requested mode and previous mode while toggling on and off.
2. Try the requested-mode path and listen again.
3. Try on dry land, near water, in a car, and while aiming. A splash that follows
   the place or the vehicle, rather than the key, is likely the title's own audio.
4. If it remains, trace the mode-change branches in `0xAA00F0` (especially the
   `prev mode == 2` branch at `0xAA0249`) and the camera selector's first-person
   branch at `0x831842`, which picks the camera metadata `0xE7F48565`.

The camera selector's first-person branch also confirms why larp's notes call it
the phone-in-car camera: it sets metadata `0xE7F48565` and is gated by the
director's `+0xBEB` / `+0xBEC` / `+0xBEE` flags.

## 4. The reflection / ray-traced body

`protagonist-swap` logs and code show the useful part:

- In first person the title drives a **second skeleton** for the reflection and
  shadow, from the same animation as the player. It is not the ped's main
  skeleton.
- The main first-person view hides the head; the reflection/RT body is drawn as a
  full body. This matches the "head is hidden looking down but visible in the
  reflection" observation.
- The second skeleton can be found by comparing live-pose quaternions: same rig
  size (within 2 bones), at least 12 sampled bones, and about 90% of the sampled
  rotations within `dot > 0.9995`.
- The reflection skinning pass runs after the main skin upload. A sculpt that is
  put back immediately after the main upload is therefore missed by the
  reflection. `protagonist-swap` turns on a persistent palette while in first
  person and re-applies it before the frame's draws/ray-traced structures; it also
  matches and sculpts the proxy skeleton.
- Even with that, the proxy is a separate consumer. If a custom morph, head or arm
  change is meant to appear in mirrors, water and RT reflections, it has to be
  applied to the proxy body too (or kept on the shared skeleton until the
  reflection pass has read it).

This is likely why the reflection did not copy some customized morphs. It is a
separate skinned body, not just a camera-space copy of the main body.

### Possible next step

If this mod later gets a body/arm/head component, treat the reflection body as a
first-class target:

1. identify it by pose matching;
2. apply the same transforms to it, or keep the transforms between the main upload
   and the reflection upload;
3. test in a mirror, a window, water and an RT reflection, with a morph that is
   easy to see.

## References

- `VI-FirstPerson`, MIT: camera component, requested-mode switching, FOV store and
  final-frame guard, key/ini ideas.
- `first_person_native` plugin, MIT: the original camera-field offsets, RVAs,
  first-person mode, final-FOV getter and FOV scaling.
- `Kerosene` first-person module: the same fields/call site with a robust component
  capture, restore path and vtable check.
- larp issue #490: https://github.com/larpcity/larp/issues/490
- larp `FirstPerson` hook data: `crates/larp-game/src/hooks.rs` and
  `crates/larp-hle/src/firstperson.rs`.
