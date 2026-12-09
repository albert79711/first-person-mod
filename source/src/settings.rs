//! `first-person.ini` beside the DLL: the toggle key, the first-person FOV multiplier, the
//! read-only head/camera probe, the optional head-follow correction, and per-view deltas over the
//! base FOV and head offsets.
//!
//! The file is written with every option and a short comment when it is missing, and an option
//! missing from an older file is appended, so what can be set is always visible. The key is
//! `F3` unless the file names another: a name (`F8`, `Insert`, `A`, `0`, ...) or a virtual-key
//! code (`0x78`). Changing it is the way out of a collision with another mod.
//!
//! The menu keeps the FOV value here too, and rewrites only that line, so a custom key survives.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU16, AtomicU32, Ordering::Relaxed};
use std::sync::OnceLock;

use crate::log;

/// F3, the default toggle.
const DEFAULT_KEY: u16 = 0x72;

static KEY: AtomicU16 = AtomicU16::new(DEFAULT_KEY);
static KEY_NAME: OnceLock<String> = OnceLock::new();
/// The head/camera probe: read-only and off by default; the menu's Head probe row enables it.
static PROBE: AtomicBool = AtomicBool::new(false);

/// The optional head-follow correction. Off by default; the offsets and rate are in metres and
/// per second.
const HEAD_FORWARD_DEFAULT: f32 = 0.18;
const HEAD_UP_DEFAULT: f32 = 0.09;
const HEAD_RATE_DEFAULT: f32 = 8.0;
static HEAD_FOLLOW: AtomicBool = AtomicBool::new(false);
static HEAD_FORWARD: AtomicU32 = AtomicU32::new(HEAD_FORWARD_DEFAULT.to_bits());
static HEAD_UP: AtomicU32 = AtomicU32::new(HEAD_UP_DEFAULT.to_bits());
static HEAD_RATE: AtomicU32 = AtomicU32::new(HEAD_RATE_DEFAULT.to_bits());

/// Per-view deltas over the base values above (`fov` is in `fov.rs`). Additive, so the base stays
/// the one place a value is set and a page only carries its difference; zero means "use the base".
/// The look limits are absolute instead: the title's own plateau is different per view.
const MODE_FOOT: usize = 0;
const MODE_VEHICLE: usize = 1;
const MODE_COUNT: usize = 2;
const DELTA_MIN: f32 = -0.5;
const DELTA_MAX: f32 = 0.5;
static FOV_DELTA: [AtomicU32; MODE_COUNT] = [AtomicU32::new(0), AtomicU32::new(0)];
static HEAD_FORWARD_DELTA: [AtomicU32; MODE_COUNT] = [AtomicU32::new(0), AtomicU32::new(0)];
static HEAD_UP_DELTA: [AtomicU32; MODE_COUNT] = [AtomicU32::new(0), AtomicU32::new(0)];
/// How much of the title's own camera position to keep near the horizon, per view. 0 is strict
/// head follow; 1 is the title's position at level, fading to strict as the view pitches away.
static HEAD_LENIENCY: [AtomicU32; MODE_COUNT] = [AtomicU32::new(0), AtomicU32::new(0)];
/// How far in front of the neck the eye sits, per view, in metres. Head follow swings this point
/// around the neck's vertical axis as the view yaw leaves the body, which is the eye movement of a
/// look over the shoulder; 0 keeps the plain head anchor.
static HEAD_SWING: [AtomicU32; MODE_COUNT] = [AtomicU32::new(0), AtomicU32::new(0)];

/// The title's own up/down look limits per context, in degrees. These are the measured plateaus;
/// the adjustable limits below are scales of them, so straight ahead stays straight ahead.
pub const LOOK_FOOT_BASE_DOWN: f32 = 80.0;
pub const LOOK_FOOT_BASE_UP: f32 = 85.0;
pub const LOOK_VEHICLE_BASE_DOWN: f32 = 28.6;
pub const LOOK_VEHICLE_BASE_UP: f32 = 45.8;

/// The adjustable look limits. They start at the title's own limits, so the view is untouched
/// until one is changed.
const LOOK_FOOT_DOWN_DEFAULT: f32 = LOOK_FOOT_BASE_DOWN;
const LOOK_FOOT_UP_DEFAULT: f32 = LOOK_FOOT_BASE_UP;
const LOOK_VEHICLE_DOWN_DEFAULT: f32 = LOOK_VEHICLE_BASE_DOWN;
const LOOK_VEHICLE_UP_DEFAULT: f32 = LOOK_VEHICLE_BASE_UP;
const LOOK_VEHICLE_FOV_DEFAULT: f32 = 50.0;
/// The FOV fallback only matters when the ped's seat cannot be read. Keep it between the two
/// contexts (vehicle ~43°, on foot ~54°); a value above the on-foot FOV would make every on-foot
/// frame use the vehicle limits.
const LOOK_VEHICLE_FOV_MIN: f32 = 30.0;
const LOOK_VEHICLE_FOV_MAX: f32 = 52.0;

static LOOK_FOOT_DOWN: AtomicU32 = AtomicU32::new(LOOK_FOOT_DOWN_DEFAULT.to_bits());
static LOOK_FOOT_UP: AtomicU32 = AtomicU32::new(LOOK_FOOT_UP_DEFAULT.to_bits());
static LOOK_VEHICLE_DOWN: AtomicU32 = AtomicU32::new(LOOK_VEHICLE_DOWN_DEFAULT.to_bits());
static LOOK_VEHICLE_UP: AtomicU32 = AtomicU32::new(LOOK_VEHICLE_UP_DEFAULT.to_bits());
static LOOK_VEHICLE_FOV: AtomicU32 = AtomicU32::new(LOOK_VEHICLE_FOV_DEFAULT.to_bits());

/// The configured toggle key as a Windows virtual-key code.
pub fn key() -> u16 {
    KEY.load(Relaxed)
}

/// The configured key's name, for the log and the menu.
pub fn key_name() -> &'static str {
    KEY_NAME.get().map(String::as_str).unwrap_or("F3")
}

/// Whether the read-only head/camera probe is on.
pub fn probe() -> bool {
    PROBE.load(Relaxed)
}

/// Whether the head-follow position correction is on.
pub fn head_follow() -> bool {
    HEAD_FOLLOW.load(Relaxed)
}

/// How far in front of the head the corrected camera sits, in metres.
pub fn head_forward() -> f32 {
    f32::from_bits(HEAD_FORWARD.load(Relaxed))
}

/// How far above the head the corrected camera sits, in metres.
pub fn head_up() -> f32 {
    f32::from_bits(HEAD_UP.load(Relaxed))
}

/// The correction's lerp rate, per second.
pub fn head_rate() -> f32 {
    f32::from_bits(HEAD_RATE.load(Relaxed))
}

fn mode_index(vehicle: bool) -> usize {
    if vehicle {
        MODE_VEHICLE
    } else {
        MODE_FOOT
    }
}

fn delta(atom: &[AtomicU32; MODE_COUNT], vehicle: bool) -> f32 {
    f32::from_bits(atom[mode_index(vehicle)].load(Relaxed))
}

/// The FOV multiplier delta for this view (added to `fov` before clamping).
pub fn fov_delta(vehicle: bool) -> f32 {
    delta(&FOV_DELTA, vehicle)
}

/// The FOV delta for the current first-person context; none means no first-person context, so 0.
pub fn fov_delta_for(context: Option<bool>) -> f32 {
    context.map_or(0.0, fov_delta)
}

/// The effective forward offset for this view, base + delta, clamped like the base.
pub fn head_forward_for(vehicle: bool) -> f32 {
    (head_forward() + delta(&HEAD_FORWARD_DELTA, vehicle)).clamp(0.0, 0.5)
}

/// The effective upward offset for this view.
pub fn head_up_for(vehicle: bool) -> f32 {
    (head_up() + delta(&HEAD_UP_DELTA, vehicle)).clamp(-0.2, 0.5)
}

/// How much of the title's own camera position head follow keeps near the horizon for this view:
/// 0 strict, 1 native at level.
pub fn head_leniency(vehicle: bool) -> f32 {
    f32::from_bits(HEAD_LENIENCY[mode_index(vehicle)].load(Relaxed)).clamp(0.0, 1.0)
}

/// The eye radius in front of the neck for this view, in metres. The swing offset is this radius
/// carried around the neck as the view turns; it is zero when looking along the body.
pub fn head_swing(vehicle: bool) -> f32 {
    f32::from_bits(HEAD_SWING[mode_index(vehicle)].load(Relaxed)).clamp(0.0, 0.5)
}

pub fn head_forward_delta(vehicle: bool) -> f32 {
    delta(&HEAD_FORWARD_DELTA, vehicle)
}

pub fn head_up_delta(vehicle: bool) -> f32 {
    delta(&HEAD_UP_DELTA, vehicle)
}

/// The wanted on-foot look-down limit, in degrees.
pub fn look_foot_down() -> f32 {
    f32::from_bits(LOOK_FOOT_DOWN.load(Relaxed))
}

/// The wanted on-foot look-up limit, in degrees.
pub fn look_foot_up() -> f32 {
    f32::from_bits(LOOK_FOOT_UP.load(Relaxed))
}

/// The wanted vehicle look-down limit, in degrees.
pub fn look_vehicle_down() -> f32 {
    f32::from_bits(LOOK_VEHICLE_DOWN.load(Relaxed))
}

/// The wanted vehicle look-up limit, in degrees.
pub fn look_vehicle_up() -> f32 {
    f32::from_bits(LOOK_VEHICLE_UP.load(Relaxed))
}

/// The raw FOV below which the title is treated as a vehicle view, in degrees.
pub fn look_vehicle_fov() -> f32 {
    f32::from_bits(LOOK_VEHICLE_FOV.load(Relaxed))
}

fn ini_path() -> Option<PathBuf> {
    crate::SELF_PATH
        .get()
        .map(|p| p.with_file_name("first-person.ini"))
}

const KEY_COMMENT: &str = concat!(
    "\n; key: the key that toggles the first-person view (tap) and opens the camera menu (hold).\n",
    ";      F1..F24, A..Z, 0..9, Insert, Delete, Home, End, PgUp, PgDn, Space, or 0xNN.\n",
    "key=F3\n",
);
const FOV_COMMENT: &str = concat!(
    "\n; fov: first-person field-of-view multiplier, 1.00 to 2.00.\n",
    "fov=1.00\n",
);
const PROBE_COMMENT: &str = concat!(
    "\n; probe: a compact head/camera line in the log, for reporting a problem (read-only).\n",
    ";        off by default; on, off. The menu's Head probe row writes this.\n",
    "probe=off\n",
);
const HEAD_COMMENT: &str = concat!(
    "\n; head_follow: anchor the first-person camera position to the head every frame.\n",
    ";              off, on. Off by default; the menu can toggle it.\n",
    "head_follow=off\n",
    "\n; head_forward: metres in front of the head the corrected camera sits.\n",
    "head_forward=0.18\n",
    "\n; head_up: metres above the head the corrected camera sits.\n",
    "head_up=0.09\n",
    "\n; head_rate: how quickly the correction reaches its offset, per second.\n",
    "head_rate=8.0\n",
);
const MODE_COMMENT: &str = concat!(
    "\n; Per-view deltas, added to the base values above. Zero uses the base. The menu edits these\n",
    "; on the Camera modes pages.\n",
    "fov_foot_delta=0.00\n",
    "fov_vehicle_delta=0.00\n",
    "head_forward_foot_delta=0.00\n",
    "head_forward_vehicle_delta=0.00\n",
    "head_up_foot_delta=0.00\n",
    "head_up_vehicle_delta=0.00\n",
);
const LENIENCY_COMMENT: &str = concat!(
    "\n; head_leniency_foot / head_leniency_vehicle: 0 to 1. Near the horizon, this much of\n",
    ";                  the title's own camera position is kept instead of the strict head\n",
    ";                  anchor; it fades to strict as the view pitches away. 0 is strict.\n",
    "head_leniency_foot=0.0\n",
    "head_leniency_vehicle=0.0\n",
);
const SWING_COMMENT: &str = concat!(
    "\n; head_swing_foot / head_swing_vehicle: metres in front of the neck the eye sits. Head\n",
    ";                  follow swings this point around the neck as the view turns away from the\n",
    ";                  body, so a look over the shoulder moves the eye sideways instead of only\n",
    ";                  up. 0 keeps the plain head anchor.\n",
    "head_swing_foot=0.0\n",
    "head_swing_vehicle=0.0\n",
);
const LOOK_COMMENT: &str = concat!(
    "\n; look_foot_down / look_foot_up: the wanted on-foot look limits, in degrees. The title's own\n",
    ";                  limits are 80 and 85; changing these scales the whole range so straight\n",
    ";                  ahead stays straight ahead.\n",
    "look_foot_down=80.0\n",
    "look_foot_up=85.0\n",
    "\n; look_vehicle_down / look_vehicle_up: the same for a vehicle (the title's own limits are 28.6\n",
    ";                  down and 45.8 up).\n",
    "look_vehicle_down=28.6\n",
    "look_vehicle_up=45.8\n",
    "\n; look_vehicle_fov: the raw-FOV fallback used only if the ped's vehicle component cannot be\n",
    ";                  read, in degrees. The title's vehicle view is near 43 and on foot near 54.\n",
    "look_vehicle_fov=50.0\n",
);

fn template() -> String {
    String::from(concat!(
        "; First Person - settings. Written by the mod; safe to edit while the title is closed.\n",
        "; key: the key that toggles the first-person view (tap) and opens the camera menu (hold).\n",
        ";      Default F3. F1..F24, A..Z, 0..9, Insert, Delete, Home, End, PgUp, PgDn, Space,\n",
        ";      or a virtual-key code like 0x78. Change it if another mod wants the same key.\n",
        "key=F3\n",
        "\n",
        "; fov: first-person field-of-view multiplier, 1.00 to 2.00.\n",
        "fov=1.00\n",
        "\n",
        "; probe: a compact head/camera line in the log, for reporting a problem (read-only).\n",
        ";        off by default; on, off. The menu's Head probe row writes this.\n",
        "probe=off\n",
        "\n",
        "; head_follow: anchor the first-person camera position to the head every frame.\n",
        ";              off, on. Off by default; the menu can toggle it.\n",
        "head_follow=off\n",
        "\n",
        "; head_forward: metres in front of the head the corrected camera sits.\n",
        "head_forward=0.18\n",
        "\n",
        "; head_up: metres above the head the corrected camera sits.\n",
        "head_up=0.09\n",
        "\n",
        "; head_rate: how quickly the correction reaches its offset, per second.\n",
        "head_rate=8.0\n",
        "\n",
        "; look_foot_down / look_foot_up: the wanted on-foot look limits, in degrees. The title's\n",
        ";                  own limits are 80 and 85; changing these scales the whole range so\n",
        ";                  straight ahead stays straight ahead.\n",
        "look_foot_down=80.0\n",
        "look_foot_up=85.0\n",
        "\n",
        "; look_vehicle_down / look_vehicle_up: the same for a vehicle (the title's own limits are\n",
        ";                  28.6 down and 45.8 up).\n",
        "look_vehicle_down=28.6\n",
        "look_vehicle_up=45.8\n",
        "\n",
        "; look_vehicle_fov: the raw-FOV fallback used only if the ped's vehicle component cannot\n",
        ";                  be read, in degrees. The vehicle view is near 43, on foot near 54.\n",
        "look_vehicle_fov=50.0\n",
        "\n",
        "; Per-view deltas, added to the base values above. Zero uses the base. The menu edits\n",
        "; these on the Camera modes pages.\n",
        "fov_foot_delta=0.00\n",
        "fov_vehicle_delta=0.00\n",
        "head_forward_foot_delta=0.00\n",
        "head_forward_vehicle_delta=0.00\n",
        "head_up_foot_delta=0.00\n",
        "head_up_vehicle_delta=0.00\n",
        "\n",
        "; head_leniency_foot / head_leniency_vehicle: 0 to 1. Near the horizon, this much of\n",
        ";                  the title's own camera position is kept instead of the strict head\n",
        ";                  anchor; it fades to strict as the view pitches away. 0 is strict.\n",
        "head_leniency_foot=0.0\n",
        "head_leniency_vehicle=0.0\n",
        "\n",
        "; head_swing_foot / head_swing_vehicle: metres in front of the neck the eye sits. Head\n",
        ";                  follow swings this point around the neck as the view turns away from\n",
        ";                  the body, so a look over the shoulder moves the eye sideways instead of\n",
        ";                  only up. 0 keeps the plain head anchor.\n",
        "head_swing_foot=0.0\n",
        "head_swing_vehicle=0.0\n",
    ))
}

/// Reads the settings, creating the ini or adding a missing option, and logs what is in force.
/// The FOV is applied here, before its hook is installed.
pub fn load() {
    let Some(path) = ini_path() else { return };
    let mut text = std::fs::read_to_string(&path).unwrap_or_default();
    let fresh = text.trim().is_empty();

    let (key, name, note) = match find_value(&text, "key") {
        Some(value) => match parse_key(value) {
            Some((vk, name)) if !reserved(vk) => (vk, name, None),
            Some((_, name)) => (
                DEFAULT_KEY,
                String::from("F3"),
                Some(format!(
                    "settings: key={value} ({name}) is used by the camera menu; using F3"
                )),
            ),
            None => (
                DEFAULT_KEY,
                String::from("F3"),
                Some(format!("settings: key={value} is not a key name; using F3")),
            ),
        },
        None => (DEFAULT_KEY, String::from("F3"), None),
    };
    KEY.store(key, Relaxed);
    let _ = KEY_NAME.set(name.clone());

    let mut changed = false;
    if fresh {
        text = template();
        changed = true;
    } else {
        if find_value(&text, "key").is_none() {
            text.push_str(KEY_COMMENT);
            changed = true;
        }
        if find_value(&text, "fov").is_none() {
            text.push_str(FOV_COMMENT);
            changed = true;
        }
        if find_value(&text, "probe").is_none() {
            text.push_str(PROBE_COMMENT);
            changed = true;
        }
        if ["head_follow", "head_forward", "head_up", "head_rate"]
            .iter()
            .any(|name| find_value(&text, name).is_none())
        {
            text.push_str(HEAD_COMMENT);
            changed = true;
        }
        if [
            "fov_foot_delta",
            "fov_vehicle_delta",
            "head_forward_foot_delta",
            "head_forward_vehicle_delta",
            "head_up_foot_delta",
            "head_up_vehicle_delta",
        ]
        .iter()
        .any(|name| find_value(&text, name).is_none())
        {
            text.push_str(MODE_COMMENT);
            changed = true;
        }
        if ["head_leniency_foot", "head_leniency_vehicle"]
            .iter()
            .any(|name| find_value(&text, name).is_none())
        {
            text.push_str(LENIENCY_COMMENT);
            changed = true;
        }
        if ["head_swing_foot", "head_swing_vehicle"]
            .iter()
            .any(|name| find_value(&text, name).is_none())
        {
            text.push_str(SWING_COMMENT);
            changed = true;
        }
        if [
            "look_foot_down",
            "look_foot_up",
            "look_vehicle_down",
            "look_vehicle_up",
            "look_vehicle_fov",
        ]
        .iter()
        .any(|name| find_value(&text, name).is_none())
        {
            text.push_str(LOOK_COMMENT);
            changed = true;
        }
        if !text.ends_with('\n') {
            text.push('\n');
            changed = true;
        }
    }
    if changed {
        match std::fs::write(&path, &text) {
            Ok(()) => log("settings: first-person.ini written with the options"),
            Err(e) => log(&format!("settings: could not write first-person.ini: {e}")),
        }
    }
    if let Some(note) = note {
        log(&note);
    }
    log(&format!("settings: toggle key is {name} ({key:#04x})"));

    if let Some(value) = find_value(&text, "fov").and_then(parse_fov) {
        let scale = crate::fov::set(value);
        log(&format!(
            "settings: FOV multiplier x{scale:.2} from first-person.ini"
        ));
    }
    if let Some(value) = find_value(&text, "probe").and_then(parse_bool) {
        PROBE.store(value, Relaxed);
        log(&format!(
            "settings: head/camera probe {} from first-person.ini",
            if value { "on" } else { "off" }
        ));
    }

    if let Some(value) = find_value(&text, "head_follow").and_then(parse_bool) {
        HEAD_FOLLOW.store(value, Relaxed);
    }
    if let Some(value) = find_value(&text, "head_forward").and_then(parse_float) {
        HEAD_FORWARD.store(value.clamp(0.0, 0.5).to_bits(), Relaxed);
    }
    if let Some(value) = find_value(&text, "head_up").and_then(parse_float) {
        HEAD_UP.store(value.clamp(-0.2, 0.5).to_bits(), Relaxed);
    }
    if let Some(value) = find_value(&text, "head_rate").and_then(parse_float) {
        HEAD_RATE.store(value.clamp(0.5, 40.0).to_bits(), Relaxed);
    }
    for (atom, name) in [
        (&FOV_DELTA, "fov"),
        (&HEAD_FORWARD_DELTA, "head_forward"),
        (&HEAD_UP_DELTA, "head_up"),
    ] {
        for (index, suffix) in [(MODE_FOOT, "foot"), (MODE_VEHICLE, "vehicle")] {
            if let Some(value) =
                find_value(&text, &format!("{name}_{suffix}_delta")).and_then(parse_float)
            {
                atom[index].store(value.clamp(DELTA_MIN, DELTA_MAX).to_bits(), Relaxed);
            }
        }
    }
    for (index, suffix) in [(MODE_FOOT, "foot"), (MODE_VEHICLE, "vehicle")] {
        if let Some(value) =
            find_value(&text, &format!("head_leniency_{suffix}")).and_then(parse_float)
        {
            HEAD_LENIENCY[index].store(value.clamp(0.0, 1.0).to_bits(), Relaxed);
        }
        if let Some(value) =
            find_value(&text, &format!("head_swing_{suffix}")).and_then(parse_float)
        {
            HEAD_SWING[index].store(value.clamp(0.0, 0.5).to_bits(), Relaxed);
        }
    }
    if let Some(value) = find_value(&text, "look_foot_down").and_then(parse_float) {
        LOOK_FOOT_DOWN.store(value.clamp(5.0, 89.0).to_bits(), Relaxed);
    }
    if let Some(value) = find_value(&text, "look_foot_up").and_then(parse_float) {
        LOOK_FOOT_UP.store(value.clamp(5.0, 89.0).to_bits(), Relaxed);
    }
    if let Some(value) = find_value(&text, "look_vehicle_down").and_then(parse_float) {
        LOOK_VEHICLE_DOWN.store(value.clamp(5.0, 89.0).to_bits(), Relaxed);
    }
    if let Some(value) = find_value(&text, "look_vehicle_up").and_then(parse_float) {
        LOOK_VEHICLE_UP.store(value.clamp(5.0, 89.0).to_bits(), Relaxed);
    }
    if let Some(value) = find_value(&text, "look_vehicle_fov").and_then(parse_float) {
        LOOK_VEHICLE_FOV.store(
            value
                .clamp(LOOK_VEHICLE_FOV_MIN, LOOK_VEHICLE_FOV_MAX)
                .to_bits(),
            Relaxed,
        );
    }
    log(&format!(
        "settings: head follow {} (forward {:.2} m, up {:.2} m, rate {:.1}/s; leniency foot {:.0}%, vehicle {:.0}%; swing foot {:.2} m, vehicle {:.2} m)",
        if head_follow() { "on" } else { "off" },
        head_forward(),
        head_up(),
        head_rate(),
        head_leniency(false) * 100.0,
        head_leniency(true) * 100.0,
        head_swing(false),
        head_swing(true)
    ));
    log(&format!(
        "settings: per-view deltas on foot fov {:+.2} fwd {:+.2} up {:+.2}; vehicle fov {:+.2} fwd {:+.2} up {:+.2}",
        fov_delta(false),
        head_forward_delta(false),
        head_up_delta(false),
        fov_delta(true),
        head_forward_delta(true),
        head_up_delta(true)
    ));
    log(&format!(
        "settings: look limits on foot {:.1}/{:.1} deg, vehicle {:.1}/{:.1} deg (FOV fallback {:.1})",
        look_foot_down(),
        look_foot_up(),
        look_vehicle_down(),
        look_vehicle_up(),
        look_vehicle_fov()
    ));
}

/// Replaces the `fov=` line, adding one if the file has none. Other lines, including a custom
/// `key=`, are left as they are.
pub fn save_fov(scale: f32) {
    let Some(path) = ini_path() else { return };
    let mut text = std::fs::read_to_string(&path).unwrap_or_else(|_| template());
    if !text.ends_with('\n') {
        text.push('\n');
    }
    let mut out = String::with_capacity(text.len() + 16);
    let mut replaced = false;
    for line in text.lines() {
        let trimmed = line.trim();
        let is_fov = !trimmed.starts_with(';')
            && !trimmed.starts_with('#')
            && trimmed
                .split_once('=')
                .is_some_and(|(name, _)| name.trim().eq_ignore_ascii_case("fov"));
        if is_fov {
            out.push_str(&format!("fov={scale:.2}\n"));
            replaced = true;
        } else {
            out.push_str(line);
            out.push('\n');
        }
    }
    if !replaced {
        out.push_str(&format!("\nfov={scale:.2}\n"));
    }
    if let Err(e) = std::fs::write(&path, out) {
        log(&format!("settings: could not write first-person.ini: {e}"));
    }
}

/// Replaces the `probe=` line, adding one if the file has none.
pub fn save_probe(on: bool) {
    PROBE.store(on, Relaxed);
    save_bool("probe", on);
}

/// Replaces the `head_follow=` line, adding one if the file has none.
pub fn save_head_follow(on: bool) {
    HEAD_FOLLOW.store(on, Relaxed);
    save_bool("head_follow", on);
}

/// Adds to the forward offset, clamps it, and writes the new value to the ini.
pub fn add_head_forward(delta: f32) -> f32 {
    let value = (head_forward() + delta).clamp(0.0, 0.5);
    HEAD_FORWARD.store(value.to_bits(), Relaxed);
    save_float("head_forward", value);
    value
}

/// Adds to the upward offset, clamps it, and writes the new value to the ini.
pub fn add_head_up(delta: f32) -> f32 {
    let value = (head_up() + delta).clamp(-0.2, 0.5);
    HEAD_UP.store(value.to_bits(), Relaxed);
    save_float("head_up", value);
    value
}

/// Puts the forward offset back to its default and writes it.
pub fn reset_head_forward() -> f32 {
    HEAD_FORWARD.store(HEAD_FORWARD_DEFAULT.to_bits(), Relaxed);
    save_float("head_forward", HEAD_FORWARD_DEFAULT);
    HEAD_FORWARD_DEFAULT
}

/// Puts the upward offset back to its default and writes it.
pub fn reset_head_up() -> f32 {
    HEAD_UP.store(HEAD_UP_DEFAULT.to_bits(), Relaxed);
    save_float("head_up", HEAD_UP_DEFAULT);
    HEAD_UP_DEFAULT
}

/// Adds to the horizon leniency for one view, clamps it to 0..1, and writes it.
pub fn add_head_leniency(vehicle: bool, delta: f32) -> f32 {
    let index = mode_index(vehicle);
    let current = f32::from_bits(HEAD_LENIENCY[index].load(Relaxed));
    let value = (current + delta).clamp(0.0, 1.0);
    HEAD_LENIENCY[index].store(value.to_bits(), Relaxed);
    save_float(
        if vehicle {
            "head_leniency_vehicle"
        } else {
            "head_leniency_foot"
        },
        value,
    );
    value
}

/// Puts one view's horizon leniency back to strict and writes it.
pub fn reset_head_leniency(vehicle: bool) -> f32 {
    HEAD_LENIENCY[mode_index(vehicle)].store(0, Relaxed);
    save_float(
        if vehicle {
            "head_leniency_vehicle"
        } else {
            "head_leniency_foot"
        },
        0.0,
    );
    0.0
}

/// Adds to one view's shoulder-swing radius, clamps it to 0..0.5 m, and writes it.
pub fn add_head_swing(vehicle: bool, delta: f32) -> f32 {
    let index = mode_index(vehicle);
    let current = f32::from_bits(HEAD_SWING[index].load(Relaxed));
    let value = (current + delta).clamp(0.0, 0.5);
    HEAD_SWING[index].store(value.to_bits(), Relaxed);
    save_float(
        if vehicle {
            "head_swing_vehicle"
        } else {
            "head_swing_foot"
        },
        value,
    );
    value
}

/// Puts one view's shoulder-swing radius back to zero and writes it.
pub fn reset_head_swing(vehicle: bool) -> f32 {
    HEAD_SWING[mode_index(vehicle)].store(0, Relaxed);
    save_float(
        if vehicle {
            "head_swing_vehicle"
        } else {
            "head_swing_foot"
        },
        0.0,
    );
    0.0
}

fn delta_name(name: &str, vehicle: bool) -> String {
    format!("{name}_{}_delta", if vehicle { "vehicle" } else { "foot" })
}

fn add_delta(atom: &[AtomicU32; MODE_COUNT], vehicle: bool, delta: f32, name: &str) -> f32 {
    let index = mode_index(vehicle);
    let current = f32::from_bits(atom[index].load(Relaxed));
    let value = (current + delta).clamp(DELTA_MIN, DELTA_MAX);
    atom[index].store(value.to_bits(), Relaxed);
    save_float(&delta_name(name, vehicle), value);
    value
}

fn reset_delta(atom: &[AtomicU32; MODE_COUNT], vehicle: bool, name: &str) -> f32 {
    atom[mode_index(vehicle)].store(0, Relaxed);
    save_float(&delta_name(name, vehicle), 0.0);
    0.0
}

pub fn add_fov_delta(vehicle: bool, delta: f32) -> f32 {
    add_delta(&FOV_DELTA, vehicle, delta, "fov")
}

pub fn add_head_forward_delta(vehicle: bool, delta: f32) -> f32 {
    add_delta(&HEAD_FORWARD_DELTA, vehicle, delta, "head_forward")
}

pub fn add_head_up_delta(vehicle: bool, delta: f32) -> f32 {
    add_delta(&HEAD_UP_DELTA, vehicle, delta, "head_up")
}

pub fn reset_fov_delta(vehicle: bool) -> f32 {
    reset_delta(&FOV_DELTA, vehicle, "fov")
}

pub fn reset_head_forward_delta(vehicle: bool) -> f32 {
    reset_delta(&HEAD_FORWARD_DELTA, vehicle, "head_forward")
}

pub fn reset_head_up_delta(vehicle: bool) -> f32 {
    reset_delta(&HEAD_UP_DELTA, vehicle, "head_up")
}

/// Clears every per-view delta for one view, for the page's reset row.
pub fn reset_mode_deltas(vehicle: bool) {
    reset_fov_delta(vehicle);
    reset_head_forward_delta(vehicle);
    reset_head_up_delta(vehicle);
    reset_head_leniency(vehicle);
    reset_head_swing(vehicle);
}

/// One Left/Right press's step for the look limits, in degrees.
pub const LOOK_STEP: f32 = 5.0;
/// One Left/Right press's step for the vehicle FOV split, in degrees.
pub const LOOK_FOV_STEP: f32 = 1.0;

pub fn add_look_foot_down(delta: f32) -> f32 {
    shift(&LOOK_FOOT_DOWN, look_foot_down(), delta, "look_foot_down")
}

pub fn add_look_foot_up(delta: f32) -> f32 {
    shift(&LOOK_FOOT_UP, look_foot_up(), delta, "look_foot_up")
}

pub fn add_look_vehicle_down(delta: f32) -> f32 {
    shift(
        &LOOK_VEHICLE_DOWN,
        look_vehicle_down(),
        delta,
        "look_vehicle_down",
    )
}

pub fn add_look_vehicle_up(delta: f32) -> f32 {
    shift(
        &LOOK_VEHICLE_UP,
        look_vehicle_up(),
        delta,
        "look_vehicle_up",
    )
}

pub fn add_look_vehicle_fov(delta: f32) -> f32 {
    let value = (look_vehicle_fov() + delta).clamp(LOOK_VEHICLE_FOV_MIN, LOOK_VEHICLE_FOV_MAX);
    LOOK_VEHICLE_FOV.store(value.to_bits(), Relaxed);
    save_float("look_vehicle_fov", value);
    value
}

pub fn reset_look_foot_down() -> f32 {
    put(&LOOK_FOOT_DOWN, LOOK_FOOT_DOWN_DEFAULT, "look_foot_down")
}

pub fn reset_look_foot_up() -> f32 {
    put(&LOOK_FOOT_UP, LOOK_FOOT_UP_DEFAULT, "look_foot_up")
}

pub fn reset_look_vehicle_down() -> f32 {
    put(
        &LOOK_VEHICLE_DOWN,
        LOOK_VEHICLE_DOWN_DEFAULT,
        "look_vehicle_down",
    )
}

pub fn reset_look_vehicle_up() -> f32 {
    put(&LOOK_VEHICLE_UP, LOOK_VEHICLE_UP_DEFAULT, "look_vehicle_up")
}

pub fn reset_look_vehicle_fov() -> f32 {
    put(
        &LOOK_VEHICLE_FOV,
        LOOK_VEHICLE_FOV_DEFAULT,
        "look_vehicle_fov",
    )
}

fn shift(atom: &AtomicU32, current: f32, delta: f32, name: &str) -> f32 {
    let value = (current + delta).clamp(5.0, 89.0);
    atom.store(value.to_bits(), Relaxed);
    save_float(name, value);
    value
}

fn put(atom: &AtomicU32, default: f32, name: &str) -> f32 {
    atom.store(default.to_bits(), Relaxed);
    save_float(name, default);
    default
}

/// Replaces one boolean line, adding one if the file has none. Other lines, including a custom
/// `key=`, are left as they are.
fn save_bool(name: &str, on: bool) {
    let Some(path) = ini_path() else { return };
    let mut text = std::fs::read_to_string(&path).unwrap_or_else(|_| template());
    if !text.ends_with('\n') {
        text.push('\n');
    }
    let value = if on { "on" } else { "off" };
    let mut out = String::with_capacity(text.len() + 16);
    let mut replaced = false;
    for line in text.lines() {
        let trimmed = line.trim();
        let is_option = !trimmed.starts_with(';')
            && !trimmed.starts_with('#')
            && trimmed
                .split_once('=')
                .is_some_and(|(key, _)| key.trim().eq_ignore_ascii_case(name));
        if is_option {
            out.push_str(&format!("{name}={value}\n"));
            replaced = true;
        } else {
            out.push_str(line);
            out.push('\n');
        }
    }
    if !replaced {
        out.push_str(&format!("\n{name}={value}\n"));
    }
    if let Err(e) = std::fs::write(&path, out) {
        log(&format!("settings: could not write first-person.ini: {e}"));
    }
}

/// Replaces one numeric line, adding one if the file has none.
fn save_float(name: &str, value: f32) {
    let Some(path) = ini_path() else { return };
    let mut text = std::fs::read_to_string(&path).unwrap_or_else(|_| template());
    if !text.ends_with('\n') {
        text.push('\n');
    }
    let line = format!("{name}={value:.2}");
    let mut out = String::with_capacity(text.len() + 16);
    let mut replaced = false;
    for old in text.lines() {
        let trimmed = old.trim();
        let is_option = !trimmed.starts_with(';')
            && !trimmed.starts_with('#')
            && trimmed
                .split_once('=')
                .is_some_and(|(key, _)| key.trim().eq_ignore_ascii_case(name));
        if is_option {
            out.push_str(&line);
            out.push('\n');
            replaced = true;
        } else {
            out.push_str(old);
            out.push('\n');
        }
    }
    if !replaced {
        out.push_str(&format!("\n{line}\n"));
    }
    if let Err(e) = std::fs::write(&path, out) {
        log(&format!("settings: could not write first-person.ini: {e}"));
    }
}

/// The first `name=value` line that is not a comment.
fn find_value<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with(';') || line.starts_with('#') {
            continue;
        }
        if let Some((key, value)) = line.split_once('=') {
            if key.trim().eq_ignore_ascii_case(name) {
                return Some(value.trim());
            }
        }
    }
    None
}

fn parse_key(value: &str) -> Option<(u16, String)> {
    let raw = value.trim();
    if raw.is_empty() {
        return None;
    }
    let upper = raw.to_ascii_uppercase();
    let name = upper.strip_prefix("VK_").unwrap_or(&upper);

    if let Some(number) = name.strip_prefix('F').and_then(|n| n.parse::<u16>().ok()) {
        if (1..=24).contains(&number) {
            return Some((0x70 + number - 1, format!("F{number}")));
        }
    }

    if name.len() == 1 {
        let c = name.chars().next().unwrap();
        if c.is_ascii_alphanumeric() {
            return Some((c as u16, c.to_string()));
        }
    }

    let named = match name {
        "SPACE" => Some((0x20, "Space")),
        "TAB" => Some((0x09, "Tab")),
        "BACKSPACE" | "BACK" => Some((0x08, "Backspace")),
        "ENTER" | "RETURN" => Some((0x0D, "Enter")),
        "ESC" | "ESCAPE" => Some((0x1B, "Esc")),
        "INSERT" | "INS" => Some((0x2D, "Insert")),
        "DELETE" | "DEL" => Some((0x2E, "Delete")),
        "HOME" => Some((0x24, "Home")),
        "END" => Some((0x23, "End")),
        "PAGEUP" | "PGUP" => Some((0x21, "PgUp")),
        "PAGEDOWN" | "PGDN" => Some((0x22, "PgDn")),
        "LEFT" => Some((0x25, "Left")),
        "UP" => Some((0x26, "Up")),
        "RIGHT" => Some((0x27, "Right")),
        "DOWN" => Some((0x28, "Down")),
        "CAPSLOCK" | "CAPS" => Some((0x14, "CapsLock")),
        "NUMLOCK" => Some((0x90, "NumLock")),
        "SCROLLLOCK" => Some((0x91, "ScrollLock")),
        "PAUSE" => Some((0x13, "Pause")),
        "PRINTSCREEN" | "PRTSC" => Some((0x2C, "PrintScreen")),
        "LEFTMOUSE" | "MOUSE1" => Some((0x01, "Mouse1")),
        "RIGHTMOUSE" | "MOUSE2" => Some((0x02, "Mouse2")),
        "MIDDLEMOUSE" | "MOUSE3" => Some((0x04, "Mouse3")),
        _ => None,
    };
    if let Some((vk, name)) = named {
        return Some((vk, name.to_string()));
    }

    if let Some(hex) = upper.strip_prefix("0X") {
        if let Ok(vk) = u16::from_str_radix(hex, 16) {
            if (1..=0xFE).contains(&vk) {
                return Some((vk, format!("0x{vk:02X}")));
            }
        }
    }
    None
}

fn parse_fov(value: &str) -> Option<f32> {
    let value: f32 = value.trim().parse().ok()?;
    Some(if value > 10.0 { value / 100.0 } else { value })
}

fn parse_bool(value: &str) -> Option<bool> {
    match value.trim().to_ascii_lowercase().as_str() {
        "on" | "yes" | "true" | "1" => Some(true),
        "off" | "no" | "false" | "0" => Some(false),
        _ => None,
    }
}

fn parse_float(value: &str) -> Option<f32> {
    let value: f32 = value.trim().parse().ok()?;
    value.is_finite().then_some(value)
}

/// The menu owns these keys; using one as the toggle would make it unusable.
fn reserved(vk: u16) -> bool {
    matches!(vk, 0x25..=0x28 | 0x0D | 0x1B)
}
