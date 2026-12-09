//! The per-context look range.
//!
//! The title clamps the first-person pitch to about 80°/85° on foot and to about 28.6°/45.8°
//! while in a vehicle. The clamp itself is not a field in the player or camera objects (5.10), so
//! the mod scales the camera's final pitch instead:
//!
//! ```text
//! p' = p * wanted_limit / title_limit
//! ```
//!
//! Straight ahead stays straight ahead, the title's plateau maps to the wanted limit, and the
//! whole range is stretched. The rotation is applied to the final rendered camera frame in
//! `frame::apply_rotation`, so it reaches the screen and frame generation exactly like the
//! position and FOV hooks.
//!
//! The context is chosen from the ped's vehicle component when it can be read; that is the seat
//! the title itself records. The raw FOV is the fallback (a vehicle sits near 43°, on foot near
//! 54°), with two degrees of hysteresis so a value on the split does not flap. Scaling stays on
//! while the context is known: an unstable FOV only delays a *change* of context, so a transient
//! FOV cannot switch the view between raw and scaled and make it jump.

use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

use crate::settings;
use crate::{head, log, vehicle};

/// Whether a scaled range is in force, and which context it is for. Read by the frame hook on the
/// frame-copying thread, written by the camera loop.
static ACTIVE: AtomicBool = AtomicBool::new(false);
static VEHICLE: AtomicBool = AtomicBool::new(false);

/// The context last seen, for the mode-change log line.
pub struct Look {
    vehicle: Option<bool>,
    pending_fov: f32,
    stable: u32,
    /// The ped's seat, refreshed a few times a second; `None` when it could not be read.
    seat: Option<bool>,
    poll: u32,
}

/// At 2 ms a tick, about a quarter second of steady FOV before the FOV fallback is trusted.
const STABLE_TICKS: u32 = 120;
/// How often the ped's vehicle component is read: 16 ticks, about 32 ms.
const POLL_TICKS: u32 = 16;

impl Look {
    pub const fn new() -> Look {
        Look {
            vehicle: None,
            pending_fov: 0.0,
            stable: 0,
            seat: None,
            poll: 0,
        }
    }

    /// One camera-loop tick, while the view is held in first person. Chooses the context and tells
    /// the frame hook which limits to use.
    pub fn tick(&mut self, base: usize) {
        let Some(player) = head::player(base) else {
            return;
        };
        let Some(fov) = head::camera_fov(player) else {
            return;
        };
        if !(1.0..170.0).contains(&fov) {
            return;
        }

        // A FOV that moved is not trusted until it has settled; the context already in force is
        // kept in the meantime.
        if (fov - self.pending_fov).abs() > 0.25 {
            self.pending_fov = fov;
            self.stable = 0;
        } else {
            self.stable = self.stable.saturating_add(1);
        }

        if self.poll % POLL_TICKS == 0 {
            self.seat = vehicle::in_vehicle(base);
        }
        self.poll = self.poll.wrapping_add(1);

        let split = settings::look_vehicle_fov();
        let by_fov = match self.vehicle {
            Some(true) => fov < split + 2.0,
            Some(false) => fov < split - 2.0,
            None => fov < split,
        };
        let (context, source) = match self.seat {
            Some(seat) => (seat, "seat"),
            None => {
                // The FOV fallback is only trusted once it has held still; until then, an
                // existing context continues so the scale does not blink off.
                match self.vehicle {
                    Some(known) if self.stable < STABLE_TICKS => (known, "FOV fallback, held"),
                    _ if self.vehicle.is_none() && self.stable < STABLE_TICKS => return,
                    _ => (by_fov, "FOV fallback"),
                }
            }
        };

        ACTIVE.store(true, Relaxed);
        VEHICLE.store(context, Relaxed);
        if self.vehicle != Some(context) {
            self.vehicle = Some(context);
            let (_, _, down, up) = limits(context);
            log(&format!(
                "look: {} view (raw FOV {:.1}, {source}); down {:.1} deg, up {:.1} deg",
                if context { "vehicle" } else { "on foot" },
                fov,
                down,
                up
            ));
        }
    }

    /// Stops the scaling and forgets the context, so re-entering first person logs it afresh.
    pub fn reset(&mut self) {
        self.vehicle = None;
        self.pending_fov = 0.0;
        self.stable = 0;
        self.seat = None;
        self.poll = 0;
        ACTIVE.store(false, Relaxed);
    }
}

/// The title's limit, the wanted limit, and the context label for one mode.
pub fn limits(vehicle: bool) -> (f32, f32, f32, f32) {
    if vehicle {
        (
            settings::LOOK_VEHICLE_BASE_DOWN,
            settings::LOOK_VEHICLE_BASE_UP,
            settings::look_vehicle_down(),
            settings::look_vehicle_up(),
        )
    } else {
        (
            settings::LOOK_FOOT_BASE_DOWN,
            settings::LOOK_FOOT_BASE_UP,
            settings::look_foot_down(),
            settings::look_foot_up(),
        )
    }
}

/// The view pitch after the look scale, for the head-follow offset shape. `down` is in radians,
/// positive down and negative up; it is clipped to the title's range first, like the frame hook.
pub fn scaled_down(down: f32) -> f32 {
    let Some(vehicle) = context() else {
        return down;
    };
    let (base_down, base_up, wanted_down, wanted_up) = limits(vehicle);
    let base_down_rad = base_down.to_radians();
    let base_up_rad = base_up.to_radians();
    // Hold the pitch to the title's range for this context. A frame past it means the context is
    // not this one, but clamping keeps the scale continuous: the view stays at the wanted limit
    // instead of switching back to the raw pitch and jumping.
    let down = down.clamp(-base_up_rad, base_down_rad);
    if down >= 0.0 {
        if base_down > 0.0 {
            down * wanted_down / base_down
        } else {
            down
        }
    } else if base_up > 0.0 {
        down * wanted_up / base_up
    } else {
        down
    }
}

/// The context in force, if any. Called by the final-frame hook.
pub fn context() -> Option<bool> {
    ACTIVE.load(Relaxed).then(|| VEHICLE.load(Relaxed))
}
