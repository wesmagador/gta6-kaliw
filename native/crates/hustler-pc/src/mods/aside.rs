// Kaliw, 2026-12-31: GPL-3.0-or-later.
//! The mods taken out of the running game for a server, and brought back for the story. None is known by name:
//!
//! 1. What has a way to stop is told to ([`system::stops`]): VISE unloads its plugins itself.
//! 2. A plugin of ViceHook's is made to be unloaded while the game runs. A script of ours does that between the plugins' own, on the thread they all
//!    run on, as ViceHook does when it loads a changed one again. Scripts and key handlers of any other mod are taken from it there too.
//! 3. Everything else is put to sleep ([`silence`]).
//!
//! If one mod cannot be, all come back and nobody goes to the server: the player reads which it is.
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::*};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use super::vimp;

mod reach;
mod silence;

/// The script runs with the world: not in a menu, and not until ViceHook has found a thread to run it on.
const RUNS_WITHIN: Duration = Duration::from_secs(25);
/// A plugin's own threads hold it until they end. One that stays is put to sleep instead.
const GONE_WITHIN: Duration = Duration::from_secs(5);
/// What the online client may know of these files: they are in the process, but asleep (`client/integrity.h`).
const SAID: &str = "KALIW_MODS_ASIDE";

/// What is needed to bring them back.
struct Aside {
    /// ViceHook's plugins that were unloaded, in the order they were loaded in.
    plugins: Vec<PathBuf>,
    /// The scripts and key handlers of the others.
    scripts: Vec<(usize, usize)>,
    keys: Vec<usize>,
    /// Those that were told to stop.
    stopped: Vec<system::Stops>,
    asleep: Option<silence::Asleep>,
}

/// Nothing: the mods are in the game. It is held for as long as that changes.
static ASIDE: Mutex<Option<Aside>> = Mutex::new(None);

fn lock<T>(what: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    what.lock().unwrap_or_else(PoisonError::into_inner)
}

/// `path` lies in one of `dirs`, however either is written.
fn lies_in(path: &Path, dirs: &[PathBuf]) -> bool {
    let plain = |path: &Path| path.to_string_lossy().trim_start_matches(r"\\?\").replace('/', "\\").trim_end_matches('\\').to_lowercase();
    let path = plain(path);
    dirs.iter().map(|dir| plain(dir)).any(|dir| !dir.is_empty() && path.strip_prefix(&dir).is_some_and(|rest| rest.starts_with('\\')))
}

/// What the player reads of the mods that stay in the game.
fn cannot(names: &[String]) -> String {
    format!("Não deu para desativar com o jogo aberto: {}. Tire da pasta Mods para entrar no online.", names.join(", "))
}

pub(super) use system::listen;

/// Takes every mod out. It waits, so not on a thread the game waits for. An error: they are all back, and nobody is to go to a server.
pub(crate) fn put_aside() -> Result<(), String> {
    let mut aside = lock(&ASIDE);
    if aside.is_some() {
        return Ok(());
    }
    // (Also from the host's own command that loads them again.)
    vimp::hide_every_plugin(true);
    let mut out = Aside { plugins: Vec::new(), scripts: Vec::new(), keys: Vec::new(), stopped: Vec::new(), asleep: None };
    if let Err(why) = take_out(&mut out) {
        tracing::warn!(why, "mods: they cannot all be taken out of the running game");
        back(out);
        return Err(why);
    }
    let names: Vec<_> = system::libraries().iter().filter(|l| l.is_mod).filter_map(|l| Some(l.path.file_name()?.to_string_lossy().to_lowercase())).collect();
    tracing::info!(unloaded = out.plugins.len(), asleep = names.len(), "mods: none runs in the game now");
    // SAFETY: on Windows other threads may read the variables meanwhile.
    unsafe { std::env::set_var(SAID, names.join(";")) };
    *aside = Some(out);
    Ok(())
}

fn take_out(out: &mut Aside) -> Result<(), String> {
    let mods = || system::libraries().into_iter().filter(|l| l.is_mod).collect::<Vec<_>>();
    let mut all = mods();
    for one in all.iter().filter_map(system::stops) {
        let name = one.name.clone();
        let stopped = one.stop();
        out.stopped.push(one);
        if !stopped {
            return Err(cannot(&[name]));
        }
    }
    if !out.stopped.is_empty() {
        all = mods();
    }
    if !system::host_is_ours() {
        // (The online client would go by the plugin host of what was just stopped.)
        return Err(cannot(&out.stopped.iter().map(|s| s.name.clone()).collect::<Vec<_>>()));
    }
    let (plugins, others): (Vec<_>, Vec<_>) = all.into_iter().partition(system::is_plugin);
    (out.scripts, out.keys) = system::registered(&others);
    if !(plugins.is_empty() && out.scripts.is_empty() && out.keys.is_empty()) {
        // (The last first: one may use another that was there before it.)
        let bases = plugins.iter().rev().map(|l| l.base).collect();
        system::on_the_plugins_thread(system::Work::Out { plugins: bases, scripts: out.scripts.clone(), keys: out.keys.clone() })?;
        out.plugins = plugins.into_iter().map(|l| l.path).collect();
        let from = Instant::now();
        while from.elapsed() < GONE_WITHIN && mods().iter().any(|l| out.plugins.contains(&l.path)) {
            std::thread::sleep(Duration::from_millis(50));
        }
    }
    if !mods().is_empty() {
        out.asleep = Some(silence::all().map_err(|names: Vec<String>| cannot(&names))?);
    }
    Ok(())
}

fn back(out: Aside) {
    vimp::hide_every_plugin(false);
    // SAFETY: as in `put_aside`.
    unsafe { std::env::remove_var(SAID) };
    if let Some(asleep) = out.asleep {
        asleep.wake();
    }
    if !(out.plugins.is_empty() && out.scripts.is_empty() && out.keys.is_empty())
        && let Err(why) = system::on_the_plugins_thread(system::Work::In { plugins: out.plugins, scripts: out.scripts, keys: out.keys })
    {
        tracing::warn!(why, "mods: ViceHook's plugins stay out until the game's next start");
    }
    out.stopped.iter().for_each(system::Stops::begin);
}

/// The story has its mods again.
pub(crate) fn bring_back() {
    let mut aside = lock(&ASIDE);
    if let Some(out) = aside.take() {
        back(out);
        tracing::info!("mods: back in the story");
    }
}

/// Watches over the mods while the player is on a server, and brings them back once the story is.
pub(crate) fn back_with_the_story() {
    static WAITING: AtomicBool = AtomicBool::new(false);
    if lock(&ASIDE).is_none() || WAITING.swap(true, AcqRel) {
        return;
    }
    let made = std::thread::Builder::new().name("pc-mods-aside".into()).spawn(|| {
        use crate::online::{ONLINE, STORY, phase};
        let (from, mut away, mut stirred, mut online) = (Instant::now(), false, 0, 0u32);
        loop {
            std::thread::sleep(Duration::from_secs(1));
            if let Some(asleep) = lock(&ASIDE).as_mut().and_then(|a| a.asleep.as_mut()) {
                let ran = asleep.stirs();
                if !ran.is_empty() {
                    stirred += 1;
                    // (It is put to sleep again, and nobody leaves the server for it. Looking takes seconds of a processor's: more and more seldom.)
                    online += u32::from(phase() == ONLINE);
                    let put_back = if phase() == ONLINE && online.is_power_of_two() { asleep.again() } else { 0 };
                    tracing::warn!(stirred, put_back, mods = ran.join(", "), "mods: one ran though it is to sleep");
                }
            }
            away |= phase() != STORY;
            // (Asked to join and never left the story: they come back too.)
            if phase() == STORY && (away || from.elapsed() > Duration::from_secs(60)) {
                // (The story's own start is over with.)
                std::thread::sleep(Duration::from_secs(5));
                if phase() == STORY {
                    break;
                }
            }
        }
        bring_back();
        WAITING.store(false, Release);
    });
    if made.is_err() {
        WAITING.store(false, Release);
    }
}

mod system {
    use std::ffi::{CStr, c_void};
    use std::os::windows::ffi::{OsStrExt, OsStringExt};
    use std::sync::atomic::AtomicUsize;

    use windows_sys::Win32::Foundation::{FreeLibrary, HMODULE};
    use windows_sys::Win32::System::LibraryLoader::{
        GetModuleFileNameW, GetModuleHandleW, GetProcAddress, LOAD_LIBRARY_SEARCH_DEFAULT_DIRS, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR, LoadLibraryExW,
    };
    use windows_sys::Win32::System::ProcessStatus::EnumProcessModules;
    use windows_sys::Win32::System::Threading::GetCurrentProcess;

    use super::*;

    /// A library in this process, or the game's program.
    #[derive(Clone, Debug)]
    pub(super) struct Library {
        pub base: usize,
        pub path: PathBuf,
        pub is_mod: bool,
        /// The plugin host and the online client.
        pub stays: bool,
        pub is_game: bool,
    }

    /// All of them, in the order they were loaded in. A mod is what lies in a mods folder or VISE's, whatever loaded it.
    pub(super) fn libraries() -> Vec<Library> {
        let vises: Vec<PathBuf> = std::env::var_os("KALIW_VISE").and_then(|proxy| Some(Path::new(&proxy).parent()?.to_path_buf())).into_iter().collect();
        let dirs = crate::mods::mod_dirs();
        let mut bases: Vec<HMODULE> = vec![std::ptr::null_mut(); 4096];
        let mut bytes = 0;
        // SAFETY: room for as many as it is told of.
        if unsafe { EnumProcessModules(GetCurrentProcess(), bases.as_mut_ptr(), size_of_val(&*bases) as u32, &mut bytes) } == 0 {
            return Vec::new();
        }
        bases.truncate(bytes as usize / size_of::<HMODULE>());
        // SAFETY: the program's own handle.
        let game = unsafe { GetModuleHandleW(std::ptr::null()) } as usize;
        bases.into_iter().filter_map(|base| Some((base as usize, path_of(base)?))).map(|(base, path)| {
            let vises_own = lies_in(&path, &vises);
            let online = !crate::mods::counts(&path) || vimp::is_client(&path) || path.file_name().is_some_and(|n| n.eq_ignore_ascii_case(vimp::CLIENT_FILE));
            let stays = online && !vises_own;
            let plugin = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("asi"));
            Library { is_mod: !stays && base != game && (vises_own || plugin || lies_in(&path, &dirs)), stays, is_game: base == game, base, path }
        }).collect()
    }

    /// (For a plugin's copy ViceHook has Windows answer with the file it is a copy of.)
    fn path_of(base: HMODULE) -> Option<PathBuf> {
        let mut path = [0u16; 1024];
        // SAFETY: room for as many words as it is told of; a library that went meanwhile has no name.
        let len = unsafe { GetModuleFileNameW(base, path.as_mut_ptr(), path.len() as u32) } as usize;
        (len > 0 && len < path.len()).then(|| std::ffi::OsString::from_wide(&path[..len]).into())
    }

    fn find(base: usize, name: &CStr) -> Option<usize> {
        // SAFETY: a library that is there, and a name that ends in a zero.
        unsafe { GetProcAddress(base as HMODULE, name.as_ptr().cast()) }.map(|f| f as usize)
    }

    pub(super) fn is_plugin(l: &Library) -> bool {
        // SAFETY: a library Windows has mapped, loaded a moment ago and taken out by nobody but us.
        unsafe { imports(l.base, b"ViceHook.dll") }
    }

    /// # Safety
    /// `base` is a 64-bit library Windows has mapped.
    unsafe fn imports(base: usize, library: &[u8]) -> bool {
        // SAFETY: its headers and import table, as Windows read them itself.
        unsafe {
            let word = |at: usize| (at as *const u32).read_unaligned() as usize;
            let table = word(base + word(base + 0x3c) + 24 + 112 + 8);
            table != 0
                && (base + table..)
                    .step_by(20)
                    .map(|row| word(row + 12))
                    .take_while(|&name| name != 0)
                    .any(|name| CStr::from_ptr((base + name) as *const _).to_bytes().eq_ignore_ascii_case(library))
        }
    }

    /// A mod that can be stopped, and begun again: VISE's `core/include/vise/core_runtime.h` promises both.
    pub(super) struct Stops {
        pub name: String,
        stop: usize,
        begin: usize,
        folder: PathBuf,
    }

    pub(super) fn stops(l: &Library) -> Option<Stops> {
        let (stop, begin) = (find(l.base, c"vise_core_shutdown")?, find(l.base, c"vise_core_bootstrap")?);
        Some(Stops { name: "VISE".into(), stop, begin, folder: l.path.parent()?.to_path_buf() })
    }

    impl Stops {
        /// It waits for its own threads and plugins, which may hang.
        pub(super) fn stop(&self) -> bool {
            let (say, hear) = std::sync::mpsc::channel();
            let at = self.stop;
            let made = std::thread::Builder::new().name("pc-mods-stop".into()).spawn(move || {
                // SAFETY: the library's own function, declared like this; it stays loaded.
                unsafe { std::mem::transmute::<usize, unsafe extern "C" fn()>(at)() };
                let _ = say.send(());
            });
            made.is_ok() && hear.recv_timeout(Duration::from_secs(20)).is_ok()
        }

        pub(super) fn begin(&self) {
            let folder: Vec<u16> = self.folder.as_os_str().encode_wide().chain(Some(0)).collect();
            // SAFETY: as above, with a folder that ends in a zero.
            let begun = unsafe { std::mem::transmute::<usize, unsafe extern "C" fn(*const u16) -> i32>(self.begin)(folder.as_ptr()) };
            tracing::info!(name = self.name, begun, "mods: begins again");
        }
    }

    type Two = unsafe extern "C" fn(usize, usize);
    type One = unsafe extern "C" fn(usize);

    /// ViceHook, which the mods brought.
    static HOST: AtomicUsize = AtomicUsize::new(0);
    /// (Module, script), and key handlers, as they were given to ViceHook: it does not say them again.
    static SCRIPTS: Mutex<Vec<(usize, usize)>> = Mutex::new(Vec::new());
    static KEYS: Mutex<Vec<usize>> = Mutex::new(Vec::new());
    /// ViceHook's own four functions behind ours.
    static THEIRS: [AtomicUsize; 4] = [const { AtomicUsize::new(0) }; 4];

    unsafe extern "C" fn script_in(module: usize, main: usize) {
        lock(&SCRIPTS).push((module, main));
        // SAFETY: ViceHook's function, with what it was called with.
        unsafe { std::mem::transmute::<usize, Two>(THEIRS[0].load(Acquire))(module, main) }
    }
    unsafe extern "C" fn script_out(module: usize) {
        lock(&SCRIPTS).retain(|s| s.0 != module);
        // SAFETY: as above.
        unsafe { std::mem::transmute::<usize, One>(THEIRS[1].load(Acquire))(module) }
    }
    unsafe extern "C" fn key_in(handler: usize) {
        lock(&KEYS).push(handler);
        // SAFETY: as above.
        unsafe { std::mem::transmute::<usize, One>(THEIRS[2].load(Acquire))(handler) }
    }
    unsafe extern "C" fn key_out(handler: usize) {
        lock(&KEYS).retain(|&k| k != handler);
        // SAFETY: as above.
        unsafe { std::mem::transmute::<usize, One>(THEIRS[3].load(Acquire))(handler) }
    }

    /// Hears what the mods give the plugin host at `path`, just loaded.
    pub(in crate::mods) fn listen(path: &Path) {
        let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
        // SAFETY: a name that ends in a zero.
        let base = unsafe { GetModuleHandleW(wide.as_ptr()) } as usize;
        if base == 0 {
            return;
        }
        HOST.store(base, Release);
        let ours: [(&CStr, usize); 4] = [
            (c"scriptRegister", script_in as *const () as usize),
            (c"scriptUnregister", script_out as *const () as usize),
            (c"keyboardHandlerRegister", key_in as *const () as usize),
            (c"keyboardHandlerUnregister", key_out as *const () as usize),
        ];
        for ((name, ours), theirs) in ours.into_iter().zip(&THEIRS) {
            let done = find(base, name).ok_or_else(|| "it has none".to_owned()).and_then(|at| {
                // SAFETY: a function of a library that was loaded a moment ago and that no mod has called yet; ours has its signature.
                let code = unsafe { std::slice::from_raw_parts(at as *const u8, 32) };
                let (len, fields) = reach::first_instructions(code, at).ok_or("its beginning cannot be moved")?;
                // SAFETY: as above.
                unsafe { larp_loader::detour(at, &code[..len], &fields, ours, theirs) }.map_err(|e| e.to_string())
            });
            if let Err(why) = done {
                tracing::warn!(?name, why, "mods: what they give ViceHook here is not heard");
            }
        }
    }

    /// The plugin host the online client would find is not one that a stopped mod brought.
    pub(super) fn host_is_ours() -> bool {
        let name: Vec<u16> = "ViceHook.dll".encode_utf16().chain(Some(0)).collect();
        // SAFETY: a name that ends in a zero.
        let base = unsafe { GetModuleHandleW(name.as_ptr()) } as usize;
        base == 0 || libraries().iter().any(|l| l.base == base && l.stays)
    }

    /// What code of these mods' was given to ViceHook.
    pub(super) fn registered(of: &[Library]) -> (Vec<(usize, usize)>, Vec<usize>) {
        let theirs = |at: usize| of.iter().any(|l| silence::extent(l.base).contains(&at));
        let scripts = lock(&SCRIPTS).iter().copied().filter(|&(module, main)| theirs(module) || theirs(main)).collect();
        let keys = lock(&KEYS).iter().copied().filter(|&k| theirs(k)).collect();
        (scripts, keys)
    }

    pub(super) enum Work {
        Out { plugins: Vec<usize>, scripts: Vec<(usize, usize)>, keys: Vec<usize> },
        In { plugins: Vec<PathBuf>, scripts: Vec<(usize, usize)>, keys: Vec<usize> },
    }

    #[derive(Clone, Copy)]
    struct Host {
        script_in: Two,
        script_out: One,
        key_in: One,
        key_out: One,
        wait: unsafe extern "C" fn(u32),
    }

    static TODO: Mutex<Option<(Host, Work)>> = Mutex::new(None);
    static DONE: AtomicBool = AtomicBool::new(false);

    fn host() -> Option<Host> {
        let base = Some(HOST.load(Acquire)).filter(|&base| base != 0)?;
        // SAFETY: the host stays loaded until the game ends. Its functions, as its `main.h` declares them.
        unsafe {
            Some(Host {
                script_in: std::mem::transmute::<usize, Two>(find(base, c"scriptRegister")?),
                script_out: std::mem::transmute::<usize, One>(find(base, c"scriptUnregister")?),
                key_in: std::mem::transmute::<usize, One>(find(base, c"keyboardHandlerRegister")?),
                key_out: std::mem::transmute::<usize, One>(find(base, c"keyboardHandlerUnregister")?),
                wait: std::mem::transmute::<usize, unsafe extern "C" fn(u32)>(find(base, c"scriptWait")?),
            })
        }
    }

    /// Has `work` done where the plugins' scripts run, and waits for it. The pause menu has the world stand still, so it closes.
    pub(super) fn on_the_plugins_thread(work: Work) -> Result<(), String> {
        let host = host().ok_or("O ViceHook dos mods não respondeu.")?;
        DONE.store(false, Release);
        *lock(&TODO) = Some((host, work));
        // SAFETY: the program's own handle, and a function that is there as long as it is.
        unsafe { (host.script_in)(GetModuleHandleW(std::ptr::null()) as usize, script as *const () as usize) };
        crate::panels::shut();
        let (from, mut pressed) = (Instant::now(), Instant::now());
        while !DONE.load(Acquire) {
            // Not begun in time: it finds nothing to do when it is.
            if from.elapsed() > RUNS_WITHIN && lock(&TODO).take().is_some() {
                return Err("Os mods não puderam ser desativados agora. Feche o menu do jogo e tente de novo.".into());
            }
            if hustler_input::in_a_menu() && pressed.elapsed() > Duration::from_millis(1200) {
                hustler_input::press_menu();
                pressed = Instant::now();
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        Ok(())
    }

    unsafe extern "C" fn script() {
        let Some((host, work)) = lock(&TODO).take() else { return };
        // SAFETY: a script of ViceHook's, where its functions are called from, and no other script or key handler runs until this one waits or ends.
        unsafe {
            match work {
                Work::Out { plugins, scripts, keys } => {
                    plugins.iter().for_each(|&base| (host.script_out)(base));
                    scripts.iter().for_each(|&(module, _)| (host.script_out)(module));
                    keys.iter().for_each(|&key| (host.key_out)(key));
                    // (Their fibers go at the end of this turn.)
                    (host.wait)(0);
                    (host.wait)(0);
                    for base in plugins {
                        FreeLibrary(base as *mut c_void);
                    }
                }
                Work::In { plugins, scripts, keys } => {
                    for path in plugins {
                        let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
                        let flags = LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_DEFAULT_DIRS;
                        if LoadLibraryExW(wide.as_ptr(), std::ptr::null_mut(), flags).is_null() {
                            tracing::warn!(path = %path.display(), error = %std::io::Error::last_os_error(), "mods: did not come back");
                        }
                    }
                    scripts.iter().for_each(|&(module, main)| (host.script_in)(module, main));
                    keys.iter().for_each(|&key| (host.key_in)(key));
                }
            }
        }
        DONE.store(true, Release);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mod_is_what_lies_in_a_mods_folder() {
        let dirs = [PathBuf::from(r"D:\Game\Mods\"), PathBuf::new()];
        assert!(lies_in(Path::new(r"d:/game/mods/Menu.asi"), &dirs) && lies_in(Path::new(r"\\?\D:\Game\Mods\sub\a.dll"), &dirs));
        assert!(!lies_in(Path::new(r"D:\Game\Mods2\a.dll"), &dirs) && !lies_in(Path::new(r"C:\Windows\System32\ntdll.dll"), &dirs));
        assert!(cannot(&["Menu".into(), "Other".into()]).contains("Menu, Other"));
    }
}
