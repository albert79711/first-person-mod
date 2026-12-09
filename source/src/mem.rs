//! Reads of the title's memory that fail instead of faulting (as in the Vicky mod's playermodel.rs).

use std::ffi::c_void;

use windows_sys::Win32::System::Diagnostics::Debug::ReadProcessMemory;
use windows_sys::Win32::System::Memory::{
    VirtualQuery, MEMORY_BASIC_INFORMATION, MEM_COMMIT, PAGE_EXECUTE_READWRITE,
    PAGE_EXECUTE_WRITECOPY, PAGE_GUARD, PAGE_NOACCESS, PAGE_READWRITE, PAGE_WRITECOPY,
};
use windows_sys::Win32::System::Threading::GetCurrentProcess;

pub fn bytes(address: usize, out: &mut [u8]) -> bool {
    if address < 0x1_0000 {
        return false;
    }
    let mut read = 0;
    // SAFETY: our own process and a buffer of ours of that size; an unreadable address makes
    // the call fail.
    let ok = unsafe {
        ReadProcessMemory(
            GetCurrentProcess(),
            address as *const c_void,
            out.as_mut_ptr().cast(),
            out.len(),
            &mut read,
        )
    };
    ok != 0 && read == out.len()
}

pub fn u8(address: usize) -> Option<u8> {
    let mut b = [0; 1];
    bytes(address, &mut b).then(|| b[0])
}

pub fn u32(address: usize) -> Option<u32> {
    let mut b = [0; 4];
    bytes(address, &mut b).then(|| u32::from_le_bytes(b))
}

pub fn u16(address: usize) -> Option<u16> {
    let mut b = [0; 2];
    bytes(address, &mut b).then(|| u16::from_le_bytes(b))
}

pub fn u64(address: usize) -> Option<u64> {
    let mut b = [0; 8];
    bytes(address, &mut b).then(|| u64::from_le_bytes(b))
}

/// Writes one byte if the page is committed and writable. Used for the ped's expression-graph
/// flag, which the title's own expression rebind expects to be set.
pub fn write_u8(address: usize, value: u8) -> bool {
    if !writable(address) {
        return false;
    }
    // SAFETY: the page was just seen committed and writable.
    unsafe { std::ptr::write_unaligned(address as *mut u8, value) };
    true
}

/// Writes one `u32` if the page is committed and writable.
pub fn write_u32(address: usize, value: u32) -> bool {
    if !writable(address) {
        return false;
    }
    // SAFETY: the page was just seen committed and writable.
    unsafe { std::ptr::write_unaligned(address as *mut u32, value) };
    true
}

/// Writes one `i32` (the camera component's mode fields are signed) if the page is writable.
pub fn write_i32(address: usize, value: i32) -> bool {
    write_u32(address, value as u32)
}

/// Copies a small block if both ends are on committed, writable pages. Used for the camera's
/// packed position row and view rows.
pub fn write_bytes(address: usize, bytes: &[u8]) -> bool {
    if bytes.is_empty() {
        return true;
    }
    let end = address + bytes.len() - 1;
    if !writable(address) || !writable(end) {
        return false;
    }
    // SAFETY: both ends of the range were just seen committed and writable.
    unsafe {
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), address as *mut u8, bytes.len());
    }
    true
}

/// Whether `address` is on a committed page this process may write.
fn writable(address: usize) -> bool {
    if address < 0x1_0000 {
        return false;
    }
    let mut info: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
    // SAFETY: a query of our own address space.
    if unsafe {
        VirtualQuery(
            address as *const c_void,
            &mut info,
            std::mem::size_of::<MEMORY_BASIC_INFORMATION>(),
        )
    } == 0
    {
        return false;
    }
    info.State == MEM_COMMIT
        && info.Protect & (PAGE_NOACCESS | PAGE_GUARD) == 0
        && info.Protect
            & (PAGE_READWRITE | PAGE_WRITECOPY | PAGE_EXECUTE_READWRITE | PAGE_EXECUTE_WRITECOPY)
            != 0
}
