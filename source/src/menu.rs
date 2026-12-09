//! The mod's camera menu, opened by holding the toggle key (F3 by default). It is a small window
//! of its own laid over the title window (topmost, never focused, mouse passes through), drawn with
//! plain Windows drawing. It never touches the title's renderer, so it is the same on every runtime
//! and cannot upset D3D12.
//!
//! The pattern and the look come from `protagonist-swap` (GPL-3.0-or-later, this project): a
//! layered window over the title's top left, a GDI picture buffer so a repaint never flickers, and
//! only edges of keys so a held one does not repeat by accident.
//!
//! Keys while open: Up/Down chooses a row, Left/Right changes it, Enter does the row's action,
//! Escape or a tap of the toggle key closes. The toggle key itself is read by `crate::input`; a
//! tap toggles the view, a hold opens this.
//!
//! **Camera modes** is a page per context, like `protagonist-swap`'s morph screen: a Mode row at
//! the top, Left/Right on it (or Page Up/Down anywhere) switches between **On foot** and
//! **Vehicle**, Up/Down chooses a value row, Left/Right changes that value, Enter resets it, and
//! Backspace goes back to the main rows. A page is a list of value rows, so another native camera
//! value (a radial/lateral over-shoulder offset, say) only adds a row and a setting.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, ClientToScreen, CreateCompatibleBitmap, CreateCompatibleDC, CreateFontW,
    CreatePen, CreateRoundRectRgn, CreateSolidBrush, DeleteDC, DeleteObject, EndPaint, FillRect,
    GetTextExtentPoint32W, InvalidateRect, RoundRect, SelectObject, SetBkMode, SetPixelV,
    SetTextColor, SetWindowRgn, TextOutW, HDC, PAINTSTRUCT, PS_SOLID, SRCCOPY, TRANSPARENT,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::GetCurrentProcessId;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, VK_BACK, VK_DOWN, VK_ESCAPE, VK_LEFT, VK_NEXT, VK_PRIOR, VK_RETURN, VK_RIGHT,
    VK_UP,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, EnumWindows, GetClientRect,
    GetForegroundWindow, GetWindowThreadProcessId, IsWindowVisible, MsgWaitForMultipleObjects,
    PeekMessageW, RegisterClassW, SetLayeredWindowAttributes, SetWindowPos, ShowWindow,
    TranslateMessage, HWND_TOPMOST, LWA_ALPHA, MSG, PM_REMOVE, QS_ALLINPUT, SWP_NOACTIVATE,
    SWP_SHOWWINDOW, SW_HIDE, WM_PAINT, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};

use crate::camera;
use crate::{first_person, fov};

static OPEN: AtomicBool = AtomicBool::new(false);
static ROW: AtomicUsize = AtomicUsize::new(0);
/// The screen: 0 the main rows, 1 the camera-mode pages.
static SCREEN: AtomicUsize = AtomicUsize::new(0);
/// The camera-mode page: 0 on foot, 1 vehicle.
static MODE: AtomicUsize = AtomicUsize::new(0);
static OVERLAY: AtomicUsize = AtomicUsize::new(0);

pub fn is_open() -> bool {
    OPEN.load(Relaxed)
}

pub fn open() {
    SCREEN.store(0, Relaxed);
    ROW.store(0, Relaxed);
    OPEN.store(true, Relaxed);
}

pub fn close() {
    SCREEN.store(0, Relaxed);
    OPEN.store(false, Relaxed);
}

// The colours: the same neutral ramp as protagonist-swap's menu, with its pink as the accent.
const PAGE: u32 = rgb(0x14, 0x14, 0x15);
const CARD: u32 = rgb(0x19, 0x19, 0x1B);
const RAISED: u32 = rgb(0x23, 0x23, 0x25);
const HAIR: u32 = rgb(0x25, 0x25, 0x26);
const SHINE: u32 = rgb(0x30, 0x30, 0x32);
const DOTS: u32 = rgb(0x37, 0x37, 0x39);
const TEXT: u32 = rgb(0xED, 0xED, 0xED);
const SECOND: u32 = rgb(0xA1, 0xA1, 0xA6);
const MUTED: u32 = rgb(0x85, 0x85, 0x8B);
const ACCENT: u32 = rgb(0xE0, 0x38, 0x7F);

const fn rgb(r: u8, g: u8, b: u8) -> u32 {
    r as u32 | (g as u32) << 8 | (b as u32) << 16
}

const WIDTH: i32 = 560;
const HEAD_H: i32 = 44;
const EDGE: i32 = 20;
const ROW_H: i32 = 32;
const MAIN_ROWS: usize = 8;
/// The tallest screen (the vehicle page has more rows than the main menu), for the window
/// height and the diagnostics panel.
const LAYOUT_ROWS: usize = 10;
const DIAG_T: i32 = HEAD_H + 8 + LAYOUT_ROWS as i32 * ROW_H + 8;
const DIAG_H: i32 = 136;
const FOOT_H: i32 = 40;
const HEIGHT: i32 = DIAG_T + DIAG_H + FOOT_H;

const ROW_FIRST: usize = 0;
const ROW_FOV: usize = 1;
const ROW_HEAD: usize = 2;
const ROW_FORWARD: usize = 3;
const ROW_UP: usize = 4;
const ROW_CAMERA: usize = 5;
const ROW_PROBE: usize = 6;
const ROW_DUMP: usize = 7;

const MODE_FOOT: usize = 0;
const MODE_VEHICLE: usize = 1;
const MODE_COUNT: usize = 2;

/// One row of a camera-mode page. The page is the context: on foot or vehicle.
#[derive(Clone, Copy, PartialEq, Eq)]
enum CameraRow {
    /// The page selector itself; Left/Right switches pages.
    Mode,
    FootDown,
    FootUp,
    VehicleDown,
    VehicleUp,
    VehicleFov,
    /// Per-view deltas over the base FOV and head offsets.
    FovDelta,
    ForwardDelta,
    UpDelta,
    /// How much of the title's own position to keep near the horizon.
    Leniency,
    /// Eye radius in front of the neck, carried around it as the view turns.
    Swing,
    /// Puts every value on this page back to the title's own.
    Reset,
}

fn screen_index() -> usize {
    SCREEN.load(Relaxed)
}

fn mode() -> usize {
    MODE.load(Relaxed).min(MODE_COUNT - 1)
}

fn mode_name(mode: usize) -> &'static str {
    if mode == MODE_VEHICLE {
        "Vehicle"
    } else {
        "On foot"
    }
}

/// The rows of one camera-mode page. Adding a per-mode value (a radial offset, say) means one more
/// variant here and one more row in the page's list; the input and drawing loops do not change.
fn camera_rows() -> Vec<CameraRow> {
    let mut rows = vec![CameraRow::Mode];
    if mode() == MODE_VEHICLE {
        rows.extend([
            CameraRow::VehicleDown,
            CameraRow::VehicleUp,
            CameraRow::VehicleFov,
        ]);
    } else {
        rows.extend([CameraRow::FootDown, CameraRow::FootUp]);
    }
    rows.extend([
        CameraRow::FovDelta,
        CameraRow::ForwardDelta,
        CameraRow::UpDelta,
        CameraRow::Leniency,
        CameraRow::Swing,
    ]);
    rows.push(CameraRow::Reset);
    rows
}

fn rows() -> usize {
    if screen_index() == 0 {
        MAIN_ROWS
    } else {
        camera_rows().len()
    }
}

/// Head-offset step for one Left/Right press.
const HEAD_STEP: f32 = 0.02;
/// FOV-multiplier step for one Left/Right press on a page's FOV delta.
const FOV_DELTA_STEP: f32 = 0.05;
/// Horizon-leniency step for one Left/Right press.
const LENIENCY_STEP: f32 = 0.10;
/// Shoulder-swing radius step for one Left/Right press.
const SWING_STEP: f32 = 0.02;

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

#[derive(Clone, Copy)]
enum At {
    Left,
    Right,
    Middle,
}

/// What the menu is drawn with: the place to draw, and its fonts.
struct Draw {
    dc: HDC,
    name: *mut core::ffi::c_void,
    normal: *mut core::ffi::c_void,
    small: *mut core::ffi::c_void,
    mono: *mut core::ffi::c_void,
}

impl Draw {
    fn fill(&self, r: RECT, color: u32) {
        // SAFETY: plain drawing on our own memory DC.
        unsafe {
            let b = CreateSolidBrush(color);
            FillRect(self.dc, &r, b);
            DeleteObject(b);
        }
    }

    /// A rectangle with round corners, filled, with a one-pixel edge if one is given.
    fn round(&self, r: RECT, radius: i32, color: u32, edge: Option<u32>) {
        // SAFETY: the brush and pen are ours and put back before they are deleted.
        unsafe {
            let (brush, pen) = (
                CreateSolidBrush(color),
                CreatePen(PS_SOLID, 1, edge.unwrap_or(color)),
            );
            let (b0, p0) = (SelectObject(self.dc, brush), SelectObject(self.dc, pen));
            RoundRect(
                self.dc,
                r.left,
                r.top,
                r.right,
                r.bottom,
                radius * 2,
                radius * 2,
            );
            SelectObject(self.dc, b0);
            SelectObject(self.dc, p0);
            DeleteObject(brush);
            DeleteObject(pen);
        }
    }

    fn size(&self, s: &str, font: *mut core::ffi::c_void) -> (i32, i32) {
        let w = wide(s);
        let mut size = SIZE { cx: 0, cy: 0 };
        // SAFETY: as above.
        unsafe {
            SelectObject(self.dc, font);
            GetTextExtentPoint32W(self.dc, w.as_ptr(), w.len() as i32, &mut size);
        }
        (size.cx, size.cy)
    }

    /// Text in the middle of a box's height, at its left, its right or its middle. Returns the
    /// text's width.
    fn text(&self, r: RECT, at: At, s: &str, color: u32, font: *mut core::ffi::c_void) -> i32 {
        let (cx, cy) = self.size(s, font);
        let x = match at {
            At::Left => r.left,
            At::Right => r.right - cx,
            At::Middle => r.left + (r.right - r.left - cx) / 2,
        };
        let w = wide(s);
        // SAFETY: as above.
        unsafe {
            SetTextColor(self.dc, color);
            TextOutW(
                self.dc,
                x,
                r.top + (r.bottom - r.top - cy) / 2,
                w.as_ptr(),
                w.len() as i32,
            );
        }
        cx
    }

    /// The place chosen: a raised surface with a lighter top edge, and the accent's tick.
    fn chosen(&self, r: RECT) {
        self.round(r, 4, RAISED, None);
        self.fill(
            RECT {
                left: r.left + 3,
                top: r.top,
                right: r.right - 3,
                bottom: r.top + 1,
            },
            SHINE,
        );
        let mid = (r.top + r.bottom) / 2;
        self.fill(
            RECT {
                left: r.left,
                top: mid - 8,
                right: r.left + 2,
                bottom: mid + 8,
            },
            ACCENT,
        );
    }

    /// A row: its name at the left, its value at the right, dots between.
    fn row(&self, r: RECT, name: &str, value: &str, here: bool) {
        if here {
            self.chosen(r);
        }
        let inner = RECT {
            left: r.left + 12,
            top: r.top,
            right: r.right - 12,
            bottom: r.bottom,
        };
        let left = inner.left
            + self.text(
                inner,
                At::Left,
                name,
                if here { TEXT } else { SECOND },
                self.normal,
            );
        let right = inner.right
            - self.text(
                inner,
                At::Right,
                value,
                if here { TEXT } else { SECOND },
                self.normal,
            );
        let y = (r.top + r.bottom) / 2 + 4;
        let mut x = left + 12;
        while x < right - 12 {
            // SAFETY: as above.
            unsafe { SetPixelV(self.dc, x, y, DOTS) };
            x += 3;
        }
    }

    fn keycap(&self, x: i32, y: i32, label: &str) -> i32 {
        let w = (self.size(label, self.small).0 + 12).max(20);
        let r = RECT {
            left: x,
            top: y,
            right: x + w,
            bottom: y + 20,
        };
        self.round(r, 4, RAISED, Some(HAIR));
        self.text(r, At::Middle, label, SECOND, self.small);
        x + w
    }

    /// Keycaps and what they do, from `x` on. Returns the place after it.
    fn hint(&self, x: i32, y: i32, keys: &[&str], what: &str) -> i32 {
        let mut x = x;
        for (n, key) in keys.iter().enumerate() {
            x = self.keycap(x + if n == 0 { 0 } else { 2 }, y, key);
        }
        x += 6;
        x + self.text(
            RECT {
                left: x,
                top: y,
                right: WIDTH,
                bottom: y + 20,
            },
            At::Left,
            what,
            MUTED,
            self.small,
        ) + 16
    }

    fn hint_right(&self, right: i32, y: i32, keys: &[&str], what: &str) {
        let width: i32 = keys
            .iter()
            .map(|k| (self.size(k, self.small).0 + 12).max(20))
            .sum::<i32>()
            + 2 * (keys.len() as i32 - 1)
            + 6
            + self.size(what, self.small).0;
        self.hint(right - width, y, keys, what);
    }
}

unsafe fn paint(hwnd: HWND) {
    let mut ps: PAINTSTRUCT = unsafe { std::mem::zeroed() };
    let screen = unsafe { BeginPaint(hwnd, &mut ps) };
    // Drawn into a picture of our own and put on the window in one piece, so a repaint never
    // shows a half-drawn menu.
    let dc = unsafe { CreateCompatibleDC(screen) };
    let picture = unsafe { CreateCompatibleBitmap(screen, WIDTH, HEIGHT) };
    let before = unsafe { SelectObject(dc, picture) };
    let font = |face: &str, size: i32, weight: i32| {
        let face = wide(&format!("{face}\0"));
        // A height below zero is the size of the letters in pixels.
        unsafe {
            CreateFontW(
                -size,
                0,
                0,
                0,
                weight,
                0,
                0,
                0,
                0,
                0,
                0,
                5,
                0,
                face.as_ptr(),
            )
        }
    };
    let d = Draw {
        dc,
        name: font("Bahnschrift SemiCondensed", 24, 600),
        normal: font("Segoe UI", 14, 400),
        small: font("Segoe UI", 12, 400),
        mono: font("Consolas", 12, 400),
    };
    unsafe { SetBkMode(dc, TRANSPARENT as i32) };

    d.fill(
        RECT {
            left: 0,
            top: 0,
            right: WIDTH,
            bottom: HEIGHT,
        },
        PAGE,
    );
    d.round(
        RECT {
            left: 0,
            top: 0,
            right: WIDTH,
            bottom: HEIGHT,
        },
        16,
        PAGE,
        Some(HAIR),
    );
    d.fill(
        RECT {
            left: 1,
            top: HEAD_H - 1,
            right: WIDTH - 1,
            bottom: HEAD_H,
        },
        HAIR,
    );

    let head = RECT {
        left: EDGE,
        top: 0,
        right: WIDTH - EDGE,
        bottom: HEAD_H,
    };
    let sub = screen_index() == 1;
    d.text(
        head,
        At::Left,
        if sub {
            "First Person  /  Camera modes"
        } else {
            "First Person"
        },
        TEXT,
        d.name,
    );
    let key = crate::settings::key_name();
    if sub {
        d.hint_right(WIDTH - EDGE, 12, &["Backspace", key], "Back / Close");
    } else {
        d.hint_right(WIDTH - EDGE, 12, &[key, "Esc"], "Close");
    }

    let at = ROW.load(Relaxed).min(rows() - 1);
    let rows: Vec<(String, String)> = if sub {
        camera_rows()
            .iter()
            .map(|row| match row {
                CameraRow::Mode => ("Mode".to_string(), mode_name(mode()).to_string()),
                CameraRow::FootDown => (
                    "Look down".to_string(),
                    format!("{:.1} deg", crate::settings::look_foot_down()),
                ),
                CameraRow::FootUp => (
                    "Look up".to_string(),
                    format!("{:.1} deg", crate::settings::look_foot_up()),
                ),
                CameraRow::VehicleDown => (
                    "Look down".to_string(),
                    format!("{:.1} deg", crate::settings::look_vehicle_down()),
                ),
                CameraRow::VehicleUp => (
                    "Look up".to_string(),
                    format!("{:.1} deg", crate::settings::look_vehicle_up()),
                ),
                CameraRow::VehicleFov => (
                    "FOV fallback".to_string(),
                    format!("{:.0} deg", crate::settings::look_vehicle_fov()),
                ),
                CameraRow::FovDelta => {
                    let vehicle = mode() == MODE_VEHICLE;
                    let effective = (fov::scale() + crate::settings::fov_delta(vehicle))
                        .clamp(fov::MIN_SCALE, fov::MAX_SCALE);
                    (
                        "FOV delta".to_string(),
                        format!(
                            "{:+.2} (x{effective:.2})",
                            crate::settings::fov_delta(vehicle)
                        ),
                    )
                }
                CameraRow::ForwardDelta => {
                    let vehicle = mode() == MODE_VEHICLE;
                    (
                        "Forward delta".to_string(),
                        format!(
                            "{:+.2} ({:.2} m)",
                            crate::settings::head_forward_delta(vehicle),
                            crate::settings::head_forward_for(vehicle)
                        ),
                    )
                }
                CameraRow::UpDelta => {
                    let vehicle = mode() == MODE_VEHICLE;
                    (
                        "Up delta".to_string(),
                        format!(
                            "{:+.2} ({:.2} m)",
                            crate::settings::head_up_delta(vehicle),
                            crate::settings::head_up_for(vehicle)
                        ),
                    )
                }
                CameraRow::Leniency => {
                    let vehicle = mode() == MODE_VEHICLE;
                    (
                        "Horizon leniency".to_string(),
                        format!("{:.0}%", crate::settings::head_leniency(vehicle) * 100.0),
                    )
                }
                CameraRow::Swing => {
                    let vehicle = mode() == MODE_VEHICLE;
                    (
                        "Shoulder swing".to_string(),
                        format!("{:.2} m", crate::settings::head_swing(vehicle)),
                    )
                }
                CameraRow::Reset => ("Reset this mode".to_string(), String::new()),
            })
            .collect()
    } else {
        vec![
            (
                "First person".to_string(),
                if first_person::on() { "ON" } else { "OFF" }.to_string(),
            ),
            ("Field of view".to_string(), format!("x{:.2}", fov::scale())),
            (
                "Head follow".to_string(),
                if crate::settings::head_follow() {
                    "ON".to_string()
                } else {
                    "OFF".to_string()
                },
            ),
            (
                "Head forward".to_string(),
                format!("{:.2} m", crate::settings::head_forward()),
            ),
            (
                "Head up".to_string(),
                format!("{:.2} m", crate::settings::head_up()),
            ),
            ("Camera modes".to_string(), "open".to_string()),
            (
                "Head probe".to_string(),
                if crate::settings::probe() {
                    "ON".to_string()
                } else {
                    "OFF".to_string()
                },
            ),
            ("Camera dump".to_string(), "write now".to_string()),
        ]
    };
    for (n, (name, value)) in rows.iter().enumerate() {
        let y = HEAD_H + 8 + n as i32 * ROW_H;
        let r = RECT {
            left: 12,
            top: y,
            right: WIDTH - 12,
            bottom: y + ROW_H,
        };
        d.row(r, name, value, n == at);
    }

    // The live picture of the camera, straight from the loop's last look.
    let diag = RECT {
        left: 12,
        top: DIAG_T,
        right: WIDTH - 12,
        bottom: DIAG_T + DIAG_H,
    };
    d.round(diag, 8, CARD, None);
    let s = camera::snapshot();
    let component = if s.component == 0 {
        "waiting for the camera update".to_string()
    } else if s.valid {
        format!("{:#x}  this build's vtable", s.component)
    } else {
        format!("{:#x}  vtable NOT this build's", s.component)
    };
    let raw = if s.raw_fov > 1.0 {
        format!("{:.1} deg", s.raw_fov)
    } else {
        "not widened yet".to_string()
    };
    let lines: Vec<String> = if sub {
        let vehicle = mode() == MODE_VEHICLE;
        let (base_down, base_up, down, up) = crate::look::limits(vehicle);
        let effective_fov = (fov::scale() + crate::settings::fov_delta(vehicle))
            .clamp(fov::MIN_SCALE, fov::MAX_SCALE);
        vec![
            format!("page {}   raw FOV {raw}", mode_name(mode())),
            format!("wanted down/up {down:.1}/{up:.1} deg (title {base_down:.1}/{base_up:.1})"),
            format!(
                "seat picks the page; FOV fallback {:.1} deg",
                crate::settings::look_vehicle_fov()
            ),
            format!(
                "FOV x{effective_fov:.2}   fwd {:.2}   up {:.2} m   leniency {:.0}%   swing {:.2} m",
                crate::settings::head_forward_for(vehicle),
                crate::settings::head_up_for(vehicle),
                crate::settings::head_leniency(vehicle) * 100.0,
                crate::settings::head_swing(vehicle)
            ),
            if crate::settings::head_follow() {
                "Head offsets apply while Head follow is ON.".to_string()
            } else {
                "Head offsets need Head follow ON.".to_string()
            },
            "Backspace goes back; Esc closes the menu.".to_string(),
        ]
    } else {
        vec![
            format!(
                "mode {}   prev {}   override {}   request {}",
                s.mode, s.prev, s.over, s.request
            ),
            format!(
                "phase {}   want {}   first person {}",
                s.phase,
                if s.want { "on" } else { "off" },
                if first_person::on() { "ON" } else { "OFF" }
            ),
            format!("component {component}"),
            format!(
                "final FOV {:.1} deg   raw {raw}   x{:.2}",
                s.final_fov,
                fov::effective_scale()
            ),
            format!(
                "FOV store {}   log first-person.log",
                if fov::installed() { "hooked" } else { "off" }
            ),
            format!(
                "{}: tap = view   hold = this menu",
                crate::settings::key_name()
            ),
        ]
    };
    for (n, line) in lines.iter().enumerate() {
        let y = diag.top + 10 + n as i32 * 20;
        d.text(
            RECT {
                left: diag.left + 12,
                top: y,
                right: diag.right - 12,
                bottom: y + 20,
            },
            At::Left,
            line,
            if n == 0 { SECOND } else { MUTED },
            d.mono,
        );
    }

    let foot = HEIGHT - 32;
    let mut x = EDGE;
    x = d.hint(x, foot, &["\u{2191}", "\u{2193}"], "Move");
    x = d.hint(x, foot, &["\u{2190}", "\u{2192}"], "Change");
    if sub {
        x = d.hint(x, foot, &["PgUp", "PgDn"], "Mode");
        d.hint(x, foot, &["Enter"], "Reset");
    } else {
        d.hint(x, foot, &["Enter"], "Do");
    }

    unsafe {
        for f in [d.name, d.normal, d.small, d.mono] {
            DeleteObject(f);
        }
        BitBlt(screen, 0, 0, WIDTH, HEIGHT, dc, 0, 0, SRCCOPY);
        SelectObject(dc, before);
        DeleteObject(picture);
        DeleteDC(dc);
        EndPaint(hwnd, &ps);
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if msg == WM_PAINT {
        unsafe { paint(hwnd) };
        return 0;
    }
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

/// The title's window: the largest visible top-level window of this process that is not ours.
fn title_window() -> HWND {
    struct Find {
        pid: u32,
        ours: usize,
        best: HWND,
        area: i64,
    }
    unsafe extern "system" fn each(hwnd: HWND, lparam: LPARAM) -> i32 {
        let f = unsafe { &mut *(lparam as *mut Find) };
        let mut pid = 0;
        unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
        if pid == f.pid && hwnd as usize != f.ours && unsafe { IsWindowVisible(hwnd) } != 0 {
            let mut r: RECT = unsafe { std::mem::zeroed() };
            unsafe { GetClientRect(hwnd, &mut r) };
            let area = i64::from(r.right - r.left) * i64::from(r.bottom - r.top);
            if area > f.area {
                f.area = area;
                f.best = hwnd;
            }
        }
        1
    }
    let mut f = Find {
        pid: unsafe { GetCurrentProcessId() },
        ours: OVERLAY.load(Relaxed),
        best: std::ptr::null_mut(),
        area: 0,
    };
    unsafe { EnumWindows(Some(each), &mut f as *mut Find as LPARAM) };
    f.best
}

fn foreground_is_ours() -> bool {
    let w = unsafe { GetForegroundWindow() };
    if w.is_null() {
        return false;
    }
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(w, &mut pid) };
    pid == unsafe { GetCurrentProcessId() }
}

/// The menu's thread: makes the window, then reads the keys every 16 ms.
pub fn run() {
    let class = wide("FirstPersonMenu\0");
    let wc = WNDCLASSW {
        lpfnWndProc: Some(wndproc),
        hInstance: unsafe { GetModuleHandleW(std::ptr::null()) },
        lpszClassName: class.as_ptr(),
        ..unsafe { std::mem::zeroed() }
    };
    unsafe { RegisterClassW(&wc) };
    let title = wide("First Person\0");
    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            class.as_ptr(),
            title.as_ptr(),
            WS_POPUP,
            0,
            0,
            WIDTH,
            HEIGHT,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            wc.hInstance,
            std::ptr::null(),
        )
    };
    if hwnd.is_null() {
        crate::log("menu: its window could not be made");
        return;
    }
    OVERLAY.store(hwnd as usize, Relaxed);
    unsafe { SetLayeredWindowAttributes(hwnd, 0, 242, LWA_ALPHA) };
    unsafe {
        SetWindowRgn(
            hwnd,
            CreateRoundRectRgn(0, 0, WIDTH + 1, HEIGHT + 1, 32, 32),
            1,
        )
    };
    crate::log(&format!(
        "menu ready: hold {} to open it; a tap toggles the view",
        crate::settings::key_name()
    ));

    let vks = [
        VK_UP, VK_DOWN, VK_LEFT, VK_RIGHT, VK_RETURN, VK_ESCAPE, VK_BACK, VK_PRIOR, VK_NEXT,
    ];
    let mut before = [false; 9];
    let mut shown = false;
    let mut dirty = true;
    let mut frame = 0u64;
    loop {
        frame += 1;
        let mut msg: MSG = unsafe { std::mem::zeroed() };
        while unsafe { PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, PM_REMOVE) } != 0 {
            unsafe {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }

        let front = foreground_is_ours();
        let mut pressed = [false; 9];
        for (i, vk) in vks.iter().enumerate() {
            let down = unsafe { GetAsyncKeyState(i32::from(*vk)) } as u16 & 0x8000 != 0;
            pressed[i] = front && down && !before[i];
            before[i] = down;
        }

        if is_open() && front {
            // Escape closes the whole menu from either screen; Backspace only goes back a level.
            if pressed[5] {
                close();
                dirty = true;
            } else if screen_index() == 1 && pressed[6] {
                SCREEN.store(0, Relaxed);
                ROW.store(ROW_CAMERA, Relaxed);
                crate::log("menu: camera modes closed (back to the main rows)");
                dirty = true;
            }
            if screen_index() == 1 && (pressed[7] || pressed[8]) {
                switch_mode(if pressed[8] { 1 } else { MODE_COUNT - 1 });
                dirty = true;
            }
            let count = rows();
            let at = ROW.load(Relaxed).min(count - 1);
            if pressed[0] {
                ROW.store((at + count - 1) % count, Relaxed);
                dirty = true;
            }
            if pressed[1] {
                ROW.store((at + 1) % count, Relaxed);
                dirty = true;
            }
            if pressed[2] {
                change(-1, &mut dirty);
            }
            if pressed[3] {
                change(1, &mut dirty);
            }
            if pressed[4] {
                enter(&mut dirty);
            }
        } else {
            // A key held while the menu closed is not taken as a fresh press later.
            if !is_open() {
                before = [false; 9];
            }
        }

        let want = is_open() && front;
        if want {
            let window = title_window();
            let mut p = POINT { x: 40, y: 40 };
            if !window.is_null() {
                unsafe { ClientToScreen(window, &mut p) };
            }
            unsafe {
                SetWindowPos(
                    hwnd,
                    HWND_TOPMOST,
                    p.x,
                    p.y,
                    WIDTH,
                    HEIGHT,
                    SWP_NOACTIVATE | SWP_SHOWWINDOW,
                )
            };
            // Live values refresh four times a second; a key marks the picture dirty at once.
            if dirty || !shown || frame % 8 == 0 {
                unsafe { InvalidateRect(hwnd, std::ptr::null(), 0) };
                dirty = false;
            }
        } else if shown {
            unsafe { ShowWindow(hwnd, SW_HIDE) };
        }
        shown = want;

        unsafe { MsgWaitForMultipleObjects(0, std::ptr::null(), 0, 16, QS_ALLINPUT) };
    }
}

fn change(direction: i32, dirty: &mut bool) {
    if screen_index() == 1 {
        change_camera(direction);
        *dirty = true;
        return;
    }
    match ROW.load(Relaxed).min(MAIN_ROWS - 1) {
        ROW_FIRST => {
            let on = direction > 0;
            first_person::set(on);
            crate::log(&format!(
                "menu: first person {}",
                if on { "ON" } else { "OFF" }
            ));
        }
        ROW_FOV => {
            let scale = fov::add(direction as f32 * fov::STEP);
            crate::settings::save_fov(scale);
            crate::log(&format!(
                "menu: FOV multiplier x{scale:.2} (first person only)"
            ));
        }
        ROW_HEAD => {
            let on = direction > 0;
            crate::settings::save_head_follow(on);
            crate::log(&format!(
                "menu: head follow {} (forward {:.2} m, up {:.2} m)",
                if on { "ON" } else { "OFF" },
                crate::settings::head_forward(),
                crate::settings::head_up()
            ));
        }
        ROW_FORWARD => {
            let value = crate::settings::add_head_forward(direction as f32 * HEAD_STEP);
            crate::log(&format!("menu: head forward {value:.2} m"));
        }
        ROW_UP => {
            let value = crate::settings::add_head_up(direction as f32 * HEAD_STEP);
            crate::log(&format!("menu: head up {value:.2} m"));
        }
        ROW_CAMERA => {}
        ROW_PROBE => {
            let on = direction > 0;
            crate::settings::save_probe(on);
            crate::log(&format!(
                "menu: head/camera probe {}",
                if on { "ON" } else { "OFF" }
            ));
        }
        ROW_DUMP => {
            camera::dump_now();
            crate::log("menu: camera fields asked for");
        }
        _ => {}
    }
    *dirty = true;
}

fn enter(dirty: &mut bool) {
    if screen_index() == 1 {
        enter_camera(dirty);
        return;
    }
    match ROW.load(Relaxed).min(MAIN_ROWS - 1) {
        ROW_FIRST => {
            let on = first_person::toggle();
            crate::log(&format!(
                "menu: first person {}",
                if on { "ON" } else { "OFF" }
            ));
        }
        ROW_FOV => {
            let scale = fov::set(1.0);
            crate::settings::save_fov(scale);
            crate::log(&format!("menu: FOV multiplier x{scale:.2} (reset)"));
        }
        ROW_HEAD => {
            let on = !crate::settings::head_follow();
            crate::settings::save_head_follow(on);
            crate::log(&format!(
                "menu: head follow {} (forward {:.2} m, up {:.2} m)",
                if on { "ON" } else { "OFF" },
                crate::settings::head_forward(),
                crate::settings::head_up()
            ));
        }
        ROW_FORWARD => {
            let value = crate::settings::reset_head_forward();
            crate::log(&format!("menu: head forward reset to {value:.2} m"));
        }
        ROW_UP => {
            let value = crate::settings::reset_head_up();
            crate::log(&format!("menu: head up reset to {value:.2} m"));
        }
        ROW_CAMERA => {
            SCREEN.store(1, Relaxed);
            MODE.store(MODE_FOOT, Relaxed);
            ROW.store(0, Relaxed);
            crate::log("menu: camera modes opened on the on-foot page");
        }
        ROW_PROBE => {
            let on = !crate::settings::probe();
            crate::settings::save_probe(on);
            crate::log(&format!(
                "menu: head/camera probe {}",
                if on { "ON" } else { "OFF" }
            ));
        }
        ROW_DUMP => {
            camera::dump_now();
            crate::log("menu: camera fields asked for");
        }
        _ => {}
    }
    *dirty = true;
}

/// Switches camera-mode page and puts the selection on its Mode row, like the morph screen's
/// region change.
fn switch_mode(delta: usize) {
    let next = (mode() + delta) % MODE_COUNT;
    MODE.store(next, Relaxed);
    ROW.store(0, Relaxed);
    crate::log(&format!("menu: camera modes page {}", mode_name(next)));
}

fn change_camera(direction: i32) {
    let rows = camera_rows();
    let row = rows[ROW.load(Relaxed).min(rows.len() - 1)];
    let vehicle = mode() == MODE_VEHICLE;
    let step = direction as f32 * crate::settings::LOOK_STEP;
    match row {
        CameraRow::Mode => switch_mode(if direction > 0 { 1 } else { MODE_COUNT - 1 }),
        CameraRow::FootDown => {
            let value = crate::settings::add_look_foot_down(step);
            crate::log(&format!("menu: on foot look down {value:.1} deg"));
        }
        CameraRow::FootUp => {
            let value = crate::settings::add_look_foot_up(step);
            crate::log(&format!("menu: on foot look up {value:.1} deg"));
        }
        CameraRow::VehicleDown => {
            let value = crate::settings::add_look_vehicle_down(step);
            crate::log(&format!("menu: vehicle look down {value:.1} deg"));
        }
        CameraRow::VehicleUp => {
            let value = crate::settings::add_look_vehicle_up(step);
            crate::log(&format!("menu: vehicle look up {value:.1} deg"));
        }
        CameraRow::VehicleFov => {
            let value = crate::settings::add_look_vehicle_fov(
                direction as f32 * crate::settings::LOOK_FOV_STEP,
            );
            crate::log(&format!("menu: vehicle FOV fallback {value:.0} deg"));
        }
        CameraRow::FovDelta => {
            let value = crate::settings::add_fov_delta(vehicle, direction as f32 * FOV_DELTA_STEP);
            crate::log(&format!(
                "menu: {} FOV delta {value:+.2} (x{:.2})",
                mode_name(mode()),
                (fov::scale() + value).clamp(fov::MIN_SCALE, fov::MAX_SCALE)
            ));
        }
        CameraRow::ForwardDelta => {
            let value =
                crate::settings::add_head_forward_delta(vehicle, direction as f32 * HEAD_STEP);
            crate::log(&format!(
                "menu: {} forward delta {value:+.2} m ({:.2} m)",
                mode_name(mode()),
                crate::settings::head_forward_for(vehicle)
            ));
        }
        CameraRow::UpDelta => {
            let value = crate::settings::add_head_up_delta(vehicle, direction as f32 * HEAD_STEP);
            crate::log(&format!(
                "menu: {} up delta {value:+.2} m ({:.2} m)",
                mode_name(mode()),
                crate::settings::head_up_for(vehicle)
            ));
        }
        CameraRow::Leniency => {
            let value =
                crate::settings::add_head_leniency(vehicle, direction as f32 * LENIENCY_STEP);
            crate::log(&format!(
                "menu: {} horizon leniency {:.0}%",
                mode_name(mode()),
                value * 100.0
            ));
        }
        CameraRow::Swing => {
            let value = crate::settings::add_head_swing(vehicle, direction as f32 * SWING_STEP);
            crate::log(&format!(
                "menu: {} shoulder swing {value:.2} m",
                mode_name(mode())
            ));
        }
        CameraRow::Reset => {}
    }
}

fn enter_camera(dirty: &mut bool) {
    let rows = camera_rows();
    let row = rows[ROW.load(Relaxed).min(rows.len() - 1)];
    match row {
        CameraRow::Mode => switch_mode(1),
        CameraRow::FootDown => {
            let value = crate::settings::reset_look_foot_down();
            crate::log(&format!("menu: on foot look down reset to {value:.1} deg"));
        }
        CameraRow::FootUp => {
            let value = crate::settings::reset_look_foot_up();
            crate::log(&format!("menu: on foot look up reset to {value:.1} deg"));
        }
        CameraRow::VehicleDown => {
            let value = crate::settings::reset_look_vehicle_down();
            crate::log(&format!("menu: vehicle look down reset to {value:.1} deg"));
        }
        CameraRow::VehicleUp => {
            let value = crate::settings::reset_look_vehicle_up();
            crate::log(&format!("menu: vehicle look up reset to {value:.1} deg"));
        }
        CameraRow::VehicleFov => {
            let value = crate::settings::reset_look_vehicle_fov();
            crate::log(&format!(
                "menu: vehicle FOV fallback reset to {value:.0} deg"
            ));
        }
        CameraRow::FovDelta => {
            crate::settings::reset_fov_delta(mode() == MODE_VEHICLE);
            crate::log(&format!("menu: {} FOV delta reset", mode_name(mode())));
        }
        CameraRow::ForwardDelta => {
            crate::settings::reset_head_forward_delta(mode() == MODE_VEHICLE);
            crate::log(&format!("menu: {} forward delta reset", mode_name(mode())));
        }
        CameraRow::UpDelta => {
            crate::settings::reset_head_up_delta(mode() == MODE_VEHICLE);
            crate::log(&format!("menu: {} up delta reset", mode_name(mode())));
        }
        CameraRow::Leniency => {
            let value = crate::settings::reset_head_leniency(mode() == MODE_VEHICLE);
            crate::log(&format!(
                "menu: {} horizon leniency reset to {:.0}%",
                mode_name(mode()),
                value * 100.0
            ));
        }
        CameraRow::Swing => {
            let value = crate::settings::reset_head_swing(mode() == MODE_VEHICLE);
            crate::log(&format!(
                "menu: {} shoulder swing reset to {value:.2} m",
                mode_name(mode())
            ));
        }
        CameraRow::Reset => {
            let vehicle = mode() == MODE_VEHICLE;
            crate::settings::reset_mode_deltas(vehicle);
            if vehicle {
                let down = crate::settings::reset_look_vehicle_down();
                let up = crate::settings::reset_look_vehicle_up();
                let fov = crate::settings::reset_look_vehicle_fov();
                crate::log(&format!(
                    "menu: vehicle camera values reset (down {down:.1}, up {up:.1}, FOV fallback {fov:.0}, deltas 0)"
                ));
            } else {
                let down = crate::settings::reset_look_foot_down();
                let up = crate::settings::reset_look_foot_up();
                crate::log(&format!(
                    "menu: on foot camera values reset (down {down:.1}, up {up:.1}, deltas 0)"
                ));
            }
        }
    }
    *dirty = true;
}
