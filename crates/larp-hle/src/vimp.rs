// Kaliw, 2026-12-29: GPL-3.0-or-later.
//! VI:MP without its own server menu: Kaliw's "Online" page has the servers. The native renderer
//! compiles this file too (`native/crates/hustler-pc/src/mods.rs`).
//!
//! Without a server (`VIMP_SERVER`, which `vimp play` sets) the client only shows its F2 list and
//! a badge that names it, and opens the list by itself in the story. So it stays out then. On a
//! server its menu gets a key no keyboard has. `KALIW_VIMP_MENU=1` leaves everything as VI:MP has it.
use std::path::Path;

const CLIENT: &str = "vimp.asi";
/// VI:MP takes a setting from here before `vimp.ini`.
const MENU_KEY: &str = "VIMP_MENU_KEY";
const NO_KEY: &str = "F24";

fn stays_out_with(server: Option<&str>, asked: Option<&str>) -> bool {
    asked.map(str::trim) != Some("1") && server.is_none_or(str::is_empty)
}

/// The client is there for nothing: the game was not started on a server.
pub fn stays_out() -> bool {
    let var = |name| std::env::var(name).ok();
    stays_out_with(var("VIMP_SERVER").as_deref(), var("KALIW_VIMP_MENU").as_deref())
}

pub fn is_client(path: &Path) -> bool {
    path.file_name().is_some_and(|name| name.eq_ignore_ascii_case(CLIENT))
}

/// Takes VI:MP's menu off its key, unless the player's environment names one.
///
/// # Safety
/// No other thread reads or writes the environment.
pub unsafe fn no_menu_key() {
    if std::env::var("KALIW_VIMP_MENU").is_ok_and(|v| v.trim() == "1") || std::env::var_os(MENU_KEY).is_some() {
        return;
    }
    // SAFETY: the caller's promise.
    unsafe { std::env::set_var(MENU_KEY, NO_KEY) };
}

/// Has the plugin host at `host`, just loaded, not find the client among the `.asi` files beside it.
/// It looks for them on a thread of its own, a good while after it was loaded. False: it is another
/// host than known, and loads the client.
#[cfg(windows)]
pub fn hide_from(host: &Path) -> bool {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    let wide: Vec<u16> = host.as_os_str().encode_wide().chain(Some(0)).collect();
    // SAFETY: a name that ends in a zero; mods stay loaded until the process ends.
    let base = unsafe { GetModuleHandleW(wide.as_ptr()) } as usize;
    // SAFETY: a module Windows has mapped and bound, and functions like those they stand in for.
    base != 0
        && unsafe {
            listing::instead(base, b"FindNextFileW", listing::next as *const () as usize)
                && listing::instead(base, b"FindFirstFileW", listing::first as *const () as usize)
        }
}

#[cfg(not(windows))]
pub fn hide_from(_host: &Path) -> bool {
    false
}

#[cfg(windows)]
mod listing {
    use std::ffi::c_void;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, HANDLE, INVALID_HANDLE_VALUE, SetLastError};
    use windows_sys::Win32::Storage::FileSystem::{FindClose, FindFirstFileW, FindNextFileW, WIN32_FIND_DATAW};
    use windows_sys::Win32::System::Memory::{PAGE_READWRITE, VirtualProtect};

    /// # Safety
    /// `data` was filled in by Windows.
    unsafe fn is_client(data: *const WIN32_FIND_DATAW) -> bool {
        // SAFETY: by the contract.
        let name = unsafe { (*data).cFileName };
        let len = name.iter().position(|&c| c == 0).unwrap_or(name.len());
        String::from_utf16_lossy(&name[..len]).eq_ignore_ascii_case(super::CLIENT)
    }

    pub(super) unsafe extern "system" fn first(what: *const u16, data: *mut WIN32_FIND_DATAW) -> HANDLE {
        // SAFETY: the caller's arguments, as Windows takes them.
        unsafe {
            let list = FindFirstFileW(what, data);
            if list == INVALID_HANDLE_VALUE || !is_client(data) || next(list, data) != 0 {
                return list;
            }
            FindClose(list);
            SetLastError(ERROR_FILE_NOT_FOUND);
            INVALID_HANDLE_VALUE
        }
    }

    pub(super) unsafe extern "system" fn next(list: HANDLE, data: *mut WIN32_FIND_DATAW) -> i32 {
        // SAFETY: as in `first`.
        unsafe {
            loop {
                let found = FindNextFileW(list, data);
                if found == 0 || !is_client(data) {
                    return found;
                }
            }
        }
    }

    /// Puts `ours` where the module at `base` keeps the address of a function it imports by `name`.
    ///
    /// # Safety
    /// `base` is a 64-bit module Windows has mapped and bound; `ours` stands in for the function.
    pub(super) unsafe fn instead(base: usize, name: &[u8], ours: usize) -> bool {
        // SAFETY: the headers and the import table of a mapped module, as Windows read them itself.
        unsafe {
            let word = |at: usize| (at as *const u32).read_unaligned() as usize;
            let long = |at: usize| (at as *const u64).read_unaligned();
            const OPTIONAL: usize = 24;
            const IMPORTS: usize = 112 + 8;
            let table = word(base + word(base + 0x3c) + OPTIONAL + IMPORTS);
            if table == 0 {
                return false;
            }
            for row in (base + table..).step_by(20) {
                let (names, library, slots) = (word(row), word(row + 12), word(row + 16));
                if library == 0 {
                    return false;
                }
                if names == 0 {
                    continue;
                }
                for i in 0.. {
                    let entry = long(base + names + 8 * i);
                    if entry == 0 {
                        break;
                    }
                    if entry >> 63 != 0 || std::ffi::CStr::from_ptr((base + entry as usize + 2) as *const _).to_bytes() != name {
                        continue;
                    }
                    let slot = (base + slots + 8 * i) as *mut c_void;
                    let mut before = 0;
                    if VirtualProtect(slot, 8, PAGE_READWRITE, &mut before) == 0 {
                        return false;
                    }
                    (*slot.cast::<AtomicUsize>()).store(ours, Ordering::Release);
                    VirtualProtect(slot, 8, before, &mut before);
                    return true;
                }
            }
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_client_is_there_on_a_server_only() {
        assert!(stays_out_with(None, None) && stays_out_with(Some(""), Some("0")));
        assert!(!stays_out_with(Some("203.0.113.1:7788"), None) && !stays_out_with(None, Some("1")));
        assert!(is_client(Path::new("mods/VIMP.asi")) && !is_client(Path::new("mods/vimp_stream.dll")));
    }

    /// Our own functions look through a folder as the plugin host does.
    #[cfg(windows)]
    #[test]
    fn a_list_of_plugins_does_not_have_the_client() {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
        use windows_sys::Win32::Storage::FileSystem::{FindClose, WIN32_FIND_DATAW};
        let dir = std::env::temp_dir().join(format!("kaliw-vimp-{}", std::process::id()));
        let list = |files: &[&str]| {
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            files.iter().for_each(|f| std::fs::write(dir.join(f), "").unwrap());
            let what: Vec<u16> = dir.join("*.asi").as_os_str().encode_wide().chain(Some(0)).collect();
            let mut found = Vec::new();
            // SAFETY: a name that ends in a zero, and room for what is found.
            unsafe {
                let mut data: WIN32_FIND_DATAW = std::mem::zeroed();
                let list = listing::first(what.as_ptr(), &mut data);
                while list != INVALID_HANDLE_VALUE {
                    let len = data.cFileName.iter().position(|&c| c == 0).unwrap();
                    found.push(String::from_utf16_lossy(&data.cFileName[..len]));
                    if listing::next(list, &mut data) == 0 {
                        FindClose(list);
                        break;
                    }
                }
            }
            found
        };
        assert_eq!(list(&["a.asi", "vimp.asi", "z.asi"]), ["a.asi", "z.asi"]);
        assert_eq!(list(&["VIMP.asi", "z.asi"]), ["z.asi"]);
        assert!(list(&["vimp.asi"]).is_empty() && list(&[]).is_empty());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
