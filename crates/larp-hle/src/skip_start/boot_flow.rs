// From larp-skip-player-inputs 1.0.2 (github.com/Geofferey/larp-skip-player-inputs, b701de9), GPL-3.0-or-later.
//! Reading the title's `boot_flow` UI app: its stack of states, top last.
//!
//! The UI app manager (`fwuiAppManager`, a pointer at [`APP_MANAGER`]) keeps a
//! sorted table of `{ u32 app_hash, _, *app }` entries at +0x20, their count at
//! +0x28 (found by ReVIctory, `boot_screen.rs`). An app's vtable slot 0x28
//! returns its state machine's owner, whose +8 is a stack: `count` at +4, an
//! array of state objects at +8, the current one last. A state's hash is at
//! +8; on the ACCOUNT PICKER / PLAYER screen it is [`INITIAL_INTERACTION`].
//!
//! Everything here only reads, and checks each address before it does.

use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEMORY_BASIC_INFORMATION, PAGE_GUARD, PAGE_NOACCESS, VirtualQuery};

pub const APP_MANAGER: usize = 0x09e2_4e10;
/// `joaat("boot_flow")`.
pub const BOOT_FLOW: u32 = 0xbaab_6434;
/// The ACCOUNT PICKER / PLAYER screen's state.
pub const INITIAL_INTERACTION: u32 = 0x4511_6851;

/// Whether `len` bytes at `address` are committed and readable now.
pub fn readable(address: usize, len: usize) -> bool {
    if address < 0x1_0000 || len == 0 {
        return false;
    }
    let mut info = MEMORY_BASIC_INFORMATION::default();
    // SAFETY: a query of our own process with a local record.
    let got = unsafe { VirtualQuery(address as *const _, &mut info, size_of::<MEMORY_BASIC_INFORMATION>()) };
    got != 0
        && info.State == MEM_COMMIT
        && info.Protect & (PAGE_NOACCESS | PAGE_GUARD) == 0
        && address.saturating_add(len) <= (info.BaseAddress as usize).saturating_add(info.RegionSize)
}

/// A value at `address`, if it is readable.
pub fn read<T: Copy>(address: usize) -> Option<T> {
    // SAFETY: checked readable for the whole value just before.
    readable(address, size_of::<T>()).then(|| unsafe { (address as *const T).read_unaligned() })
}

/// Whether `code` is at `address`.
pub fn code_is(address: usize, code: &[u8]) -> bool {
    readable(address, code.len())
        // SAFETY: checked readable just before.
        && unsafe { core::slice::from_raw_parts(address as *const u8, code.len()) } == code
}

/// The hash of `boot_flow`'s current state (None: no state, or no boot_flow
/// app: before boot and after it).
///
/// # Safety
/// `base` is the mapped title image (of [`super::RETAIL_BUILD`]).
pub unsafe fn current(base: usize, image_size: usize) -> Option<Option<u32>> {
    let in_image = |a: usize| a >= base && a < base + image_size;
    let manager: usize = read(base + APP_MANAGER)?;
    let entries: usize = read(manager + 0x20)?;
    let count: u16 = read(manager + 0x28)?;
    if count == 0 || count > 512 || !readable(entries, count as usize * 16) {
        return None;
    }
    let app = (0..count as usize).find_map(|i| {
        let entry = entries + i * 16;
        (read::<u32>(entry)? == BOOT_FLOW).then(|| read::<usize>(entry + 8)).flatten()
    })?;
    let getter: usize = read(read::<usize>(app)? + 0x28)?;
    if !in_image(getter) {
        return None; // not the title's code: do not call it
    }
    // SAFETY: the title's own getter on its own app, as GetAppState calls it.
    let getter: unsafe extern "system" fn(usize) -> usize = unsafe { core::mem::transmute(getter) };
    let owner = unsafe { getter(app) };
    let machine: usize = read(owner + 8)?;
    let depth: u32 = read(machine + 4)?;
    if depth == 0 {
        return Some(None);
    }
    if depth > 64 {
        return None;
    }
    let top: usize = read(read::<usize>(machine + 8)? + (depth as usize - 1) * 8)?;
    Some(read::<u32>(top + 8))
}
