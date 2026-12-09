//! The title's own first-person switch: the mod asks for the view through the requested-mode
//! field instead of writing the current mode, and writes down what the camera component does.
//!
//! The component's per-frame update (vtable slot 5, RVA `0x42240E0`) makes exactly one call to the
//! view-mode switch (RVA `0xAA00F0`), from the `call rel32` at RVA `0x4224457`, with the component
//! in `rcx`. Redirecting that call through a tiny capture stub is how the component is found
//! without a global (it is made by a factory).
//!
//! The switch reads:
//!
//! | Offset | Meaning |
//! |---|---|
//! | `+0x98` | current view mode (`0` third person, `2` first person) |
//! | `+0x9C` | previous view mode |
//! | `+0xA4` | one-shot override (`-1` = none) |
//! | `+0xA8` | requested view mode |
//!
//! While the view is wanted, `+0xA8` is held at `2`; the title's own switch then does the head
//! hiding, aim and control state. Turning it off requests `0`, waits for `+0x98` to become `0`,
//! and then puts the title's own request back (normally `-1`). That is the path the title uses for
//! its own hidden first-person moments, rather than writing `+0x98` directly.
//!
//! The fields and the call site are the same ones `VI-FirstPerson` (MIT) and the
//! `first_person_native` plugin (MIT) use, cross-checked on this build with `Kerosene`.

use std::sync::atomic::{
    AtomicBool, AtomicI32, AtomicU32, AtomicU8, AtomicUsize, Ordering::Relaxed,
};
use std::time::{Duration, Instant};

use crate::hook;
use crate::mem;
use crate::{first_person, fov, log};

/// `call rel32` in the component update that runs the view-mode switch; `rcx` = the component.
const CALL_SITE_RVA: usize = 0x42_24_457;
const CALL_TARGET_RVA: usize = 0x0AA_00F0;
/// `mov rcx, rsi; call rel32; mov rcx, rsi` - the call is the known one on this build.
const CALL_HEAD: [u8; 11] = [
    0x48, 0x89, 0xF1, 0xE8, 0x94, 0xBC, 0x87, 0xFC, 0x48, 0x89, 0xF1,
];
/// `push rsi; push rdi; push rbx; sub rsp, 20h; mov rsi, rcx; mov ecx, [rcx+0A4h]; mov ebx, [rsi+0A8h]`.
const SWITCH_PROLOGUE: [u8; 22] = [
    0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x20, 0x48, 0x89, 0xCE, 0x8B, 0x89, 0xA4, 0x00, 0x00, 0x00,
    0x8B, 0x9E, 0xA8, 0x00, 0x00, 0x00,
];
/// The component's vtable, and slot 5, its per-frame update.
const COMPONENT_VTABLE_RVA: usize = 0x65B_7D70;
const COMPONENT_UPDATE_RVA: usize = 0x42_240_E0;

const MODE: usize = 0x98;
const PREV: usize = 0x9C;
const OVERRIDE: usize = 0xA4;
const REQUEST: usize = 0xA8;

const FIRST_PERSON: i32 = 2;
const THIRD_PERSON: i32 = 0;

/// The component last caught at the call site; `0` while none has run yet.
static OBJECT: AtomicUsize = AtomicUsize::new(0);
/// Set by a menu row, drained by the camera loop (which has the title's fields in hand).
static DUMP_NOW: AtomicBool = AtomicBool::new(false);

// The last look, for the menu's live panel. Written only by the camera loop.
static S_COMPONENT: AtomicUsize = AtomicUsize::new(0);
static S_VALID: AtomicBool = AtomicBool::new(false);
static S_MODE: AtomicI32 = AtomicI32::new(-1);
static S_PREV: AtomicI32 = AtomicI32::new(-1);
static S_OVER: AtomicI32 = AtomicI32::new(-1);
static S_REQUEST: AtomicI32 = AtomicI32::new(-1);
static S_WANT: AtomicBool = AtomicBool::new(false);
static S_PHASE: AtomicU8 = AtomicU8::new(0);
static S_FOV: AtomicU32 = AtomicU32::new(0);
static S_RAW: AtomicU32 = AtomicU32::new(0);

/// The camera component last seen at the call site, for read-only probes. `0` while none has run.
pub fn component() -> usize {
    OBJECT.load(Relaxed)
}

/// What the menu shows of the camera, read without touching the title.
#[derive(Clone, Copy)]
pub struct Snapshot {
    pub component: usize,
    pub valid: bool,
    pub mode: i32,
    pub prev: i32,
    pub over: i32,
    pub request: i32,
    pub want: bool,
    pub phase: &'static str,
    /// The final rendered frame's vertical FOV in degrees; 0 until read once.
    pub final_fov: f32,
    /// The title's angle before the multiplier; 0 until one has been widened.
    pub raw_fov: f32,
}

pub fn snapshot() -> Snapshot {
    Snapshot {
        component: S_COMPONENT.load(Relaxed),
        valid: S_VALID.load(Relaxed),
        mode: S_MODE.load(Relaxed),
        prev: S_PREV.load(Relaxed),
        over: S_OVER.load(Relaxed),
        request: S_REQUEST.load(Relaxed),
        want: S_WANT.load(Relaxed),
        phase: Phase::from_u8(S_PHASE.load(Relaxed)).name(),
        final_fov: f32::from_bits(S_FOV.load(Relaxed)),
        raw_fov: f32::from_bits(S_RAW.load(Relaxed)),
    }
}

/// The capture stub: every camera update stores its `rcx` here and carries on to the switch.
unsafe extern "C" fn captured(regs: *mut hook::Regs) {
    let rcx = unsafe { (*regs).rcx } as usize;
    if rcx > 0x1_0000 {
        OBJECT.store(rcx, Relaxed);
    }
}

/// Asks the camera loop to write the component's fields to the log on its next look.
pub fn dump_now() {
    DUMP_NOW.store(true, Relaxed);
}

fn take_dump() -> bool {
    DUMP_NOW.swap(false, Relaxed)
}

/// Whether `base` looks like this build's mapped image: the component vtable's slot 5 is relocated
/// to the per-frame update at this base. A copy of the executable has the preferred-image-base
/// values there, so it does not match. The camera call itself is checked at install, where a
/// conflict with another mod can be named in the log.
pub fn is_this_build(base: usize) -> bool {
    mem::u64(base + COMPONENT_VTABLE_RVA + 5 * 8) == Some((base + COMPONENT_UPDATE_RVA) as u64)
}

/// Redirects the component update's one mode-switch call through the capture stub.
pub fn install(base: usize) -> Result<String, String> {
    let site = base + CALL_SITE_RVA;
    let target = base + CALL_TARGET_RVA;

    let mut head = [0u8; 11];
    if !mem::bytes(site - 3, &mut head) || head != CALL_HEAD {
        return Err(format!(
            "the camera call at {site:#x} is not this build's (another first-person mod?); the requested-mode path is off"
        ));
    }
    let mut prologue = [0u8; 22];
    if !mem::bytes(target, &mut prologue) || prologue != SWITCH_PROLOGUE {
        return Err(format!(
            "the view-mode switch at {target:#x} is not this build's; the requested-mode path is off"
        ));
    }
    let slot5 = mem::u64(base + COMPONENT_VTABLE_RVA + 5 * 8);
    if slot5 != Some((base + COMPONENT_UPDATE_RVA) as u64) {
        return Err(format!(
            "the camera component's vtable slot 5 is {slot5:?}, not the update at {:#x}; the requested-mode path is off",
            base + COMPONENT_UPDATE_RVA
        ));
    }

    let patch = hook::redirect_call(site, target, captured, false, "camera component capture")?;
    hook::write_live(&[patch])?;
    Ok(format!(
        "camera capture is at {site:#x}; the view is requested through +0xA8 (the title's own switch), not written into +0x98"
    ))
}

/// The camera loop: follows the component, drives the requested-mode state machine, and writes the
/// transitions down. Never returns; the mod lives as long as the title does.
pub fn run(base: usize) -> ! {
    let mut last_obj = 0usize;
    let mut last = (i32::MIN, i32::MIN, i32::MIN, i32::MIN);
    let mut phase = Phase::Off;
    let mut saved_request = -1i32;
    let mut wait_since = 0u32;
    let mut warned_wait = false;
    let mut request_since = 0u32;
    let mut warned_request = false;
    let mut release_since = 0u32;
    let mut warned_release = false;
    let mut last_fov = 0.0f32;
    let mut fov_lines = 0u32;
    let mut tick = 0u32;
    let mut follow = crate::follow::Follow::new();
    let mut look = crate::look::Look::new();
    let mut last_tick = Instant::now();

    log(&format!(
        "first person: {} taps the view; holding it opens the camera menu",
        crate::settings::key_name()
    ));
    if fov::installed() {
        log(&format!(
            "camera: the final frame object is {:#x}",
            fov::final_frame()
        ));
    } else {
        log("camera: the FOV hook did not go in; camera diagnostics still run");
    }

    loop {
        let now = Instant::now();
        let dt = now.duration_since(last_tick).as_secs_f32().min(0.1);
        last_tick = now;
        tick = tick.wrapping_add(1);
        fov::tick(tick);

        let obj = OBJECT.load(Relaxed);
        if obj != last_obj {
            if obj == 0 {
                if last_obj != 0 {
                    log("camera: the component is gone; waiting for the update to bring another one");
                }
                wait_since = tick;
                warned_wait = false;
                fov::set_active(false);
                S_COMPONENT.store(0, Relaxed);
                S_VALID.store(false, Relaxed);
            } else {
                phase = Phase::Off;
                saved_request = -1;
                last = (i32::MIN, i32::MIN, i32::MIN, i32::MIN);
                S_COMPONENT.store(obj, Relaxed);
                S_VALID.store(true, Relaxed);
                S_PHASE.store(phase as u8, Relaxed);
                dump(base, obj, "camera component");
            }
            last_obj = obj;
        }

        if obj == 0 {
            if tick.wrapping_sub(wait_since) > 2500 && !warned_wait {
                warned_wait = true;
                log("camera: the update has not run for 5 s (menu, loading, cutscene?); still waiting");
            }
            pause();
            continue;
        }

        if !is_component(base, obj) {
            log(&format!(
                "camera: {obj:#x} is no longer the camera component; catching the next one"
            ));
            OBJECT.store(0, Relaxed);
            fov::set_active(false);
            S_VALID.store(false, Relaxed);
            pause();
            continue;
        }

        let (Some(mode), Some(prev), Some(over), Some(request)) = (
            read_i32(obj, MODE),
            read_i32(obj, PREV),
            read_i32(obj, OVERRIDE),
            read_i32(obj, REQUEST),
        ) else {
            pause();
            continue;
        };

        let want = first_person::on();
        let first = mode == FIRST_PERSON;
        fov::set_active(first);
        S_COMPONENT.store(obj, Relaxed);
        S_VALID.store(true, Relaxed);
        S_MODE.store(mode, Relaxed);
        S_PREV.store(prev, Relaxed);
        S_OVER.store(over, Relaxed);
        S_REQUEST.store(request, Relaxed);
        S_WANT.store(want, Relaxed);
        S_PHASE.store(phase as u8, Relaxed);
        S_RAW.store(if first { fov::raw_fov().to_bits() } else { 0 }, Relaxed);
        if tick % 16 == 0 {
            if let Some(shown) = fov::final_fov(base) {
                S_FOV.store(shown.to_bits(), Relaxed);
            }
        }

        if (mode, prev, over, request) != last {
            log(&format!(
                "camera: mode {mode} (prev {prev}, override {over}, request {request}) | want {}, phase {}",
                if want { "on" } else { "off" },
                phase.name()
            ));
            last = (mode, prev, over, request);
        }

        if take_dump() {
            dump(base, obj, "camera (menu)");
        }

        match phase {
            Phase::Off => {
                if want {
                    // Normalise the title's own 2: putting 2 back on release would ask for first
                    // person again. The title's "no request" is -1, and that is what goes back.
                    saved_request = if request == FIRST_PERSON { -1 } else { request };
                    phase = Phase::Requesting;
                    request_since = tick;
                    warned_request = false;
                    log(&format!(
                        "requested-mode: on; saved the title's request {saved_request}"
                    ));
                    if request != FIRST_PERSON && !mem::write_i32(obj + REQUEST, FIRST_PERSON) {
                        log("requested-mode: could not write +0xA8");
                    }
                }
            }
            Phase::Requesting => {
                if !want {
                    phase = Phase::Releasing;
                    release_since = tick;
                    warned_release = false;
                    log("requested-mode: cancelled before the title switched");
                } else if mode == FIRST_PERSON {
                    phase = Phase::Held;
                    log("requested-mode: the title switched to first person");
                    dump(base, obj, "first person");
                } else if request != FIRST_PERSON {
                    mem::write_i32(obj + REQUEST, FIRST_PERSON);
                }
                if phase == Phase::Requesting
                    && tick.wrapping_sub(request_since) > 2500
                    && !warned_request
                {
                    warned_request = true;
                    log(&format!(
                        "requested-mode: still asking after 5 s (mode {mode}, override {over}, request {request}); the title may be holding another view"
                    ));
                }
            }
            Phase::Held => {
                if !want {
                    phase = Phase::Releasing;
                    release_since = tick;
                    warned_release = false;
                    log("requested-mode: off; asking the title for third person");
                    if request != THIRD_PERSON {
                        mem::write_i32(obj + REQUEST, THIRD_PERSON);
                    }
                } else if request != FIRST_PERSON {
                    mem::write_i32(obj + REQUEST, FIRST_PERSON);
                }
            }
            Phase::Releasing => {
                if want {
                    phase = Phase::Requesting;
                    request_since = tick;
                    warned_request = false;
                    log("requested-mode: on again while the release was in progress");
                } else if request != THIRD_PERSON {
                    mem::write_i32(obj + REQUEST, THIRD_PERSON);
                }
                if phase == Phase::Releasing && mode == THIRD_PERSON {
                    // The title's own value, including -1 (no request), goes back now that the
                    // switch to third person has happened.
                    let restore = saved_request;
                    if request != restore {
                        mem::write_i32(obj + REQUEST, restore);
                    }
                    phase = Phase::Off;
                    log(&format!(
                        "requested-mode: the title switched back; request restored to {restore} (saved {saved_request})"
                    ));
                    saved_request = -1;
                    dump(base, obj, "third person");
                } else if phase == Phase::Releasing
                    && !want
                    && tick.wrapping_sub(release_since) > 2500
                    && !warned_release
                {
                    warned_release = true;
                    log(&format!(
                        "requested-mode: still releasing after 5 s (mode {mode}, override {over}, request {request}); the title may be holding the view"
                    ));
                }
            }
        }

        if first && phase == Phase::Held && want {
            look.tick(base);
            follow.tick(base, dt);
        } else {
            look.reset();
            follow.reset();
        }

        S_WANT.store(want, Relaxed);
        S_PHASE.store(phase as u8, Relaxed);

        // The final frame's angle, when it moves enough to be worth a line. Capped, so a forgotten
        // trace cannot fill the disk.
        if want || phase != Phase::Off {
            if let Some(shown) = fov::final_fov(base) {
                if (shown - last_fov).abs() >= 1.0 && fov_lines < 200 {
                    fov_lines += 1;
                    let raw = if first {
                        format!("{:.1}", fov::raw_fov())
                    } else {
                        String::from("n/a")
                    };
                    log(&format!(
                        "fov: final frame {shown:.1} deg (x{:.2}, raw {raw}, mode {mode})",
                        fov::effective_scale()
                    ));
                    last_fov = shown;
                }
            }
        }

        // The head probe samples four times a second while first person is held, so a short
        // animation or a look-down pose is not missed between two-second summaries.
        if tick % 250 == 0 && crate::settings::probe() && first {
            crate::head::log(base, "probe");
        }

        // A quiet summary every two seconds while the view is ours, so a log always has a recent
        // sample of everything at once.
        if tick % 1000 == 0 && (want || phase != Phase::Off) {
            log(&format!(
                "summary: mode {mode}, prev {prev}, override {over}, request {request}, want {want}, phase {}, final FOV {:.1} deg (x{:.2})",
                phase.name(),
                fov::final_fov(base).unwrap_or(0.0),
                fov::effective_scale()
            ));
        }

        pause();
    }
}

/// Ticks the loop. ~500 Hz: plenty to hold the request every camera frame, cheap enough.
fn pause() {
    std::thread::sleep(Duration::from_millis(2));
}

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
enum Phase {
    Off,
    Requesting,
    Held,
    Releasing,
}

impl Phase {
    fn from_u8(value: u8) -> Phase {
        match value {
            1 => Phase::Requesting,
            2 => Phase::Held,
            3 => Phase::Releasing,
            _ => Phase::Off,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Phase::Off => "off",
            Phase::Requesting => "requesting",
            Phase::Held => "held",
            Phase::Releasing => "releasing",
        }
    }
}

fn is_component(base: usize, obj: usize) -> bool {
    mem::u64(obj) == Some((base + COMPONENT_VTABLE_RVA) as u64)
}

fn read_i32(obj: usize, offset: usize) -> Option<i32> {
    mem::u32(obj + offset).map(|v| v as i32)
}

/// Writes the component's view fields and a run of its bytes, so a transition can be compared
/// against what the title has around them.
fn dump(base: usize, obj: usize, why: &str) {
    let mut raw = [0u8; 0x60];
    let hex = if mem::bytes(obj + 0x90, &mut raw) {
        raw.iter()
            .map(|b| format!("{b:02X}"))
            .collect::<Vec<_>>()
            .join(" ")
    } else {
        "<unreadable>".to_string()
    };
    let field = |offset: usize| {
        read_i32(obj, offset)
            .map(|v| v.to_string())
            .unwrap_or_else(|| "?".to_string())
    };
    let vtable = mem::u64(obj).unwrap_or(0);
    let expected = (base + COMPONENT_VTABLE_RVA) as u64;
    log(&format!(
        "{why}: camera {obj:#x} vtable {vtable:#x} ({}), mode {} prev {} override {} request {} | +0x90: {hex}",
        if vtable == expected { "this build's" } else { "NOT this build's" },
        field(MODE),
        field(PREV),
        field(OVERRIDE),
        field(REQUEST),
    ));
    crate::head::log(base, why);
}
