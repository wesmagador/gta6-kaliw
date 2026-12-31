//! Native mods: every `.dll` and `.asi` in the `mods` folder beside the
//! program (and in `LARP_MODS_DIR`, when set) is loaded before the title
//! starts. Ported from LarpCity's `apps/larp/src/mods.rs` (the `mods\`
//! loader; its MFG Unlocker, `winmm.dll` and host-name parts are not part of
//! this port). `LARP_NO_MODS=1` turns it off.
//!
//! Launchers that install mods know VODKA's folder and not ours, so the mods
//! of a VODKA installed for the player (`%LOCALAPPDATA%\vodka\mods`) load as
//! well, after our own (`LARP_VODKA_MODS=0`: only our own). A file name found
//! in both folders loads from ours. The copy in the title's folder has one
//! mods folder instead, `Mods` there (`game_folder`).
//!
//! VISE is no file of a mods folder: its `xinput1_4.dll` stands beside the
//! executable, in VODKA's folder or in `Mods\VISE`, and starts `vise_core.dll`.
//! [`load_vise`] loads it by its path.
//!
//! VI:MP's client is a part of the game (`larp_hle::vimp`), not one of these.
//!
//! `LARP_ULTRAWIDE=1` (the launcher's Ultrawide toggle) starts the built-in
//! VI-Ultrawide by outcome (github.com/outcome/VI-Ultrawide, crate
//! `larp-ultrawide`), its options in `ultrawide\uw-options.ini`. Choosing 3440x1440
//! or a 16:10 preset through `LARP_RESOLUTION` starts only the resolution,
//! aspect and UI patches at the requested size.
//!
//! The `.asi` files beside a plugin host ([`ASI_HOSTS`], ViceHook) are left
//! to that host, which loads them itself once it has loaded; if it fails to
//! load, they are loaded here as without it.

use crate::game_folder;
use larp_hle::{built_in, vimp};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// Plugin hosts that load the `.asi` files beside them themselves.
const ASI_HOSTS: &[&str] = &["vicehook.dll"];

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
fn load_library(path: &Path) -> Result<(), u32> {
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

/// The folders mods are read from, in order: `LARP_MODS_DIR` when set, `mods`
/// beside the executable, then VODKA's ([`vodka_dir`]). In the title's folder: `Mods` there, and so without a
/// mod in either of them ([`games_own`]).
pub fn mod_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(dir) = std::env::var_os("LARP_MODS_DIR").filter(|v| !v.is_empty()) {
        dirs.push(PathBuf::from(dir));
    }
    let usual = match game_folder::mods() {
        Some(only) => vec![only],
        None => games_own().map_or_else(launchers, |only| vec![only]),
    };
    for dir in usual {
        if !dirs.contains(&dir) {
            dirs.push(dir);
        }
    }
    dirs
}

/// The mods folders launchers know.
fn launchers() -> Vec<PathBuf> {
    own_dir().into_iter().chain(vodka_dir()).map(|dir| dir.join("mods")).collect()
}

/// The mods in the title's folder, for a launcher's start: a launcher that was reinstalled, or whose folders are gone,
/// leaves the player without any, while those that were copied there are still whole.
fn games_own() -> Option<PathBuf> {
    static OWN: std::sync::OnceLock<Option<PathBuf>> = std::sync::OnceLock::new();
    OWN.get_or_init(|| {
        let own = game_folder::launched_mods()?;
        let empty = !launchers().iter().any(|dir| game_folder::has_mods(dir)) && game_folder::has_mods(&own);
        empty.then(|| {
            tracing::info!(folder = %own.display(), "the launcher's folders have no mods: those in the game's folder are used");
            own
        })
    })
    .clone()
}

/// The folder VODKA is installed in for the player, whose mods we share.
fn vodka_dir() -> Option<PathBuf> {
    if std::env::var("LARP_VODKA_MODS").is_ok_and(|v| v.trim() == "0") {
        return None;
    }
    Some(PathBuf::from(std::env::var_os("LOCALAPPDATA").filter(|v| !v.is_empty())?).join("vodka"))
}

fn own_dir() -> Option<PathBuf> {
    std::env::current_exe().ok()?.parent().map(Path::to_path_buf)
}

/// The first of `dirs` with a whole VISE: its proxy and the core it starts.
/// An `xinput1_4.dll` alone can be anything and is not ours to load.
fn vise_proxy(dirs: &[PathBuf]) -> Option<PathBuf> {
    dirs.iter()
        .find(|dir| dir.join("vise_core.dll").is_file() && dir.join("xinput1_4.dll").is_file())
        .map(|dir| dir.join("xinput1_4.dll"))
}

/// The proxy of an installed VISE, ours before VODKA's; in the title's folder the one among its mods,
/// and so where the mods are taken from there.
fn installed_vise() -> Option<PathBuf> {
    match game_folder::vise() {
        Some(only) => vise_proxy(&[only]),
        None => {
            let own = games_own().map(|mods| mods.join(game_folder::VISE));
            vise_proxy(&own_dir().into_iter().chain(vodka_dir()).chain(own).collect::<Vec<_>>())
        }
    }
}

/// The same mods for the native renderer (`crate::native`): the folders as one
/// path list, and VISE's proxy.
pub fn for_native() -> (std::ffi::OsString, Option<PathBuf>) {
    // A folder whose name no list can hold is left out alone.
    let folders = mod_dirs().into_iter().filter(|dir| std::env::join_paths([dir]).is_ok());
    (std::env::join_paths(folders).unwrap_or_default(), installed_vise())
}

/// Starts VISE if it is installed. Loading a proxy Windows already loaded
/// from the same path only counts it once more.
fn load_vise() -> Option<PathBuf> {
    let proxy = installed_vise()?;
    if vimp::stays_out() && !vimp::hide_from_vise(&proxy, load_library) {
        tracing::warn!("VISE loads another VI:MP client");
    }
    match load_library(&proxy) {
        Ok(()) => {
            tracing::info!(path = %proxy.display(), "VISE loaded");
            eprintln!("VISE loaded ({}).", proxy.display());
        }
        Err(code) => {
            tracing::warn!(path = %proxy.display(), error = code, "VISE failed to load");
            eprintln!("VISE did not load (Windows error {code}): running without it.");
        }
    }
    proxy.parent().map(Path::to_path_buf)
}

/// Pending resolution patches. The title can still report a listed size
/// when the mod renders to a different output and UI target.
#[derive(Clone, Copy)]
pub struct UltrawideTarget {
    pub output: (u32, u32),
    pub ui: (u32, u32),
    pub hosted: bool,
}

static ULTRAWIDE_TARGET: std::sync::OnceLock<UltrawideTarget> = std::sync::OnceLock::new();

pub fn ultrawide_target() -> Option<UltrawideTarget> {
    ULTRAWIDE_TARGET.get().copied()
}

/// Starts the built-in VI-Ultrawide ([`larp_ultrawide`]) when
/// `LARP_ULTRAWIDE=1`, its options in `ultrawide\uw-options.ini` beside the
/// executable; or, for a Resolution the title does not list
/// ([`unlisted_resolution`], 3440x1440 or 16:10), only its resolution, aspect and UI
/// patches at that size, whatever the toggle says: the ini is not used
/// then, and the back-buffer block, heaps and page pool stay this layer's
/// (`hooks` capacities and `backbuffer_budget`, sized from that output).
/// `game_dir` is the title's folder (its version check), `settings` its settings file.
pub fn start_ultrawide(game_dir: Option<&Path>, settings: &Path) {
    let toggled = std::env::var("LARP_ULTRAWIDE").is_ok_and(|v| v.trim() == "1");
    let custom = unlisted_resolution(settings);
    if !toggled && custom.is_none() {
        return;
    }
    let Some(dir) = std::env::current_exe().ok().and_then(|exe| exe.parent().map(|d| d.join("ultrawide"))) else {
        return;
    };
    let started = larp_ultrawide::start_at(dir, game_dir.map(Path::to_path_buf), custom);
    if started.patching
        && let Some(output) = started.res
    {
        let _ = ULTRAWIDE_TARGET.set(UltrawideTarget {
            output,
            ui: started.ui.unwrap_or(output),
            hosted: started.hosted,
        });
        larp_hle::settings::any_size_patches(larp_ultrawide::settle);
    }
    let res = started.res.map_or("the title's own".to_string(), |(w, h)| format!("{w}x{h}"));
    tracing::info!(res = %res, patching = started.patching, toggled, hosted = started.hosted, "ultrawide on");
    match custom {
        Some(_) => eprintln!(
            "Resolution {res} requests the built-in VI-Ultrawide patches by outcome. This preset ignores uw-options.ini."
        ),
        None => eprintln!(
            "Ultrawide on (VI-Ultrawide by outcome): {res} resolution; options in {}.",
            started.ini.display()
        ),
    }
}

/// Reads `resolution = ...` from `settings.ini` when `LARP_RESOLUTION` is unset.
pub fn settings_ini_resolution(path: &Path) -> Option<String> {
    let text = std::fs::read_to_string(path).ok()?;
    for line in text.trim_start_matches('\u{feff}').lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with([';', '#', '[']) {
            continue;
        }
        if let Some((key, rest)) = trimmed.split_once('=')
            && key.trim().eq_ignore_ascii_case("resolution")
        {
            let value = rest.split([';', '#']).next().unwrap_or("").trim();
            if !value.is_empty() && !value.eq_ignore_ascii_case("default") {
                return Some(value.to_owned());
            }
        }
    }
    None
}

/// The Resolution option's size (`LARP_RESOLUTION`, else `settings.ini`) when
/// the title's own mode list lacks it (3440x1440 or a 16:10 preset). These
/// sizes need [`larp_ultrawide`]'s any-resolution patches, which this then
/// starts with that size whatever the Ultrawide toggle says.
fn unlisted_resolution(settings: &Path) -> Option<(u32, u32)> {
    let text = std::env::var("LARP_RESOLUTION")
        .ok()
        .filter(|v| !v.trim().is_empty())
        .or_else(|| settings_ini_resolution(settings))?;
    let (w, h) = larp_game::settings::output_choice(&text)?;
    (!larp_game::settings::title_lists(w, h)).then_some((w, h))
}

/// A game on a server has what comes from the server and nothing of the player's: no mod, menu or replaced file. The client is loaded alone.
/// Mods stay where they are, for the story.
fn load_for_a_server() {
    // SAFETY: the start's first thread, before anything else is loaded.
    unsafe { vimp::no_menu_key() };
    vimp::hide_every_plugin(true);
    // (F10 still lists them.)
    larp_hle::settings::configure_mods(mod_dirs(), None);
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
    vimp::load_client(load_library);
}

/// Loads the `.dll` and `.asi` mods ([`mod_dirs`], [`load_folders`]), unless
/// `LARP_NO_MODS=1`.
pub fn load_mods() {
    if std::env::var("LARP_NO_MODS").is_ok_and(|v| v.trim() == "1") {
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
    let vise = load_vise();
    let roots = mod_dirs();
    larp_hle::settings::configure_mods(roots.clone(), vise);
    let folders: Vec<Vec<PathBuf>> = roots
        .iter()
        .filter_map(|dir| std::fs::read_dir(dir).ok())
        .map(|entries| {
            entries
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.is_file() && (has_ext(p, "dll") || has_ext(p, "asi")))
                .filter(|p| !(vimp::is_client(p) && no_client))
                .filter(|p| !p.file_name().is_some_and(|name| built_in::is(&name.to_string_lossy())))
                .collect()
        })
        .collect();
    load_folders(folders, |path| {
        load_library(path)?;
        // (Before it looks for the plugins beside it.)
        if no_client && ASI_HOSTS.iter().any(|host| path.file_name().is_some_and(|n| n.eq_ignore_ascii_case(host))) && !vimp::hide_from(path) {
            tracing::warn!(host = %path.display(), "this plugin host loads another VI:MP client");
        }
        Ok(())
    }, |event| match event {
        ModEvent::Loaded(dll) => {
            let name = file_stem(&dll);
            tracing::info!(mod_name = %name, path = %dll.display(), "mod loaded");
            eprintln!("Mod {name} loaded ({}).", dll.display());
        }
        ModEvent::Failed(dll, code) => {
            let name = file_stem(&dll);
            tracing::warn!(mod_name = %name, path = %dll.display(), error = code, "mod failed to load");
            eprintln!("Mod {name} did not load (Windows error {code}): running without it.");
        }
        ModEvent::LeftToHost { asi, host } => {
            let name = file_stem(&asi);
            let host_file = host.file_name().unwrap_or_default().to_string_lossy();
            tracing::info!(mod_name = %name, path = %asi.display(), host = %host.display(), "mod left to its plugin host");
            eprintln!("Mod {name}: left to {host_file}, which loads the .asi files beside it.");
        }
    });
    vimp::load_client(load_library);
}

#[cfg(test)]
mod tests {
    use super::{ModEvent, load_folders, vise_proxy};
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
    fn vise_is_its_proxy_with_its_core_and_the_one_of_the_mods_first() {
        let root = std::env::temp_dir().join(format!("kaliw-vise-{}", std::process::id()));
        let dirs = [root.join("mods"), root.join("own")];
        for dir in &dirs {
            std::fs::create_dir_all(dir).unwrap();
            std::fs::write(dir.join("xinput1_4.dll"), b"").unwrap();
        }
        assert_eq!(vise_proxy(&dirs), None);
        std::fs::write(dirs[1].join("vise_core.dll"), b"").unwrap();
        assert_eq!(vise_proxy(&dirs), Some(dirs[1].join("xinput1_4.dll")));
        std::fs::write(dirs[0].join("vise_core.dll"), b"").unwrap();
        assert_eq!(vise_proxy(&dirs), Some(dirs[0].join("xinput1_4.dll")));
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn the_resolution_is_read_from_the_settings_file_in_use() {
        let path = std::env::temp_dir().join(format!("kaliw-size-{}.ini", std::process::id()));
        std::fs::write(&path, "[picture]\n; resolution = 1280x720\nresolution = 3440x1440 ; mine\n").unwrap();
        assert_eq!(super::settings_ini_resolution(&path).as_deref(), Some("3440x1440"));
        std::fs::write(&path, "resolution = default\n").unwrap();
        assert_eq!(super::settings_ini_resolution(&path), None);
        std::fs::remove_file(&path).unwrap();
        assert_eq!(super::settings_ini_resolution(&path), None);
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
