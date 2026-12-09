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

**What this mod does now:** it hooks the update's call at `0x4224457` to catch
the component, then writes `+0xA8 = 2` each frame. That is the title's own
requested-mode path, so the title runs the switch and its own bookkeeping. On
release it requests `0`, waits for `+0x98` to become `0`, then restores the old
`+0xA8` value (usually `-1`).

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
(usually `-1`). That request path is what removed the water splash (section 3).

The same build holds the toggle key (F3 by default) for about half a second to
open a small GDI overlay (the same layered-window pattern as `protagonist-swap`):
first person on/off, the FOV multiplier, a read-only head/camera probe, a
camera-field dump action, and a live panel with the component,
`mode/prev/override/request`, phase and final FOV. A tap of the key still toggles
the view. The overlay never touches the title's renderer.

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

## 5. Head bone, camera transform, and a head-follow path

The first-person view still uses the title's camera transform, not the head
bone. That is why the camera can look still while an animation moves the body
under it: the camera is driven by the title's hip/eye state, and the head is
only a bone in the skeleton. The head can be read, and the camera transform can
be read; a head-follow camera means blending the second towards the first.

### 5.1 The player, its ped and its skeleton

| What | RVA / offset |
|---|---|
| Player object getter (no arguments) | `0x5073C10` |
| `PLAYER_PED_ID` helper (writes the ped reference, two cells) | `0x5172940` |
| Reference -> `CPed*` resolver | `0x526E340` |
| `CPed` vtable slot that returns the skeleton object | `+0xA8` |
| Skeleton: pose buffer, `n0`, all bones, posed slots | `+0x00`, `+0x1D0`, `+0x1D4`, `+0x1D8` |
| Bone name -> index (`SkeletonBoneIdToIndex`) | `0x746E0` |
| Object-space -> world position / rotation | `0x4FB4F10`, `0x5129280` |
| Head bone (`skel_head`) JOAAT hash | `0x34C53E77` |

The pose buffer is the same layout the body-shape work already uses:

```text
n local transforms      48 bytes each
1 root transform        48 bytes
n world transforms      48 bytes each    <- the visible pose
bone -> slot table      i16 per bone
```

A transform is `quat[4]`, `position[3]`, pad, `scale[3]`, pad. The head's
object-space transform is at:

```text
buf + (n + 1 + slot) * 48
```

where `slot` is the i16 at `buf + (2*n + 1) * 48 + bone_index * 2`. The title's
own `worldPos` and `worldRot` routines (RVAs `0x4FB4F10` and `0x5129280`) turn
that object-space transform into world space through the ped's entity matrix;
the probe calls those, so its numbers are directly comparable with the camera.
This gives the head's world position and rotation every frame, including
running, aiming and ragdoll. No camera hook is needed to read it.

### 5.2 The camera transform

The player object holds the active camera object at `+0x238`. That camera has
two views:

| Offset | Meaning |
|---|---|
| `+0x20` | view A |
| `+0xD0` | view B; selected when the flags at `+0x29C` have bit 1 |
| view `+0x00` | right row (4 floats) |
| view `+0x10` | forward row (4 floats; the view direction) |
| view `+0x20` | up row (4 floats) |
| view `+0x30` | packed position row (16 bytes, fixed point) |

The player object also keeps a gameplay-camera copy:

| Offset | Meaning |
|---|---|
| `+0x180` | right row |
| `+0x190` | forward row |
| `+0x1A0` | up row |
| `+0x1B0` | packed position |
| `+0x1D0` | camera FOV, in degrees |

The game's own read helpers confirm the layout:

- `GET_GAMEPLAY_CAM_COORD`'s worker `0x5DAD6B0` reads `player+0x1B0` and
  unpacks it. The 16 bytes are three `f32` remainders and one `u32` cell pair.
  The low `i16` of the fourth dword is the X cell, the high `i16` its Y cell,
  and each cell is `32.0` world units. The position is
  `(x_remainder + cell_x * 32, y_remainder + cell_y * 32, z_remainder)`;
  the fourth lane is `0`. The disassembly of the worker and the scaling
  constant `[32.0, 32.0, 0.0, 0.0]` at RVA `0x6159C90` agree with the bytes
  the probe logs (for example cells `(-34, 22)`, remainders
  `(-2.385, 13.389, 5.465)` give `(-1090.385, 717.389, 5.465)`).
- `GET_GAMEPLAY_CAM_FOV`'s worker `0x3CE2080` reads `player+0x1D0`.
- `GET_GAMEPLAY_CAM_ROT`'s worker `0x3CE1FF0` copies the `+0x180`/`+0x190` rows
  and the packed `+0x1B0` row, and turns them into euler angles. Its `asin`
  branch clamps to `+/- pi/2`; that is the conversion's own clamp, not the
  input's look limit.

The viewport record at `0xA94BBB0` (record `+0xC0`) also holds a camera matrix,
but it is the copy taken for post-processing and frame generation. It is not
the transform to edit for the drawn scene.

### 5.3 Feasibility

**Position.** Read the head world position, add a configurable forward/up
offset, and blend the camera's position row towards it:

```text
target = head_pos + forward * fwd_offset + up * up_offset
cam_pos = lerp(cam_pos, target, 1 - exp(-rate * dt))
```

A rigid attach (alpha 1) will show every animation and every footstep in the
camera. A lower rate keeps the title's smoothness and only follows larger body
motion. The offset can also be made vertical-only or forward-only, so the
default can stay close to the title's eye position.

**Rotation.** The head's world quaternion can be applied as a delta on top of
the camera's current basis. Taking the head relative to the body (or to the
camera's own parent) and composing that with the look rotation makes the camera
tilt with the head when the character falls backwards or forwards, while mouse
look still works. A simpler first test is a weighted blend of the camera basis
towards the head basis; that will show the effect and tell us how much of the
head rotation is already in the camera.

**Vertical angles.** If the camera orientation is built in head space instead
of world space, the existing pitch limits stop being world-relative. The
title's `asin` path only clamps its conversion to `+/- pi/2`; the actual input
clamp is elsewhere. A head-space basis can keep the same numeric limit but make
it relative to the head, so a character lying on its back can look further
"down" relative to the world without changing the camera's local limit.

**Where to write.** The camera object's selected view (`+0x20`/`+0xD0`) and
the player's `+0x180` copy are the two candidates. The view rows are the
transform the game keeps for the camera; the player copy is what the script
helpers read. Which one the renderer consumes before the viewport copy must be
confirmed in game with a small, reversible position offset.

**Controls.** The implementation is a default-off head-anchored position, not a
rigid attach with rotation. While **Head follow** is on it sets the camera to
`head + body-forward * forward + world-up * up`, with the offset sliding forward
as the view pitches down. The offsets and lerp rate are in `first-person.ini`;
the menu has a **Head follow** switch plus **Head forward** and **Head up**
adjustment rows. Rotation is not changed yet: the capture shows the camera yaw
staying independent of the body, and a head-tilt blend is a separate
experiment. The neck-hole case needs the position fix first.

### 5.4 Risks and unknowns

- The camera object can be replaced (character change, load, death); the
  pointer at `player+0x238` must be re-read each frame and validated.
- Writing the transform from the mod's loop races the camera thread. A write
  hook or a copy hook is safer if the renderer reads the object directly.
- The first-person view hides the head; a head-follow camera makes the hidden
  head the camera origin, so clipping and near-plane issues need checking
  against walls, vehicles and the character's own shoulders.
- Frame generation reads the viewport camera matrix. If the transform is
  changed before the viewport copy, its motion is consistent; changing the
  viewport copy afterwards is not.
- The title's first-person metadata hashes (`0xE7F48565` from the selector and
  `0xA954340E` from the component's mode function) identify camera behaviours,
  not the transform. They are useful for confirming which camera is active, not
  for moving it.

### 5.5 What the probe logs

The mod's `probe=on` option (also the **Head probe** menu row) is read-only and
off by default. While first person is on it writes one compact line every four
seconds with:

- the head world position, the gameplay-camera position, forward direction,
  pitch and FOV, and the head-to-camera distance;
- the final rendered frame's position, forward/pitch, look context and any
  published override.

Camera dumps log the component's fields on a transition; they no longer append a
head probe. The earlier research probe (bones, viewport copy, mode bytes, pitch
field scan) was removed once the design settled; the findings below are what it
established.

### 5.6 What the first probe run found

The first run collected 23 complete samples across standing, walking, falling
and a scripted transition. The current view behaves as follows.

**The camera already follows the head, with smoothing.** When the camera is
level the head-to-camera distance is 0.05–0.12 m, mostly along world up. Looking
down changes the anchor: at 60° down the camera is about 0.15 m from the head
with roughly 0.11 m of that along the head's forward axis, and at 80° down it is
about 0.20 m away with about 0.20 m forward. So the title's first-person eye sits
near the head and slides towards the front of the head as the view pitches down.
The head bone itself is about 0.50 m above `skel_root`.

**The title smooths that anchor.** During fast falls and the scripted
transition the gap grows to 0.24 m, 0.35 m, 0.64 m and 2.94 m. That is not the
head moving away from the body; it is the camera lagging behind a fast-moving
head. A rigid head attach would remove that lag and make every fall, landing and
ragdoll frame visible in the view. A rate-limited lerp is therefore the sensible
default, not alpha 1.

**One idle behaviour collapses the eye offset.** The captures caught
the case behind the neck hole. Across several idle spans the camera position
fell from the normal 0.15–0.21 m to 0.037–0.04 m — essentially the head origin,
inside the neck cut — while `skel_head` tilted from 6° to 40° and back with the
animation. In the first capture the camera rotation also stayed at exactly
`(-1.369, 0.000, 2.145)` for 7.3 s; in the second, rotation sometimes changed
while the position stayed at 0.039 m, so the defect is primarily the position,
not lost look control. The component stayed at mode 2, request 2, override -1
throughout, and no byte in its `+0x90` state block changed. When a span ended,
the camera jumped 0.72 m with the head.

The probe logged that state block on every sample across two further triggers.
No byte changed at any point, so the behaviour is not exposed there; it is
selected deeper in the camera stack. The position correction therefore watches
the resulting offset rather than a flag.

**The camera does not use the head's rotation.** The camera basis is always
yaw plus pitch: its right row has `z = 0` in every sample, so the camera never
rolls. The head, by contrast, tilts away from world up by 0–45° in ordinary
animation samples (and more in a fall). Camera yaw also moves independently of
the body: the head can face one way while the camera looks another. Composing
the head world quaternion straight onto the camera would add head-bob, animation
tilt and, if the head carries look yaw, doubled yaw. Only the head's tilt away
from the body should be applied, and only as an optional blend.

**Head axes.** The head bone's local frame is not axis-aligned with the body:
its X axis is up (the head-to-neck direction) and its Y axis is forward. The
head world quaternion therefore includes the skeleton's rest orientation, not
just the current animation. For offsets, read the world axes and use
`head + X*up + Y*forward`; do not feed the raw quaternion into a camera basis.
The logged local-pose quaternion is only the small animation delta on top of
the rest pose.

**Row order.** The view rows are right, forward and up: the right row is the
cross product of the forward and up rows (with a sign convention), the forward
row points where the camera looks, and the up row is the screen's up. The
camera never rolls: the right row's `z` is zero in every sample, so the up row
can be nearly horizontal when the camera looks steeply down. Reading the middle
row as "up" instead of "forward" makes the pitch look wrong; with the correct
order, the logged pitch goes from level to about 80° down in the idle case.

**The camera object and the player copy are identical.** In every sample the
camera object's selected view rows and packed position bytes match
`player+0x180`/`+0x1B0` exactly. The viewport record is a reordered copy:
viewport row 0 is the camera right row, row 1 is the camera up row, row 2 is the
negated camera forward row (`back` in the renderer's convention), and its
position equals the gameplay camera coord to rounding. The two source
candidates still cannot be told apart from these samples alone, but writing
both keeps them consistent and keeps the script helpers and the viewport path
in agreement.

**Consequences for the controls.** The neck-hole case needs the position
correction first. A rotation blend that follows only the head's tilt relative to
the body is a separate experiment; the camera's yaw must stay independent of the
body. The head-space vertical-limit idea is not part of this build.

### 5.7 The first head-follow correction

The implementation (`source/src/follow.rs`) is position-only and starts off.
While **Head follow** is on, every camera-loop tick reads the head position and
the root bone's forward direction, decodes the title's current camera position,
and keeps its own head-relative offset between ticks. The offset starts at the
title's current position when the option is enabled, then lerps to the
configured target, so turning it on does not snap:

```text
down        = angle below the horizon from the camera's forward row
down_factor = clamp((down - 20 deg) / 60 deg, 0, 1)

target = head
       + body_forward_horizontal * head_forward * down_factor
       + world_up * head_up * (1 - 0.5 * down_factor)
```

At level that is `head_up` above the head; at 80° down it is `head_forward`
forward and half `head_up` above, which is close to the healthy offsets the
probe measured. The target is published to `source/src/frame.rs` as a packed
world position; that module replaces the position row of the final rendered
camera frame (see 5.9). The mod keeps its own offset state because the title
recomputes its camera every frame and would otherwise undo a partial lerp.

Defaults are `head_forward=0.18`, `head_up=0.09` and `head_rate=8.0`. The menu's
**Head follow** row toggles `head_follow`; the **Head forward** and **Head up**
rows adjust the offsets and write them to the ini. Rotation is intentionally
untouched in this version.

An earlier build gated the correction on the title's camera being closer to the
head than a pitch-scaled threshold. That version was too conservative: it
flapped between engaged and released while the title changed its own offset, and
the menu offsets did nothing whenever the gate happened to be closed. The
current version always applies while the option is on, which is what makes the
offsets directly adjustable.

### 5.8 The first in-game correction run

The first run that enabled the correction used the earlier `0.2.0` test build
(constant offsets `head_forward=0.16`, `head_up=0.05`). It shows the correction
did engage, even though that build had no engage/release log lines. A later run
used the gated `0.3.0` build and exposed the gate's problems.

After the view was toggled off and on, the head-to-camera offset settled at
exactly **0.168 m** and stayed there from about 17:58:40 to 17:59:49 — over a
minute. That is `sqrt(0.16^2 + 0.05^2) = 0.168`, the old build's correction
target, not a title value. In head space the components moved with the head
(about 0.09–0.10 m up and 0.13–0.14 m forward at 63° down) while the magnitude
stayed fixed. The camera rotation kept changing during the same span
(`camRotX -1.394` to `-0.578`), so the "snapped" feeling is the fixed position
offset, not a rotation clamp.

The few samples that fell back to 0.06–0.08 m are frames where the title put its
own camera position back between the mod's writes; the correction re-engaged on
the next tick. Most samples held 0.168 m, so the mod's own writes were taking
effect in the camera object and the player copy. That was not enough to reach the
screen; 5.9 explains why the rendered camera stayed at the title's offset.

Healthy offsets at the same downward pitch were 0.15–0.21 m, which is why the
fixed 0.168 m target can feel tighter than a normal camera.

The later `0.3.0` run showed why the gated version was not enough. Between
`18:12:45` and `18:12:46` the log alternated `engaged` / `released` several
times in under a second: the title's own offset crossed the threshold, the
correction moved it past the threshold, and the release test stopped it again.
After `18:12:55` the gate stayed closed for the rest of the menu adjustments, so
changing **Head forward** from `0.16` to `0.00` and **Head up** to `-0.20` had
no visible effect. The values were changing in the ini and in memory; the
correction simply was not running. That is the reason the current build applies
the offsets whenever **Head follow** is on, rather than only when the camera has
already collapsed.

Tuning `head_forward` or `head_up` now changes where the corrected camera sits
for the whole first-person session, and the menu rows make that possible without
editing the file.

### 5.9 Why the offsets did not reach the screen

The `0.3.1` run enabled **Head follow** at `18:21:19` with the extreme persisted
offsets (`forward 0.36 m`, `up -0.20 m`) and held it for about 34 seconds. The
probe sampled the head, the camera object/player copy and the viewport copy four
times a second. The two position paths disagreed for the whole span:

| time | camera copy to head | viewport to head | downward pitch |
|---|---:|---:|---:|
| `18:21:20` | 0.373 m | 0.211 m | 80° |
| `18:21:30` | 0.373 m | 0.216 m | 80° |
| `18:21:42` | 0.471 m | 0.212 m | 80° |
| `18:21:47` | 0.490 m | 0.212 m | 80° |

The camera copy followed the mod's published target (roughly
`sqrt(0.36^2 + 0.1^2) = 0.374 m` at full downward pitch); the viewport copy
stayed at the title's own healthy ~0.21 m. The probe read the camera copy on the
same loop tick as the write, so it showed the mod's value, but the title
recomputed both the camera object view and the player copy every frame before
they were copied into the frame that is actually rendered. Those writes were
therefore overwritten before the screen.

The per-frame copy is this build's routine at RVA `0x53AF8B0`. Its first store
copies the packed position row:

```text
RVA 0x53AF8EF:  c5 f8 29 41 30    vmovaps [rcx+0x30], xmm0
```

`rcx` is the destination frame and `xmm0` is the position row. The same routine
writes the frame's FOV at `+0x50`, which is the store the FOV hook already uses,
and the final frame is the object the FOV getter points into (`finalFov - 0x50`).
So the rendered frame is the correct place to apply a position offset, and the
copy routine is the correct time.

The current build hooks that store in `source/src/frame.rs`. While **Head
follow** is on, the camera loop publishes one world position per tick; the hook
replaces `xmm0` with its packed form only when the destination is the final
frame. Every other frame copy is untouched, and the FOV hook still applies to
the same destination. The probe now logs the final frame's position and the
published override, so a run shows directly whether the rendered frame carries
the offset.

### 5.10 The vertical look restriction in vehicles

The next run used `0.3.2` and the frame position now matches the published
override, so the head offsets reach the screen. The same run also shows a
different problem: while sitting in a vehicle the camera stops looking down at a
clean plateau, while on foot it went to about 80°.

Reading the probe's `cam coord` pitch (the euler X from the title's own
`GET_GAMEPLAY_CAM_ROT(2)`; negative is down), the run has these spans:

| time | context (raw FOV) | pitch range |
|---|---|---|
| `18:47:05`–`13` | on foot (54°) | down to +79.8°, up to -38° |
| `18:47:16`–`30` | vehicle 1 (43°) | down to +28.8°, up to -47° |
| `18:47:42`–`51` | vehicle 2 (43°) | down to +28.6°, held for 2 s |
| `18:47:58`–`59` | vehicle 2 (43°) | down to +23.2°, held for 1.2 s |

While the camera was level, or at about 10° down, the probe also caught the head
tilted 20–25° from world up. That tilt is animation, not the limit: the camera
keeps its own yaw and does not follow the head bone.

Two things fit the data. `28.6°` is exactly `0.5 rad`, a round limit. The
`23.2°` plateau is 5.4° less, which could be a vehicle-relative limit on a
vehicle that was pitched up, or a second limit for another seat/state. The
component's `+0x90` state block did not change between on-foot and vehicle
spans (only the transient `+0xA0` did), so the mode is not exposed there. The
vehicle state is selected deeper in the camera/player stack, as with the idle
collapse in 5.6.

**Diagnostic (removed in `0.7.3`).** `0.4.0` added a read-only scan of the
player, ped, camera object and camera component for a float equal to the
current camera pitch (radians or degrees, either sign). A field had to match on
two samples before it was logged; it also logged the mode bytes. The scan and
its log lines were removed once the control settled at the final frame; the
findings below are what it established.

The follow-up run holds each state still, so the limits are clean:

| context | down | up |
|---|---:|---:|
| on foot (raw FOV 54°) | **79.6°**, held | **84.9°**, held |
| vehicle (raw FOV 43°) | **28.6°**, held for 2 s | **45.6–45.8°**, held for 3 s |

`28.6°` is `0.5 rad` and `45.8°` is close to `0.8 rad`; the on-foot pair is
close to `1.4`/`1.5 rad`. So the vehicle limit is probably a pair of pitch
limits in radians, asymmetric, with the on-foot pair in the same units.

The field scan did **not** find a stored pitch angle. Its hits (`player+0x38`,
`player+0x44`, `player+0x1a4`, `player+0xa80`, `camera+0x44`, and others) are
camera basis components: `player+0x38`, for example, is `sin(pitch)` (the
forward row's Z), which only looks like the angle while the pitch sweeps
through it. The mode bytes that were logged (`player/ped +0x131`, component
`+0xAC`/`+0xB0`/`+0xD1`) did not change between on-foot and vehicle spans. The
limit is deeper in the camera/control code and is not a field in these three
objects.

**The chosen control.** Since the clamp is not a field, the camera is made
adjustable at the final frame: the camera's pitch is scaled instead of offset.
With the title's current pitch `p`, a mode's title limit `old` and the wanted
limit `new`:

```text
p' = p * new / old
```

Straight ahead stays straight ahead, the title's plateau maps to the new one,
and the whole range is stretched smoothly. A pure offset was rejected: it tilts
the resting view.

### 5.11 The look-range scale

`0.5.0` implements the scale; `0.6.0` turns the menu's camera screen into
per-context pages with Backspace for Back; `0.6.1` takes the context from the
ped's vehicle component and removes a pitch plateau that could jump the view.

- `source/src/look.rs` picks the context. It reads the seat from the local ped's
  vehicle component (`source/src/vehicle.rs`; the layout is the title build
  1.0.2.1's, as in larp's `vehicle` module), refreshed about every 32 ms. The
  raw FOV (`player+0x1D0`) is the fallback only, for when that read fails: a
  vehicle sits near 43°, on foot near 54°, so the split defaults to 50° and has
  2° of hysteresis. The fallback is clamped to 30–52° so it cannot sit above the
  on-foot view and make every on-foot frame use the vehicle limits. Scaling now
  stays on while a context is known; an unstable FOV only delays a *change* of
  context, so a transient FOV cannot blink the scale off and on.
- `source/src/frame.rs` has `rotate_rows`. A second store hook on the last
  camera row (`RVA 0x53AF_A9B`, `vmovaps [rcx+0x20], xmm0`) calls it after the
  copy has written the rows. The copy routine's invalid-source branch jumps over
  the row stores straight to the FOV store, so the rotation only runs when the
  rows are fresh. `rotate_rows` reads the frame's own pitch, clamps it to the
  title's range for the context, works out `extra = p * (new / old - 1)` and
  rotates the forward and up rows around the right row by that angle. The right
  row, the packed position and the FOV are untouched, so the view, the
  frame-generation camera and the position hook stay consistent. The head-follow
  offset shape uses the same scaled pitch, so the eye does not stay behind the
  stretched view.
  The clamp matters: an earlier build left a frame past the title's range alone.
  With a wanted limit above the title's, that made the view jump back to the raw
  angle when the pitch crossed the plateau, then jump down again on the way out
  (the "switch between two modes" seen in testing). Clamping holds the wanted
  limit instead, so the scale is continuous. `look::scaled_down` clamps the same
  way for the head-follow shape.
- The defaults are the title's own limits, so nothing changes until a value is
  edited. **Camera modes** is a page per context, like `protagonist-swap`'s
  morph screen: a **Mode** row (Left/Right, or Page Up/Down anywhere) switches
  between **On foot** and **Vehicle**, Up/Down chooses a value, Left/Right
  steps it (limits 5°, the fallback 1°), Enter resets it, Backspace goes back,
  and **Reset this mode** restores the page. The page lists are the schema for
  later native-camera values: a radial/lateral over-shoulder offset only adds a
  row and a setting. The lines are `look_foot_down/up`,
  `look_vehicle_down/up` and `look_vehicle_fov` in `first-person.ini`.

Two limits of this approach:

- The title still stops accepting pitch input at its own plateau. The scale
  stretches what it does give, so the mouse/right-stick pitch travel is
  proportional to the new range: a 60° vehicle down limit makes the pitch
  faster than the title's 28.6° one, not a free unbounded look.
- The seat read is the title's own ped component; if a future runtime changes
  that layout, the raw-FOV fallback takes over. The scale is applied to the
  rendered frame, not to the title's gameplay camera, so aiming or firing past
  the title's old plateau still uses the title's direction even when the view
  has been stretched.

### 5.12 Per-view deltas, horizon leniency and shoulder swing

`0.7.0` adds a base-plus-delta model. The main menu keeps the base `fov`,
`head_forward` and `head_up`; each Camera modes page holds additive deltas for
the view: `fov_*_delta`, `head_forward_*_delta` and `head_up_*_delta`. Zero
means "use the base", so there is still one place each value is set and a page
only records its difference. The look limits stay absolute, because the title's
own plateau is different per view. `Reset this mode` clears the page's deltas
and restores its look limits.

- `source/src/fov.rs` adds `settings::fov_delta_for(look::context())` to the base
  multiplier and clamps the result, so each first-person view can have its own
  FOV without duplicating the global `fov`.
- `source/src/follow.rs` uses `head_forward_for` and `head_up_for` for the active
  view. The head offsets only act with **Head follow** on; with it off, the
  title's own camera position is used.

**What the shoulder run showed.** With head follow off, the title's own
first-person camera in a vehicle sat about 0.11 m to one side of the head at
rest (the `head-space` Z component in the probe). The strict head-follow target
had no lateral term, so turning it on removed that native offset. That is the
"head follow prevents it" observation. The same run also showed the title's own
camera jumping to a pose about 0.42 m above the head with 0.1-0.2 m of lateral
movement when the view yaw left the body; that is a title look-around camera,
not the mod's scale.

A constant lateral offset was the wrong control: it shifted the view even when
looking straight ahead. The useful part of the native behaviour is that its
position is kept near the horizon and the strict head anchor only matters when
the view pitches away (where it fixes the neck hole). So `0.7.0` adds
`head_leniency_foot`/`head_leniency_vehicle`:

```text
horizon  = 1 at level, smoothly 0 by about 35 deg away from the horizon
native   = title_camera_position - head_position   (head-relative offset)
wanted   = lerp(head_follow_target, native, leniency * horizon)
```

The blend has to be in head-relative offsets, not world positions: the strict
target is an offset of a few centimetres, so mixing a world position into it
throws the camera by the map coordinates. The first test of this feature did
exactly that, and the error grew with distance from the origin (a camera that
"flew across the map" from a 10% setting). `0.7.1` fixed the blend and drops any
native reading more than 1 m from the head as a transition/third-person copy.

At 0 leniency the target is the strict head anchor, as before. At 1 the camera
is the title's own position at level and hands over to the head anchor as the
view pitches away. The menu exposes it per view as **Horizon leniency**, in 10%
steps, and the effect is smoothed by the existing head-follow rate. This keeps
the native lateral/over-shoulder movement near level while preserving the
downward correction.

**Shoulder swing (`0.7.2`).** Leniency alone only reproduces what the title
does, and in a vehicle that is mostly a vertical raise: the eye's lateral
placement stays on the seat centreline. A real look over the shoulder also
carries the eye sideways around the neck. `head_swing_foot`/`head_swing_vehicle`
add that movement explicitly:

```text
yaw     = signed angle from body forward to view heading (positive = body right)
eye     = swing * (sin(yaw) along body-right + (cos(yaw) - 1) along body-forward)
wanted += eye
```

Both terms are zero at `yaw = 0`, so a centred view stays centred; the first is
the sideways eye movement and the second draws it back toward the neck, the way
the eye rides an arc in front of the neck. It is applied after the leniency
blend, so `100%` leniency cannot cancel it. The body forward comes from the
root bone and the view heading from the camera's forward row, both of which the
tick already reads for the rest of the correction. This is a few
multiplications and one `atan2` per frame: no dolly-cam call, no extra memory
read, and no allocation, so the cost is negligible. It is our own offset rather
than a title value, so it does not need the 1 m native-reading guard.

Limits for now:

- The blend uses the title's whole camera position, not just its lateral part.
  If a title look-around pose is active near level, leniency will show it; use a
  lower percentage if that is not wanted.
- Shoulder swing takes the view heading relative to the root bone's forward. In
  a vehicle that is the vehicle's heading, which is what the seat-fixed eye
  movement needs; on foot a body that is turning with the view naturally
  produces little or no swing.
- On-foot and vehicle are the two pages the game currently exposes well enough
  to test; the page list is just data, so another view can be added when a
  reliable way to identify it is found.

### 5.13 Depth of field

The title's DoF is a GPU post-process with a screen-centre autofocus. Two
temporary probe builds looked for a CPU-side lens/focus field on both the
camera object (`player+0x238`) and the camera-mode object; the four candidate
floats were zero in every sample, including first person, third person and
aiming, and the script-camera DoF parameter object was never present. The
behaviour matches the GPU autofocus: a drawn weapon puts near geometry at the
centre and looks sharp; holstered, the centre falls past the body and near
objects blur. There is no exposed setting, and the native
`SET_CAM_FOCUS_DISTANCE` / `SET_CAM_DOF_PARAMS` calls only apply to script
cameras.

A clean first-person-only switch therefore belongs in larp's GPU layer, which
already lists the DoF programs (`crates/larp-gpu/src/dof.rs`): the first-person
gate can come from `firstperson::selecting`, which sees the title's view mode,
but a clean effect bypass needs the title's `CS_SkipComposite` in the
composite's place (or a lens-constant patch). `LARP_SKIP_PIPELINES` only drops
a pass and leaves its target stale. Given the blur is marginal, this is left as
a future larp feature; the probes and their log lines were removed in `0.7.3`.

## References

- `VI-FirstPerson`, MIT: camera component, requested-mode switching, FOV store and
  final-frame guard, key/ini ideas.
- `first_person_native` plugin, MIT: the original camera-field offsets, RVAs,
  first-person mode, final-FOV getter and FOV scaling.
- `Kerosene` first-person module: the same fields/call site with a robust component
  capture, restore path and vtable check.
- larp's `vehicle` module (GPL-3.0-or-later): the ped component table and vehicle
  seat read used by `source/src/vehicle.rs`.
- larp issue #490: https://github.com/larpcity/larp/issues/490
- larp `FirstPerson` hook data: `crates/larp-game/src/hooks.rs` and
  `crates/larp-hle/src/firstperson.rs`.
