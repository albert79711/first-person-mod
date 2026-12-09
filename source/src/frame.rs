//! The rendered camera frame's position and look range.
//!
//! The title builds its camera view every tick and then copies it into the final camera frame: the
//! object whose vertical FOV lives at `+0x50` (see `fov`). The copy is this build's short routine
//! at RVA `0x53AF8B0`; its first store is
//!
//! ```text
//! RVA 0x53AF8EF:  c5 f8 29 41 30    vmovaps [rcx+0x30], xmm0
//! ```
//!
//! where `rcx` is the destination frame and `xmm0` holds the packed position row. Writing the
//! camera object view or the player copy is not enough: the title recomputes both every tick
//! before it copies them into the frame that is actually rendered, so an outside write is
//! overwritten before it can reach the screen.
//!
//! The position hook changes `xmm0` at that store, but only for the final frame object and only
//! while a position is published. The camera loop publishes one packed position per tick while
//! **Head follow** is on. Every other frame copy passes through untouched.
//!
//! A second hook sits on the last row store, `RVA 0x53AF_A9B` (`vmovaps [rcx+0x20], xmm0`). The
//! copy routine's invalid-source branch jumps over the row writes straight to the FOV store, so
//! this hook runs only when the rows were freshly written. It rotates the forward and up rows for
//! the per-context look range (`look`), then jumps back. The right row, packed position and FOV
//! are left alone.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};

use crate::head;
use crate::hook;
use crate::look;
use crate::mem;

/// `vmovaps [rcx+0x30], xmm0` - the final frame's packed position store.
const POSITION_STORE: usize = 0x53AF_8EF;
const POSITION_BYTES: [u8; 5] = [0xC5, 0xF8, 0x29, 0x41, 0x30];

/// `vmovaps [rcx+0x20], xmm0` - the last camera row the copy writes. The routine's invalid-source
/// branch jumps over this to the FOV store, so the look rotation only runs when the rows are fresh.
const ROWS_STORE: usize = 0x53AF_A9B;
const ROWS_BYTES: [u8; 5] = [0xC5, 0xF8, 0x29, 0x41, 0x20];

/// A world position to put in the final frame, published by the camera loop.
static ACTIVE: AtomicBool = AtomicBool::new(false);
static POS_X: AtomicU32 = AtomicU32::new(0);
static POS_Y: AtomicU32 = AtomicU32::new(0);
static POS_Z: AtomicU32 = AtomicU32::new(0);

/// Publishes the world position the rendered frame should use. `None` returns it to the title.
pub fn publish(pos: Option<[f32; 3]>) {
    match pos {
        Some(pos) => {
            POS_X.store(pos[0].to_bits(), Relaxed);
            POS_Y.store(pos[1].to_bits(), Relaxed);
            POS_Z.store(pos[2].to_bits(), Relaxed);
            ACTIVE.store(true, Relaxed);
        }
        None => ACTIVE.store(false, Relaxed),
    }
}

/// The published position, for the probe. `None` while the title's own position is used.
pub fn target() -> Option<[f32; 3]> {
    if !ACTIVE.load(Relaxed) {
        return None;
    }
    Some([
        f32::from_bits(POS_X.load(Relaxed)),
        f32::from_bits(POS_Y.load(Relaxed)),
        f32::from_bits(POS_Z.load(Relaxed)),
    ])
}

/// Places the final-frame hooks: the packed position store, and the last camera-row store for the
/// look range. The FOV hook must be installed first, because its final frame address is what the
/// position filter compares against.
pub fn install(base: usize) -> Result<String, String> {
    let final_frame = crate::fov::final_frame();
    if final_frame == 0 {
        return Err("the final frame is not known yet; the frame hooks are off".into());
    }
    let position = base + POSITION_STORE;
    let mut store = [0u8; 5];
    if !mem::bytes(position, &mut store) || store != POSITION_BYTES {
        return Err(format!(
            "the frame position store at {position:#x} is not this build's; position override off"
        ));
    }
    let rows = base + ROWS_STORE;
    if !mem::bytes(rows, &mut store) || store != ROWS_BYTES {
        return Err(format!(
            "the frame row store at {rows:#x} is not this build's; look range off"
        ));
    }
    let position_thunk = hook::place(position, &position_thunk_code(position))?;
    let rows_thunk = hook::place(rows, &rows_thunk_code(rows))?;
    let mut position_jump = vec![0xE9];
    position_jump.extend(hook::rel32(position + 5, position_thunk)?);
    let mut rows_jump = vec![0xE9];
    rows_jump.extend(hook::rel32(rows + 5, rows_thunk)?);
    hook::write_live(&[
        hook::Patch {
            at: position,
            expected: POSITION_BYTES.to_vec(),
            new: position_jump,
            what: "final-frame position store",
        },
        hook::Patch {
            at: rows,
            expected: ROWS_BYTES.to_vec(),
            new: rows_jump,
            what: "final-frame row store",
        },
    ])?;
    Ok(format!(
        "frame hooks at {position:#x} and {rows:#x} (final frame {final_frame:#x}); the head offsets and look range use them"
    ))
}

/// The position thunk: save, call [`filter`] with the destination frame in `rcx` and a pointer to
/// the saved `xmm0` in `rdx`, reload `xmm0`, run the original store, jump back.
fn position_thunk_code(site: usize) -> Vec<u8> {
    let mut c = Vec::with_capacity(160);
    c.extend([
        0x9C, 0x50, 0x51, 0x52, 0x41, 0x50, 0x41, 0x51, 0x41, 0x52, 0x41, 0x53,
    ]); // pushfq; push rax rcx rdx r8 r9 r10 r11
    c.extend([0x55, 0x48, 0x89, 0xE5]); // push rbp; mov rbp, rsp
    c.extend([0x48, 0x83, 0xE4, 0xF0]); // and rsp, -16
    c.extend([0x48, 0x83, 0xEC, 0x60]); // sub rsp, 0x60: xmm1-5, then the position bytes
    for x in 0..5u8 {
        // xmm1..xmm5, [rsp+0x10*x]: ModRM = mod 01, reg = 1..5, rm = 100 (SIB).
        let reg = 0x44 | ((x + 1) << 3);
        c.extend([0xC5, 0xF8, 0x11, reg, 0x24, 0x10 * x]); // vmovups [rsp+..], xmmN
    }
    c.extend([0xC5, 0xF8, 0x11, 0x44, 0x24, 0x50]); // vmovups [rsp+0x50], xmm0
    c.extend([0x48, 0x8D, 0x54, 0x24, 0x50]); // lea rdx, [rsp+0x50]: the position bytes
    c.extend([0x48, 0xB8]);
    c.extend((filter as *const () as usize as u64).to_le_bytes()); // mov rax, filter
    c.extend([0xFF, 0xD0]); // call rax
    for x in 0..5u8 {
        // Restore xmm1..xmm5, which the call is allowed to clobber.
        let reg = 0x44 | ((x + 1) << 3);
        c.extend([0xC5, 0xF8, 0x10, reg, 0x24, 0x10 * x]); // vmovups xmmN, [rsp+..]
    }
    c.extend([0xC5, 0xF8, 0x10, 0x44, 0x24, 0x50]); // vmovups xmm0, [rsp+0x50]
    c.extend([0x48, 0x89, 0xEC, 0x5D]); // mov rsp, rbp; pop rbp
    c.extend([
        0x41, 0x5B, 0x41, 0x5A, 0x41, 0x59, 0x41, 0x58, 0x5A, 0x59, 0x58,
    ]); // pop r11 r10 r9 r8 rdx rcx rax
    c.extend([0x9D]); // popfq
    c.extend(POSITION_BYTES); // the original vmovaps [rcx+0x30], xmm0
    c.extend([0xFF, 0x25, 0, 0, 0, 0]); // jmp [rip+0]
    c.extend(((site + 5) as u64).to_le_bytes());
    c
}

/// The row thunk: save, run the original row store, call [`rotate_rows`] with `rcx` (the
/// destination frame) and restore everything. The row store precedes this, so the rotation sees
/// the fresh forward and up rows.
fn rows_thunk_code(site: usize) -> Vec<u8> {
    let mut c = Vec::with_capacity(160);
    c.extend([
        0x9C, 0x50, 0x51, 0x52, 0x41, 0x50, 0x41, 0x51, 0x41, 0x52, 0x41, 0x53,
    ]); // pushfq; push rax rcx rdx r8 r9 r10 r11
    c.extend([0x55, 0x48, 0x89, 0xE5]); // push rbp; mov rbp, rsp
    c.extend([0x48, 0x83, 0xE4, 0xF0]); // and rsp, -16
    c.extend([0x48, 0x83, 0xEC, 0x70]); // sub rsp, 0x70: xmm0-5
    for x in 0..6u8 {
        // xmm0..xmm5, [rsp+0x10*x].
        let reg = 0x44 | (x << 3);
        c.extend([0xC5, 0xF8, 0x11, reg, 0x24, 0x10 * x]); // vmovups [rsp+..], xmmN
    }
    c.extend(ROWS_BYTES); // the original vmovaps [rcx+0x20], xmm0
    c.extend([0x48, 0xB8]);
    c.extend((rotate_rows as *const () as usize as u64).to_le_bytes()); // mov rax, rotate_rows
    c.extend([0xFF, 0xD0]); // call rax
    for x in 0..6u8 {
        let reg = 0x44 | (x << 3);
        c.extend([0xC5, 0xF8, 0x10, reg, 0x24, 0x10 * x]); // vmovups xmmN, [rsp..]
    }
    c.extend([0x48, 0x89, 0xEC, 0x5D]); // mov rsp, rbp; pop rbp
    c.extend([
        0x41, 0x5B, 0x41, 0x5A, 0x41, 0x59, 0x41, 0x58, 0x5A, 0x59, 0x58,
    ]); // pop r11 r10 r9 r8 rdx rcx rax
    c.extend([0x9D]); // popfq
    c.extend([0xFF, 0x25, 0, 0, 0, 0]); // jmp [rip+0]
    c.extend(((site + 5) as u64).to_le_bytes());
    c
}

/// Called on the frame-copying thread. Rewrites the position bytes only when the destination is
/// the final rendered frame and the camera loop has published a position.
extern "C" fn filter(dst: usize, bytes: *mut u8) {
    if !ACTIVE.load(Relaxed) || dst != crate::fov::final_frame() {
        return;
    }
    let pos = [
        f32::from_bits(POS_X.load(Relaxed)),
        f32::from_bits(POS_Y.load(Relaxed)),
        f32::from_bits(POS_Z.load(Relaxed)),
    ];
    let Some(raw) = head::encode_position(pos) else {
        return;
    };
    // SAFETY: the thunk passes a pointer to its own 16-byte stack slot.
    unsafe { std::ptr::copy_nonoverlapping(raw.as_ptr(), bytes, raw.len()) };
}

/// Rotates the final frame's forward and up rows by the scaled look range. Called by the row
/// thunk after the copy has written the frame's last row; `dst` is the final frame object.
extern "C" fn rotate_rows(dst: usize) {
    if dst != crate::fov::final_frame() {
        return;
    }
    let Some(vehicle) = look::context() else {
        return;
    };
    let (base_down, base_up, wanted_down, wanted_up) = look::limits(vehicle);
    if (wanted_down - base_down).abs() < 1e-4 && (wanted_up - base_up).abs() < 1e-4 {
        return;
    }

    let mut raw = [0u8; 0x30];
    if !mem::bytes(dst, &mut raw) {
        return;
    }
    let lane = |row: usize, lane: usize| {
        f32::from_le_bytes([
            raw[row * 16 + lane * 4],
            raw[row * 16 + lane * 4 + 1],
            raw[row * 16 + lane * 4 + 2],
            raw[row * 16 + lane * 4 + 3],
        ])
    };
    let mut forward = [lane(1, 0), lane(1, 1), lane(1, 2)];
    let mut up = [lane(2, 0), lane(2, 1), lane(2, 2)];
    let f4 = lane(1, 3);
    let u4 = lane(2, 3);

    // The angle below the horizon; positive down, negative up. The title clamps it, but a frame
    // caught during a transition can be past the limit, so it is held to the title's range before
    // scaling. Holding it (rather than leaving the frame alone) keeps the scale continuous when
    // the raw pitch runs past the limit: the view stays at the wanted limit instead of jumping
    // back to the raw angle.
    let down = (-forward[2] as f64).clamp(-1.0, 1.0).asin() as f32;
    let base_down_rad = base_down.to_radians();
    let base_up_rad = base_up.to_radians();
    let down = down.clamp(-base_up_rad, base_down_rad);
    let (base, wanted) = if down >= 0.0 {
        (base_down.to_radians(), wanted_down.to_radians())
    } else {
        (base_up.to_radians(), wanted_up.to_radians())
    };
    let extra = scaled_extra(down, base, wanted);
    if extra.abs() < 1e-5 || !extra.is_finite() {
        return;
    }

    let (sin, cos) = extra.sin_cos();
    for i in 0..3 {
        let f = forward[i];
        let u = up[i];
        forward[i] = f * cos - u * sin;
        up[i] = u * cos + f * sin;
    }
    if !normalize3(&mut forward) || !normalize3(&mut up) {
        return;
    }

    let mut out = [0u8; 0x20];
    for i in 0..3 {
        out[i * 4..i * 4 + 4].copy_from_slice(&forward[i].to_le_bytes());
        out[0x10 + i * 4..0x10 + i * 4 + 4].copy_from_slice(&up[i].to_le_bytes());
    }
    out[0x0C..0x10].copy_from_slice(&f4.to_le_bytes());
    out[0x1C..0x20].copy_from_slice(&u4.to_le_bytes());
    mem::write_bytes(dst + 0x10, &out);
}

/// The extra pitch for one direction. At `down == 0` it is zero; at the title's limit `base` it is
/// `wanted - base`, so the old plateau becomes the wanted one.
fn scaled_extra(down: f32, base: f32, wanted: f32) -> f32 {
    if base <= 0.0 {
        0.0
    } else {
        down * (wanted / base - 1.0)
    }
}

fn normalize3(v: &mut [f32; 3]) -> bool {
    let length = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if !(length > 1e-6) || !length.is_finite() {
        return false;
    }
    for value in v.iter_mut() {
        *value /= length;
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scaled_extra_keeps_straight_ahead_and_moves_the_plateau() {
        let base = 28.6f32.to_radians();
        let wanted = 60.0f32.to_radians();
        assert!(scaled_extra(0.0, base, wanted).abs() < 1e-6);
        let at_plateau = scaled_extra(base, base, wanted);
        assert!((at_plateau - (wanted - base)).abs() < 1e-5);
        // The up side is a negative angle and a different pair.
        let up_base = 45.8f32.to_radians();
        let up_wanted = 70.0f32.to_radians();
        let up = scaled_extra(-up_base, up_base, up_wanted);
        assert!((up - (-up_base + up_wanted)).abs() < 1e-5);
    }
}
