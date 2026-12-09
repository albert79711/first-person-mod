//! Whether the local ped is in a vehicle, read from the ped's vehicle component.
//!
//! The first-person look limits differ between on foot and a vehicle, and the raw FOV is only a
//! hint: an aiming pose or a transitional FOV can look like the other context. The title already
//! records the seat in the ped's component table, so this reads that instead. The layout and
//! constants are the title build 1.0.2.1's, as used by the larp translation layer's `vehicle`
//! module (GPL-3.0-or-later); every read goes through [`crate::mem`] and fails to `None` rather
//! than faulting.
//!
//! `None` means "not known" (the player/table could not be read), so the caller can fall back to
//! the FOV split. A readable table with no vehicle component means on foot, and is `Some(false)`.

use crate::mem;

/// The local player's ped entity, a `u64` pointer in the image's data (the same global the
/// title's `PLAYER_PED_ID` helper reads).
const LOCAL_PLAYER: usize = 0x0AB5_6E38;
/// The ped component table: stride (`u32`), map (`*u16`), pools (`*{ptr,u64}` pairs).
const PED_COMP_STRIDE: usize = 0x0ABB_EECC;
const PED_COMP_MAP: usize = 0x0ABB_EED8;
const PED_COMP_POOLS: usize = 0x0ABB_EEE8;
/// The two vehicle components: the current one and the legacy/alternate seat.
const PED_COMP_VEH_ALT: usize = 0x46;
const PED_COMP_VEHICLE: usize = 0x47;
const PED_IN_VEHICLE_BIT: u32 = 0x20;
const ENTITY_TYPE_PED: u8 = 3;
const ENTITY_TYPE_VEHICLE: u8 = 2;
const INVALID_HANDLE_IDX: u32 = 0x0001_ffff;
/// A ped entity handle has this in its type bits.
const PED_HANDLE_TYPE: u32 = 0x003e_0000;
const PED_HANDLE_PED: u32 = 0x0006_0000;

fn ptr_ok(at: usize) -> bool {
    at >= 0x1_0000 && (at >> 47) == 0 && (at & 3) == 0
}

fn ptr_ok_u16(at: usize) -> bool {
    at >= 0x1_0000 && (at >> 47) == 0 && (at & 1) == 0
}

/// Where the ped sits, if the player and table can be read. `Ok(None)` is a readable slot with no
/// component (the normal on-foot case); `Err(())` is an unreadable table.
fn ped_comp(base: usize, handle: u32, comp_id: usize) -> Result<Option<usize>, ()> {
    if handle & PED_HANDLE_TYPE != PED_HANDLE_PED {
        return Ok(None);
    }
    let idx = handle & INVALID_HANDLE_IDX;
    if idx == INVALID_HANDLE_IDX {
        return Ok(None);
    }
    let Some(stride) = mem::u32(base + PED_COMP_STRIDE) else {
        return Err(());
    };
    let stride = stride as usize;
    let Some(map) = mem::u64(base + PED_COMP_MAP).map(|v| v as usize) else {
        return Err(());
    };
    let Some(pools) = mem::u64(base + PED_COMP_POOLS).map(|v| v as usize) else {
        return Err(());
    };
    if !(1..=512).contains(&stride) || comp_id >= stride || !ptr_ok_u16(map) || !ptr_ok(pools) {
        return Err(());
    }
    let idx = idx as usize;
    let at = idx
        .checked_mul(stride)
        .and_then(|n| n.checked_add(comp_id))
        .and_then(|n| n.checked_mul(2))
        .and_then(|n| map.checked_add(n));
    let Some(slot) = at.and_then(mem::u16) else {
        return Err(());
    };
    if slot == 0xffff {
        return Ok(None);
    }
    let Some(pool_base) = mem::u64(pools + comp_id * 16).map(|v| v as usize) else {
        return Err(());
    };
    let Some(elem_size) = mem::u64(pools + comp_id * 16 + 8).map(|v| v as usize) else {
        return Err(());
    };
    if !ptr_ok(pool_base) || !(1..=0x4_0000).contains(&elem_size) {
        return Err(());
    }
    let Some(comp) = (slot as usize)
        .checked_mul(elem_size)
        .and_then(|n| pool_base.checked_add(n))
    else {
        return Err(());
    };
    if !ptr_ok(comp) {
        return Err(());
    }
    Ok(Some(comp))
}

fn vehicle_at(comp: usize, flags_at: usize, veh_at: usize, flags_mask: u32) -> Option<bool> {
    let flags = mem::u32(comp + flags_at)?;
    if flags & flags_mask == 0 {
        return Some(false);
    }
    let veh = mem::u64(comp + veh_at)? as usize;
    if ptr_ok(veh) && mem::u8(veh + 0x30) == Some(ENTITY_TYPE_VEHICLE) {
        Some(true)
    } else {
        Some(false)
    }
}

/// Whether the local ped is in a vehicle. `None` if that cannot be read this tick.
pub fn in_vehicle(base: usize) -> Option<bool> {
    let player = mem::u64(base + LOCAL_PLAYER)? as usize;
    if !ptr_ok(player) || mem::u8(player + 0x30)? != ENTITY_TYPE_PED {
        return None;
    }
    let handle = mem::u32(player + 0x9c)?;

    let primary = ped_comp(base, handle, PED_COMP_VEHICLE);
    if let Ok(Some(comp)) = primary {
        match vehicle_at(comp, 0x10, 0x898, PED_IN_VEHICLE_BIT) {
            Some(true) => return Some(true),
            Some(false) => {}
            None => return None,
        }
    }
    let alternate = ped_comp(base, handle, PED_COMP_VEH_ALT);
    if let Ok(Some(comp)) = alternate {
        match vehicle_at(comp, 0xdb2, 0xda0, 1) {
            Some(true) => return Some(true),
            Some(false) => {}
            None => return None,
        }
    }
    // Both tables were readable and neither says a vehicle: on foot.
    if primary.is_ok() && alternate.is_ok() {
        Some(false)
    } else {
        None
    }
}
