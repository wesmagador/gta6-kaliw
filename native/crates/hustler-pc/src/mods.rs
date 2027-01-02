//! Native mods: every `.dll` and `.asi` in Kaliw's mods folders
//! (and in `LARP_MODS_DIR`, when set) is loaded before the title
//! starts. Ported from LarpCity's `apps/larp/src/mods.rs` (the `mods\`
//! loader; its MFG Unlocker, `winmm.dll` and host-name parts are not part of
//! this port). `LARP_NO_MODS=1` turns it off.
//!
//! Kaliw names its own folders, in its order, in `KALIW_MODS_DIRS`, and the
//! proxy of an installed VISE in `KALIW_VISE`, so the same mods load whichever
//! of the two programs draws.
//!
//! The `.asi` files beside a plugin host ([`ASI_HOSTS`], ViceHook) are left
//! to that host, which loads them itself once it has loaded; if it fails to
//! load, they are loaded here as without it.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

#[path = "../../../../crates/larp-hle/src/vimp.rs"]
pub(crate) mod vimp;
#[path = "../../../../crates/larp-hle/src/built_in.rs"]
mod of_kaliw;
pub(crate) mod aside;

/// What this renderer has itself besides: `achievements.rs`.
const ACHIEVEMENTS: &str = "Achievements.dll";

/// Whether the mod of this file name is a part of this program.
pub(crate) fn built_in(name: &str) -> bool {
    of_kaliw::is(name) || name.eq_ignore_ascii_case(ACHIEVEMENTS)
}

/// Plugin hosts that load the `.asi` files beside them themselves.
const ASI_HOSTS: &[&str] = &["vicehook.dll"];

/// The mod that has whole files in the place of the game's. It stands between
/// a program and Windows, which this program does not need: the game's files
/// are opened by us, so its `rpf` folder is read instead
/// (`system::replaced`) and the library itself stays out.
const FILES_MOD: &str = "vicerpf_mods.dll";

fn is_files_mod(path: &Path) -> bool {
    path.file_name().is_some_and(|name| name.eq_ignore_ascii_case(FILES_MOD))
}

fn off() -> bool {
    std::env::var("LARP_NO_MODS").is_ok_and(|v| v.trim() == "1")
}

/// The `rpf` folder beside [`FILES_MOD`], of the first folder that has it.
pub fn replaced_files() -> Option<PathBuf> {
    if off() || vimp::on_a_server() { None } else { files_beside(&mod_dirs()) }
}

fn files_beside(dirs: &[PathBuf]) -> Option<PathBuf> {
    let dir = dirs.iter().find(|dir| dir.join(FILES_MOD).is_file())?;
    let rpf = dir.join("rpf");
    rpf.is_dir().then_some(rpf)
}

/// What happened to one mod file in [`load_folders`].
#[derive(Debug, PartialEq, Eq)]
enum ModEvent {
    /// Loaded.
    Loaded(PathBuf),
    /// `LoadLibraryW` failed with this Windows error.
    Failed(PathBuf, u32),
    /// An `.asi` beside a plugin host that loaded: the host loads it. Loaded
    /// here as well, it would run twice, or fail with error 126 when it sorts
    /// before the host DLL it imports.
    LeftToHost { asi: PathBuf, host: PathBuf },
}

#[cfg(windows)]
pub(crate) fn load_library(path: &Path) -> Result<(), u32> {
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn LoadLibraryW(name: *const u16) -> *mut std::ffi::c_void;
        fn GetLastError() -> u32;
    }
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
    // SAFETY: a NUL-terminated UTF-16 path; the module stays loaded for the process.
    let handle = unsafe { LoadLibraryW(wide.as_ptr()) };
    if handle.is_null() {
        // SAFETY: plain query of this thread's last error.
        Err(unsafe { GetLastError() })
    } else {
        Ok(())
    }
}

#[cfg(not(windows))]
fn load_library(_path: &Path) -> Result<(), u32> {
    Err(0)
}

fn has_ext(path: &Path, ext: &str) -> bool {
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case(ext))
}

fn file_stem(path: &Path) -> String {
    path.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

/// Loads the mods of `folders` (each one's `.dll` and `.asi` files, the
/// folders in search order) with `load`, by file name within a folder, a file
/// name already seen in an earlier folder skipped, and tells `event` what
/// happened to each. In a folder with a plugin host, the `.asi` files wait
/// for the host's result: left to the host once it has loaded, else loaded
/// after it, as without a host.
fn load_folders(folders: Vec<Vec<PathBuf>>, mut load: impl FnMut(&Path) -> Result<(), u32>, mut event: impl FnMut(ModEvent)) {
    let lower = |p: &Path| p.file_name().map(|n| n.to_string_lossy().to_ascii_lowercase());
    let mut seen: HashSet<String> = HashSet::new();
    let mut load_one = |path: PathBuf, event: &mut dyn FnMut(ModEvent)| -> bool {
        match load(&path) {
            Ok(()) => {
                event(ModEvent::Loaded(path));
                true
            }
            Err(code) => {
                event(ModEvent::Failed(path, code));
                false
            }
        }
    };
    for mut files in folders {
        files.sort();
        let host = files
            .iter()
            .find(|p| lower(p).is_some_and(|n| ASI_HOSTS.contains(&n.as_str()) && !seen.contains(&n)))
            .cloned();
        let mut waiting: Vec<PathBuf> = Vec::new();
        let mut host_loaded = false;
        for path in files {
            let Some(name) = lower(&path) else { continue };
            if !seen.insert(name) {
                continue;
            }
            if host.is_some() && has_ext(&path, "asi") {
                waiting.push(path);
            } else if host.as_ref() == Some(&path) {
                host_loaded = load_one(path, &mut event);
            } else {
                load_one(path, &mut event);
            }
        }
        for asi in waiting {
            match &host {
                Some(host) if host_loaded => event(ModEvent::LeftToHost { asi, host: host.clone() }),
                _ => {
                    load_one(asi, &mut event);
                }
            }
        }
    }
}

/// The folders mods are read from, in order: `LARP_MODS_DIR` when set, then
/// Kaliw's (`KALIW_MODS_DIRS`). Without either, `mods` beside the executable.
pub(crate) fn mod_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(dir) = std::env::var_os("LARP_MODS_DIR").filter(|v| !v.is_empty()) {
        dirs.push(PathBuf::from(dir));
    }
    for dir in std::env::var_os("KALIW_MODS_DIRS").iter().flat_map(std::env::split_paths) {
        if !dir.as_os_str().is_empty() && !dirs.contains(&dir) {
            dirs.push(dir);
        }
    }
    if dirs.is_empty() {
        dirs.extend(std::env::current_exe().ok().and_then(|exe| Some(exe.parent()?.join("mods"))));
    }
    dirs
}

/// A game on a server has what comes from the server and nothing of the player's: no mod, menu or replaced file. The client is loaded alone.
/// Mods stay where they are, for the story.
fn load_for_a_server() {
    // SAFETY: the start's first thread, before anything else is loaded.
    unsafe { vimp::no_menu_key() };
    vimp::hide_every_plugin(true);
    let (mut parts, mut left_out) = (Vec::new(), 0);
    for dir in mod_dirs() {
        for path in std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()) {
            if path.is_file() && (has_ext(&path, "dll") || has_ext(&path, "asi")) {
                if vimp::taken_on_a_server(&path) { parts.push(path) } else { left_out += 1 }
            }
        }
    }
    tracing::info!(left_out, "mods: none on a server");
    // (The host first, and each file name once.)
    parts.sort_by_key(|p| (has_ext(p, "asi"), file_stem(p).to_ascii_lowercase()));
    parts.dedup_by_key(|p| p.file_name().map(|n| n.to_ascii_lowercase()));
    load_folders(vec![parts], |path| {
        load_library(path)?;
        if ASI_HOSTS.iter().any(|host| path.file_name().is_some_and(|n| n.eq_ignore_ascii_case(host))) && !vimp::hide_from(path) {
            tracing::warn!(host = %path.display(), "this plugin host may load other plugins");
        }
        Ok(())
    }, |event| tracing::info!(?event, "online: a part of VI:MP among the mods"));
    if !crate::online::clean_start() {
        vimp::load_client(load_library);
    }
}

/// Some mod is in this process, or stands in for the game's files. For a server the first are taken out ([`aside`]); the files stay until the next start.
static WITH_MODS: AtomicBool = AtomicBool::new(false);

pub(crate) fn with_mods() -> bool {
    WITH_MODS.load(Ordering::Acquire)
}

/// Whether this file makes the game one with mods: the plugin host by itself and VI:MP's own library do nothing.
fn counts(path: &Path) -> bool {
    path.file_name().is_none_or(|name| !["vicehook.dll", "vimp_stream.dll"].iter().any(|own| name.eq_ignore_ascii_case(own)))
}

/// Loads the `.dll` and `.asi` mods ([`mod_dirs`], [`load_folders`]), unless
/// `LARP_NO_MODS=1`.
pub fn load_mods() {
    if off() {
        tracing::info!("mods: off (LARP_NO_MODS=1)");
        return;
    }
    if vimp::on_a_server() {
        load_for_a_server();
        return;
    }
    let no_client = vimp::stays_out();
    // SAFETY: the start's first thread, before any mod is loaded.
    unsafe { vimp::no_menu_key() };
    if no_client {
        tracing::info!("VI:MP's client among the mods stays out");
    }
    if let Some(proxy) = std::env::var_os("KALIW_VISE").filter(|v| !v.is_empty()).map(PathBuf::from) {
        if vimp::stays_out() && !vimp::hide_from_vise(&proxy, load_library) {
            tracing::warn!("VISE loads another VI:MP client");
        }
        match load_library(&proxy) {
            Ok(()) => {
                WITH_MODS.store(true, Ordering::Release);
                tracing::info!(path = %proxy.display(), "VISE loaded");
            }
            Err(code) => tracing::warn!(path = %proxy.display(), error = code, "VISE failed to load"),
        }
    }
    let folders: Vec<Vec<PathBuf>> = mod_dirs()
        .iter()
        .filter_map(|dir| std::fs::read_dir(dir).ok())
        .map(|entries| {
            entries
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.is_file() && (has_ext(p, "dll") || has_ext(p, "asi")))
                .filter(|p| !is_files_mod(p))
                .filter(|p| !(vimp::is_client(p) && no_client))
                .filter(|p| !p.file_name().is_some_and(|name| built_in(&name.to_string_lossy())))
                .collect()
        })
        .collect();
    if let Some(folder) = replaced_files() {
        WITH_MODS.store(true, Ordering::Release);
        tracing::info!(mod_name = "vicerpf_mods", folder = %folder.display(), "mod's files are used by the program itself");
    }
    load_folders(folders, |path| {
        load_library(path)?;
        // (Before it looks for the plugins beside it.)
        let host = ASI_HOSTS.iter().any(|host| path.file_name().is_some_and(|n| n.eq_ignore_ascii_case(host)));
        if host {
            aside::listen(path);
        }
        if no_client && host && !vimp::hide_from(path) {
            tracing::warn!(host = %path.display(), "this plugin host loads another VI:MP client");
        }
        Ok(())
    }, |event| match event {
        ModEvent::Loaded(dll) => {
            WITH_MODS.fetch_or(counts(&dll), Ordering::AcqRel);
            let name = file_stem(&dll);
            tracing::info!(mod_name = %name, path = %dll.display(), "mod loaded");
                    }
        ModEvent::Failed(dll, code) => {
            let name = file_stem(&dll);
            tracing::warn!(mod_name = %name, path = %dll.display(), error = code, "mod failed to load");
        }
        ModEvent::LeftToHost { asi, host } => {
            WITH_MODS.store(true, Ordering::Release);
            let name = file_stem(&asi);
            tracing::info!(mod_name = %name, path = %asi.display(), host = %host.display(), "mod left to its plugin host");
        }
    });
    vimp::load_client(load_library);
}

#[cfg(test)]
mod tests {
    use super::{ModEvent, load_folders};
    use std::path::PathBuf;

    fn run(folders: Vec<Vec<&str>>, fail: &[&str]) -> Vec<ModEvent> {
        let folders = folders.into_iter().map(|f| f.into_iter().map(PathBuf::from).collect()).collect();
        let mut events = Vec::new();
        load_folders(
            folders,
            |p| if fail.iter().any(|f| p.ends_with(f)) { Err(126) } else { Ok(()) },
            |e| events.push(e),
        );
        events
    }

    #[test]
    fn loads_dlls_and_asis_and_skips_duplicate_names() {
        let events = run(vec![vec!["a/menu.dll", "a/trainer.asi"], vec!["b/MENU.dll", "b/other.dll"]], &[]);
        assert_eq!(
            events,
            vec![
                ModEvent::Loaded("a/menu.dll".into()),
                ModEvent::Loaded("a/trainer.asi".into()),
                ModEvent::Loaded("b/other.dll".into()),
            ]
        );
    }

    #[test]
    fn a_host_alone_is_no_mod() {
        assert!(!super::counts("m/ViceHook.dll".as_ref()) && !super::counts("vimp_stream.dll".as_ref()));
        assert!(super::counts("m/Menyoo.asi".as_ref()) && super::counts("m/dxgi.dll".as_ref()));
    }

    #[test]
    fn a_part_of_the_game_is_no_mod() {
        assert!(["achievements.dll", "larp_skip_player_inputs.dll", "larp_exit_game.dll"].iter().all(|name| super::built_in(name)));
        assert!(!super::built_in("vicehook.dll") && !super::built_in("Modmee.asi"));
    }

    #[test]
    fn the_files_mod_counts_once_and_only_when_it_is_active() {
        let root = std::env::temp_dir().join(format!("kaliw-files-mod-{}", std::process::id()));
        let dirs: Vec<PathBuf> = ["a", "b"].iter().map(|name| root.join(name)).collect();
        for dir in &dirs {
            std::fs::create_dir_all(dir.join("rpf")).unwrap();
        }
        std::fs::write(dirs[0].join("vicerpf_mods.dll.disabled"), "").unwrap();
        assert_eq!(super::files_beside(&dirs), None);
        std::fs::write(dirs[1].join("vicerpf_mods.dll"), "").unwrap();
        assert_eq!(super::files_beside(&dirs), Some(dirs[1].join("rpf")));
        assert!(super::is_files_mod(&dirs[1].join("ViceRPF_Mods.dll")));
        std::fs::remove_dir_all(root).unwrap();
    }

    /// The only test here that touches the environment.
    #[test]
    fn kaliws_folders_are_read_in_its_order() {
        let dirs = [PathBuf::from("a"), PathBuf::from("b"), PathBuf::from("a")];
        // SAFETY: nobody else in these tests reads or writes this name.
        unsafe { std::env::set_var("KALIW_MODS_DIRS", std::env::join_paths(dirs).unwrap()) };
        let found = super::mod_dirs();
        // SAFETY: as above.
        unsafe { std::env::remove_var("KALIW_MODS_DIRS") };
        assert_eq!(found[found.len() - 2..], [PathBuf::from("a"), PathBuf::from("b")]);
    }

    #[test]
    fn asis_beside_vicehook_are_left_to_it_unless_it_fails() {
        let events = run(vec![vec!["m/x.asi", "m/ViceHook.dll"]], &[]);
        assert_eq!(
            events,
            vec![
                ModEvent::Loaded("m/ViceHook.dll".into()),
                ModEvent::LeftToHost { asi: "m/x.asi".into(), host: "m/ViceHook.dll".into() },
            ]
        );
        let events = run(vec![vec!["m/x.asi", "m/ViceHook.dll"]], &["ViceHook.dll"]);
        assert_eq!(
            events,
            vec![ModEvent::Failed("m/ViceHook.dll".into(), 126), ModEvent::Loaded("m/x.asi".into())]
        );
    }
}
