//! Scales the final rendered frame's vertical field of view, and reports it.
//!
//! The title writes a camera frame's vertical FOV (degrees) with
//!
//! ```text
//! RVA 0x53AFAC5:  c5 fa 11 41 50    vmovss [rcx+0x50], xmm0
//! ```
//!
//! `rcx` is the destination frame. The title copies several frames per tick; only the final one
//! goes to the screen, and only that one may be scaled. The final angle is read by the getter at
//! RVA `0x53D3CD0`, whose `rip`-relative load points at the final frame's FOV.
//!
//! A field of view is scaled through the tangent, not linearly:
//!
//! ```text
//! out = 2 * atan(tan(fov / 2) * multiplier)
//! ```
//!
//! The title eases its camera from the frame it works on, so widening every copy of the FOV would
//! feed back into the next tick. Two guards stop that: only the final frame is touched, and the
//! angles handed out lately are remembered for a short time, so our own output coming back through
//! the store is left alone. Both ideas are from `VI-FirstPerson` (MIT). The filter is also told by
//! the camera loop when the camera is actually in first person; the multiplier only applies then.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering::Relaxed};

use crate::hook;
use crate::mem;

/// `vmovss [rcx+0x50], xmm0` - the store of a camera frame's vertical FOV.
const FRAME_FOV_STORE: usize = 0x53AF_AC5;
const STORE_BYTES: [u8; 5] = [0xC5, 0xFA, 0x11, 0x41, 0x50];

/// `vmovss xmm0, [rip+disp32]; ret` - reads the final rendered frame's FOV.
const FINAL_FOV_GETTER: usize = 0x53D3_CD0;
const GETTER_BYTES: [u8; 9] = [0xC5, 0xFA, 0x10, 0x05, 0xB8, 0x92, 0xC5, 0x04, 0xC3];
/// The FOV's offset in the final frame object.
const FRAME_FOV_OFFSET: usize = 0x50;

/// `FINAL_FOV` in the image, as read out of the getter above; a runtime float.
const FINAL_FOV_RVA: usize = 0xA02C_F90;

/// No camera of the title's own asks for more than this. Anything wider coming in is our own
/// output returning through the store, so it is left alone.
const RAW_CEILING: f32 = 75.0;

/// Angles this filter handed out lately (low 32 bits = `f32` bits, high 32 = tick), so a copy of
/// our own widened frame is recognised and not widened again.
const RECENT: usize = 64;
const RECENT_AGE: u32 = 128; // ticks of the camera loop, about 0.25 s at 2 ms
const RECENT_SLACK: f32 = 0.25;

static FINAL_FRAME: AtomicUsize = AtomicUsize::new(0);
static SCALE: AtomicU32 = AtomicU32::new(0x3F80_0000); // 1.0f32
/// Whether the camera is actually in first person now; the camera loop keeps it current.
static ACTIVE: AtomicBool = AtomicBool::new(false);
static TICK: AtomicU32 = AtomicU32::new(0);
static RAW: AtomicU32 = AtomicU32::new(0);
static INSTALLED: AtomicBool = AtomicBool::new(false);
static RECENT_VALUES: [AtomicU64; RECENT] = [const { AtomicU64::new(0) }; RECENT];
static RECENT_AT: AtomicU32 = AtomicU32::new(0);

/// The multipliers the menu steps through; 1.00 first, so the view is untouched until asked for.
pub const MIN_SCALE: f32 = 1.00;
pub const MAX_SCALE: f32 = 2.00;
pub const STEP: f32 = 0.05;

/// Address of the final frame object, or 0 before [`install`].
pub fn final_frame() -> usize {
    FINAL_FRAME.load(Relaxed)
}

pub fn installed() -> bool {
    INSTALLED.load(Relaxed)
}

/// Tells the filter whether the camera is in first person; only then is the angle scaled.
pub fn set_active(active: bool) {
    ACTIVE.store(active, Relaxed);
}

pub fn scale() -> f32 {
    f32::from_bits(SCALE.load(Relaxed))
}

/// The multiplier actually applied: the base `fov` plus this view's delta. Outside first person
/// there is no view context, so the base alone is used.
pub fn effective_scale() -> f32 {
    (scale() + crate::settings::fov_delta_for(crate::look::context())).clamp(MIN_SCALE, MAX_SCALE)
}

/// The last angle the title really asked for, before widening; 0 until the first widening.
pub fn raw_fov() -> f32 {
    f32::from_bits(RAW.load(Relaxed))
}

/// The angle the final rendered frame holds right now, read from the title's own global.
pub fn final_fov(base: usize) -> Option<f32> {
    mem::u32(base + FINAL_FOV_RVA).map(f32::from_bits)
}

/// Advances the clock the recent-output guard ages by. Called by the camera loop.
pub fn tick(now: u32) {
    TICK.store(now, Relaxed);
}

/// Moves the multiplier by `delta`, kept on a 0.05 grid and within range. Returns the new value.
pub fn add(delta: f32) -> f32 {
    let next = ((scale() + delta) / STEP).round() * STEP;
    set(next)
}

/// Sets the multiplier, clamped to [`MIN_SCALE`]..[`MAX_SCALE`]. Returns what was stored.
pub fn set(value: f32) -> f32 {
    let next = value.clamp(MIN_SCALE, MAX_SCALE);
    SCALE.store(next.to_bits(), Relaxed);
    if (next - 1.0).abs() < 0.0001 {
        // The view is the title's own again; there is no widened angle to report.
        RAW.store(0, Relaxed);
    }
    next
}

/// Places the store hook. Reads the getter first, so a different build is left untouched.
pub fn install(base: usize) -> Result<String, String> {
    let getter = base + FINAL_FOV_GETTER;
    let mut got = [0u8; 9];
    if !mem::bytes(getter, &mut got) || got != GETTER_BYTES {
        return Err(format!(
            "the final-FOV getter at {getter:#x} is not this build's; FOV left alone"
        ));
    }
    let final_fov = base + FINAL_FOV_RVA;
    FINAL_FRAME.store(final_fov - FRAME_FOV_OFFSET, Relaxed);

    let site = base + FRAME_FOV_STORE;
    let mut store = [0u8; 5];
    if !mem::bytes(site, &mut store) || store != STORE_BYTES {
        return Err(format!(
            "the frame FOV store at {site:#x} is not this build's; FOV left alone"
        ));
    }

    let thunk = hook::place(site, &thunk_code(site))?;
    let mut jump = vec![0xE9];
    jump.extend(hook::rel32(site + 5, thunk)?);
    let patch = hook::Patch {
        at: site,
        expected: STORE_BYTES.to_vec(),
        new: jump,
        what: "final-frame FOV store",
    };
    hook::write_live(&[patch])?;
    INSTALLED.store(true, Relaxed);
    Ok(format!(
        "FOV store hooked at {site:#x} (final frame {final_fov:#x}); multiplier x{:.2}, the menu adjusts it",
        scale()
    ))
}

/// The thunk: save, call [`filter`] with the FOV in `xmm0` and the destination frame in `rdx`,
/// restore, run the original store with the returned angle, jump back.
fn thunk_code(site: usize) -> Vec<u8> {
    let mut c = Vec::with_capacity(160);
    c.extend([
        0x9C, 0x50, 0x51, 0x52, 0x41, 0x50, 0x41, 0x51, 0x41, 0x52, 0x41, 0x53,
    ]); // pushfq; push rax rcx rdx r8 r9 r10 r11
    c.extend([0x55, 0x48, 0x89, 0xE5]); // push rbp; mov rbp, rsp
    c.extend([0x48, 0x83, 0xE4, 0xF0]); // and rsp, -16
    c.extend([0x48, 0x83, 0xEC, 0x70]); // sub rsp, 0x70: keeps rsp 16-aligned for the call
    for x in 0..5u8 {
        // xmm1..xmm5, [rsp+0x20+0x10*x]: ModRM = mod 01, reg = 1..5, rm = 100 (SIB).
        let reg = 0x44 | ((x + 1) << 3);
        c.extend([0xC5, 0xF8, 0x11, reg, 0x24, 0x20 + 0x10 * x]); // vmovups [rsp+..], xmm1+x
    }
    c.extend([0x48, 0x89, 0xCA]); // mov rdx, rcx: the destination frame
    c.extend([0x48, 0xB8]);
    c.extend((filter as *const () as usize as u64).to_le_bytes()); // mov rax, filter
    c.extend([0xFF, 0xD0]); // call rax
    for x in 0..5u8 {
        let reg = 0x44 | ((x + 1) << 3);
        c.extend([0xC5, 0xF8, 0x10, reg, 0x24, 0x20 + 0x10 * x]); // vmovups xmm1+x, [rsp+..]
    }
    c.extend([0x48, 0x89, 0xEC, 0x5D]); // mov rsp, rbp; pop rbp
    c.extend([
        0x41, 0x5B, 0x41, 0x5A, 0x41, 0x59, 0x41, 0x58, 0x5A, 0x59, 0x58,
    ]); // pop r11 r10 r9 r8 rdx rcx rax
    c.extend([0x9D]); // popfq
    c.extend(STORE_BYTES); // the original vmovss [rcx+0x50], xmm0
    c.extend([0xFF, 0x25, 0, 0, 0, 0]); // jmp [rip+0]
    c.extend(((site + 5) as u64).to_le_bytes());
    c
}

/// Called on the frame-copying thread. `fov` is in degrees, `dst` the destination frame object.
extern "C" fn filter(fov: f32, dst: usize) -> f32 {
    if dst != FINAL_FRAME.load(Relaxed) {
        return fov;
    }
    let scale = effective_scale();
    if (scale - 1.0).abs() < 0.0001 || !(1.0..170.0).contains(&fov) {
        return fov;
    }
    if !ACTIVE.load(Relaxed) {
        // The multiplier belongs to the first-person view; third person keeps the title's angle.
        return fov;
    }
    if fov > RAW_CEILING {
        return fov;
    }
    let now = TICK.load(Relaxed);
    for entry in &RECENT_VALUES {
        let packed = entry.load(Relaxed);
        if packed == 0 {
            continue;
        }
        let previous = f32::from_bits(packed as u32);
        let when = (packed >> 32) as u32;
        if now.wrapping_sub(when) > RECENT_AGE {
            continue;
        }
        if (previous - fov).abs() <= RECENT_SLACK {
            return fov; // our own widened angle coming back
        }
    }
    RAW.store(fov.to_bits(), Relaxed);
    let out = widen(fov, scale);
    let at = RECENT_AT.fetch_add(1, Relaxed) % RECENT as u32;
    RECENT_VALUES[at as usize].store((u64::from(now) << 32) | u64::from(out.to_bits()), Relaxed);
    out
}

/// A field of view is an angle: scale its tangent, so the picture zooms out evenly.
fn widen(degrees: f32, multiplier: f32) -> f32 {
    let half = f64::from(degrees) * std::f64::consts::PI / 360.0;
    ((half.tan() * f64::from(multiplier)).atan() * 360.0 / std::f64::consts::PI) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn widening_through_the_tangent_is_even() {
        // The identity multiplier leaves the angle alone.
        assert!((widen(54.0, 1.0) - 54.0).abs() < 1e-4);
        // A wider multiplier widens a narrow angle more than a wide one, in relative terms.
        let narrow = widen(30.0, 1.5) / 30.0;
        let wide = widen(80.0, 1.5) / 80.0;
        assert!(narrow > wide);
        // And it never reaches the pole.
        assert!(widen(54.0, 1.6).is_finite() && widen(54.0, 1.6) < 170.0);
    }

    #[test]
    fn the_multiplier_steps_on_a_grid_and_stays_in_range() {
        SCALE.store(1.0f32.to_bits(), Relaxed);
        assert!((add(0.05) - 1.05).abs() < 1e-5);
        assert!((add(-0.05) - 1.0).abs() < 1e-5);
        assert!((set(9.0) - MAX_SCALE).abs() < 1e-5);
        assert!((set(0.0) - MIN_SCALE).abs() < 1e-5);
        assert!((add(0.03) - 1.05).abs() < 1e-5); // kept on the grid
    }
}
