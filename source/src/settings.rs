//! `first-person.ini` beside the DLL: the toggle key and the first-person FOV multiplier.
//!
//! The file is written with every option and a short comment when it is missing, and an option
//! missing from an older file is appended, so what can be set is always visible. The key is
//! `F3` unless the file names another: a name (`F8`, `Insert`, `A`, `0`, ...) or a virtual-key
//! code (`0x78`). Changing it is the way out of a collision with another mod.
//!
//! The menu keeps the FOV value here too, and rewrites only that line, so a custom key survives.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU16, Ordering::Relaxed};
use std::sync::OnceLock;

use crate::log;

/// F3, the default toggle.
const DEFAULT_KEY: u16 = 0x72;

static KEY: AtomicU16 = AtomicU16::new(DEFAULT_KEY);
static KEY_NAME: OnceLock<String> = OnceLock::new();

/// The configured toggle key as a Windows virtual-key code.
pub fn key() -> u16 {
    KEY.load(Relaxed)
}

/// The configured key's name, for the log and the menu.
pub fn key_name() -> &'static str {
    KEY_NAME.get().map(String::as_str).unwrap_or("F3")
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

/// The menu owns these keys; using one as the toggle would make it unusable.
fn reserved(vk: u16) -> bool {
    matches!(vk, 0x25..=0x28 | 0x0D | 0x1B)
}
