// Kaliw, 2026-12-30: GPL-3.0-or-later.
//! What the player achieved: kept on the PC, said on the picture, and listed under "Conquistas" in the advanced settings
//! (`panels/achievements.rs`).
//!
//! The game says how far each achievement is (`system/achievements.rs`). This is SumoNoir's Achievements 3.2.1 (github.com/Sumo1433/SumoNoir-Achievements,
//! MIT, `LICENSE.txt` beside this file) as a part of the game, and goes on with the same files, `achievements\progress.txt` and `config.ini` in the
//! data folder: `progress.rs` and `stats.rs` are its own, `completion.rs` is made of its `saves.rs` and `checklist_i18n.rs`, the bell below of its
//! `runtime.rs`, and `names.pt-BR.tsv` is its list, with descriptions written for that mod. Its windows, themes, key and pictures are not here: the menu
//! and the renderer draw, and the pictures are the game's owners'.
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

pub(crate) mod completion;
pub(crate) mod progress;
pub(crate) mod stats;

use progress::Progress;

/// Number, name, description; in the order they are shown in.
const NAMES: &str = include_str!("names.pt-BR.tsv");

/// One of the game's achievements, in words.
pub(crate) struct Named {
    pub(crate) id: u32,
    pub(crate) name: &'static str,
    pub(crate) about: &'static str,
}

pub(crate) fn all() -> &'static [Named] {
    static ALL: OnceLock<Vec<Named>> = OnceLock::new();
    ALL.get_or_init(|| {
        let one = |line: &'static str| {
            let mut parts = line.split('\t').map(str::trim);
            Some(Named { id: parts.next()?.parse().ok()?, name: parts.next()?, about: parts.next()? })
        };
        NAMES.lines().filter_map(one).collect()
    })
}

struct Kept {
    folder: PathBuf,
    saves: PathBuf,
    progress: Progress,
    /// The file is there and could not be read: it is not written over.
    unread: bool,
}

static KEPT: Mutex<Option<Kept>> = Mutex::new(None);
static TOLD: OnceLock<Sender<(u32, u32)>> = OnceLock::new();

fn kept() -> MutexGuard<'static, Option<Kept>> {
    KEPT.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Begins to keep what the game says, beside its `saves` (`<data>\<title>\saves`). `unlocked` hears of each new one, on a thread of its own.
/// `LARP_ACHIEVEMENTS=0`: nothing is kept.
pub(crate) fn install(saves: &Path, unlocked: fn(u32)) {
    if std::env::var("LARP_ACHIEVEMENTS").is_ok_and(|v| v.trim() == "0") {
        return tracing::info!("achievements: not kept (LARP_ACHIEVEMENTS=0)");
    }
    let Some(data) = saves.ancestors().nth(2) else { return };
    let folder = data.join("achievements");
    let (progress, unread) = match std::fs::read_to_string(folder.join(FILE)) {
        Ok(text) => (Progress::from_text(&text), false),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => (Progress::new(), false),
        Err(e) => {
            tracing::warn!("achievements: {FILE} cannot be read, and nothing is kept in this game: {e}");
            (Progress::new(), true)
        }
    };
    let ids: Vec<u32> = all().iter().map(|one| one.id).collect();
    tracing::info!(unlocked = progress.unlocked_among(&ids), of = ids.len(), "achievements: kept on this PC");
    *kept() = Some(Kept { folder, saves: saves.to_owned(), progress, unread });
    let (say, heard) = channel();
    if std::thread::Builder::new().name("pc-achievements".into()).spawn(move || keep(&heard, unlocked)).is_ok() {
        let _ = TOLD.set(say);
    }
}

const FILE: &str = "progress.txt";

fn keep(heard: &Receiver<(u32, u32)>, unlocked: fn(u32)) {
    while let Ok(first) = heard.recv() {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(1, |t| t.as_secs());
        let (mut new, mut to_write) = (Vec::new(), None);
        if let Some(kept) = &mut *kept() {
            let before = kept.progress.clone();
            for (id, percent) in std::iter::once(first).chain(heard.try_iter()) {
                if kept.progress.apply(id, percent, now) {
                    new.push(id);
                }
            }
            if kept.progress != before && !kept.unread {
                to_write = Some((kept.folder.join(FILE), kept.progress.clone()));
            }
        }
        if let Some((path, progress)) = to_write && let Err(e) = progress::save(&path, &progress) {
            tracing::warn!("achievements: {}: {e}", path.display());
        }
        for id in new {
            tracing::info!(id, "achievements: a new one");
            unlocked(id);
        }
    }
}

/// Somebody listens to what the game says of achievements.
pub(crate) fn kept_here() -> bool {
    TOLD.get().is_some()
}

/// The game says how far one is. It does not wait for anything here.
pub(crate) fn told(id: u32, percent: u32) {
    if let Some(told) = TOLD.get() {
        let _ = told.send((id, percent));
    }
}

/// What there is of all of them now.
pub(crate) fn progress() -> Progress {
    kept().as_ref().map(|kept| kept.progress.clone()).unwrap_or_default()
}

/// How much of the game is done in the newest save (percent).
pub(crate) fn in_newest_save() -> Option<f32> {
    let saves = kept().as_ref()?.saves.clone();
    completion::newest(&[saves]).map(|(percent, ..)| percent)
}

// ---- What the player chose ----------------------------------------------------------------------------------------------------------------------

/// Where a new one is said on the picture: column (left, middle, right), row (top, bottom).
pub(crate) const PLACES: [(&str, &str, (u8, u8)); 6] = [
    ("bottom", "embaixo", (1, 1)),
    ("bottom-left", "embaixo, à esquerda", (0, 1)),
    ("bottom-right", "embaixo, à direita", (2, 1)),
    ("top", "em cima", (1, 0)),
    ("top-left", "em cima, à esquerda", (0, 0)),
    ("top-right", "em cima, à direita", (2, 0)),
];

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Choices {
    pub(crate) sound: bool,
    /// 0 to 100.
    pub(crate) volume: u8,
    /// One of [`PLACES`].
    pub(crate) place: usize,
    pub(crate) seconds: f32,
}

impl Default for Choices {
    fn default() -> Self {
        Choices { sound: true, volume: 80, place: 0, seconds: 5.5 }
    }
}

fn values(text: &str) -> BTreeMap<String, &str> {
    let of = |line| -> Option<(String, &str)> {
        let (key, value) = str::split(line, [';', '#']).next()?.split_once('=')?;
        Some((key.trim().to_ascii_lowercase(), value.trim()))
    };
    text.trim_start_matches('\u{feff}').lines().filter_map(of).collect()
}

fn choices_in(text: &str) -> Choices {
    let (values, mut all) = (values(text), Choices::default());
    let get = |key: &str| values.get(key).copied();
    all.sound = !matches!(get("sound").map(str::to_ascii_lowercase).as_deref(), Some("off" | "0" | "no" | "false" | "hide"));
    all.volume = get("volume").and_then(|v| v.parse::<u32>().ok()).map_or(all.volume, |v| v.min(100) as u8);
    all.seconds = get("toast_seconds").and_then(|v| v.parse::<f32>().ok()).filter(|v| v.is_finite()).map_or(all.seconds, |v| v.clamp(2.0, 15.0));
    all.place = get("place").and_then(|v| PLACES.iter().position(|place| place.0.eq_ignore_ascii_case(v))).unwrap_or(all.place);
    all
}

fn config() -> Option<PathBuf> {
    Some(kept().as_ref()?.folder.join("config.ini"))
}

pub(crate) fn choices() -> Choices {
    config().and_then(|path| std::fs::read_to_string(path).ok()).map(|text| choices_in(&text)).unwrap_or_default()
}

/// The text with another value for `key`; every other line stays as it is.
fn with(text: &str, key: &str, value: &str) -> String {
    let mut there = false;
    let mut out = String::new();
    for line in text.split_inclusive('\n') {
        if !there && values(line).contains_key(key) {
            there = true;
            let end = &line[line.trim_end_matches(['\r', '\n']).len()..];
            out.push_str(&format!("{key} = {value}{end}"));
        } else {
            out.push_str(line);
        }
    }
    if !there {
        if !out.is_empty() && !out.ends_with('\n') {
            out.push('\n');
        }
        out.push_str(&format!("{key} = {value}\n"));
    }
    out
}

pub(crate) fn choose(key: &str, value: &str) -> Result<(), String> {
    let failed = |e: std::io::Error| format!("Não foi possível salvar as opções das conquistas: {e}");
    let path = config().ok_or("As conquistas não estão sendo guardadas nesta sessão.")?;
    let before = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(failed(e)),
    };
    std::fs::create_dir_all(path.parent().expect("a file in a folder")).map_err(failed)?;
    let part = path.with_extension("tmp");
    std::fs::write(&part, with(&before, key, value)).and_then(|()| std::fs::rename(&part, &path)).map_err(failed)
}

// ---- The bell -----------------------------------------------------------------------------------------------------------------------------------

/// Three rising notes (SumoNoir's own), as a sound file.
fn bell(volume: u8) -> Vec<u8> {
    const RATE: u32 = 44_100;
    let samples = RATE * 6 / 5;
    let mut sound = Vec::with_capacity(44 + samples as usize * 2);
    sound.extend(b"RIFF");
    sound.extend((36 + samples * 2).to_le_bytes());
    sound.extend(b"WAVEfmt ");
    sound.extend(16u32.to_le_bytes());
    sound.extend([1u16, 1].map(u16::to_le_bytes).concat());
    sound.extend([RATE, RATE * 2].map(u32::to_le_bytes).concat());
    sound.extend([2u16, 16].map(u16::to_le_bytes).concat());
    sound.extend(b"data");
    sound.extend((samples * 2).to_le_bytes());
    for i in 0..samples {
        let t = i as f32 / RATE as f32;
        let note = |start: f32, pitch: f32| {
            let since = t - start;
            if since < 0.0 {
                return 0.0;
            }
            let turn = std::f32::consts::TAU * pitch * since;
            (since / 0.005).min(1.0) * (-since / 0.32).exp() * (turn.sin() + 0.35 * (2.0 * turn).sin() + 0.12 * (3.01 * turn).sin())
        };
        let level = f32::from(volume) / 100.0 * 0.2 * (note(0.0, 880.0) + note(0.12, 1318.5) + 0.6 * note(0.24, 1760.0));
        sound.extend(((level.clamp(-1.0, 1.0) * 32_000.0) as i16).to_le_bytes());
    }
    sound
}

/// Rings, if the player wants it to.
pub(crate) fn ring(choices: &Choices) {
    if !choices.sound || choices.volume == 0 {
        return;
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::Media::Audio::{PlaySoundW, SND_ASYNC, SND_MEMORY, SND_NODEFAULT};
        static SOUNDS: Mutex<BTreeMap<u8, &'static [u8]>> = Mutex::new(BTreeMap::new());
        // (Windows reads it while it plays: it stays.)
        let sound = *SOUNDS.lock().unwrap_or_else(PoisonError::into_inner).entry(choices.volume).or_insert_with(|| bell(choices.volume).leak());
        // SAFETY: a whole sound file that is never freed.
        unsafe { PlaySoundW(sound.as_ptr().cast(), std::ptr::null_mut(), SND_ASYNC | SND_MEMORY | SND_NODEFAULT) };
    }
    #[cfg(not(windows))]
    let _ = bell;
}

/// Day and time of a second since 1970, by this PC's clock.
pub(crate) fn when(second: u64) -> Option<String> {
    // (The mod wrote a 1 where it did not know.)
    (second > 86_400).then(|| date(here(second)))
}

#[cfg(windows)]
fn here(second: u64) -> u64 {
    use windows_sys::Win32::Foundation::FILETIME;
    use windows_sys::Win32::Storage::FileSystem::FileTimeToLocalFileTime;
    /// From 1601 to 1970.
    const BEFORE: u64 = 11_644_473_600;
    let of = (second + BEFORE) * 10_000_000;
    let (utc, mut local) = (FILETIME { dwLowDateTime: of as u32, dwHighDateTime: (of >> 32) as u32 }, FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 });
    // SAFETY: two records of our own.
    if unsafe { FileTimeToLocalFileTime(&utc, &mut local) } == 0 {
        return second;
    }
    ((u64::from(local.dwHighDateTime) << 32 | u64::from(local.dwLowDateTime)) / 10_000_000).saturating_sub(BEFORE)
}

#[cfg(not(windows))]
fn here(second: u64) -> u64 {
    second
}

fn date(second: u64) -> String {
    // (Years that begin in March: the day a leap year has more is their last.)
    let days = second / 86_400 + 719_468;
    let (era, of_era) = (days / 146_097, days % 146_097);
    let year = (of_era - of_era / 1460 + of_era / 36_524 - of_era / 146_096) / 365;
    let of_year = of_era - (365 * year + year / 4 - year / 100);
    let month = (5 * of_year + 2) / 153;
    let day = of_year - (153 * month + 2) / 5 + 1;
    let (month, year) = if month < 10 { (month + 3, year) } else { (month - 9, year + 1) };
    format!("{day:02}/{month:02}/{} {:02}:{:02}", era * 400 + year, second / 3600 % 24, second / 60 % 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_achievement_of_the_game_has_words() {
        assert_eq!(all().iter().map(|one| one.id).collect::<Vec<_>>(), (1..=54).collect::<Vec<_>>());
        assert!(all().iter().all(|one| !one.name.is_empty() && !one.about.is_empty()));
    }

    #[test]
    fn the_mods_choices_go_on_and_only_the_changed_line_changes() {
        let text = "; Achievements\r\nlanguage = pt-BR\r\nplace = top-right\r\nsound = off ; quiet\r\nvolume = 150\r\ntoast_seconds = 1\r\n";
        assert_eq!(choices_in(text), Choices { sound: false, volume: 100, place: 5, seconds: 2.0 });
        assert_eq!((choices_in(""), choices_in("place = auto\nvolume = loud")), (Choices::default(), Choices::default()));
        let new = with(text, "sound", "on");
        assert_eq!(new, text.replace("sound = off ; quiet", "sound = on"));
        assert_eq!(with("a = 1", "volume", "50"), "a = 1\nvolume = 50\n");
    }

    #[test]
    fn a_day_is_the_calendars() {
        assert_eq!((date(0), date(951_782_400), date(1_798_332_099)), ("01/01/1970 00:00".into(), "29/02/2000 00:00".into(), "27/12/2026 00:41".into()));
        assert_eq!(when(1), None);
    }

    #[test]
    fn the_bell_is_a_whole_sound_file() {
        let sound = bell(80);
        assert_eq!(u32::from_le_bytes(sound[4..8].try_into().unwrap()) as usize + 8, sound.len());
        assert!(bell(0)[44..].iter().all(|&b| b == 0) && sound[44..].iter().any(|&b| b != 0));
    }
}
