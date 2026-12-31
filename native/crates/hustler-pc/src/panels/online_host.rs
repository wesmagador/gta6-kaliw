//! What Kaliw's "Online" screen (`crates/larp-hle/src/settings/menu/online.rs`) asks of this program. It is one of three: Kaliw's, which the player
//! started, its starter's, and the game's, which this is. VI:MP starts Kaliw anew on another server once this game has ended.
use std::ffi::OsString;
use std::path::PathBuf;
use std::process::Command;
use std::time::Duration;

use crate::online;

pub(super) fn roots() -> Vec<PathBuf> {
    super::mods::native_roots().to_vec()
}

pub(super) fn layer() -> Option<PathBuf> {
    super::kaliw()
}

pub(super) fn game() -> Option<PathBuf> {
    let folder = std::env::var_os("LARP_GAME_DIR").filter(|dir| !dir.is_empty())?;
    Some(PathBuf::from(folder).join(crate::title::PROGRAM))
}

/// Kaliw's process: it is the last to end.
pub(super) fn pid() -> u32 {
    std::env::var("KALIW_PID").ok().and_then(|pid| pid.trim().parse().ok()).unwrap_or_else(std::process::id)
}

/// A variable as Kaliw was started with it.
pub(super) fn var(name: &str) -> Option<OsString> {
    first(name).filter(|v| !v.is_empty()).map(OsString::from)
}

/// Where Kaliw has the saves and the settings, and what may be made again.
pub(super) fn data() -> Option<PathBuf> {
    folder("LARP_DATA_DIR")
}

pub(super) fn cache() -> Option<PathBuf> {
    folder("KALIW_CACHE")
}

fn folder(var: &str) -> Option<PathBuf> {
    std::env::var_os(var).filter(|dir| !dir.is_empty()).map(PathBuf::from)
}

/// What it starts is Kaliw anew, as the player started it: without what Kaliw and its starter told this program.
pub(super) fn prepare(command: &mut Command) {
    for (name, _) in std::env::vars_os() {
        if told_us(&name.to_string_lossy()) {
            command.env_remove(name);
        }
    }
    // (Said to the client in this game, not to the next one's.)
    command.env_remove("VIMP_SESSION");
    if let Some(folder) = layer().and_then(|exe| Some(exe.parent()?.to_path_buf())) {
        command.current_dir(folder);
    }
    for (name, value) in began_with(&std::env::var("KALIW_ENV").unwrap_or_default()) {
        command.env(name, value);
    }
}

/// The game can go to a server without being started anew ([`crate::online`]).
pub(super) fn in_place() -> bool {
    online::ready()
}

/// Mods are in this game. They are put aside for a server.
pub(super) fn with_mods() -> bool {
    crate::mods::with_mods()
}

/// The player chose this server: a screen says so until the game loads, and the mods are put aside while the server is asked. What is given back waits
/// for that. Not on a thread the game waits for.
pub(super) fn enter(server: &str) -> Box<dyn FnOnce() -> Result<(), String> + Send> {
    super::entering::begin(server);
    if !with_mods() {
        return Box::new(|| Ok(()));
    }
    match std::thread::Builder::new().name("pc-mods-out".into()).spawn(crate::mods::aside::put_aside) {
        Ok(out) => Box::new(|| out.join().unwrap_or_else(|_| Err("Os mods não puderam ser desativados.".into()))),
        Err(_) => Box::new(crate::mods::aside::put_aside),
    }
}

/// Nobody goes there: all is as it was.
pub(super) fn stay() {
    if online::phase() == online::STORY {
        crate::mods::aside::bring_back();
    }
    super::entering::over();
}

/// Goes there with what `vimp play` would have set. Ok(false): it takes another start after all.
pub(super) fn join_here(vars: &[(String, String)]) -> Result<bool, String> {
    if !online::ready() {
        return Ok(false);
    }
    crate::mods::aside::put_aside()?;
    let joined = online::join(vars);
    super::entering::asked();
    // (Not gone there: they come back too.)
    crate::mods::aside::back_with_the_story();
    joined
}

pub(super) fn leave_here() -> bool {
    online::leave()
}

/// The server the game is on.
pub(super) fn current() -> Option<String> {
    if online::ready() { online::server() } else { std::env::var("VIMP_SERVER").ok().filter(|server| !server.is_empty()) }
}

/// The corner of one of the panels, as the settings file names it; none: this program has no such option.
pub(super) fn corner(key: &str) -> Option<String> {
    crate::settings::said(key)
}

pub(super) fn set_corner(key: &str, name: &str) -> Result<(), String> {
    crate::settings::choose(key, crate::settings::named(key, name)?)
}

pub(super) fn phase() -> i32 {
    online::phase()
}

pub(super) fn story_saved() -> Option<Duration> {
    crate::system::sessions::story_saved()
}

pub(super) fn end() {
    crate::system::end("another server");
}

/// Ends this game and has Kaliw start it anew, in the story: nothing of the server is said to the new one.
pub(crate) fn story_anew() -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const NEW_GROUP: u32 = 0x200;
    const BREAKAWAY: u32 = 0x0100_0000;
    let mut command = Command::new(layer().ok_or("Kaliw did not start this game")?);
    prepare(&mut command);
    for (name, _) in std::env::vars_os().filter(|(name, _)| name.to_string_lossy().to_ascii_uppercase().starts_with("VIMP_")) {
        command.env_remove(name);
    }
    let nothing = std::process::Stdio::null;
    command.env("GTA6_AFTER_PID", pid().to_string()).stdin(nothing()).stdout(nothing()).stderr(nothing());
    // (What this game starts belongs to the Kaliw that started it, which waits for all of it and has it end with itself: 2026-12-31, the new one waited for
    // the old one and the old one for the new one, a minute long, and then the new one was gone. So it leaves the family.)
    command.creation_flags(CREATE_NO_WINDOW | NEW_GROUP | BREAKAWAY);
    let new = command.spawn().map_err(|e| e.to_string())?;
    tracing::info!(pid = new.id(), "online: Kaliw begins anew");
    crate::system::end("the story begins anew");
    Ok(())
}

/// Variables that Kaliw or its starter may have set.
fn told_us(name: &str) -> bool {
    let name = name.to_ascii_uppercase();
    ["LARP_", "HUSTLER_", "GTA6_", "VODKA_", "KALIW_"].iter().any(|of| name.starts_with(of))
}

/// Those that Kaliw had itself: one a line (`apps/larp/src/native.rs`).
fn began_with(told: &str) -> impl Iterator<Item = (&str, &str)> {
    told.lines().filter_map(|line| line.split_once('=')).filter(|(name, _)| told_us(name))
}

fn first(name: &str) -> Option<String> {
    let all = std::env::var("KALIW_ENV").ok()?;
    began_with(&all).find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, value)| value.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn another_start_gets_what_the_player_started_kaliw_with() {
        let all: Vec<_> = began_with("LARP_RESOLUTION=3440x1440\nPATH=x\nLARP_MODS_DIR=C:\\a=b\nnothing\n").collect();
        assert_eq!(all, [("LARP_RESOLUTION", "3440x1440"), ("LARP_MODS_DIR", "C:\\a=b")]);
        assert!(told_us("KALIW_EXE") && told_us("Gta6_Native_Root") && !told_us("VIMP_SERVER"));
    }
}
