// Kaliw, 2026-12-29: GPL-3.0-or-later.
//! Has Steam show that the player plays "Grand Theft Auto VI" (`steam_status` in the settings).
//!
//! Steam shows a game from outside its shop while a program it started itself runs. So the copy in the title's folder is
//! in the player's Steam library, with the argument `steam`, and every start asks Steam to start that: it finds the game
//! running and only waits for its end. A Steam that is closed stays closed. Started from the library with no game there, it is the game.
//!
//! Steam reads its list of such games when it starts, and writes it itself while it runs. So it is closed once to add
//! ours, and the player is asked before.

use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use larp_hle::settings::startup;
use windows_sys::Win32::Foundation::{ERROR_ACCESS_DENIED, GetLastError, WAIT_ABANDONED, WAIT_OBJECT_0};
use windows_sys::Win32::System::Registry::{
    HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RRF_RT_REG_SZ, RegGetValueW,
};
use windows_sys::Win32::System::Threading::{
    CreateMutexW, INFINITE, OpenMutexW, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
    QueryFullProcessImageNameW, ReleaseMutex, SYNCHRONIZATION_SYNCHRONIZE, WaitForSingleObject,
};

mod pictures;
mod shortcuts;

/// What Steam starts the copy with.
pub const ARGUMENT: &str = "steam";
const OPTION: &str = "steam_status";
/// Owned while a game runs, and there while the one Steam started waits for it.
const GAME: &str = "Local\\gta6-playing";
const WAITS: &str = "Local\\gta6-steam-waits";
const KEY: &str = "Software\\Valve\\Steam";

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}

fn owned(handle: *mut std::ffi::c_void) -> Option<OwnedHandle> {
    // SAFETY: a handle that was just opened and is nobody else's.
    (!handle.is_null()).then(|| unsafe { OwnedHandle::from_raw_handle(handle) })
}

fn by_steam() -> bool {
    let mut arguments = std::env::args_os().skip(1);
    arguments.next().is_some_and(|a| a == ARGUMENT) && arguments.next().is_none()
}

/// For the program Steam started: whether a game ran, which it then waited for. Else this is to be the game.
pub fn waited() -> bool {
    if !by_steam() {
        return false;
    }
    let (game, waits) = (wide(GAME), wide(WAITS));
    let mut waiting = None;
    let mut ran = false;
    loop {
        // SAFETY: a name that ends with a zero.
        let Some(running) = owned(unsafe { OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, 0, game.as_ptr()) }) else {
            // SAFETY: only reads this thread's last error. (A game with more rights than Steam has: there is one.)
            return ran || unsafe { GetLastError() } == ERROR_ACCESS_DENIED;
        };
        // SAFETY: as above, with no particular rights.
        waiting = waiting.or_else(|| owned(unsafe { CreateMutexW(std::ptr::null(), 0, waits.as_ptr()) }));
        ran = true;
        // SAFETY: a live handle.
        if !matches!(unsafe { WaitForSingleObject(running.as_raw_handle(), INFINITE) }, WAIT_OBJECT_0 | WAIT_ABANDONED) {
            return true;
        }
        // SAFETY: this thread has it since.
        unsafe { ReleaseMutex(running.as_raw_handle()) };
        drop(running);
        // A game that starts itself anew, for another server, is soon there.
        std::thread::sleep(Duration::from_secs(5));
    }
}

/// While it is there, the game runs.
pub struct Playing(OwnedHandle);

impl Playing {
    fn begin() -> Option<Playing> {
        let name = wide(GAME);
        // SAFETY: a name that ends with a zero, no particular rights.
        let game = owned(unsafe { CreateMutexW(std::ptr::null(), 0, name.as_ptr()) })?;
        // SAFETY: a live handle. (Another game may run. This one is then told so.)
        let got = unsafe { WaitForSingleObject(game.as_raw_handle(), 2000) };
        matches!(got, WAIT_OBJECT_0 | WAIT_ABANDONED).then_some(Playing(game))
    }
}

impl Drop for Playing {
    fn drop(&mut self) {
        // SAFETY: a live handle, which the thread that made this has.
        unsafe { ReleaseMutex(self.0.as_raw_handle()) };
    }
}

fn registry_text(name: &str) -> Option<String> {
    let (key, name) = (wide(KEY), wide(name));
    let mut text = [0u16; 1024];
    let mut size = size_of_val(&text) as u32;
    // SAFETY: names that end with a zero, and a buffer of `size` bytes.
    let done = unsafe {
        RegGetValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr(), RRF_RT_REG_SZ, std::ptr::null_mut(), text.as_mut_ptr().cast(), &mut size)
    };
    let end = text.iter().position(|c| *c == 0)?;
    (done == 0 && end > 0).then(|| String::from_utf16(&text[..end]).ok()).flatten()
}

fn registry_number(name: &str) -> Option<u32> {
    let (key, name) = (wide(&format!("{KEY}\\ActiveProcess")), wide(name));
    let (mut number, mut size) = (0u32, 4u32);
    // SAFETY: as above.
    let done = unsafe {
        RegGetValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr(), RRF_RT_REG_DWORD, std::ptr::null_mut(), (&raw mut number).cast(), &mut size)
    };
    (done == 0 && number != 0).then_some(number)
}

struct Steam {
    program: PathBuf,
    folder: PathBuf,
}

impl Steam {
    fn installed() -> Option<Steam> {
        let steam = Steam { program: registry_text("SteamExe")?.into(), folder: registry_text("SteamPath")?.into() };
        steam.program.is_file().then_some(steam)
    }

    /// Its process, when it runs. (The number stays in the registry after a crash, and may be another program's then.)
    fn runs() -> Option<OwnedHandle> {
        // SAFETY: opens a process for a look at its name and its end.
        let process = owned(unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE, 0, registry_number("pid")?) })?;
        let mut name = [0u16; 1024];
        let mut size = name.len() as u32;
        // SAFETY: a live handle and a buffer of `size` characters.
        let done = unsafe { QueryFullProcessImageNameW(process.as_raw_handle(), 0, name.as_mut_ptr(), &mut size) };
        let name = String::from_utf16_lossy(&name[..size as usize]);
        // SAFETY: a live handle.
        let ended = unsafe { WaitForSingleObject(process.as_raw_handle(), 0) } == WAIT_OBJECT_0;
        (done != 0 && !ended && name.to_ascii_lowercase().ends_with("\\steam.exe")).then_some(process)
    }

    /// The list of the player who is signed in, else of the last one who was.
    fn list(&self) -> Option<PathBuf> {
        let users = self.folder.join("userdata");
        let config = |user: u32| users.join(user.to_string()).join("config");
        let signed_in = Self::runs().and_then(|_| registry_number("ActiveUser")).map(config).filter(|dir| dir.is_dir());
        let last = || {
            let all = std::fs::read_dir(&users).ok()?.flatten();
            let numbers = all.filter_map(|e| e.file_name().to_str()?.parse::<u32>().ok()).filter(|n| *n != 0);
            let used = |dir: &PathBuf| std::fs::metadata(dir.join("localconfig.vdf")).and_then(|m| m.modified()).ok();
            numbers.map(config).filter(|dir| dir.is_dir()).max_by_key(used)
        };
        Some(signed_in.or_else(last)?.join("shortcuts.vdf"))
    }

    fn close(&self) -> Result<(), String> {
        let Some(process) = Self::runs() else { return Ok(()) };
        let asked = Command::new(&self.program).arg("-shutdown").stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
        asked.map_err(|e| e.to_string())?;
        // SAFETY: a live handle.
        match unsafe { WaitForSingleObject(process.as_raw_handle(), 60_000) } {
            WAIT_OBJECT_0 => Ok(()),
            _ => Err("o Steam não fechou".into()),
        }
    }
}

fn read(list: &Path) -> std::io::Result<Vec<u8>> {
    match std::fs::read(list) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        other => other,
    }
}

const UNKNOWN: &str = "a lista de jogos do Steam tem um formato desconhecido e não foi alterada";

fn add(list: &Path, program: &str, folder: &str) -> Result<u32, String> {
    let said = |e: std::io::Error| e.to_string();
    let old = read(list).map_err(said)?;
    let new = shortcuts::with(&old, program, folder, ARGUMENT).map_err(|_| UNKNOWN)?;
    let id = shortcuts::find(&new, program, ARGUMENT).ok().flatten().ok_or(UNKNOWN)?;
    if !old.is_empty() {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |t| t.as_secs());
        std::fs::write(list.with_file_name(format!("shortcuts.vdf.gta6-{now}")), &old).map_err(said)?;
    }
    let part = list.with_file_name("shortcuts.vdf.gta6-part");
    std::fs::write(&part, &new).and_then(|()| std::fs::rename(&part, list)).map_err(said)?;
    Ok(id)
}

const QUESTION: &str = "Mostrar no Steam que você está jogando Grand Theft Auto VI?\n\n\
    O jogo entra na sua biblioteca do Steam. O Steam fecha e abre de novo, só desta vez: \
    termine antes o que estiver fazendo nele.\n\n\
    Dá para mudar depois em Configurações Avançadas, na opção Status no Steam.";

fn fill(list: PathBuf, id: u32) -> Option<std::thread::JoinHandle<()>> {
    std::thread::Builder::new().name("gta6: Steam".into()).spawn(move || pictures::fill(&list, id)).ok()
}

/// The number of the copy in `game` in Steam's list, where it is put when the player wants it.
fn listed(settings: &Path, game: &Path) -> Result<Option<u32>, String> {
    let Some(steam) = Steam::installed() else { return Ok(None) };
    let folder = std::path::absolute(game).map_err(|e| e.to_string())?.join("x64");
    let program = folder.join("GTA6.exe");
    if !program.is_file() {
        return Err("a cópia do programa não está na pasta do jogo".into());
    }
    let (Some(program), Some(folder)) = (program.to_str(), folder.to_str()) else { return Err("o caminho do jogo não serve para o Steam".into()) };
    let list = steam.list().ok_or("nenhuma conta do Steam neste PC")?;
    let there = read(&list).map_err(|e| e.to_string())?;
    if let Some(id) = shortcuts::find(&there, program, ARGUMENT).map_err(|_| UNKNOWN)? {
        // (Those who had the game in their library before it had pictures.)
        fill(list, id);
        return Ok(Some(id));
    }
    if !crate::native::ask(QUESTION) {
        startup::choose(settings, OPTION, "off").map_err(|e| e.to_string())?;
        return Ok(None);
    }
    steam.close()?;
    let id = add(&list, program, folder)?;
    // Steam is closed, and shows them as it starts. It does not wait long for a slow network: they are then there next time.
    let filled = fill(list, id);
    let until = Instant::now() + Duration::from_secs(20);
    while filled.as_ref().is_some_and(|thread| !thread.is_finished()) && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(100));
    }
    Ok(Some(id))
}

/// Tells Steam, unless the player does not want it. The game goes on whatever comes of it, and is over with the result.
pub fn playing(settings: &Path, game: &Path) -> Option<Playing> {
    let playing = Playing::begin()?;
    if startup::written(settings, OPTION).is_some_and(|v| v.eq_ignore_ascii_case("off")) {
        return Some(playing);
    }
    // Steam started this one, or the launcher it comes from; or its program still waits, from before a change of server.
    let shown = by_steam() || std::env::var("SteamGameId").is_ok_and(|id| !matches!(id.trim(), "" | "0"));
    let name = wide(WAITS);
    // SAFETY: a name that ends with a zero.
    if shown || owned(unsafe { OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, 0, name.as_ptr()) }).is_some() {
        return Some(playing);
    }
    // (To ask it would open it.)
    if Steam::runs().is_none() {
        tracing::info!("Steam: is closed, and stays closed");
        return Some(playing);
    }
    match listed(settings, game) {
        Ok(Some(id)) => {
            // By the desktop's own program: Steam may have ended meanwhile, and is then started neither in a launcher's
            // group of processes nor with its log open.
            let asked = Command::new("explorer.exe").arg(shortcuts::address(id)).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
            match asked {
                Ok(_) => tracing::info!("Steam: asked to show the game"),
                Err(error) => tracing::warn!(%error, "Steam: not asked to show the game"),
            }
        }
        Ok(None) => tracing::info!("Steam: does not show the game"),
        Err(why) => tracing::warn!(why, "Steam: does not show the game"),
    }
    Some(playing)
}
