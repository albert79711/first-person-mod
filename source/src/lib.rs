//! The First-Person mod, a standalone DLL: it loads into the runtime (Darner or larp/CNF), finds
//! the title's image in memory, and asks the title for its hidden first-person view the way the
//! title itself switches views: through the camera component's requested-mode field, not by
//! writing the current mode. The toggle key is F3 by default (`first-person.ini`). The title
//! exposes no control for that view; this is the same view the larp translation layer reaches
//! with F7.
//!
//! Holding the toggle key opens a small camera/FOV menu, drawn in a layered window of the mod's
//! own so the title's renderer is never touched. It also carries the live camera diagnostics.
//!
//! Two ways in:
//! - from a runtime's `mods` folder (any name): larp loads `mods\*.dll` itself, and so does Darner;
//! - as `winmm.dll` beside the runtime's exe (both darner.exe and larp.exe import winmm.dll):
//!   every winmm export is passed on to Windows' own winmm.dll (`exports`). Only one mod can use
//!   that name, so a `mods` folder is the normal way to run this beside other mods.
//!
//! The log is `first-person.log` beside this DLL, cleared at the start of every run.

#![allow(non_snake_case, static_mut_refs, clippy::missing_safety_doc)]

mod camera;
mod exports;
mod first_person;
mod follow;
mod fov;
mod frame;
mod head;
#[allow(dead_code)] // the other hook helpers are kept from the example for future work
mod hook;
mod iat;
mod input;
mod look;
#[allow(dead_code)] // the other memory readers are kept from the example for future work
mod mem;
mod menu;
mod settings;
mod vehicle;

use std::ffi::c_void;
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::OnceLock;
use std::time::Duration;

use windows_sys::core::BOOL;
use windows_sys::Win32::Foundation::{HMODULE, SYSTEMTIME, TRUE};
use windows_sys::Win32::System::Diagnostics::Debug::ReadProcessMemory;
use windows_sys::Win32::System::LibraryLoader::{
    DisableThreadLibraryCalls, GetModuleFileNameW, GetProcAddress, LoadLibraryW,
};
use windows_sys::Win32::System::Memory::{
    VirtualQuery, MEMORY_BASIC_INFORMATION, MEM_COMMIT, PAGE_GUARD, PAGE_NOACCESS,
};
use windows_sys::Win32::System::SystemInformation::{GetLocalTime, GetSystemDirectoryW};
use windows_sys::Win32::System::SystemServices::DLL_PROCESS_ATTACH;
use windows_sys::Win32::System::Threading::{CreateThread, GetCurrentProcess, GetCurrentProcessId};

const VERSION: &str = "0.7.3";

/// The title this is for: game_scarlett_master.exe of the Xbox version 1.0.2.1, by its PE header.
const TITLE_MACHINE: u16 = 0x8664;
const TITLE_TIMESTAMP: u32 = 0x6AF7_83D4;
const TITLE_SIZE_OF_IMAGE: u32 = 0x0B06_D000;

/// This DLL's own path, and how it came in.
pub(crate) static SELF_PATH: OnceLock<PathBuf> = OnceLock::new();
static mut AS_PROXY: bool = false;

#[no_mangle]
pub unsafe extern "system" fn DllMain(
    module: HMODULE,
    reason: u32,
    _reserved: *mut c_void,
) -> BOOL {
    if reason == DLL_PROCESS_ATTACH {
        DisableThreadLibraryCalls(module);
        let path = module_path(module);
        let as_proxy = path
            .file_name()
            .is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case("winmm.dll"));
        let _ = SELF_PATH.set(path);
        AS_PROXY = as_proxy;
        if as_proxy {
            // The host calls winmm (timeBeginPeriod) before any thread of ours runs: the real
            // functions must be in place now. Windows' winmm.dll needs nothing unusual to load.
            bind_real();
        }
        // The thread starts once the loader lock is released.
        CreateThread(
            std::ptr::null(),
            0,
            Some(worker),
            std::ptr::null(),
            0,
            std::ptr::null_mut(),
        );
    }
    TRUE
}

/// Fills `VS_SLOTS` from Windows' own winmm.dll, by full path (so not this DLL again).
unsafe fn bind_real() {
    let mut dir = [0u16; 260];
    let n = GetSystemDirectoryW(dir.as_mut_ptr(), dir.len() as u32) as usize;
    if n == 0 || n >= dir.len() {
        return;
    }
    let mut path: Vec<u16> = dir[..n].to_vec();
    path.extend("\\winmm.dll".encode_utf16());
    path.push(0);
    let real = LoadLibraryW(path.as_ptr());
    if real.is_null() {
        return;
    }
    for (i, (name, ordinal)) in exports::EXPORTS.iter().enumerate() {
        let proc = if name.is_empty() {
            GetProcAddress(real, *ordinal as usize as *const u8)
        } else {
            let mut z = name.as_bytes().to_vec();
            z.push(0);
            GetProcAddress(real, z.as_ptr())
        };
        exports::VS_SLOTS[i] = proc.map_or(0, |f| f as usize);
    }
}

fn module_path(module: HMODULE) -> PathBuf {
    let mut buf = [0u16; 1024];
    let n = unsafe { GetModuleFileNameW(module, buf.as_mut_ptr(), buf.len() as u32) } as usize;
    PathBuf::from(String::from_utf16_lossy(&buf[..n.min(buf.len())]))
}

/// One line at a time: the title's thread and the mod's both write.
static LOG_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
/// A hard stop, so a forgotten debug option cannot fill the disk. The compact log stays far
/// below this in normal play.
const MAX_LOG_LINES: u32 = 20_000;
static LOG_LINES: AtomicU32 = AtomicU32::new(0);

pub(crate) fn log(line: &str) {
    if LOG_LINES.fetch_add(1, Relaxed) >= MAX_LOG_LINES {
        return;
    }
    let Some(path) = SELF_PATH.get() else { return };
    let file = path.with_file_name("first-person.log");
    let _held = LOG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut t: SYSTEMTIME = unsafe { std::mem::zeroed() };
    unsafe { GetLocalTime(&mut t) };
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(file)
    {
        let _ = writeln!(
            f,
            "{:04}-{:02}-{:02} {:02}:{:02}:{:02}.{:03}  {line}",
            t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond, t.wMilliseconds
        );
    }
}

unsafe extern "system" fn worker(_: *mut c_void) -> u32 {
    let host = module_path(std::ptr::null_mut());
    let how = if AS_PROXY {
        let bound = exports::VS_SLOTS.iter().filter(|&&s| s != 0).count();
        format!(
            "as winmm.dll ({bound} of {} winmm functions passed on)",
            exports::COUNT
        )
    } else {
        "from a mods folder".to_string()
    };
    // A fresh log each run: a run's lines are only useful next to that run's, and the file is
    // emptied before any hook can write to it. If another program holds the file open (a failed
    // remove), truncating is the next best thing.
    if let Some(path) = SELF_PATH.get() {
        let file = path.with_file_name("first-person.log");
        let _ = std::fs::remove_file(&file);
        let _ = std::fs::OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .open(&file);
    }
    log(&format!(
        "First-Person {VERSION} loaded {how}; host {} (pid {})",
        host.display(),
        GetCurrentProcessId()
    ));
    // The ini's key (default F3) and the FOV multiplier. Called before any hook or the input
    // thread, so the key it names is the one hidden from the title.
    settings::load();

    // The title's image: looked for every 0.25 s for up to five minutes (the runtime maps it
    // some time after the start).
    let mut title = 0usize;
    for _ in 0..1200 {
        if let Some(base) = find_title() {
            title = base;
            break;
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    if title == 0 {
        log("title NOT found within five minutes (another title version?): the mod stays off");
        return 0;
    }
    log(&format!(
        "title found at 0x{title:X} (game_scarlett_master.exe 1.0.2.1)"
    ));

    // The camera loop never returns; it lives as long as the title does.
    run(title)
}

/// Installs the hooks and hands this thread to the camera loop. Never returns.
fn run(base: usize) -> ! {
    match camera::install(base) {
        Ok(line) => log(&line),
        Err(e) => log(&format!("requested-mode path NOT installed: {e}")),
    }
    match fov::install(base) {
        Ok(line) => log(&line),
        Err(e) => log(&format!("FOV hook NOT installed: {e}")),
    }
    match frame::install(base) {
        Ok(line) => log(&line),
        Err(e) => log(&format!("camera frame position hook NOT installed: {e}")),
    }
    log(&iat::install());
    std::thread::spawn(menu::run);
    std::thread::spawn(input::run);
    camera::run(base)
}

/// Walks this process's memory for the start of a mapped image whose PE header is the title's.
/// Headers are read with ReadProcessMemory, so a page that goes away meanwhile is only a failed
/// read.
unsafe fn find_title() -> Option<usize> {
    let process = GetCurrentProcess();
    let mut addr = 0x10000usize;
    let mut info: MEMORY_BASIC_INFORMATION = std::mem::zeroed();
    while addr < 0x7FFF_FFFF_0000 {
        if VirtualQuery(
            addr as *const c_void,
            &mut info,
            std::mem::size_of::<MEMORY_BASIC_INFORMATION>(),
        ) == 0
        {
            break;
        }
        let base = info.BaseAddress as usize;
        let size = info.RegionSize;
        // Not only allocation starts: a runtime may map the image inside a larger reservation.
        if info.State == MEM_COMMIT
            && info.Protect & (PAGE_NOACCESS | PAGE_GUARD) == 0
            && size >= 0x1000
            && is_title_header(process, base)
            // A copy of the file (Darner keeps one) has the same header; only the mapped image
            // has this build's relocated vtable and camera code.
            && camera::is_this_build(base)
        {
            return Some(base);
        }
        let next = base.saturating_add(size);
        if next <= addr {
            break;
        }
        addr = next;
    }
    None
}

unsafe fn is_title_header(process: *mut c_void, base: usize) -> bool {
    let mut h = [0u8; 0x400];
    let mut read = 0usize;
    if ReadProcessMemory(
        process,
        base as *const c_void,
        h.as_mut_ptr().cast(),
        h.len(),
        &mut read,
    ) == 0
        || read != h.len()
    {
        return false;
    }
    if &h[..2] != b"MZ" {
        return false;
    }
    let pe = u32::from_le_bytes([h[0x3c], h[0x3d], h[0x3e], h[0x3f]]) as usize;
    if pe + 24 + 60 > h.len() || &h[pe..pe + 4] != b"PE\0\0" {
        return false;
    }
    let u16_at = |o: usize| u16::from_le_bytes([h[o], h[o + 1]]);
    let u32_at = |o: usize| u32::from_le_bytes([h[o], h[o + 1], h[o + 2], h[o + 3]]);
    u16_at(pe + 4) == TITLE_MACHINE
        && u32_at(pe + 8) == TITLE_TIMESTAMP
        && u32_at(pe + 24 + 56) == TITLE_SIZE_OF_IMAGE
}
