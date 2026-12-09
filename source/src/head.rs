//! Read-only research: where the player's head is, and where the title's camera is.
//!
//! This does not change the view. It reads the head bone's world transform and the camera
//! transform the title keeps for the player, and writes both to the log so the two can be
//! compared while running, falling, rolling and aiming.
//!
//! Facts this leans on (all this build, 1.0.2.1):
//!
//! - The player object is returned by the getter at RVA `0x5073C10`; the active camera object
//!   is its `+0x238`, and its gameplay camera copy is at `+0x180` (matrix rows) and `+0x1B0`
//!   (packed position), with the FOV at `+0x1D0`.
//! - The camera object's view is at `+0x20`, or `+0xD0` when `+0x29C` has bit 1: four rows,
//!   right, forward, up and packed position. The viewport copy uses right, up, back instead.
//! - `PLAYER_PED_ID`'s helper at RVA `0x5172940` writes the player ped reference (two cells);
//!   `0x526E340` resolves that reference to the `CPed` pointer.
//! - A `CPed`'s vtable slot `+0xA8` returns its skeleton object. The skeleton's pose buffer
//!   holds local transforms (`n`), one root, then `n` world/object-space transforms, then the
//!   bone -> slot table. A world transform is 48 bytes: quaternion, position, scale.
//! - `SkeletonBoneIdToIndex` at RVA `0x746E0` maps a bone name's JOAAT hash to its index.
//!
//! Every memory read goes through `crate::mem`, and the only game routines called are the
//! small read-only getters named above.

use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

use crate::mem;

/// The image is this build's; an image pointer outside it is never a game object.
const IMAGE_SIZE: usize = 0x0B06_D000;

const PLAYER_GETTER: usize = 0x507_3C10;
const PLAYER_PED: usize = 0x517_2940;
const ENTITY_RESOLVE: usize = 0x526_E340;
const BONE_INDEX: usize = 0x746_E0;
const WORLD_POS: usize = 0x4FB_4F10;
const WORLD_ROT: usize = 0x512_9280;
const GAMEPLAY_CAM_COORD: usize = 0x5DA_D6B0;
const GAMEPLAY_CAM_FOV: usize = 0x3CE_2080;
const GAMEPLAY_CAM_ROT: usize = 0x3CE_1FF0;
const VIEWPORT_TABLE: usize = 0xA94_BBB0;
const VIEWPORT_INDEX: [usize; 2] = [0xA21_0D10, 0xA21_0D14];
const VIEWPORT_RECORD: usize = 0x730;
const VIEWPORT_CAMERA: usize = 0xC0;

const PLAYER_CAMERA: usize = 0x238;
const PLAYER_CAM_MATRIX: usize = 0x180;
const PLAYER_CAM_FOV: usize = 0x1D0;
const CAMERA_FLAGS: usize = 0x29C;
const CAMERA_VIEW_A: usize = 0x20;
const CAMERA_VIEW_B: usize = 0xD0;

const SKEL_GETTER_SLOT: usize = 0xA8;
const SKEL_BUF: usize = 0x00;
const SKEL_N0: usize = 0x1D0;
const SKEL_COUNT: usize = 0x1D4;
const SKEL_SLOTS: usize = 0x1D8;
const TRANSFORM: usize = 48;

/// Enough lines for a few minutes of fast sampling, without ever filling the disk.
const MAX_LINES: u32 = 4000;
static LINES: AtomicU32 = AtomicU32::new(0);
static SCANNED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// A script entity reference: two 8-byte cells.
#[repr(C)]
#[derive(Clone, Copy)]
struct Ref {
    a: u64,
    b: u64,
}

struct Skel {
    obj: usize,
    buf: usize,
    /// Posed slots (`n`).
    n: i32,
    /// All bones of the rig.
    count: u32,
}

/// The head's world transform, in the title's world units.
#[derive(Clone, Copy)]
struct Bone {
    bone: i32,
    slot: i32,
    pos: [f32; 3],
    quat: [f32; 4],
}

/// The head and body directions the follow correction needs, in the title's world units.
#[derive(Clone, Copy)]
pub(crate) struct Pose {
    pub pos: [f32; 3],
    /// The root bone's forward direction in world space, flattened to the horizon.
    pub forward: [f32; 3],
}

/// One 4x4 camera view: rows right, forward, up, and a packed position row.
#[derive(Clone, Copy)]
struct View {
    at: usize,
    rows: [[f32; 4]; 3],
    packed: [u8; 16],
}

pub fn log(base: usize, why: &str) {
    if LINES.fetch_add(1, Relaxed) >= MAX_LINES {
        return;
    }
    let Some(player) = player(base) else {
        crate::log(&format!("head probe ({why}): no player object"));
        return;
    };
    let Some(ped) = ped(base) else {
        crate::log(&format!(
            "head probe ({why}): player {player:#x}; no player ped"
        ));
        return;
    };
    let Some(skel) = skeleton_of(base, ped) else {
        crate::log(&format!(
            "head probe ({why}): player {player:#x} ped {ped:#x}; no skeleton"
        ));
        return;
    };
    let Some(head) = bone_world(base, &skel, "skel_head") else {
        crate::log(&format!(
            "head probe ({why}): skel {:#x} ({} bones); no head bone",
            skel.obj, skel.count
        ));
        return;
    };
    let (camera, view) = camera(base, player);
    let (coord, rot, fov) = camera_pose(base, view.is_some());
    if !SCANNED.swap(true, Relaxed) {
        scan(base, player, camera, ped);
    }
    let mut player_matrix = [0u8; 0x40];
    let matrix_ok = mem::bytes(player + PLAYER_CAM_MATRIX, &mut player_matrix);

    let pos = head.pos;
    let (cx, cy, cz) = (coord[0], coord[1], coord[2]);
    let d = ((pos[0] - cx).powi(2) + (pos[1] - cy).powi(2) + (pos[2] - cz).powi(2)).sqrt();
    crate::log(&format!(
        "head probe ({why}): player {player:#x} ped {ped:#x} skel {:#x} ({} bones, {} posed) bone {} slot {}",
        skel.obj, skel.count, skel.n, head.bone, head.slot
    ));
    crate::log(&format!(
        "head probe: head pos ({:.3}, {:.3}, {:.3}) quat ({:.3}, {:.3}, {:.3}, {:.3})",
        pos[0], pos[1], pos[2], head.quat[0], head.quat[1], head.quat[2], head.quat[3]
    ));
    let local_at = skel.buf + head.slot as usize * TRANSFORM;
    let mut local = [0u8; TRANSFORM];
    if mem::bytes(local_at, &mut local) {
        let f = |i: usize| {
            f32::from_le_bytes([
                local[i * 4],
                local[i * 4 + 1],
                local[i * 4 + 2],
                local[i * 4 + 3],
            ])
        };
        crate::log(&format!(
            "head probe: head local pose pos ({:.3}, {:.3}, {:.3}) quat ({:.3}, {:.3}, {:.3}, {:.3})",
            f(4),
            f(5),
            f(6),
            f(0),
            f(1),
            f(2),
            f(3)
        ));
    }
    if let Some(root) = bone_world(base, &skel, "skel_root") {
        crate::log(&format!(
            "head probe: root pos ({:.3}, {:.3}, {:.3}) quat ({:.3}, {:.3}, {:.3}, {:.3}) (head relative to this)",
            root.pos[0], root.pos[1], root.pos[2], root.quat[0], root.quat[1], root.quat[2], root.quat[3]
        ));
    }
    if let Some(neck) = bone_world(base, &skel, "skel_neck1") {
        let hn = distance(pos, neck.pos);
        crate::log(&format!(
            "head probe: neck1 pos ({:.3}, {:.3}, {:.3}) quat ({:.3}, {:.3}, {:.3}, {:.3}); head->neck1 {hn:.3}",
            neck.pos[0], neck.pos[1], neck.pos[2],
            neck.quat[0], neck.quat[1], neck.quat[2], neck.quat[3]
        ));
    }
    let delta = [coord[0] - pos[0], coord[1] - pos[1], coord[2] - pos[2]];
    let local = qrot(qconj(head.quat), delta);
    crate::log(&format!(
        "head probe: cam coord ({cx:.3}, {cy:.3}, {cz:.3}) rot ({:.3}, {:.3}, {:.3}) fov {fov:.2}; head->cam {d:.3}; head-space ({:.3}, {:.3}, {:.3})",
        rot[0], rot[1], rot[2],
        local[0], local[1], local[2]
    ));
    match view {
        Some(view) => {
            let r = view.rows;
            let vtable = mem::u64(camera).map(|v| v as usize).unwrap_or(0);
            crate::log(&format!(
                "head probe: camera {camera:#x} vtable {vtable:#x} view {:#x}; right ({:.3}, {:.3}, {:.3}) forward ({:.3}, {:.3}, {:.3}) up ({:.3}, {:.3}, {:.3})",
                view.at,
                r[0][0], r[0][1], r[0][2],
                r[1][0], r[1][1], r[1][2],
                r[2][0], r[2][1], r[2][2],
            ));
            crate::log(&format!(
                "head probe: camera packed pos {}",
                hex(&view.packed)
            ));
        }
        None => crate::log(&format!(
            "head probe: camera object {camera:#x} not readable"
        )),
    }
    if matrix_ok {
        let row = |i: usize| {
            f32::from_le_bytes([
                player_matrix[i * 4],
                player_matrix[i * 4 + 1],
                player_matrix[i * 4 + 2],
                player_matrix[i * 4 + 3],
            ])
        };
        crate::log(&format!(
            "head probe: player cam rows right ({:.3}, {:.3}, {:.3}) forward ({:.3}, {:.3}, {:.3}) up ({:.3}, {:.3}, {:.3})",
            row(0), row(1), row(2), row(4), row(5), row(6), row(8), row(9), row(10)
        ));
        crate::log(&format!(
            "head probe: player cam packed pos {}",
            hex(&player_matrix[0x30..0x40])
        ));
    }
    if let Some(fov) = mem::u32(player + PLAYER_CAM_FOV) {
        crate::log(&format!(
            "head probe: player camera fov field {:.3}",
            f32::from_bits(fov)
        ));
    }
    viewport(base);
    final_frame_probe();
    component_flags();
    let component = crate::camera::component();
    crate::scan::state(player, ped, component);
    crate::scan::pitch_fields(player, ped, camera, component, rot[0]);
}

/// The final rendered camera frame's packed position and forward row: the values the hooks
/// replace. Logging them next to the published target shows whether the render path is the one the
/// mod writes, and what angle the look range has produced.
fn final_frame_probe() {
    let at = crate::fov::final_frame();
    if at == 0 {
        return;
    }
    let mut raw = [0u8; 0x40];
    if !mem::bytes(at, &mut raw) {
        crate::log("head probe: final frame unreadable");
        return;
    }
    let f = |i: usize| f32::from_le_bytes([raw[i], raw[i + 1], raw[i + 2], raw[i + 3]]);
    let forward = [f(0x10), f(0x14), f(0x18)];
    let down = ((-forward[2] as f64).clamp(-1.0, 1.0)).asin().to_degrees();
    let mut packed = [0u8; 16];
    packed.copy_from_slice(&raw[0x30..0x40]);
    let pos = decode_position(&packed);
    let shown = pos.map_or_else(
        || "<bad>".to_string(),
        |p| format!("({:.3}, {:.3}, {:.3})", p[0], p[1], p[2]),
    );
    let look = match crate::look::context() {
        Some(true) => "vehicle",
        Some(false) => "on foot",
        None => "off",
    };
    match crate::frame::target() {
        Some(t) => crate::log(&format!(
            "head probe: final frame pos {shown} packed {}; override ({:.3}, {:.3}, {:.3}); forward ({:.3}, {:.3}, {:.3}) down {down:.1}; look {look}",
            hex(&raw[0x30..0x40]),
            t[0],
            t[1],
            t[2],
            forward[0],
            forward[1],
            forward[2]
        )),
        None => crate::log(&format!(
            "head probe: final frame pos {shown} packed {}; override off; forward ({:.3}, {:.3}, {:.3}) down {down:.1}; look {look}",
            hex(&raw[0x30..0x40]),
            forward[0],
            forward[1],
            forward[2]
        )),
    }
}

/// The camera component's state bytes, once per sample. Comparing them across a frozen span shows
/// which flag or counter changes when the title stops updating the view.
fn component_flags() {
    let obj = crate::camera::component();
    if obj == 0 {
        return;
    }
    let mut raw = [0u8; 0x60];
    if !mem::bytes(obj + 0x90, &mut raw) {
        return;
    }
    let field = |offset: usize| {
        mem::u32(obj + offset)
            .map(|v| (v as i32).to_string())
            .unwrap_or_else(|| "?".to_string())
    };
    crate::log(&format!(
        "head probe: component {obj:#x} mode {} prev {} override {} request {} | +0x90: {}",
        field(0x98),
        field(0x9C),
        field(0xA4),
        field(0xA8),
        hex(&raw)
    ));
}

/// Reads the head position plus the head-up and body-forward directions. Read-only; the follow
/// correction uses this every frame while it is on.
pub(crate) fn pose(base: usize) -> Option<Pose> {
    player(base)?;
    let ped = ped(base)?;
    let skel = skeleton_of(base, ped)?;
    let head = bone_world(base, &skel, "skel_head")?;
    let root = bone_world(base, &skel, "skel_root")?;
    let root_forward = qrot(root.quat, [0.0, 1.0, 0.0]);
    let forward = normalize([root_forward[0], root_forward[1], 0.0])?;
    Some(Pose {
        pos: head.pos,
        forward,
    })
}

/// The title's current gameplay-camera position, decoded from the packed copy the script helpers
/// read.
pub(crate) fn camera_position(_base: usize, player: usize) -> Option<[f32; 3]> {
    let mut raw = [0u8; 16];
    if !mem::bytes(player + PLAYER_CAM_MATRIX + 0x30, &mut raw) {
        return None;
    }
    decode_position(&raw)
}

/// The title's own camera FOV (the raw angle before the mod widens it), in degrees.
pub(crate) fn camera_fov(player: usize) -> Option<f32> {
    mem::u32(player + PLAYER_CAM_FOV).map(|v| f32::from_bits(v))
}

/// The title camera's heading and downward pitch, from one read of its view.
pub(crate) struct CameraAxes {
    /// Forward flattened to the horizon and normalized; `None` when the view is near straight up
    /// or down and the heading is not meaningful.
    pub heading: Option<[f32; 3]>,
    /// Downward pitch in radians (0 level, `pi/2` straight down).
    pub down: f32,
}

/// How far below the horizon the title's camera looks, plus its flat heading. Both come from the
/// same view row so the per-tick follow does not read the camera twice.
pub(crate) fn camera_axes(base: usize, player: usize) -> Option<CameraAxes> {
    let (_, view) = camera(base, player);
    let forward = view?.rows[1];
    let down = (-(forward[2] as f64)).clamp(-1.0, 1.0).asin() as f32;
    let horizontal = (forward[0] as f64).hypot(forward[1] as f64) as f32;
    let heading =
        (horizontal > 0.1).then(|| [forward[0] / horizontal, forward[1] / horizontal, 0.0]);
    Some(CameraAxes { heading, down })
}

/// The camera matrix the post-processing/frame-generation path reads, for comparison with the
/// camera object and the player copy. It is a copy, not the transform the mod would edit.
fn viewport(base: usize) {
    let mut seen = [usize::MAX; 2];
    for (n, index_at) in VIEWPORT_INDEX.iter().enumerate() {
        let Some(index) = mem::u32(base + index_at) else {
            continue;
        };
        let index = index as usize;
        if index > 0x100 || seen[..n].contains(&index) {
            continue;
        }
        seen[n] = index;
        let at = base + VIEWPORT_TABLE + index * VIEWPORT_RECORD + VIEWPORT_CAMERA;
        let mut raw = [0u8; 0x40];
        if !mem::bytes(at, &mut raw) {
            continue;
        }
        let row = |i: usize| {
            f32::from_le_bytes([raw[i * 4], raw[i * 4 + 1], raw[i * 4 + 2], raw[i * 4 + 3]])
        };
        crate::log(&format!(
            "head probe: viewport {n} record {index} right ({:.3}, {:.3}, {:.3}) up ({:.3}, {:.3}, {:.3}) back ({:.3}, {:.3}, {:.3}) pos ({:.3}, {:.3}, {:.3})",
            row(0), row(1), row(2),
            row(4), row(5), row(6),
            row(8), row(9), row(10),
            row(12), row(13), row(14)
        ));
    }
}

/// The player object, via the title's no-argument accessor.
pub(crate) fn player(base: usize) -> Option<usize> {
    let at = base + PLAYER_GETTER;
    let mut head = [0u8; 8];
    if !mem::bytes(at, &mut head) || head[..3] != [0x48, 0x8B, 0x05] {
        return None;
    }
    // SAFETY: the bytes are the getter's own `mov rax, [rip+disp32]; ret`, checked above.
    let get: unsafe extern "system" fn() -> usize = unsafe { std::mem::transmute(at) };
    readable(base, unsafe { get() })
}

/// The `CPed` pointer, via the helper behind `PLAYER_PED_ID` and the entity resolver.
fn ped(base: usize) -> Option<usize> {
    let at = base + PLAYER_PED;
    let mut head = [0u8; 8];
    if !mem::bytes(at, &mut head) || head[..5] != [0xC5, 0xF8, 0x57, 0xC0, 0x48] {
        return None;
    }
    // SAFETY: the helper's own prologue, checked above; it writes two reference cells.
    let get: unsafe extern "system" fn(*mut Ref) = unsafe { std::mem::transmute(at) };
    let mut r = Ref { a: 0, b: 0 };
    unsafe { get(&mut r) };
    if r.a == 0 && r.b == 0 {
        return None;
    }
    let resolve_at = base + ENTITY_RESOLVE;
    if !mem::bytes(resolve_at, &mut head) || head[..6] != [0x56, 0x48, 0x83, 0xEC, 0x20, 0xE8] {
        return None;
    }
    // SAFETY: the resolver's own prologue, checked above; the reference came from the title.
    let resolve: unsafe extern "system" fn(*const Ref) -> usize =
        unsafe { std::mem::transmute(resolve_at) };
    readable(base, unsafe { resolve(&r) })
}

/// The ped's skeleton object, through its vtable getter.
fn skeleton_of(base: usize, ped: usize) -> Option<Skel> {
    let vtable = mem::u64(ped)? as usize;
    if !in_image(base, vtable) {
        return None;
    }
    let getter = mem::u64(vtable + SKEL_GETTER_SLOT)? as usize;
    if !in_image(base, getter) {
        return None;
    }
    // SAFETY: the slot is inside the image and the ped came from the title's reference.
    let get: unsafe extern "system" fn(usize) -> usize = unsafe { std::mem::transmute(getter) };
    let obj = unsafe { get(ped) };
    let buf = mem::u64(obj + SKEL_BUF)? as usize;
    let n = mem::u32(obj + SKEL_SLOTS)? as i32;
    let n0 = mem::u32(obj + SKEL_N0)?;
    let count = mem::u32(obj + SKEL_COUNT)?;
    if readable(base, obj).is_none()
        || buf < 0x1_0000
        || !(1..=2048).contains(&n)
        || count == 0
        || count > 4096
        || n0 > count
    {
        return None;
    }
    Some(Skel { obj, buf, n, count })
}

fn bone_world(base: usize, skel: &Skel, name: &str) -> Option<Bone> {
    let at = base + BONE_INDEX;
    let mut sig = [0u8; 8];
    if !mem::bytes(at, &mut sig) || sig[..7] != [0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41] {
        return None;
    }
    // SAFETY: the bone lookup's own prologue, checked above.
    let index: unsafe extern "system" fn(usize, u32, *mut i32) -> u8 =
        unsafe { std::mem::transmute(at) };
    let mut bone = -1i32;
    if unsafe { index(skel.obj, joaat(name), &mut bone) } == 0
        || bone < 0
        || bone as u32 >= skel.count
    {
        return None;
    }
    let slot_at = skel.buf + (2 * skel.n as usize + 1) * TRANSFORM + bone as usize * 2;
    let slot = mem::u16(slot_at)? as i16 as i32;
    if slot < 0 || slot >= skel.n {
        return None;
    }
    let pos_at = base + WORLD_POS;
    let rot_at = base + WORLD_ROT;
    let mut pos_sig = [0u8; 16];
    let mut rot_sig = [0u8; 16];
    if !mem::bytes(pos_at, &mut pos_sig)
        || pos_sig
            != [
                0x56, 0x57, 0x48, 0x83, 0xEC, 0x68, 0xC5, 0xF8, 0x29, 0x74, 0x24, 0x50, 0x41, 0x83,
                0xF8, 0xFF,
            ]
        || !mem::bytes(rot_at, &mut rot_sig)
        || rot_sig
            != [
                0x56, 0x57, 0x48, 0x81, 0xEC, 0x98, 0, 0, 0, 0xC5, 0x78, 0x29, 0x8C, 0x24, 0x80, 0,
            ]
    {
        return None;
    }
    // SAFETY: the two world-transform routines' own prologues, checked above; the skeleton object
    // and bone index came from the title's own lookup.
    let world_pos: unsafe extern "system" fn(usize, *mut [f32; 4], i32) =
        unsafe { std::mem::transmute(pos_at) };
    let world_rot: unsafe extern "system" fn(usize, *mut [f32; 4], i32) =
        unsafe { std::mem::transmute(rot_at) };
    let mut pos = [0.0f32; 4];
    let mut quat = [0.0f32; 4];
    unsafe {
        world_pos(skel.obj, &mut pos, bone);
        world_rot(skel.obj, &mut quat, bone);
    }
    if !pos.iter().all(|v| v.is_finite()) || !quat.iter().all(|v| v.is_finite()) {
        return None;
    }
    Some(Bone {
        bone,
        slot,
        pos: [pos[0], pos[1], pos[2]],
        quat,
    })
}

fn camera(base: usize, player: usize) -> (usize, Option<View>) {
    let Some(camera) = mem::u64(player + PLAYER_CAMERA).map(|p| p as usize) else {
        return (0, None);
    };
    if readable(base, camera).is_none() {
        return (camera, None);
    }
    let Some(flags) = mem::u32(camera + CAMERA_FLAGS) else {
        return (camera, None);
    };
    let at = camera
        + if flags & 2 != 0 {
            CAMERA_VIEW_B
        } else {
            CAMERA_VIEW_A
        };
    let mut raw = [0u8; 0x40];
    if !mem::bytes(at, &mut raw) {
        return (camera, None);
    }
    let mut rows = [[0.0f32; 4]; 3];
    for (row, values) in rows.iter_mut().enumerate() {
        for (lane, value) in values.iter_mut().enumerate() {
            let i = row * 16 + lane * 4;
            *value = f32::from_le_bytes([raw[i], raw[i + 1], raw[i + 2], raw[i + 3]]);
        }
    }
    let mut packed = [0u8; 16];
    packed.copy_from_slice(&raw[0x30..0x40]);
    (camera, Some(View { at, rows, packed }))
}

/// The game's own `GET_GAMEPLAY_CAM_COORD`, `GET_GAMEPLAY_CAM_ROT(2)` and
/// `GET_GAMEPLAY_CAM_FOV` helpers, called with their plain signatures.
fn camera_pose(base: usize, camera_ok: bool) -> ([f32; 4], [f32; 4], f32) {
    let mut coord = [0.0f32; 4];
    let mut rot = [0.0f32; 4];
    let mut fov = 0.0f32;
    let coord_at = base + GAMEPLAY_CAM_COORD;
    let rot_at = base + GAMEPLAY_CAM_ROT;
    let fov_at = base + GAMEPLAY_CAM_FOV;
    let mut sig = [0u8; 8];
    if mem::bytes(coord_at, &mut sig) && sig[..3] == [0x56, 0x48, 0x83] {
        // SAFETY: the coord helper's own prologue, checked above; it writes a four-lane vector.
        let get: unsafe extern "system" fn(*mut [f32; 4]) =
            unsafe { std::mem::transmute(coord_at) };
        unsafe { get(&mut coord) };
    }
    if mem::bytes(fov_at, &mut sig) && sig[..3] == [0x48, 0x83, 0xEC] {
        // SAFETY: the FOV helper's own prologue, checked above; it returns a float.
        let get: unsafe extern "system" fn() -> f32 = unsafe { std::mem::transmute(fov_at) };
        fov = unsafe { get() };
    }
    if mem::bytes(rot_at, &mut sig) && sig[..3] == [0x56, 0x57, 0x48] && camera_ok {
        // SAFETY: the rotation helper's own prologue, checked above; it writes a four-lane vector.
        let get: unsafe extern "system" fn(*mut [f32; 4], i32) =
            unsafe { std::mem::transmute(rot_at) };
        unsafe { get(&mut rot, 2) };
    }
    (coord, rot, fov)
}

fn in_image(base: usize, p: usize) -> bool {
    p >= base && p < base + IMAGE_SIZE
}

fn readable(_base: usize, p: usize) -> Option<usize> {
    if p < 0x1_0000 {
        return None;
    }
    let mut b = [0u8; 8];
    mem::bytes(p, &mut b).then_some(p)
}

/// Once per session: where (if anywhere) the player and camera objects hold the ped pointer.
/// This is only a hint for later work; nothing depends on it yet.
fn scan(base: usize, player: usize, camera: usize, ped: usize) {
    let ped = ped as u64;
    let player_ptr = player as u64;
    for (what, at, len) in [
        ("player", player, 0x2000usize),
        ("camera", camera, 0x2A0usize),
    ] {
        if at < 0x1_0000 {
            continue;
        }
        for offset in (0..len).step_by(8) {
            let Some(value) = mem::u64(at + offset) else {
                continue;
            };
            if value == ped {
                crate::log(&format!(
                    "head probe scan: ped pointer at {what}+{offset:#x}"
                ));
            }
            if value == player_ptr && what != "player" {
                crate::log(&format!(
                    "head probe scan: player pointer at {what}+{offset:#x}"
                ));
            }
        }
    }
    let _ = base;
}

fn normalize(v: [f32; 3]) -> Option<[f32; 3]> {
    let length = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    (length > 1e-6 && length.is_finite()).then(|| [v[0] / length, v[1] / length, v[2] / length])
}

/// The packed position row: three `f32` remainders, then the X and Y cell indices as two `i16`.
/// The title computes `(x + cell_x * 32, y + cell_y * 32, z)`. A cell is the truncated quotient,
/// so the remainder can be either sign.
fn decode_position(raw: &[u8; 16]) -> Option<[f32; 3]> {
    let float =
        |i: usize| f32::from_le_bytes([raw[i * 4], raw[i * 4 + 1], raw[i * 4 + 2], raw[i * 4 + 3]]);
    let cell = |i: usize| i16::from_le_bytes([raw[i], raw[i + 1]]) as f32;
    let pos = [
        float(0) + cell(12) * 32.0,
        float(1) + cell(14) * 32.0,
        float(2),
    ];
    pos.iter().all(|v| v.is_finite()).then_some(pos)
}

pub(crate) fn encode_position(pos: [f32; 3]) -> Option<[u8; 16]> {
    if !pos.iter().all(|v| v.is_finite()) {
        return None;
    }
    let cell_x = (pos[0] / 32.0) as i32;
    let cell_y = (pos[1] / 32.0) as i32;
    let cell_x = i16::try_from(cell_x).ok()?;
    let cell_y = i16::try_from(cell_y).ok()?;
    let mut raw = [0u8; 16];
    let remainder = [
        pos[0] - f32::from(cell_x) * 32.0,
        pos[1] - f32::from(cell_y) * 32.0,
        pos[2],
    ];
    for (i, value) in remainder.iter().enumerate() {
        raw[i * 4..i * 4 + 4].copy_from_slice(&value.to_le_bytes());
    }
    raw[12..14].copy_from_slice(&cell_x.to_le_bytes());
    raw[14..16].copy_from_slice(&cell_y.to_le_bytes());
    Some(raw)
}

fn distance(a: [f32; 3], b: [f32; 3]) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

fn qconj(q: [f32; 4]) -> [f32; 4] {
    [-q[0], -q[1], -q[2], q[3]]
}

/// Rotates `v` by quaternion `q` (x, y, z, w).
fn qrot(q: [f32; 4], v: [f32; 3]) -> [f32; 3] {
    let (x, y, z, w) = (q[0], q[1], q[2], q[3]);
    let (vx, vy, vz) = (v[0], v[1], v[2]);
    let tx = 2.0 * (y * vz - z * vy);
    let ty = 2.0 * (z * vx - x * vz);
    let tz = 2.0 * (x * vy - y * vx);
    [
        vx + w * tx + y * tz - z * ty,
        vy + w * ty + z * tx - x * tz,
        vz + w * tz + x * ty - y * tx,
    ]
}

fn hex(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|b| format!("{b:02X}"))
        .collect::<Vec<_>>()
        .join(" ")
}

/// The standard JOAAT hash the title's bone lookup takes (lower-case names).
fn joaat(name: &str) -> u32 {
    let mut h = 0u32;
    for b in name.bytes() {
        h = h.wrapping_add(u32::from(b.to_ascii_lowercase()));
        h = h.wrapping_add(h << 10);
        h ^= h >> 6;
    }
    h = h.wrapping_add(h << 3);
    h ^= h >> 11;
    h = h.wrapping_add(h << 15);
    h
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn joaat_is_the_usual_one() {
        assert_eq!(joaat("skel_head"), 0x34c5_3e77);
    }

    #[test]
    fn packed_position_matches_a_logged_sample() {
        // From the in-game log: cells (-34, 22), remainders (-2.385, 13.389, 5.465).
        let raw = [
            0x93, 0xA7, 0x18, 0xC0, 0x3C, 0x39, 0x56, 0x41, 0xC3, 0xDE, 0xAE, 0x40, 0xDE, 0xFF,
            0x16, 0x00,
        ];
        let pos = decode_position(&raw).unwrap();
        assert!((pos[0] + 1090.385).abs() < 0.001);
        assert!((pos[1] - 717.389).abs() < 0.001);
        assert!((pos[2] - 5.465).abs() < 0.001);

        let again = decode_position(&encode_position(pos).unwrap()).unwrap();
        for lane in 0..3 {
            assert!((again[lane] - pos[lane]).abs() < 0.001);
        }
    }

    #[test]
    fn packed_position_keeps_negative_cells() {
        let pos = [-1090.385, 717.389, 5.465];
        let raw = encode_position(pos).unwrap();
        assert_eq!(i16::from_le_bytes([raw[12], raw[13]]), -34);
        assert_eq!(i16::from_le_bytes([raw[14], raw[15]]), 22);
    }
}
