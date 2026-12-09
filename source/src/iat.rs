//! The title must not see the mod's toggle key (F3 by default), which the mod uses. Both runtimes
//! read the keyboard with `GetAsyncKeyState` (Darner also with raw input), through their exe's
//! import table; those entries are pointed at ours, which ask the real functions and hide the
//! mod's keys. A pad read another way is not touched. The mod's own reads are its own module's
//! imports and still see them.

use std::ffi::c_void;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Memory::{VirtualProtect, PAGE_READWRITE};

/// The menu's own keys while it is open; the toggle key comes from `crate::settings`.
const VK_UP: i32 = 0x26;
const VK_DOWN: i32 = 0x28;
const VK_LEFT: i32 = 0x25;
const VK_RIGHT: i32 = 0x27;
const VK_RETURN: i32 = 0x0D;
const VK_ESCAPE: i32 = 0x1B;
const VK_BACK: i32 = 0x08;
const VK_PRIOR: i32 = 0x21;
const VK_NEXT: i32 = 0x22;

fn is_mod_key(vk: i32) -> bool {
    if vk == i32::from(crate::settings::key()) {
        return true;
    }
    // While the menu is open, the keys that drive it are the mod's, not the title's.
    crate::menu::is_open()
        && matches!(
            vk,
            VK_UP
                | VK_DOWN
                | VK_LEFT
                | VK_RIGHT
                | VK_RETURN
                | VK_ESCAPE
                | VK_BACK
                | VK_PRIOR
                | VK_NEXT
        )
}

static REAL_ASYNC: AtomicUsize = AtomicUsize::new(0);
static REAL_RAW: AtomicUsize = AtomicUsize::new(0);

unsafe extern "system" fn async_key_state(vk: i32) -> i16 {
    if is_mod_key(vk) {
        return 0;
    }
    let real: unsafe extern "system" fn(i32) -> i16 =
        unsafe { std::mem::transmute(REAL_ASYNC.load(Relaxed)) };
    unsafe { real(vk) }
}

unsafe extern "system" fn raw_input_data(
    input: *mut c_void,
    command: u32,
    data: *mut u8,
    size: *mut u32,
    header: u32,
) -> u32 {
    let real: unsafe extern "system" fn(*mut c_void, u32, *mut u8, *mut u32, u32) -> u32 =
        unsafe { std::mem::transmute(REAL_RAW.load(Relaxed)) };
    let r = unsafe { real(input, command, data, size, header) };
    const RID_INPUT: u32 = 0x1000_0003;
    if command == RID_INPUT && !data.is_null() && r != u32::MAX && r >= 24 + 16 {
        // RAWINPUTHEADER (24 bytes on x64): dwType first; 1 is a keyboard. RAWKEYBOARD: MakeCode,
        // Flags, Reserved, VKey (u16 each), ...
        let kind = unsafe { std::ptr::read_unaligned(data as *const u32) };
        if kind == 1 {
            let vkey = unsafe { data.add(24 + 6) } as *mut u16;
            if is_mod_key(i32::from(unsafe { std::ptr::read_unaligned(vkey) })) {
                unsafe { std::ptr::write_unaligned(vkey, 0xFF) };
                unsafe { std::ptr::write_unaligned(data.add(24) as *mut u16, 0) };
            }
        }
    }
    r
}

/// Points the host exe's imports at ours. Returns how many were changed, for the log.
pub fn install() -> String {
    let base = unsafe { GetModuleHandleW(std::ptr::null()) } as usize;
    let mut done = Vec::new();
    for (dll, name, ours, real) in [
        (
            "user32.dll",
            "GetAsyncKeyState",
            async_key_state as *const () as usize,
            &REAL_ASYNC,
        ),
        (
            "user32.dll",
            "GetRawInputData",
            raw_input_data as *const () as usize,
            &REAL_RAW,
        ),
    ] {
        if let Some(slot) = import_slot(base, dll, name) {
            let old = unsafe { std::ptr::read_volatile(slot as *const usize) };
            real.store(old, Relaxed);
            let mut prot = 0;
            unsafe {
                if VirtualProtect(slot as _, 8, PAGE_READWRITE, &mut prot) != 0 {
                    std::ptr::write_volatile(slot as *mut usize, ours);
                    VirtualProtect(slot as _, 8, prot, &mut prot);
                    done.push(name);
                }
            }
        }
    }
    let keys = format!("{} and the open menu's keys", crate::settings::key_name());
    format!(
        "{keys} hidden from the title: {}",
        if done.is_empty() {
            "none (no imports found)".to_string()
        } else {
            done.join(", ")
        }
    )
}

/// The address of the import-table entry of `dll!name` in the module at `base`.
fn import_slot(base: usize, dll: &str, name: &str) -> Option<usize> {
    let rd32 = |a: usize| unsafe { std::ptr::read_unaligned(a as *const u32) } as usize;
    let rd64 = |a: usize| unsafe { std::ptr::read_unaligned(a as *const u64) };
    let cstr = |a: usize| {
        unsafe { std::ffi::CStr::from_ptr(a as *const std::ffi::c_char) }
            .to_string_lossy()
            .into_owned()
    };
    let pe = base + rd32(base + 0x3c);
    let imports = rd32(pe + 24 + 112 + 8);
    if imports == 0 {
        return None;
    }
    let mut d = base + imports;
    loop {
        let (names, dll_name, iat) = (rd32(d), rd32(d + 12), rd32(d + 16));
        if dll_name == 0 {
            return None;
        }
        if cstr(base + dll_name).eq_ignore_ascii_case(dll) {
            let lookup = if names != 0 { names } else { iat };
            let mut i = 0;
            loop {
                let entry = rd64(base + lookup + i * 8);
                if entry == 0 {
                    break;
                }
                if entry >> 63 == 0 && cstr(base + entry as usize + 2) == name {
                    return Some(base + iat + i * 8);
                }
                i += 1;
            }
        }
        d += 20;
    }
}
