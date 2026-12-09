//! The view the mod wants: the toggle key (F3 by default) and the menu set it, and `crate::camera`
//! reads it each frame and drives the title's requested-mode switch. The title's own first-person
//! test is true when the camera component's current mode is 2; asking for mode 2 through the
//! requested field lets the title do the switch itself.

use std::sync::atomic::{
    AtomicBool,
    Ordering::{Acquire, Release},
};

static ON: AtomicBool = AtomicBool::new(false);

/// Switches the view, returning its new state.
pub fn toggle() -> bool {
    let on = !ON.load(Acquire);
    ON.store(on, Release);
    on
}

/// Sets the view from the menu, returning the state stored.
pub fn set(on: bool) -> bool {
    ON.store(on, Release);
    on
}

pub fn on() -> bool {
    ON.load(Acquire)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn set_and_toggle_keep_one_state() {
        set(false);
        assert!(!on());
        assert!(toggle());
        assert!(on());
        assert!(!toggle());
        assert!(!on());
        assert!(set(true));
        assert!(on());
        set(false);
        assert!(!on());
    }
}
