// Kaliw, 2026-12-29: GPL-3.0-or-later.
//! A server joined and left while the game runs, as a session of its own: the client's side is `client/session.h` of
//! github.com/wesmagador/gta6-mp (`hud-kaliw/0003-entrar-sem-reiniciar.patch`).
//!
//! The client is loaded when the player picks the first server, with what `vimp play` would have given it as variables; a game in which nobody goes
//! online never has it. It has the game make a world of its own, and on the way back the story from its last save. Meanwhile the saves are set aside
//! ([`crate::system::sessions`]): what the game saves on a server never reaches the story's.
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::*};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use crate::system::sessions::{self, Saves};
use crate::mods::vimp;
use crate::worlds::{self, Requests};

/// What the client says it is doing (`gta6_online_state`).
pub(crate) const STORY: i32 = 0;
pub(crate) const ONLINE: i32 = 2;
const LEAVING: i32 = 3;
/// It has given up waiting for the story.
const STUCK: i32 = 4;

type State = unsafe extern "C" fn() -> i32;
type Ask = unsafe extern "C" fn();
type SetHost = unsafe extern "C" fn(unsafe extern "C" fn(i32) -> i32);

struct Client {
    state: State,
    join: Ask,
    leave: Ask,
    /// Whether the picture is to stay black (`gta6_online_covered`); an older client does not say.
    covered: Option<State>,
}
/// What `vimp play` may have said of the server before, and does not say of every one.
const OF_THE_LAST: [&str; 5] = ["VIMP_PASSWORD", "VIMP_DISCORD_PASS", "VIMP_STREAM_DIR", "VIMP_STREAM_REV", "VIMP_LOADSCREEN_DIR"];

static CLIENT: OnceLock<Client> = OnceLock::new();
/// The server joined last.
static SERVER: Mutex<Option<String>> = Mutex::new(None);

/// This game can go to a server as it is: it has its own client and was not started on one.
pub(crate) fn ready() -> bool {
    static STARTED_ON_ONE: OnceLock<bool> = OnceLock::new();
    // (Joining sets the variable: asked for the first time, it is still the start's.)
    let started = *STARTED_ON_ONE.get_or_init(|| CLIENT.get().is_none() && std::env::var("VIMP_SERVER").is_ok_and(|v| !v.is_empty()));
    let off = std::env::var("KALIW_ONLINE_RESTART").is_ok_and(|v| v.trim() == "1");
    (!started || CLIENT.get().is_some()) && !off && vimp::own().is_some()
}

/// Only for a verified server without streamed files. The launcher supplied
/// VIMP_SERVER, so no story plugins or replacement files were loaded. Wait
/// for the world before starting a managed session so Leave can read the save.
pub(crate) fn clean_start() -> bool {
    if std::env::var("KALIW_CLEAN_JOIN").as_deref() != Ok("1") {
        return false;
    }
    let (Some(dir), Ok(server)) = (vimp::own(), std::env::var("VIMP_SERVER")) else { return false };
    // SAFETY: the game is starting on Windows, before loading the client.
    unsafe {
        std::env::remove_var("KALIW_CLEAN_JOIN");
        std::env::set_var("VIMP_SESSION", "1");
    }
    let made = std::thread::Builder::new().name("pc-clean-join".into()).spawn(move || {
        tracing::info!("online: clean start, waiting for the story world");
        let mut clear = None;
        let began = Instant::now();
        while !crate::render::frames::world_drawn() || !settled(&mut clear) {
            if began.elapsed() > Duration::from_secs(300) {
                tracing::warn!("online: the world was not ready for the clean session");
                return;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        crate::panels::entering::begin(&server);
        *SERVER.lock().unwrap_or_else(PoisonError::into_inner) = Some(server);
        match load(&dir) {
            Ok(client) => {
                let _ = CLIENT.set(client);
                tracing::info!("online: joining from a clean game");
            }
            Err(why) => {
                crate::panels::entering::over();
                tracing::warn!(why, "online: clean session could not start");
            }
        }
    });
    if let Err(error) = made {
        tracing::warn!(%error, "online: using the standalone server client");
        // SAFETY: no session worker was started.
        unsafe { std::env::remove_var("VIMP_SESSION") };
        return false;
    }
    true
}

pub(crate) fn phase() -> i32 {
    // SAFETY: the client's function; it is never unloaded.
    CLIENT.get().map_or(STORY, |client| unsafe { (client.state)() })
}

/// The new world is there, and the player not yet where the server has them: nobody is to see how the story begins anew.
pub(crate) fn covered() -> bool {
    // SAFETY: the client's function; it is never unloaded.
    CLIENT.get().and_then(|client| client.covered).is_some_and(|covered| unsafe { covered() } != 0)
}

/// The server the game is on, or on the way to.
pub(crate) fn server() -> Option<String> {
    matches!(phase(), 1 | ONLINE).then(|| SERVER.lock().unwrap_or_else(PoisonError::into_inner).clone())?
}

/// Takes the game to the server that `vars` name. Not on a thread the game waits for.
/// Ok(false): it cannot be done here, and the game has to be started anew for it.
pub(crate) fn join(vars: &[(String, String)]) -> Result<bool, String> {
    if !ready() {
        return Ok(false);
    }
    let server = vars.iter().find(|(name, _)| name == "VIMP_SERVER").map(|(_, value)| value.clone()).ok_or("O VI:MP não disse em qual servidor entrar.")?;
    if matches!(phase(), 1 | 3) {
        return Err("O jogo ainda está trocando de sessão.".into());
    }
    // SAFETY: on Windows other threads may read the variables meanwhile.
    unsafe { OF_THE_LAST.iter().for_each(|name| std::env::remove_var(name)) };
    for (name, value) in vars.iter().map(|(name, value)| (&**name, &**value)).chain([("VIMP_SESSION", "1")]) {
        // SAFETY: as above.
        unsafe { std::env::set_var(name, value) };
    }
    *SERVER.lock().unwrap_or_else(PoisonError::into_inner) = Some(server);
    match CLIENT.get() {
        // SAFETY: the client's function; it is never unloaded.
        Some(client) => unsafe { (client.join)() },
        None => {
            let client = match vimp::own().ok_or_else(|| "it is not here".to_owned()).and_then(|dir| load(&dir)) {
                Ok(client) => client,
                Err(why) => {
                    tracing::warn!(why, "online: the client does not go in while the game runs");
                    return Ok(false);
                }
            };
            let _ = CLIENT.set(client);
        }
    }
    tracing::info!("online: joining a server from the running game");
    if std::env::var("KALIW_TRACE_HUD").is_ok_and(|v| v.trim() == "1") {
        note_the_hud();
    }
    leave_the_menu();
    Ok(true)
}

/// Writes down which parts of the game's HUD come and go on a server, so that the server's own can keep to them: which names stand for the map, the
/// player's health and the money is not known yet. The first game on a server only, and so many lines.
fn note_the_hud() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let _ = std::thread::Builder::new().name("pc-hud-notes".into()).spawn(|| {
            let (mut before, mut lines, mut seen_online) = (Vec::new(), 0, false);
            while lines < 150 && !(seen_online && phase() != ONLINE) {
                std::thread::sleep(Duration::from_millis(250));
                if phase() != ONLINE {
                    continue;
                }
                seen_online = true;
                let now = hustler_input::hud_shown();
                let (came, went) = (names(&now, &before), names(&before, &now));
                if !(came.is_empty() && went.is_empty()) {
                    tracing::info!("online: HUD: came [{came}] went [{went}]");
                    lines += 1;
                }
                before = now;
            }
        });
    });
}

/// Those of `these` that are not among `others`.
fn names(these: &[u32], others: &[u32]) -> String {
    these.iter().filter(|name| !others.contains(name)).map(|name| format!("{name:08x}")).collect::<Vec<_>>().join(" ")
}

/// Back to the story. False: the game is on no server it joined itself.
pub(crate) fn leave() -> bool {
    static REQUEST: Mutex<()> = Mutex::new(());
    let Ok(_request) = REQUEST.try_lock() else { return true };
    let Some(client) = CLIENT.get() else { return false };
    if phase() != ONLINE {
        // A second click during the transition is already handled.
        return matches!(phase(), LEAVING | STUCK);
    }
    let session = SESSION.load(Acquire);
    crate::panels::shut();
    // Keep VI:MP ticking under the menu until the title actually releases pause.
    // This runs on the panel worker, never on a script or rendering thread.
    let from = Instant::now();
    let mut clear = None;
    while from.elapsed() < CLOSES_WITHIN {
        if SESSION.load(Acquire) != session || phase() != ONLINE {
            return true;
        }
        dismiss_pause();
        if settled(&mut clear) {
            if SESSION.load(Acquire) == session && phase() == ONLINE {
                tracing::info!(elapsed = ?from.elapsed(), "online: leaving for the story");
                // SAFETY: the client's function. Host::Back checks pause again after cleanup.
                unsafe { (client.leave)() };
            }
            return true;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    tracing::warn!(menu = hustler_input::menu(), requests = worlds::pause_requests(), "online: still paused, staying online");
    false
}

/// VI:MP's own Disconnect button bypasses leave(). Close its pause during
/// part(), before undo() relinquishes the script and calls Host::Back.
/// Keep doing this even if the script stops ticking. Stop before switching saves.
pub(crate) fn close_on_disconnect() {
    if !LOADING.load(Acquire) && phase() == LEAVING {
        crate::panels::shut();
        dismiss_pause();
    }
}

fn leave_the_menu() {
    crate::panels::shut();
    let before = phase();
    for _ in 0..5 {
        std::thread::sleep(Duration::from_millis(500));
        if phase() != before || !dismiss_pause() {
            return;
        }
    }
    tracing::warn!("online: the pause menu stays open; the session changes once the player closes it");
}

// Loading and system pause also count as menus. Toggling them queues a
// new pause as soon as the player exists again.
fn can_dismiss(menu: Option<&str>) -> bool {
    matches!(menu, Some("map" | "frontend" | "user_pause" | "menu_pause" | "pause_menu"))
}

// Share the debounce across both sides of the script handoff.
fn dismiss_pause() -> bool {
    static LAST: Mutex<Option<Instant>> = Mutex::new(None);
    let mut last = LAST.lock().unwrap_or_else(PoisonError::into_inner);
    if !can_dismiss(hustler_input::menu()) {
        return false;
    }
    if last.is_none_or(|at| at.elapsed() >= PRESSES_EVERY) {
        hustler_input::press_menu();
        *last = Some(Instant::now());
    }
    true
}

static SESSION: AtomicUsize = AtomicUsize::new(0);

static LOADING: AtomicBool = AtomicBool::new(false);
static CLEAR: Mutex<Option<(Instant, u64)>> = Mutex::new(None);
/// Cancel before disconnecting if the game still has a pause request.
const CLOSES_WITHIN: Duration = Duration::from_secs(14);
/// The menu is gone for the player some time before the game is done with it, and a story asked for in between never loads: 2026-12-31, asked for 0.4 s
/// after the press, the game stood at its loading screen for 100 s and read no save, as on the 29th. So long, and so many frames, nothing of it is to be seen.
const DONE_AFTER: (Duration, u64) = (Duration::from_millis(1500), 45);
/// Between two presses: the menu fades out, and another press would open it again.
const PRESSES_EVERY: Duration = Duration::from_millis(900);

/// Host::Back polls every 50 ms on the script thread. The frame path closes
/// pause even if the script is suspended. Only a real clear window counts:
/// elapsed time alone must never grant permission to load behind a menu.
fn menu_closed_for_the_story() -> bool {
    if LOADING.load(Acquire) {
        return true;
    }
    if !settled(&mut CLEAR.lock().unwrap_or_else(PoisonError::into_inner)) {
        return false;
    }
    LOADING.store(true, Release);
    tracing::info!("online: pause released, returning to the story");
    true
}

fn settled(clear: &mut Option<(Instant, u64)>) -> bool {
    stable(clear, hustler_input::menu(), worlds::pause_requests(), (Instant::now(), crate::render::frames::now()))
}

fn stable(clear: &mut Option<(Instant, u64)>, menu: Option<&str>, requests: u32, now: (Instant, u64)) -> bool {
    if menu.is_some() || requests != 0 {
        *clear = None;
        return false;
    }
    is_done_with(*clear.get_or_insert(now), now)
}

/// The menu was seen last at `since` (when, and which frame).
fn is_done_with(since: (Instant, u64), now: (Instant, u64)) -> bool {
    now.0.duration_since(since.0) >= DONE_AFTER.0 && now.1.saturating_sub(since.1) >= DONE_AFTER.1
}

// A timeout is never permission to close the player's window.
const OFFER_RECOVERY: Duration = Duration::from_secs(60);

fn can_recover(elapsed: Duration, phase: i32, same_session: bool, read: bool) -> bool {
    same_session && matches!(phase, LEAVING | STUCK) && !read && elapsed >= OFFER_RECOVERY
}

#[cfg(windows)]
fn player_wants_story() -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        IDYES, MB_DEFBUTTON2, MB_ICONQUESTION, MB_SETFOREGROUND, MB_YESNO, MessageBoxW,
    };
    let title = windows_sys::w!("Kaliw - Voltar ao modo história");
    let question = windows_sys::w!("O jogo ainda não leu o save da história. Deseja reabrir o modo história agora?\n\nEscolha Sim para reabrir a história pelo launcher ou Não para continuar aguardando com o jogo aberto.");
    // SAFETY: static, terminated UTF-16 on the watcher thread.
    unsafe { MessageBoxW(std::ptr::null_mut(), question, title, MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON2 | MB_SETFOREGROUND) == IDYES }
}

#[cfg(not(windows))]
fn player_wants_story() -> bool { false }

fn watch_the_way_back(session: usize) {
    let (from, mut before, mut said) = (Instant::now(), None, 0);
    while SESSION.load(Acquire) == session && matches!(phase(), LEAVING | STUCK) {
        if sessions::story_was_read() {
            return;
        }
        let (now, seconds, read) = (Requests::now(), from.elapsed().as_secs(), sessions::story_was_read());
        if now != before {
            tracing::info!(seconds, read, "worlds: {}", now.map_or("nothing is there".to_owned(), |now| now.to_string()));
            before = now;
        }
        if seconds / 10 > said {
            said = seconds / 10;
            tracing::warn!(seconds, menu = hustler_input::menu(), read, "online: the story is not back yet");
        }
        let stalled = || can_recover(from.elapsed(), phase(), SESSION.load(Acquire) == session, sessions::story_was_read());
        if stalled() {
            tracing::warn!("online: stalled while returning to the story; keeping the game open");
            if let Some(code) = std::env::var("KALIW_STORY_EXIT").ok().and_then(|s| s.parse::<u32>().ok())
                && player_wants_story() && stalled()
            {
                crate::system::return_to_story(code);
            }
            return;
        }
        std::thread::sleep(Duration::from_millis(250));
    }
}

/// The client asks about the saves (`Host` in `session.h`): 0 not yet, 1 done, -1 it cannot be.
unsafe extern "C" fn host(what: i32) -> i32 {
    static ASKED: AtomicUsize = AtomicUsize::new(0);
    match what {
        // (The client asks for the other world next, on this thread, which runs its script.)
        1 => {
            if ASKED.load(Acquire) == 0 {
                SESSION.fetch_add(1, AcqRel);
                *CLEAR.lock().unwrap_or_else(PoisonError::into_inner) = None;
                LOADING.store(false, Release);
            }
            let answer = sessions::change(Saves::Server, &ASKED);
            if answer != 0 {
                crate::panels::entering::over();
            }
            if answer > 0 {
                // SAFETY: a script of the game's runs on this thread, and the client's functions with it.
                unsafe { worlds::free() };
            }
            answer
        }
        2 if !menu_closed_for_the_story() => 0,
        2 => {
            let answer = sessions::change(Saves::Returning, &ASKED);
            if answer > 0 {
                // SAFETY: as above.
                unsafe { worlds::free() };
                // The client requests the world only after this callback succeeds.
                let session = SESSION.load(Acquire);
                if let Err(error) = std::thread::Builder::new().name("pc-story-watch".into()).spawn(move || watch_the_way_back(session)) {
                    tracing::warn!(%error, "online: could not watch the story load");
                }
            }
            answer
        }
        3 => {
            // Stop the watcher before switching save roots clears the read flag.
            if ASKED.load(Acquire) == 0 {
                SESSION.fetch_add(1, AcqRel);
            }
            sessions::change(Saves::Story, &ASKED)
        }
        4 => i32::from(sessions::story_was_read()),
        _ => -1,
    }
}

#[cfg(windows)]
fn load(dir: &Path) -> Result<Client, String> {
    use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
    for name in ["ViceHook.dll", vimp::CLIENT_FILE] {
        if vimp::loaded(name) {
            continue;
        }
        let path = dir.join(name);
        crate::mods::load_library(&path).map_err(|error| {
            tracing::warn!(path = %path.display(), error, "online: did not load");
            format!("{name}: error {error}")
        })?;
        tracing::info!(path = %path.display(), "online: loaded");
    }
    let name: Vec<u16> = vimp::CLIENT_FILE.encode_utf16().chain(Some(0)).collect();
    // SAFETY: names that end in a zero; the module stays loaded.
    let find = |function: &std::ffi::CStr| unsafe { GetProcAddress(GetModuleHandleW(name.as_ptr()), function.as_ptr().cast()) };
    let all = (find(c"gta6_online_host"), find(c"gta6_online_state"), find(c"gta6_online_join"), find(c"gta6_online_leave"));
    let (Some(set_host), Some(state), Some(join), Some(leave)) = all else {
        return Err("another client than this program knows".into());
    };
    let covered = find(c"gta6_online_covered");
    // SAFETY: the client's functions, declared like this at the end of its `vimp.cpp`.
    unsafe {
        std::mem::transmute::<_, SetHost>(set_host)(host);
        Ok(Client {
            state: std::mem::transmute::<_, State>(state),
            join: std::mem::transmute::<_, Ask>(join),
            leave: std::mem::transmute::<_, Ask>(leave),
            covered: covered.map(|covered| std::mem::transmute::<_, State>(covered)),
        })
    }
}

#[cfg(not(windows))]
fn load(_dir: &Path) -> Result<Client, String> {
    let _: (Option<SetHost>, _) = (None, host as unsafe extern "C" fn(i32) -> i32);
    Err("only on Windows".into())
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_pending_pause_or_reopened_menu_resets_the_clear_window() {
        use super::*;
        let start = Instant::now();
        let mut clear = None;
        let mut check = |s, menu, count| stable(&mut clear, menu, count, (start + Duration::from_secs(s), s * 50));
        assert!(!check(0, None, 0));
        assert!(!check(2, None, 1));
        assert!(!check(3, None, 0));
        assert!(!check(5, Some("pause_menu"), 0));
        assert!(!check(6, None, 0));
        assert!(check(8, None, 0));
        assert!(!can_dismiss(Some("extra_pause")));
    }

    #[test]
    fn the_menu_is_done_with_after_a_time_and_some_frames() {
        let t = std::time::Instant::now();
        let after = |ms, frames: u64| super::is_done_with((t, 100), (t + std::time::Duration::from_millis(ms), 100 + frames));
        assert!(!after(400, 60) && !after(1600, 10) && after(1500, 45));
    }

    #[test]
    fn loading_is_not_a_pause_and_a_slow_or_finished_return_is_not_restarted() {
        use super::*;
        assert!(can_dismiss(Some("pause_menu")) && can_dismiss(Some("map")));
        for menu in [None, Some("sys_pause"), Some("no_local_player"), Some("modal")] {
            assert!(!can_dismiss(menu));
        }
        assert!(!can_recover(Duration::from_secs(27), LEAVING, true, false));
        assert!(!can_recover(OFFER_RECOVERY, LEAVING, false, false));
        assert!(!can_recover(OFFER_RECOVERY, LEAVING, true, true));
        assert!(!can_recover(OFFER_RECOVERY, STORY, true, false));
        assert!(can_recover(OFFER_RECOVERY, STUCK, true, false));
    }

    #[test]
    fn what_came_is_what_was_not_there() {
        assert_eq!(super::names(&[1, 0x2c79_0e9c], &[1, 7]), "2c790e9c");
        assert_eq!(super::names(&[1], &[1]), "");
    }
}
