//! The keys that open the mods' own menus, and combinations of a pad that press them. (Shared, see `list.rs`.)
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use super::host;
use super::list::{Entry, Kind, plain};

#[derive(Debug, Clone)]
pub(super) struct Hotkey {
    path: PathBuf,
    field: String,
    decimal: bool,
    pub vk: u8,
    pub original: u8,
}

pub(crate) fn value<'a>(text: &'a str, field: &str) -> Option<&'a str> {
    text.lines().find_map(|line| {
        let (k, v) = line.split([';', '#']).next()?.split_once('=')?;
        k.trim().trim_start_matches('\u{feff}').eq_ignore_ascii_case(field).then_some(v.trim())
    })
}

fn parse(s: &str) -> Option<u8> {
    let key = s.to_ascii_uppercase();
    match key.as_str() {
        "HOME" => Some(0x24),
        "END" => Some(0x23),
        "INSERT" => Some(0x2D),
        "PAGEUP" => Some(0x21),
        "PAGEDOWN" => Some(0x22),
        "DELETE" => Some(0x2E),
        "PAUSE" => Some(0x13),
        "SCROLLLOCK" => Some(0x91),
        _ if key.len() == 1 && key.as_bytes()[0].is_ascii_alphanumeric() => Some(key.as_bytes()[0]),
        _ => key.strip_prefix('F')?.parse::<u8>().ok().filter(|i| (1..=24).contains(i)).map(|i| i + 0x6F),
    }
}

pub(super) fn label(vk: u8) -> String {
    match vk {
        0x70..=0x87 => format!("F{}", vk - 0x6F),
        0x13 => "Pause".into(),
        0x91 => "ScrollLock".into(),
        _ => host::vk_name(vk),
    }
}

// Edit existing, known action fields only. A random DLL has no standard
// activation interface. Never invent an INI option for an unknown plugin.
pub(super) fn discover(root: &Path, stem: &str, kind: Kind) -> Option<Hotkey> {
    if kind == Kind::Script { return None }
    let lower = stem.to_ascii_lowercase();
    let (path, field, decimal) = match lower.as_str() {
        "hotcofvie" => (root.join(stem).join("keys.ini"), "menu", false),
        "vicepeds" => (root.join(format!("{stem}.ini")), "menu", true),
        "modmee" => (root.join(format!("{stem}.ini")), "editor_key", false),
        "variableweather" => (root.join(format!("{stem}.ini")), "key_toggle", false),
        _ => (root.join(format!("{stem}.ini")), "menu_key", false),
    };
    if !plain(&path, false) || !plain(path.parent()?, true) { return None }
    let data = fs::read_to_string(&path).ok()?;
    let key = value(&data, field)?;
    let vk = if decimal { key.parse().ok()? } else { parse(key)? };
    Some(Hotkey { path, field: field.into(), decimal, vk, original: vk })
}

pub(crate) fn modify(path: &Path, field: &str, before: Option<&str>, after: Option<&str>) -> Result<(), String> {
    let old = match fs::read_to_string(path) {
        Ok(s) if plain(path, false) => Some(s),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound && before.is_none() => None,
        _ => return Err("Não foi possível ler a configuração.".into()),
    };
    let source = old.as_deref().unwrap_or_default();
    if value(source, field) != before {
        return Err("Configuração alterada externamente. Reabra esta tela.".into());
    }
    let mut updated = String::new();
    let mut matched = false;
    for line in source.split_inclusive('\n') {
        if let Some(text) = value(line, field) {
            if matched { return Err("A mesma opção está definida duas vezes no arquivo.".into()) }
            matched = true;
            if let Some(new) = after {
                let start = line.find('=').unwrap() + 1;
                let start = line.len() - line[start..].trim_start_matches([' ', '\t']).len();
                updated.push_str(&line[..start]);
                updated.push_str(new);
                updated.push_str(&line[start + text.len()..]);
            }
        } else {
            updated.push_str(line);
        }
    }
    if !matched && let Some(new) = after {
        if !updated.is_empty() && !updated.ends_with('\n') { updated.push('\n') }
        updated.push_str(&format!("{field}={new}\n"));
    }
    host::save(path, old.as_deref(), &updated).map_err(|e| format!("Falha ao salvar: {e}"))
}

fn store() -> Option<PathBuf> {
    // With the mods: every copy of the program shares them.
    super::native_roots().last().cloned().or_else(host::home).map(|p| p.join("gta6-mods.ini"))
}

pub(super) fn saved() -> BTreeMap<String, u32> {
    let Some(data) = store().and_then(|p| fs::read_to_string(p).ok()) else { return BTreeMap::new() };
    data.lines().filter_map(|line| {
        let (name, v) = line.rsplit_once('=')?;
        let buttons = v.trim().parse().ok()?;
        (buttons != 0 && buttons & !0xffff_u32 == 0).then(|| (name.to_ascii_lowercase(), buttons))
    }).collect()
}

pub(super) fn assign(entries: &mut [Entry], at: usize, keyboard: bool, input: u32) -> Result<(), String> {
    let entry = &entries[at];
    let key = entry.key.as_ref().ok_or("Este mod não expõe um atalho configurável.")?;
    if keyboard {
        let vk = u8::try_from(input).map_err(|_| "Tecla inválida.")?;
        let name = label(vk);
        let fkey = (0x70..=0x7b).contains(&vk);
        let stem = entry.name.to_ascii_lowercase();
        let supported = match stem.as_str() {
            "hotcofvie.asi" => fkey,
            "modmee.asi" => (0x70..=0x87).contains(&vk) || matches!(vk, 0x2D | 0x24 | 0x23 | 0x13 | 0x91),
            _ => key.decimal || parse(&name) == Some(vk),
        };
        if !supported || !bridge_key(vk) {
            return Err("Tecla inválida para o mod. Tente uma tecla de função.".into());
        }
        if vk != key.vk && matches!(vk, 0x74..=0x77) {
            return Err("Tecla reservada pelo Kaliw. Escolha outra.".into());
        }
        if entries.iter().enumerate().any(|(i, other)| i != at && other.active && other.key.as_ref().is_some_and(|k| k.vk == vk && k.path != key.path)) {
            return Err("Tecla ocupada por outro mod ativo.".into());
        }
        let source = fs::read_to_string(&key.path).map_err(|e| e.to_string())?;
        let old = value(&source, &key.field).ok_or("Tecla ausente no arquivo.")?;
        let found = if key.decimal { old.parse().ok() } else { parse(old) };
        if found != Some(key.vk) { return Err("Tecla alterada externamente. Reabra Mods.".into()) }
        let text = if key.decimal { vk.to_string() } else { name.to_ascii_uppercase() };
        modify(&key.path, &key.field, Some(old), Some(&text))?;
        let path = key.path.clone();
        for k in entries.iter_mut().filter_map(|e| e.key.as_mut()).filter(|k| k.path == path) { k.vk = vk; }
    } else {
        if input != 0 && !bridge_key(key.vk) {
            return Err("Escolha primeiro uma tecla de função na aba Teclado.".into());
        }
        if input & !0xffff != 0 || input & 3 != 0 || input.count_ones() > 3 {
            return Err("Escolha até três botões, sem Start ou Select.".into());
        }
        if input != 0 && entries.iter().enumerate().any(|(i, other)| i != at && other.combo != 0 && (other.combo & input == input || other.combo & input == other.combo)) {
            return Err("Combinação em conflito com outro mod.".into());
        }
        let id = entry.id();
        let path = store().ok_or("Pasta do executável indisponível.")?;
        let old = (entry.combo != 0).then(|| entry.combo.to_string());
        let new = (input != 0).then(|| input.to_string());
        modify(&path, &id, old.as_deref(), new.as_deref())?;
        entries[at].combo = input;
    }
    refresh_shortcuts(entries);
    Ok(())
}

#[derive(Default)]
struct Shortcuts {
    mapping: Vec<(u32, u8)>,
    previous: u32,
    suppress: u32,
    release: Option<(u8, Instant)>,
}

static BINDINGS: OnceLock<Mutex<Shortcuts>> = OnceLock::new();

pub(super) fn refresh_shortcuts(entries: &[Entry]) {
    let mut state = BINDINGS.get_or_init(Default::default).lock().unwrap_or_else(|p| p.into_inner());
    state.mapping = entries.iter().filter(|e| e.active && e.combo != 0)
        .filter_map(|e| e.key.as_ref().map(|k| (e.combo, k.original))).collect();
}

impl Shortcuts {
    fn transition(&mut self, down: u32, allow: bool) -> Option<(u32, u8)> {
        let previous = std::mem::replace(&mut self.previous, down);
        self.suppress &= down;
        if !allow || self.release.is_some() { return None }
        self.mapping.iter().find(|&&(mask, _)| down == mask && previous & mask != mask).copied()
    }
}

// Native mods also read Win32 key state independently of GameInput. Limit the
// pulse to a configured menu key, with the game foreground and no modifiers.
pub(crate) fn poll_shortcuts(buttons: &mut u32, focused: bool, busy: bool) {
    let Some(lock) = BINDINGS.get() else { return };
    let Ok(mut state) = lock.try_lock() else { return };
    if state.mapping.is_empty() && state.release.is_none() && state.suppress == 0 { return; }
    let now = Instant::now();
    if let Some((vk, due)) = state.release && (now >= due || !focused || busy) {
        if send(vk, true) { state.release = None; }
    }
    if let Some((mask, vk)) = state.transition(*buttons, focused && !busy)
        && !host::in_a_menu() && safe_press(vk) && send(vk, false)
    {
        state.suppress = mask;
        state.release = Some((vk, now + Duration::from_millis(85)));
    }
    *buttons &= !state.suppress;
}

fn bridge_key(vk: u8) -> bool {
    matches!(vk, 0x21..=0x24 | 0x2D..=0x2E | 0x30..=0x39 | 0x41..=0x5A | 0x70..=0x87)
}

#[cfg(windows)]
fn safe_press(vk: u8) -> bool {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};
    let mut pid = 0;
    // SAFETY: query the foreground process and button state only.
    unsafe {
        GetWindowThreadProcessId(GetForegroundWindow(), &mut pid);
        pid == std::process::id() && bridge_key(vk)
            && [vk, 0x10, 0x11, 0x12, 0x5B, 0x5C].iter().all(|&k| GetAsyncKeyState(i32::from(k)) >= 0)
    }
}

#[cfg(windows)]
fn send(vk: u8, release: bool) -> bool {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{INPUT, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, SendInput};
    let input = INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: windows_sys::Win32::UI::Input::KeyboardAndMouse::INPUT_0 {
            ki: KEYBDINPUT { wVk: vk.into(), dwFlags: if release { KEYEVENTF_KEYUP } else { 0 }, ..Default::default() },
        },
    };
    // SAFETY: one initialized keyboard INPUT with the Win32 structure size.
    unsafe { SendInput(1, &input, std::mem::size_of::<INPUT>() as i32) == 1 }
}

#[cfg(not(windows))]
fn safe_press(_: u8) -> bool { false }
#[cfg(not(windows))]
fn send(_: u8, _: bool) -> bool { false }

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn target_only_changes_the_chosen_field() {
        let dir = std::env::temp_dir().join(format!("kaliw-key-test-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let file = dir.join("keys.ini");
        fs::write(&file, "; menu = F5\r\nmenu = F12 ; original\r\nlauncher = End\r\n").unwrap();
        modify(&file, "menu", Some("F12"), Some("F3")).unwrap();
        assert_eq!(fs::read_to_string(&file).unwrap(), "; menu = F5\r\nmenu = F3 ; original\r\nlauncher = End\r\n");
        assert!(modify(&file, "menu", Some("F12"), Some("F6")).is_err());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn combo_fires_once_and_never_across_a_menu_close() {
        let mut s = Shortcuts { mapping: vec![(0x440, 0x72)], ..Default::default() };
        assert_eq!(s.transition(0x400, true), None);
        assert_eq!(s.transition(0x440, true), Some((0x440, 0x72)));
        assert_eq!(s.transition(0x440, true), None);
        s.transition(0, true);
        assert_eq!(s.transition(0x440, false), None);
        assert_eq!(s.transition(0x440, true), None);
    }
}
