//! The toggle key (F3 by default, from `first-person.ini`) is the mod's only key, and the title
//! never sees it (`crate::iat`).
//!
//! - A tap toggles the title's first-person view.
//! - A hold (about half a second) opens the camera menu, where the FOV multiplier and the live
//!   diagnostics live. While the menu is open, a tap closes it instead of toggling the view.

use std::time::{Duration, Instant};

use windows_sys::Win32::System::Threading::GetCurrentProcessId;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};

use crate::first_person;

pub fn run() {
    let key = crate::settings::key();
    let name = crate::settings::key_name();
    crate::log(&format!(
        "{name}: tap toggles the view; hold (about 0.5 s) opens the camera menu"
    ));
    let hold = Duration::from_millis(500);
    let mut before = false;
    let mut since: Option<Instant> = None;
    // Whether this press already did its thing (opened the menu), so its release does nothing.
    let mut done = false;
    loop {
        if !foreground_is_ours() {
            // Focus left: forget the press, so coming back does not look like a release.
            before = false;
            since = None;
            done = false;
            std::thread::sleep(Duration::from_millis(16));
            continue;
        }

        let down = key_down(key);
        if down && !before {
            since = Some(Instant::now());
            done = false;
        }
        if down && !done && !crate::menu::is_open() && since.is_some_and(|t| t.elapsed() >= hold) {
            done = true;
            crate::menu::open();
            crate::log(&format!("{name} held: the camera menu is open"));
        }
        if !down && before {
            if !done {
                if crate::menu::is_open() {
                    crate::menu::close();
                    crate::log(&format!("{name}: the camera menu is closed"));
                } else {
                    let on = first_person::toggle();
                    crate::log(&format!(
                        "{name}: first-person view {}",
                        if on { "ON" } else { "OFF" }
                    ));
                }
            }
            since = None;
        }
        before = down;
        std::thread::sleep(Duration::from_millis(16));
    }
}

fn key_down(key: u16) -> bool {
    (unsafe { GetAsyncKeyState(i32::from(key)) }) as u16 & 0x8000 != 0
}

/// Whether the front window belongs to this process, so a press in another program is not ours.
fn foreground_is_ours() -> bool {
    let w = unsafe { GetForegroundWindow() };
    if w.is_null() {
        return false;
    }
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(w, &mut pid) };
    pid == unsafe { GetCurrentProcessId() }
}
