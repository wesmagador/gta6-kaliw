// Kaliw, 2026-12-29: GPL-3.0-or-later.
//! The menu of the MFG Unlocker (https://github.com/dashdogy/MFG-Unlocker) stays closed until the player asks for it.
//!
//! It opens by itself the first time a program has it, which it notes in a file beside that program, and its key is Backspace, which the game has a
//! use for. The native renderer (`native/crates/hustler-pc/src/render/streamline.rs`) compiles this file too.
use std::path::Path;

const FILE: &str = "RTX40MFG-UI.ini";
const SECTION: &str = "[Overlay]";
/// Insert, by its virtual-key code. (The menu's footer changes it.)
const SAYS: [(&str, &str); 2] = [("ToggleKey", "45"), ("FirstLaunchMenuShown", "1")];

/// Says so in the menu's own file, before `library` is loaded into this program. What the player chose there stays.
pub(crate) fn stays_closed(library: &Path) {
    if !library.file_name().is_some_and(|name| name.eq_ignore_ascii_case("MFGUnlocker.dll")) {
        return;
    }
    let Some(file) = std::env::current_exe().ok().map(|exe| exe.with_file_name(FILE)) else { return };
    let has = match std::fs::read_to_string(&file) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return tracing::warn!("MFG Unlocker: {FILE} cannot be read: {e}"),
    };
    if let Some(text) = with_ours(&has)
        && let Err(e) = std::fs::write(&file, text)
    {
        tracing::warn!("MFG Unlocker: {FILE} cannot be written: {e}");
    }
}

/// The file with what it does not say yet; nothing: it says it all.
fn with_ours(text: &str) -> Option<String> {
    let mut lines: Vec<&str> = text.lines().collect();
    let begins = lines.iter().position(|line| line.trim_start_matches('\u{feff}').trim().eq_ignore_ascii_case(SECTION));
    let own = begins.map_or(&[][..], |at| {
        let rest = &lines[at + 1..];
        &rest[..rest.iter().position(|line| line.trim_start().starts_with('[')).unwrap_or(rest.len())]
    });
    let said = |key: &str| own.iter().any(|line| line.split_once('=').is_some_and(|(k, v)| k.trim().eq_ignore_ascii_case(key) && !v.trim().is_empty()));
    let new: Vec<String> = SAYS.iter().filter(|(key, _)| !said(key)).map(|(key, value)| format!("{key}={value}")).collect();
    if new.is_empty() {
        return None;
    }
    let at = begins.unwrap_or_else(|| {
        lines.push(SECTION);
        lines.len() - 1
    });
    lines.splice(at + 1..at + 1, new.iter().map(String::as_str));
    Some(lines.join("\r\n") + "\r\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_menu_stays_closed_and_the_players_key_stays() {
        let first = with_ours("").unwrap();
        assert_eq!(first, "[Overlay]\r\nToggleKey=45\r\nFirstLaunchMenuShown=1\r\n");
        assert_eq!(with_ours(&first), None);
        let shown = "[Keybinds]\r\nToggleKey=9\r\n[Overlay]\r\nFirstLaunchMenuShown=1\r\nLanguage=pt\r\n[Logs]\r\nA=1\r\n";
        let text = with_ours(shown).unwrap();
        assert_eq!(text, "[Keybinds]\r\nToggleKey=9\r\n[Overlay]\r\nToggleKey=45\r\nFirstLaunchMenuShown=1\r\nLanguage=pt\r\n[Logs]\r\nA=1\r\n");
        assert_eq!(with_ours("[overlay]\ntogglekey = 119\nFirstLaunchMenuShown=1\n"), None, "a key of the player's");
    }
}
