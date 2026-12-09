//! Read-only diagnostics for the look-angle restriction.
//!
//! The title's first-person camera can look much further down on foot than while sitting in a
//! vehicle. The log shows the rendered camera stopping at a clean plateau in those states. To find
//! out where that angle is kept, this scans the player, ped, camera object and camera component for
//! a float that equals the camera's current pitch (in radians or degrees, either sign).
//!
//! A field that tracks the pitch is a candidate for the clamped look state. Fields that only
//! appear once are random float coincidences and are not logged: a candidate has to match on two
//! samples before it is written down. The scan is read-only; it never writes the title's memory.

use std::sync::Mutex;

use crate::mem;

/// A field that has matched the camera pitch at least twice.
struct Candidate {
    region: u8,
    offset: u32,
    hits: u32,
}

/// Every region is sampled from its object base; the sizes cover the fields this build keeps the
/// camera and player state in.
const REGIONS: [(&str, usize); 4] = [
    ("player", 0x2000),
    ("ped", 0x4000),
    ("camera", 0xC00),
    ("component", 0x100),
];

/// The largest region, and the buffer one scan uses.
const MAX_REGION: usize = 0x4000;
/// A field must match on this many samples before it is logged.
const MIN_HITS: u32 = 2;
/// At most this many candidates are reported at once.
const MAX_REPORT: usize = 8;

static CANDIDATES: Mutex<Vec<Candidate>> = Mutex::new(Vec::new());

/// Scans the four regions for the camera's current pitch. `pitch` is `GET_GAMEPLAY_CAM_ROT(2).x`
/// in radians, which is negative when the camera looks down.
pub fn pitch_fields(player: usize, ped: usize, camera: usize, component: usize, pitch: f32) {
    if !pitch.is_finite() || pitch.abs() < 0.09 {
        // Near level every zero float matches; the useful states are the pitched ones.
        return;
    }
    let degrees = pitch.to_degrees();
    let targets = [pitch, -pitch, degrees, -degrees];
    let tolerance = |value: f32| {
        if value.abs() > 3.0 {
            0.5 // a degree value
        } else {
            0.01 // a radian value
        }
    };

    let mut buf = vec![0u8; MAX_REGION];
    let mut found: Vec<(u8, u32)> = Vec::new();
    for (ri, &(_, len)) in REGIONS.iter().enumerate() {
        let base = match ri {
            0 => player,
            1 => ped,
            2 => camera,
            _ => component,
        };
        if base < 0x1_0000 || len > buf.len() {
            continue;
        }
        if !mem::bytes(base, &mut buf[..len]) {
            continue;
        }
        for i in (0..=len - 4).step_by(4) {
            let v = f32::from_le_bytes([buf[i], buf[i + 1], buf[i + 2], buf[i + 3]]);
            if !v.is_finite() || v.abs() < 0.02 || v.abs() > 1000.0 {
                continue;
            }
            let tol = tolerance(v);
            if targets.iter().any(|t| (v - t).abs() <= tol)
                && !is_transform_lane(ri as u8, i as u32)
            {
                found.push((ri as u8, i as u32));
            }
        }
    }

    let mut candidates = CANDIDATES.lock().unwrap_or_else(|e| e.into_inner());
    for &(region, offset) in &found {
        match candidates
            .iter_mut()
            .find(|c| c.region == region && c.offset == offset)
        {
            Some(c) => c.hits = c.hits.saturating_add(1),
            None => {
                // One-off float coincidences must not push the real field out of the list.
                if candidates.len() >= 64 {
                    candidates.retain(|c| c.hits >= MIN_HITS);
                    if candidates.len() >= 64 {
                        continue;
                    }
                }
                candidates.push(Candidate {
                    region,
                    offset,
                    hits: 1,
                });
            }
        }
    }
    let mut lines = Vec::new();
    for c in candidates.iter().filter(|c| c.hits >= MIN_HITS) {
        let base = match c.region {
            0 => player,
            1 => ped,
            2 => camera,
            _ => component,
        };
        let Some(v) = mem::u32(base + c.offset as usize).map(f32::from_bits) else {
            continue;
        };
        let region = REGIONS[c.region as usize].0;
        lines.push(format!("{region}+{:#x}={v:.4}", c.offset));
        if lines.len() == MAX_REPORT {
            break;
        }
    }
    if !lines.is_empty() {
        crate::log(&format!("head probe: pitch fields {}", lines.join(" ")));
    }
}

/// The camera's own forward-row Z is `-sin(pitch)`, which is close to the pitch angle itself
/// around 20°, and would otherwise be reported as a stored pitch.
fn is_transform_lane(region: u8, offset: u32) -> bool {
    match region {
        0 => offset == 0x198,               // player camera forward row, Z
        2 => matches!(offset, 0x38 | 0xE8), // camera view A / B forward row, Z
        _ => false,
    }
}

/// The player/ped/component state bytes that may name the current camera mode. Logged next to the
/// pitch so a vehicle span can be told from an on-foot one in the same run.
pub fn state(player: usize, ped: usize, component: usize) {
    let byte = |at: usize| mem::u8(at).map_or_else(|| "?".to_string(), |v| format!("{v:02X}"));
    let word = |at: usize| mem::u32(at).map_or_else(|| "?".to_string(), |v| format!("{v}"));
    crate::log(&format!(
        "head probe: state player +131={} ped +131={} +258={} +25E={} +2154={}; component +AC={} +B0={} +D1={}",
        byte(player + 0x131),
        byte(ped + 0x131),
        word(ped + 0x258),
        byte(ped + 0x25E),
        word(ped + 0x2154),
        word(component + 0xAC),
        word(component + 0xB0),
        byte(component + 0xD1),
    ));
}
