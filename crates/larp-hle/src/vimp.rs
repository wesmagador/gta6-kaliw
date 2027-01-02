// Kaliw, 2026-12-29: GPL-3.0-or-later.
//! VI:MP as a part of the game. Its client comes with the program (`vimp\gta6-online.dll`, built from
//! VI:MP's sources with `hud-kaliw` of github.com/wesmagador/gta6-mp) and is loaded from there for a game
//! on a server; a `vimp.asi` among the mods is not used. In a build without it, that one still is. The
//! native renderer compiles this file too (`native/crates/hustler-pc/src/mods.rs`).
//!
//! Without a server (`VIMP_SERVER`, which `vimp play` sets) the client only shows its F2 list and
//! a badge that names it, and opens the list by itself in the story. So it stays out then: Kaliw's
//! "Online" page has the servers. On a server its menu gets a key no keyboard has. `KALIW_VIMP_MENU=1`
//! leaves the menu, and a client among the mods without a server, as VI:MP has them.
use std::path::{Path, PathBuf};

const CLIENT: &str = "vimp.asi";
/// The game's own client.
pub const CLIENT_FILE: &str = "gta6-online.dll";
/// VI:MP takes a setting from here before `vimp.ini`.
const MENU_KEY: &str = "VIMP_MENU_KEY";
const NO_KEY: &str = "F24";

/// This game was started on a server (`vimp play` says which). Nothing of the mods is loaded for it then: only VI:MP's own parts.
pub fn on_a_server() -> bool {
    std::env::var("VIMP_SERVER").is_ok_and(|v| !v.trim().is_empty())
}

/// What VI:MP itself is made of. A build without a client of its own takes them from the mods.
const PARTS: [&str; 3] = [CLIENT, "ViceHook.dll", "vimp_stream.dll"];

fn part(path: &Path) -> bool {
    path.file_name().is_some_and(|name| PARTS.iter().any(|p| name.eq_ignore_ascii_case(p)))
}

/// Whether this file among the mods is loaded for a game on a server. With a client of its own the program needs none of them.
pub fn taken_on_a_server(path: &Path) -> bool {
    own().is_none() && part(path)
}

/// A game on a server: a plugin host finds no plugin beside it but, where the program has none of its own, the client.
static SERVER_ONLY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// From now on [`hide_from`] keeps every plugin but the client from a host, or (false) only the client again.
pub fn hide_every_plugin(all: bool) {
    SERVER_ONLY.store(all, std::sync::atomic::Ordering::Release);
}

/// Also gate the native mod panel and pad bindings during the transition.
pub fn server_only() -> bool {
    SERVER_ONLY.load(std::sync::atomic::Ordering::Acquire)
}

/// Whether a plugin host is not to find the file at `path`.
#[cfg(any(windows, test))]
fn hidden(path: &Path, server_only: bool, own_client: bool) -> bool {
    if !server_only {
        return is_client(path);
    }
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case("asi")) && (own_client || !is_client(path))
}

fn stays_out_with(server: Option<&str>, asked: Option<&str>) -> bool {
    asked.map(str::trim) != Some("1") && server.is_none_or(str::is_empty)
}

/// The folder of the VI:MP that comes with the program, when it has the client.
pub fn own() -> Option<PathBuf> {
    // (In the native renderer's program, Kaliw says where it is itself.)
    let kaliw = std::env::var_os("KALIW_EXE").filter(|v| !v.is_empty()).map(PathBuf::from);
    let dir = kaliw.or_else(|| std::env::current_exe().ok())?.parent()?.join("vimp");
    dir.join(CLIENT_FILE).is_file().then_some(dir)
}

/// Loads the game's own client for a game on a server, after the mods: it uses their ViceHook and stream
/// library when they have them, and else those beside it.
pub fn load_client(load: impl Fn(&Path) -> Result<(), u32>) {
    let Some(dir) = own().filter(|_| on_a_server()) else { return };
    for name in ["ViceHook.dll", "vimp_stream.dll", CLIENT_FILE] {
        if loaded(name) {
            continue;
        }
        let path = dir.join(name);
        match load(&path) {
            Ok(()) => {
                tracing::info!(path = %path.display(), "online: loaded");
                if name == "ViceHook.dll" && !hide_from(&path) {
                    tracing::warn!(path = %path.display(), "online: this plugin host may load plugins of its own");
                }
            }
            Err(error) => tracing::warn!(path = %path.display(), error, "online: did not load"),
        }
    }
}

#[cfg(windows)]
pub fn loaded(name: &str) -> bool {
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    let wide: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
    // SAFETY: a name that ends in a zero.
    !unsafe { GetModuleHandleW(wide.as_ptr()) }.is_null()
}

#[cfg(not(windows))]
pub fn loaded(_name: &str) -> bool {
    false
}

/// A client among the mods is not for this game: it has its own, or was not started on a server.
pub fn stays_out() -> bool {
    let var = |name| std::env::var(name).ok();
    own().is_some() || stays_out_with(var("VIMP_SERVER").as_deref(), var("KALIW_VIMP_MENU").as_deref())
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

/// Has the plugin host at `host`, just loaded, neither find the client among its `.asi` files nor
/// load it. It looks for them a good while after it was loaded: ViceHook on a thread of its own, and
/// VISE's `vise_core.dll` when its proxy asks it to begin. False: it is another host than known, and
/// may load the client.
#[cfg(windows)]
pub fn hide_from(host: &Path) -> bool {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    let wide: Vec<u16> = host.as_os_str().encode_wide().chain(Some(0)).collect();
    // SAFETY: a name that ends in a zero; mods stay loaded until the process ends.
    let base = unsafe { GetModuleHandleW(wide.as_ptr()) } as usize;
    if base == 0 {
        return false;
    }
    let instead = |name: &[u8], ours: *const ()| {
        // SAFETY: a module Windows has mapped and bound, and functions like those they stand in for.
        unsafe { listing::instead(base, name, ours as usize) }
    };
    // (Each host has some of them.)
    let first = instead(b"FindFirstFileW", listing::first as *const ());
    let first_ex = instead(b"FindFirstFileExW", listing::first_ex as *const ());
    let next = instead(b"FindNextFileW", listing::next as *const ());
    let load = instead(b"LoadLibraryW", listing::load as *const ());
    let load_ex = instead(b"LoadLibraryExW", listing::load_ex as *const ());
    next && (first || first_ex) || load || load_ex
}

/// Loads VISE's `vise_core.dll` beside its `proxy` and hides the client from it, before the proxy
/// starts it. The proxy asks for the same file and gets what is loaded. True: there is no core here,
/// or it cannot load the client.
pub fn hide_from_vise(proxy: &Path, load: impl FnOnce(&Path) -> Result<(), u32>) -> bool {
    let core = proxy.with_file_name("vise_core.dll");
    // (One that does not load now does not for the proxy either.)
    !core.is_file() || load(&core).is_err() || hide_from(&core)
}

#[cfg(not(windows))]
pub fn hide_from(_host: &Path) -> bool {
    false
}

#[cfg(windows)]
mod listing {
    use std::ffi::c_void;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, HANDLE, HMODULE, INVALID_HANDLE_VALUE, SetLastError};
    use windows_sys::Win32::Storage::FileSystem::{
        FindClose, FindFirstFileExW, FindFirstFileW, FindNextFileW, WIN32_FIND_DATAW,
    };
    use windows_sys::Win32::System::LibraryLoader::{LoadLibraryExW, LoadLibraryW};
    use windows_sys::Win32::System::Memory::{PAGE_READWRITE, VirtualProtect};

    fn kept_out(path: &str) -> bool {
        super::hidden(std::path::Path::new(path), super::server_only(), super::own().is_some())
    }

    /// # Safety
    /// `data` was filled in by Windows.
    unsafe fn is_client(data: *const WIN32_FIND_DATAW) -> bool {
        // SAFETY: by the contract.
        let name = unsafe { (*data).cFileName };
        let len = name.iter().position(|&c| c == 0).unwrap_or(name.len());
        kept_out(&String::from_utf16_lossy(&name[..len]))
    }

    pub(super) unsafe extern "system" fn first(what: *const u16, data: *mut WIN32_FIND_DATAW) -> HANDLE {
        // SAFETY: the caller's arguments, as Windows takes them.
        unsafe { begun(FindFirstFileW(what, data), data) }
    }

    pub(super) unsafe extern "system" fn first_ex(
        what: *const u16,
        level: i32,
        data: *mut c_void,
        search: i32,
        filter: *const c_void,
        flags: u32,
    ) -> HANDLE {
        // SAFETY: as in `first`; every level there is fills in the same structure.
        unsafe { begun(FindFirstFileExW(what, level, data, search, filter, flags), data.cast()) }
    }

    /// # Safety
    /// `list` has just been begun, with its first file in `data`.
    unsafe fn begun(list: HANDLE, data: *mut WIN32_FIND_DATAW) -> HANDLE {
        // SAFETY: by the contract.
        unsafe {
            if list == INVALID_HANDLE_VALUE || !is_client(data) || next(list, data) != 0 {
                return list;
            }
            FindClose(list);
            SetLastError(ERROR_FILE_NOT_FOUND);
            INVALID_HANDLE_VALUE
        }
    }

    /// # Safety
    /// `path` is null or ends in a zero.
    unsafe fn names_client(path: *const u16) -> bool {
        if path.is_null() {
            return false;
        }
        // SAFETY: by the contract.
        let path = unsafe {
            let len = (0..).position(|i| *path.add(i) == 0).unwrap_or(0);
            String::from_utf16_lossy(std::slice::from_raw_parts(path, len))
        };
        kept_out(&path)
    }

    pub(super) unsafe extern "system" fn load(path: *const u16) -> HMODULE {
        // SAFETY: the caller's argument, as Windows takes it.
        unsafe {
            if names_client(path) {
                SetLastError(ERROR_FILE_NOT_FOUND);
                return std::ptr::null_mut();
            }
            LoadLibraryW(path)
        }
    }

    pub(super) unsafe extern "system" fn load_ex(path: *const u16, file: HANDLE, flags: u32) -> HMODULE {
        // SAFETY: as in `load`.
        unsafe {
            if names_client(path) {
                SetLastError(ERROR_FILE_NOT_FOUND);
                return std::ptr::null_mut();
            }
            LoadLibraryExW(path, file, flags)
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

    #[test]
    fn a_server_gets_the_client_and_no_other_plugin() {
        let hides = |name: &str, server, own| hidden(Path::new(name), server, own);
        // The story: only the client stays out.
        assert!(hides("vimp.asi", false, true) && !hides("Menyoo.asi", false, true));
        // A server: every plugin does, and the client where the program has its own.
        assert!(hides(r"mods/Menyoo.ASI", true, true) && hides("Kerosene.asi", true, false) && hides("vimp.asi", true, true));
        assert!(!hides("vimp.asi", true, false) && !hides("dxgi.dll", true, true));
        assert!(part(Path::new("mods/vicehook.dll")) && part(Path::new("VIMP.asi")) && !part(Path::new("vicerpf_mods.dll")));
    }

    /// Our own functions look through a folder as the plugin host does.
    #[cfg(windows)]
    #[test]
    fn a_list_of_plugins_does_not_have_the_client() {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
        use windows_sys::Win32::Storage::FileSystem::{FindClose, WIN32_FIND_DATAW};
        let dir = std::env::temp_dir().join(format!("kaliw-vimp-{}", std::process::id()));
        let list = |files: &[&str], ex: bool| {
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            files.iter().for_each(|f| std::fs::write(dir.join(f), "").unwrap());
            let what: Vec<u16> = dir.join("*.asi").as_os_str().encode_wide().chain(Some(0)).collect();
            let mut found = Vec::new();
            // SAFETY: a name that ends in a zero, and room for what is found.
            unsafe {
                let mut data: WIN32_FIND_DATAW = std::mem::zeroed();
                let list = if ex {
                    listing::first_ex(what.as_ptr(), 1, (&raw mut data).cast(), 0, std::ptr::null(), 0)
                } else {
                    listing::first(what.as_ptr(), &mut data)
                };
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
        for ex in [false, true] {
            assert_eq!(list(&["a.asi", "vimp.asi", "z.asi"], ex), ["a.asi", "z.asi"]);
            assert_eq!(list(&["VIMP.asi", "z.asi"], ex), ["z.asi"]);
            assert!(list(&["vimp.asi"], ex).is_empty() && list(&[], ex).is_empty());
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn a_host_does_not_load_the_client() {
        use windows_sys::Win32::Foundation::GetLastError;
        let wide = |name: &str| name.encode_utf16().chain(Some(0)).collect::<Vec<u16>>();
        // SAFETY: names that end in a zero.
        unsafe {
            for path in [r"C:\mods\plugins\VIMP.asi", "vimp.asi", "mods/vimp.asi"].map(wide) {
                assert!(listing::load(path.as_ptr()).is_null() && GetLastError() == 2);
                assert!(listing::load_ex(path.as_ptr(), std::ptr::null_mut(), 0).is_null() && GetLastError() == 2);
            }
            let system = wide("kernel32.dll");
            assert!(!listing::load(system.as_ptr()).is_null());
            assert!(!listing::load_ex(system.as_ptr(), std::ptr::null_mut(), 0).is_null());
        }
    }

    #[test]
    fn vises_core_is_loaded_before_its_proxy_only_where_there_is_one() {
        let dir = std::env::temp_dir().join(format!("kaliw-vise-core-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let proxy = dir.join("xinput1_4.dll");
        assert!(hide_from_vise(&proxy, |_| unreachable!()));
        std::fs::write(dir.join("vise_core.dll"), "").unwrap();
        assert!(hide_from_vise(&proxy, |core| { assert!(core.ends_with("vise_core.dll")); Err(193) }));
        // (Said to be loaded, and it is not: nothing could be hidden.)
        assert!(!hide_from_vise(&proxy, |_| Ok(())));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
