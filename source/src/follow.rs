//! Optional head-follow camera position.
//!
//! When enabled, the rendered first-person camera is anchored to the head every tick, at a
//! configurable forward/upward offset. The offset slides forward as the view pitches down, which
//! is the shape the title itself uses; the ends are adjustable in the menu and the ini, and each
//! view can add its own delta. Near the horizon, a configurable leniency keeps part of the title's
//! own camera position, so the native lateral/over-shoulder behaviour is not lost; it fades to the
//! strict head anchor as the view pitches away. A per-view shoulder-swing radius can also carry the
//! eye point around the neck as the view turns, which gives the sideways eye movement of a look
//! over the shoulder without a constant offset. This also covers the idle animations that
//! otherwise drop the camera onto the head or the body centre and expose the neck cut.
//!
//! The correction reads the head through `crate::head` and publishes the target world position to
//! `crate::frame`, which replaces the position row of the final rendered camera frame. Writing the
//! camera object view or the player copy does not work: the title recomputes both before the frame
//! copy that reaches the screen. Rotation is deliberately not touched: the measurements show the
//! camera's yaw staying independent of the body, and tilting it with the head would add the idle
//! animation's head movement to the view.

use crate::frame;
use crate::head;
use crate::log;
use crate::settings;

/// State kept between ticks. The offset is in world space relative to the head, so the head can
/// keep moving while the offset smoothly reaches its target.
pub struct Follow {
    offset: Option<[f32; 3]>,
}

impl Follow {
    pub const fn new() -> Follow {
        Follow { offset: None }
    }

    /// Drops the correction state. Called when the view is not held first person.
    pub fn reset(&mut self) {
        self.offset = None;
        frame::publish(None);
    }

    /// One camera-loop tick. `dt` is the time since the previous tick, in seconds.
    pub fn tick(&mut self, base: usize, dt: f32) {
        if !settings::head_follow() {
            self.offset = None;
            frame::publish(None);
            return;
        }
        let Some(player) = head::player(base) else {
            self.offset = None;
            frame::publish(None);
            return;
        };
        let (Some(pose), Some(camera), Some(axes)) = (
            head::pose(base),
            head::camera_position(base, player),
            head::camera_axes(base, player),
        ) else {
            self.offset = None;
            frame::publish(None);
            return;
        };

        // Keep the signed pitch for the leniency band; the offset shape below only needs down.
        let pitch = axes.down;
        let down = pitch.clamp(0.0, std::f32::consts::FRAC_PI_2);
        // The offset shape follows the view the screen shows, not the title's clamped pitch.
        let view_down = crate::look::scaled_down(down).clamp(0.0, std::f32::consts::FRAC_PI_2);
        let down_factor = ((view_down.to_degrees() - 20.0) / 60.0).clamp(0.0, 1.0);

        // Per-view values are the base setting plus that page's delta.
        let vehicle = crate::look::context().unwrap_or(false);
        let forward = settings::head_forward_for(vehicle);
        let up = settings::head_up_for(vehicle);

        // The title's healthy offset slides from mostly upward at level to mostly forward when
        // the view pitches down. Match that shape, using the configured values as the ends.
        let mut target = add(
            scale(pose.forward, forward * down_factor),
            [0.0, 0.0, up * (1.0 - 0.5 * down_factor)],
        );

        // Near the horizon, keep a configurable amount of the title's own offset. That is the
        // native lateral/over-shoulder behaviour; the strict head anchor takes over as the view
        // pitches away, which is where it fixes the neck hole. The blend is in head-relative
        // offsets, never in world positions: mixing a world position into this lerp throws the
        // camera by the map coordinates, which grows with distance from the origin. A camera
        // reading far from the head is a transition or third-person copy, not an eye offset, so
        // it is not blended in.
        let native_offset = sub(camera, pose.pos);
        let native = if length(native_offset) <= 1.0 {
            native_offset
        } else {
            target
        };
        // The leniency follows the pitch the screen shows: the scaled down angle, or the raw up
        // angle (the down shape clamps up to zero).
        let visible_pitch = if pitch >= 0.0 { view_down } else { pitch };
        let leniency =
            settings::head_leniency(vehicle) * horizon_weight(visible_pitch.to_degrees());
        target = lerp(target, native, leniency);

        // The eye sits a radius in front of the neck. Turning the view away from the body carries
        // that point around the neck's vertical axis: it moves sideways and draws back toward the
        // neck, which is the eye movement of a real look over the shoulder. It is added after the
        // leniency blend so a high leniency cannot cancel it, and both terms are zero when the
        // view looks along the body, so straight ahead stays centred. Pure vector math on the
        // head and camera rows already read above; no extra camera work.
        let swing = settings::head_swing(vehicle);
        if swing > 0.0 {
            if let Some(heading) = axes.heading {
                target = add(target, swing_offset(pose.forward, heading, swing));
            }
        }

        if self.offset.is_none() {
            // Start from where the title put the camera, so enabling the option does not snap.
            // Right after a view switch that copy can still be the old third-person camera; a
            // reading that far from the head is not an eye offset, so start at the target instead.
            let current = sub(camera, pose.pos);
            let start = if length(current) <= 1.0 {
                current
            } else {
                target
            };
            self.offset = Some(start);
            log(&format!(
                "head follow: position active from {:.3} m (down {:.0} deg; fwd {forward:.2}, up {up:.2} m; leniency {:.0}%, swing {swing:.2} m)",
                length(start),
                view_down.to_degrees(),
                leniency * 100.0
            ));
        }

        let alpha = (1.0 - (-settings::head_rate() * dt).exp()).clamp(0.0, 1.0);
        let offset = lerp(self.offset.unwrap(), target, alpha);
        self.offset = Some(offset);
        frame::publish(Some(add(pose.pos, offset)));
    }
}

fn add(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn scale(v: [f32; 3], by: f32) -> [f32; 3] {
    [v[0] * by, v[1] * by, v[2] * by]
}

fn length(v: [f32; 3]) -> f32 {
    (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt()
}

fn lerp(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

/// 1 at a level view, falling smoothly to 0 by about 35 degrees away from the horizon (up or
/// down). The leniency is only meant to keep the title's own position near level.
fn horizon_weight(pitch_degrees: f32) -> f32 {
    let t = ((pitch_degrees.abs() - 5.0) / 30.0).clamp(0.0, 1.0);
    1.0 - t * t * (3.0 - 2.0 * t)
}

/// How far the eye moves as it swings around the neck's vertical axis by the view's yaw relative
/// to the body. Zero when the view looks along the body, so a centred view stays centred; a look
/// to the body's right moves it right and draws it back toward the neck. `body` and `heading` are
/// flat unit vectors and `swing` is the eye radius in metres.
fn swing_offset(body: [f32; 3], heading: [f32; 3], swing: f32) -> [f32; 3] {
    // The body's right on the horizon, matching `right = forward x world up`.
    let right = [body[1], -body[0], 0.0];
    let along = heading[0] * body[0] + heading[1] * body[1];
    let across = heading[0] * right[0] + heading[1] * right[1];
    let yaw = across.atan2(along);
    let lateral = swing * yaw.sin();
    let pull = swing * (yaw.cos() - 1.0);
    [
        right[0] * lateral + body[0] * pull,
        right[1] * lateral + body[1] * pull,
        0.0,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: [f32; 3], b: [f32; 3]) -> bool {
        (0..3).all(|i| (a[i] - b[i]).abs() < 1e-5)
    }

    #[test]
    fn swing_is_zero_along_the_body() {
        let body = [0.0, 1.0, 0.0];
        assert!(close(swing_offset(body, body, 0.1), [0.0; 3]));
    }

    #[test]
    fn swing_moves_toward_the_look_side_and_back() {
        let body = [0.0, 1.0, 0.0];
        // Looking to the body's right: eye moves right and back toward the neck.
        assert!(close(
            swing_offset(body, [1.0, 0.0, 0.0], 0.1),
            [0.1, -0.1, 0.0]
        ));
        // The opposite side mirrors it.
        assert!(close(
            swing_offset(body, [-1.0, 0.0, 0.0], 0.1),
            [-0.1, -0.1, 0.0]
        ));
        // Looking straight back only draws the eye back; no lateral term.
        assert!(close(
            swing_offset(body, [0.0, -1.0, 0.0], 0.1),
            [0.0, -0.2, 0.0]
        ));
    }

    #[test]
    fn horizon_weight_is_one_at_level_and_zero_away() {
        assert!((horizon_weight(0.0) - 1.0).abs() < 1e-6);
        assert!(horizon_weight(35.0).abs() < 1e-6);
        assert!(horizon_weight(-40.0).abs() < 1e-6);
    }
}
