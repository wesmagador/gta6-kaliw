// Kaliw, 2026-12-29: GPL-3.0-or-later.
//! What this program has in the title's own folder: a whole copy of itself (`x64`), so that the game
//! starts without a launcher too (`x64\\GTA6.exe`), and the mods of that copy (`Mods`).
//!
//! A start from a launcher keeps the mods folders launchers know (`mods` beside the program, the folder of a VODKA
//! installed for the player) and renews the copy. It reads `Mods` only when those have no mods. Saves, settings and what is made again when
//! it is missing are the same for both, in `%LOCALAPPDATA%\gta6` (`one_place`). A file that is new in a launcher's mods
//! folder is copied into `Mods` once; what is there already is never written over, and what the player deletes from
//! `Mods` does not come back. `LARP_VODKA_MODS=0` leaves the second folder alone. `LARP_GAME_COPY=0`: no copy of the program.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;

pub const TITLE: &str = "game_scarlett_master.exe";
const MODS: &str = "Mods";
/// Named as in the series' PC versions. Not beside the title: its folder has C++ libraries of the console under the
/// names of Windows' own, and a `data`.
const HOME: &str = "x64";
/// Its name in the first version of this.
const BIN: &str = "bin";
/// VISE, whole, inside `Mods`.
pub const VISE: &str = "VISE";
const PROGRAM: &str = "GTA6.exe";
/// Without it a build is not whole, and is not copied.
const NATIVE: &str = "native/hustler.exe";
/// What the copy started from its folder says.
const LOG: &str = "GTA6.log";
/// What was brought into `Mods`, one a line.
const BROUGHT: &str = "gta6-mods-copiados.txt";
/// The files of ours in `x64`, one a line: those a newer build no longer has are deleted.
const FILES: &str = "gta6-arquivos.txt";
/// How the launcher last started the title: its arguments and switches.
const START: &str = "gta6-inicio.txt";

/// (`scripts` is for the build alone.)
const FOLDERS: [&str; 12] = [
    "D3D12", "dlss", "dlss-int8", "dlss-nr-compat", "fsr", "mfg", "native", "shader-replace", "streamline",
    "ultrawide", "vimp", "xess",
];
const LOOSE: [&str; 5] = ["SDL3.dll", "nvngx_dlss.dll", "nvngx_dlssd.dll", "sdl3-license.txt", "shader-replace.sha256"];
/// The player's own: copied when it is not there yet.
const PLAYERS: [&str; 4] = ["bindings.ini", "gta6.env", "kaliw.env", "kaliw-mods.ini"];

/// The title's folder, when this is the copy there.
pub fn own_game() -> Option<&'static Path> {
    static GAME: OnceLock<Option<PathBuf>> = OnceLock::new();
    GAME.get_or_init(|| {
        let me = std::env::current_exe().ok()?;
        let bin = me.parent()?;
        let game = bin.parent()?;
        (bin.file_name()?.eq_ignore_ascii_case(HOME) && game.join(TITLE).is_file()).then(|| game.to_path_buf())
    })
    .as_deref()
}

/// Where the title of a launcher's start is.
static LAUNCHED: OnceLock<PathBuf> = OnceLock::new();

/// Before the mods folders are asked for: this run starts the title at `exe`.
pub fn starts(exe: &Path) {
    if let Some(game) = std::path::absolute(exe).ok().and_then(|exe| exe.parent().map(Path::to_path_buf)).filter(|game| game.join(TITLE).is_file()) {
        let _ = LAUNCHED.set(game);
    }
}

/// `Mods` in the title's folder, for a launcher's start whose own folders have no mods.
pub fn launched_mods() -> Option<PathBuf> {
    LAUNCHED.get().map(|game| existing(game, MODS)).filter(|dir| dir.is_dir())
}

/// Whether `dir` has a mod, on or off, that is no part of the game.
pub fn has_mods(dir: &Path) -> bool {
    fs::read_dir(dir).into_iter().flatten().flatten().any(|entry| {
        let name = key(Path::new(&entry.file_name()));
        (name.ends_with(".dll") || name.ends_with(".asi")) && !leftover(&name) && entry.path().is_file()
    })
}

/// The one mods folder of the copy, and VISE's in it. A start from a launcher has its own.
pub fn mods() -> Option<PathBuf> {
    own_game().map(|game| existing(game, MODS))
}

pub fn vise() -> Option<PathBuf> {
    mods().map(|dir| dir.join(VISE))
}

fn local(name: &str) -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA").filter(|v| !v.is_empty()).map(|dir| PathBuf::from(dir).join(name))
}

/// Before the mods load, for the title at `exe`: takes in new mods, and renews the copy in its folder. `folders`: where
/// this run has its mods.
///
/// # Safety
/// No other thread reads or writes the environment.
pub unsafe fn enter(exe: &Path, began: &Began, folders: &[PathBuf]) {
    let Some(game) = std::path::absolute(exe).ok().and_then(|exe| exe.parent().map(Path::to_path_buf)) else { return };
    if !game.join(TITLE).is_file() {
        return;
    }
    let Some(own) = std::env::current_exe().ok().and_then(|exe| exe.parent().map(Path::to_path_buf)) else { return };
    let mods = existing(&game, MODS);
    let off = |name: &str| std::env::var(name).is_ok_and(|v| v.trim() == "0");
    let copy = own_game().is_some();
    let vodka = local("vodka").filter(|_| !off("LARP_VODKA_MODS"));
    let build = if copy { Began::parse(&fs::read_to_string(own.join(START)).unwrap_or_default()).from } else { Some(own.clone()) };
    // (A launcher's start does it as well, so that everything is there before the copy is first opened.)
    let wanted = copy || !off("LARP_GAME_COPY");
    match if wanted { bring(&mods, &sources(build.as_deref(), vodka.as_deref())) } else { Ok(0) } {
        Ok(0) => {}
        Ok(n) => tracing::info!(files = n, folder = %mods.display(), "mods copied into the game's folder"),
        Err(error) => tracing::warn!(%error, folder = %mods.display(), "not every mod was copied into the game's folder"),
    }
    let server = std::env::var("VIMP_SERVER").is_ok_and(|v| !v.is_empty());
    match online(&own.join("vimp"), local(NEW).as_deref(), copy, folders) {
        Ok(Some(dir)) => {
            // SAFETY: the caller's promise.
            unsafe { std::env::set_var("GTA6_ONLINE_DIR", dir) };
            if let Some(first) = folders.last() {
                // SAFETY: as above.
                unsafe { std::env::set_var("GTA6_MODS_DIR", first) };
            }
        }
        Ok(None) => {}
        Err(error) => tracing::warn!(%error, "the online settings are not there"),
    }
    // (On a server the saves and switches are VI:MP's for that game, and a title that starts itself anew has its own arguments.)
    if copy || server || std::env::var_os("LARP_RELAUNCHED_FROM").is_some() || off("LARP_GAME_COPY") || !own.join(NATIVE).is_file() {
        return;
    }
    if let Err(error) = renamed(&game) {
        // (A game runs from there: the next start does it.)
        return tracing::warn!(%error, "the copy of the program in the game's folder is in use");
    }
    match publish(&own, &game, began) {
        Ok(0) => {}
        Ok(n) => tracing::info!(files = n, folder = %game.display(), "copy of the program in the game's folder renewed"),
        Err(error) => return tracing::warn!(%error, folder = %game.display(), "no copy of the program in the game's folder"),
    }
    if let Err(error) = without_starter(&game) {
        tracing::warn!(%error, "the old {PROGRAM} beside the title is still there");
    }
}

/// Deletes the small `GTA6.exe` that earlier versions had beside the title to start the copy. Another program of that
/// name, which does not say what ours said, stays.
fn without_starter(game: &Path) -> io::Result<()> {
    const SAYS: &[u8] = b", ao lado deste programa, precisa do GTA6.exe completo";
    let old = game.join(PROGRAM);
    if !fs::metadata(&old).is_ok_and(|m| m.is_file() && m.len() < 4 << 20) {
        return Ok(());
    }
    if fs::read(&old)?.windows(SAYS.len()).any(|part| part == SAYS) { fs::remove_file(old) } else { Ok(()) }
}

/// The mods and our copy in the title's folder, which are no files of the title.
pub fn is_ours(name: &std::ffi::OsStr) -> bool {
    [MODS, HOME, BIN].iter().any(|ours| name.eq_ignore_ascii_case(ours))
}

/// `name` in `dir` as it is spelled there.
fn existing(dir: &Path, name: &str) -> PathBuf {
    let found = fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.file_name());
    dir.join(found.into_iter().find(|n| n.eq_ignore_ascii_case(name)).unwrap_or_else(|| name.into()))
}

/// The files below `root`, from there. A folder that leads elsewhere is not followed.
fn files(root: &Path) -> Vec<PathBuf> {
    fn walk(root: &Path, below: &Path, out: &mut Vec<PathBuf>) {
        for entry in fs::read_dir(root.join(below)).into_iter().flatten().flatten() {
            let path = below.join(entry.file_name());
            match entry.file_type() {
                Ok(kind) if kind.is_dir() => walk(root, &path, out),
                Ok(kind) if kind.is_file() => out.push(path),
                _ => {}
            }
        }
    }
    let mut out = Vec::new();
    walk(root, Path::new(""), &mut out);
    out.sort();
    out
}

/// A folder mods come from: `only` names what is taken of it, and `to` where in `Mods` it goes.
struct Source {
    from: PathBuf,
    to: &'static str,
    only: Option<fn(&str) -> bool>,
}

fn sources(build: Option<&Path>, vodka: Option<&Path>) -> Vec<Source> {
    let bases = || [build, vodka].into_iter().flatten();
    let mut all: Vec<_> = bases().map(|base| Source { from: base.join("mods"), to: "", only: None }).collect();
    for base in bases() {
        if !base.join("vise_core.dll").is_file() || !base.join("xinput1_4.dll").is_file() {
            continue;
        }
        all.push(Source { from: base.to_path_buf(), to: "VISE", only: Some(|name| {
            name.starts_with("vise") || name == "xinput1_4.dll" || name == "vicehook.dll"
        }) });
        // What it reads beside itself. (Its streamed files are in a `mods` of its own.)
        for (from, to) in [
            ("plugins", "VISE/plugins"),
            ("scripts", "VISE/scripts"),
            ("profiles", "VISE/profiles"),
            ("mods/stream", "VISE/mods/stream"),
            ("mods/textures", "VISE/mods/textures"),
        ] {
            all.push(Source { from: base.join(from), to, only: None });
        }
    }
    all
}

/// Mods that are a part of the game now (`larp_hle::built_in`, and the native renderer's `achievements.rs`).
const BUILT_IN: [&str; 5] = ["larp_exit_game.dll", "larp_skip_player_inputs.dll", "achievements.dll", "vimp_stream.dll", "vimp_disconnect_story.dll"];

/// Notes and leftovers of a run or a compiler, which no mod needs, and what the game has itself.
fn leftover(name: &str) -> bool {
    ["lock", "vimp.asi", "vimp.ini", "gta6-starter.exe"].contains(&name) || BUILT_IN.contains(&name) || [".log", ".pdb", ".lib", ".exp", ".part"].iter().any(|end| name.ends_with(end))
}

/// One name for a mod whether it is on or off (`x.dll.disabled`, `.disabled/x.asi`).
fn key(path: &Path) -> String {
    let parts: Vec<String> = path
        .components()
        .filter_map(|c| if let Component::Normal(c) = c { Some(c.to_string_lossy().to_ascii_lowercase()) } else { None })
        .filter(|c| c != ".disabled")
        .collect();
    let whole = parts.join("/");
    [".disabled", ".off"].iter().find_map(|end| whole.strip_suffix(end)).unwrap_or(&whole).to_owned()
}

/// Copies what is new in `sources` into `mods`; how many files that were.
fn bring(mods: &Path, sources: &[Source]) -> io::Result<usize> {
    let note = mods.join(BROUGHT);
    let text = fs::read_to_string(&note).unwrap_or_default();
    let mut known: BTreeSet<String> = text.lines().map(|l| l.trim().to_owned()).filter(|l| !l.is_empty()).collect();
    let before = known.len();
    let there: BTreeSet<String> = files(mods).iter().map(|f| key(f)).collect();
    let (mut copied, mut failed) = (0, None);
    // (Our copies of them, made before the game had them. The launcher's stay. The name on the disk can have capitals.)
    for file in files(mods).iter().filter(|f| known.contains(&key(f)) && BUILT_IN.contains(&key(f).as_str())) {
        match fs::remove_file(mods.join(file)) {
            Ok(()) => tracing::info!("{} is a part of the game now and left the mods folder", file.display()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => failed = Some(error),
        }
    }
    for source in sources {
        let found = match source.only {
            None => files(&source.from),
            Some(wanted) => fs::read_dir(&source.from)
                .into_iter()
                .flatten()
                .flatten()
                .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
                .map(|e| PathBuf::from(e.file_name()))
                .filter(|f| wanted(&f.to_string_lossy().to_ascii_lowercase()))
                .collect(),
        };
        for file in found {
            if leftover(&file.file_name().unwrap_or_default().to_string_lossy().to_ascii_lowercase()) {
                continue;
            }
            let to = Path::new(source.to).join(&file);
            let name = key(&to);
            if known.contains(&name) {
                continue;
            }
            if !there.contains(&name) {
                if let Err(error) = place(&source.from.join(&file), &mods.join(&to)) {
                    failed.get_or_insert(io::Error::new(error.kind(), format!("{}: {error}", file.display())));
                    continue;
                }
                copied += 1;
            }
            known.insert(name);
        }
    }
    if known.len() != before {
        fs::create_dir_all(mods)?;
        write(&note, &lines(&known))?;
    }
    failed.map_or(Ok(copied), Err)
}

fn lines<'a>(all: impl IntoIterator<Item = &'a String>) -> String {
    all.into_iter().map(|line| format!("{line}\r\n")).collect()
}

/// Copies one file with its time, under its name only once it is whole.
fn place(from: &Path, to: &Path) -> io::Result<()> {
    place_as(from, to, |_| Ok(()))
}

/// The same, with a last `change` to the copy.
fn place_as(from: &Path, to: &Path, change: fn(&Path) -> io::Result<()>) -> io::Result<()> {
    if let Some(dir) = to.parent() {
        fs::create_dir_all(dir)?;
    }
    let part = beside(to, "part");
    let done = fs::copy(from, &part).and_then(|_| change(&part)).and_then(|()| {
        if let Ok(time) = fs::metadata(from).and_then(|m| m.modified()) {
            // (A read-only file keeps today's, and is copied again next time.)
            let _ = fs::File::options().write(true).open(&part).and_then(|f| f.set_modified(time));
        }
        fs::rename(&part, to)
    });
    if done.is_err() {
        let _ = fs::remove_file(&part);
    }
    done
}

/// Makes a console program one without: Windows opens no console for it. The player opens the copy with a double click;
/// the build itself stays as it is, for launchers and command lines. (One field of the file's header.)
fn no_console(program: &Path) -> io::Result<()> {
    use std::io::{Read, Seek, SeekFrom, Write};
    let mut file = fs::File::options().read(true).write(true).open(program)?;
    let mut head = Vec::new();
    (&file).take(4096).read_to_end(&mut head)?;
    let Some(at) = head.get(0x3C..0x40).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize) else { return Ok(()) };
    // The signature, the file header (20 bytes), and 68 bytes into the next one the kind: 3 is a console's, 2 a window's.
    let kind = at.saturating_add(4 + 20 + 68);
    if head.get(at..at.saturating_add(4)) != Some(b"PE\0\0") || head.get(kind..kind.saturating_add(2)) != Some(&[3, 0]) {
        return Ok(());
    }
    file.seek(SeekFrom::Start(kind as u64))?;
    file.write_all(&[2, 0])
}

fn write(to: &Path, text: &str) -> io::Result<()> {
    let part = beside(to, "part");
    fs::write(&part, text)?;
    fs::rename(&part, to)
}

fn beside(path: &Path, end: &str) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_owned();
    name.push(".");
    name.push(end);
    path.with_file_name(name)
}

/// Whether `to` is `from` already, by size and time (which some drives keep to two seconds).
fn unchanged(from: &Path, to: &Path) -> bool {
    let (Ok(a), Ok(b)) = (fs::metadata(from), fs::metadata(to)) else { return false };
    let (Ok(x), Ok(y)) = (a.modified(), b.modified()) else { return false };
    a.len() == b.len() && x.duration_since(y).unwrap_or_else(|e| e.duration()) <= Duration::from_secs(2)
}

/// Gives the copy its new name, with all that the player changed in it. A `bin` without our list is not ours.
fn renamed(game: &Path) -> io::Result<()> {
    let (old, new) = (game.join(BIN), game.join(HOME));
    if old.join(FILES).is_file() && !new.exists() { fs::rename(old, new) } else { Ok(()) }
}

/// Brings the copy in `game` up to this program's folder.
fn publish(own: &Path, game: &Path, began: &Began) -> io::Result<usize> {
    let bin = game.join(HOME);
    let mut all: BTreeMap<String, PathBuf> = BTreeMap::new();
    let mut add = |path: PathBuf| {
        let name = path.file_name().unwrap_or_default().to_string_lossy().to_ascii_lowercase();
        if !leftover(&name) {
            all.insert(path.to_string_lossy().replace('\\', "/"), path);
        }
    };
    for folder in FOLDERS {
        files(&own.join(folder)).into_iter().for_each(|file| add(Path::new(folder).join(file)));
    }
    LOOSE.iter().filter(|name| own.join(name).is_file()).for_each(|name| add(name.into()));
    add(PROGRAM.into());
    fs::create_dir_all(&bin)?;
    let mut copied = 0;
    // The program itself first: it cannot be replaced while a game runs from there, and then nothing is.
    for file in std::iter::once(Path::new(PROGRAM)).chain(all.values().map(PathBuf::as_path).filter(|f| *f != Path::new(PROGRAM))) {
        let (from, to) = (own.join(file), bin.join(file));
        // What a tool wrote for the player beside its library (`mfg\*.ini`) is the player's.
        let ini = file.extension().is_some_and(|e| e.eq_ignore_ascii_case("ini"));
        if if ini { to.exists() } else { unchanged(&from, &to) } {
            continue;
        }
        place_as(&from, &to, if file == Path::new(PROGRAM) { no_console } else { |_| Ok(()) })?;
        copied += 1;
    }
    for name in PLAYERS {
        let (from, to) = (own.join(name), bin.join(name));
        if from.is_file() && !to.exists() {
            place(&from, &to)?;
        }
    }
    let note = bin.join(FILES);
    let old = fs::read_to_string(&note).unwrap_or_default();
    for gone in old.lines().map(str::trim).filter(|l| !l.is_empty() && !all.contains_key(*l)) {
        let path = Path::new(gone);
        if path.components().all(|c| matches!(c, Component::Normal(_))) {
            let _ = fs::remove_file(bin.join(path));
            // (Windows deletes no folder that still has something.)
            if let Some(folder) = path.parent().filter(|folder| !folder.as_os_str().is_empty()) {
                let _ = fs::remove_dir(bin.join(folder));
            }
        }
    }
    let new = lines(all.keys());
    if new != old {
        write(&note, &new)?;
    }
    let start = began.text(own, &bin);
    if fs::read_to_string(bin.join(START)).ok().as_deref() != Some(start.as_str()) {
        write(&bin.join(START), &start)?;
    }
    Ok(copied)
}

/// How this program was started: the title's arguments and the switches, as they came.
#[derive(Default)]
pub struct Began {
    arguments: Vec<String>,
    switches: Vec<(String, String)>,
    /// The launcher's program's folder.
    from: Option<PathBuf>,
}

/// These name a place or a run and not what the player chose.
const NOT_KEPT: [&str; 6] = ["LARP_TRANSLATING_RENDERER", "LARP_DATA_DIR", "LARP_GAME_DIR", "LARP_MODS_DIR", "LARP_GAME_COPY", "LARP_BUILD_ID"];

impl Began {
    /// Call it before anything changes the environment.
    pub fn now() -> Self {
        let text = |v: OsString| v.into_string().ok().filter(|v| !v.contains(['\r', '\n']));
        let mut switches: Vec<_> = std::env::vars_os()
            .filter_map(|(name, value)| Some((text(name)?, text(value)?)))
            .filter(|(name, value)| name.starts_with("LARP_") && !value.is_empty() && !NOT_KEPT.contains(&name.as_str()))
            .collect();
        switches.sort();
        // `run`, the title and the rest.
        let mut arguments: Vec<_> = std::env::args_os().skip(2).filter_map(text).collect();
        if let Some(at) = arguments.iter().position(|a| a.to_ascii_lowercase().ends_with(TITLE)) {
            arguments.remove(at);
        }
        let from = std::env::current_exe().ok().and_then(|exe| exe.parent().map(Path::to_path_buf));
        Self { arguments, switches, from }
    }

    /// As a file for the copy in `x64`; places inside this program's folder are the copy's there.
    fn text(&self, own: &Path, bin: &Path) -> String {
        let moved = |value: &str| {
            let own = own.to_string_lossy();
            match value.get(..own.len()) {
                Some(start) if start.eq_ignore_ascii_case(&own) && matches!(value.as_bytes().get(own.len()), None | Some(b'\\' | b'/')) => {
                    format!("{}{}", bin.display(), &value[own.len()..])
                }
                _ => value.to_owned(),
            }
        };
        let arguments = self.arguments.iter().map(|a| format!("argumento {}\r\n", moved(a)));
        let build = self.from.iter().map(|dir| format!("build {}\r\n", dir.display()));
        build.chain(arguments).chain(self.switches.iter().map(|(name, value)| format!("{name}={}\r\n", moved(value)))).collect()
    }

    fn parse(text: &str) -> Self {
        let mut began = Self::default();
        for line in text.lines() {
            if let Some(argument) = line.strip_prefix("argumento ") {
                began.arguments.push(argument.to_owned());
            } else if let Some(dir) = line.strip_prefix("build ") {
                began.from = Some(dir.into());
            } else if let Some((name, value)) = line.split_once('=').filter(|(name, _)| name.starts_with("LARP_")) {
                began.switches.push((name.to_owned(), value.to_owned()));
            }
        }
        began
    }
}

/// Once: brings what earlier versions had in `%LOCALAPPDATA%\larp` to `%LOCALAPPDATA%\gta6`, the one place of every
/// start. A place the player named is left alone. What cannot be moved now (a game runs) is used where it is, and moved by a
/// later start. Says what it did.
///
/// # Safety
/// No other thread reads or writes the environment.
pub unsafe fn one_place() -> Vec<String> {
    let (Some(old), Some(new)) = (local(OLD), local(NEW)) else { return Vec::new() };
    let places = [("LARP_DATA_DIR", "data"), ("LARP_CACHE_DIR", "cache")];
    for (name, sub) in places {
        // (A launcher may name the old place itself.)
        if std::env::var_os(name).is_some_and(|dir| same_place(Path::new(&dir), &old.join(sub))) {
            // SAFETY: the caller's promise.
            unsafe { std::env::remove_var(name) };
        }
    }
    let Ok(cfg) = larp_core::Config::load() else { return Vec::new() };
    let mut said = Vec::new();
    let usual = [cfg.data_dir == new.join("data"), cfg.cache_dir == new.join("cache")];
    let stay = unite(&old, &new, usual, &mut said);
    for ((name, sub), _) in places.into_iter().zip(stay).filter(|(_, stay)| *stay) {
        // SAFETY: as above.
        unsafe { std::env::set_var(name, old.join(sub)) };
    }
    said
}

const OLD: &str = "larp";
const NEW: &str = "gta6";
/// In `NEW`: what has been brought. Another program may make `OLD` again, and that is its own.
const UNITED: &str = "pasta-unica.txt";
/// In `NEW`: the saves that were not the newest, and what else was there twice.
const ASIDE: &str = "saves-antigos";

fn same_place(a: &Path, b: &Path) -> bool {
    let plain = |p: &Path| p.to_string_lossy().replace('\\', "/").trim_end_matches('/').to_lowercase();
    plain(a) == plain(b)
}

/// `usual`: whether the data and the cache are at their usual place. Which of them have to be used in `old` for now.
fn unite(old: &Path, new: &Path, usual: [bool; 2], said: &mut Vec<String>) -> [bool; 2] {
    let note = new.join(UNITED);
    let mut done: BTreeSet<String> = fs::read_to_string(&note).unwrap_or_default().lines().map(|l| l.trim().to_owned()).collect();
    let (before, mut stay) = (done.len(), [false; 2]);
    let steps: [(&str, fn(&Path, &Path) -> io::Result<Option<String>>); 2] = [("data", one_data), ("cache", one_cache)];
    for (n, (name, step)) in steps.into_iter().enumerate() {
        if !usual[n] || done.contains(name) {
            continue;
        }
        match step(old, new) {
            Ok(what) => {
                said.extend(what);
                done.insert(name.to_owned());
            }
            Err(error) => {
                // (A cache that came in part is whole again after a while; saves come at once or not at all.)
                stay[n] = old.join(name).is_dir() && (name == "data" || !new.join(name).exists());
                said.push(format!("{} was not moved to {} yet: {error}", old.join(name).display(), new.display()));
            }
        }
    }
    if done.len() == before {
        return stay;
    }
    if done.len() == 2 {
        for name in ["online", "bindings.ini"] {
            let (from, to) = (old.join(name), new.join(name));
            if from.exists()
                && let Err(error) = if to.exists() { aside(&from, new, name).map(drop) } else { fs::rename(&from, &to) }
            {
                said.push(format!("{} was not moved: {error}", from.display()));
            }
        }
        // (Only when nothing is left in it.)
        if old.is_dir() {
            said.push(match fs::remove_dir(old) {
                Ok(()) => format!("{} is empty and gone", old.display()),
                Err(_) => format!("{} still has files that are not the game's", old.display()),
            });
        }
    }
    if let Err(error) = fs::create_dir_all(new).and_then(|()| write(&note, &lines(&done))) {
        said.push(format!("{}: {error}", note.display()));
    }
    stay
}

/// Of the launcher's saves and those of the copy in the title's folder, those last played go on; the others are kept.
fn one_data(old: &Path, new: &Path) -> io::Result<Option<String>> {
    let (theirs, ours) = (old.join("data"), new.join("data"));
    if !theirs.is_dir() {
        return Ok(None);
    }
    fs::create_dir_all(new)?;
    if !ours.exists() {
        fs::rename(&theirs, &ours)?;
        return Ok(Some(format!("saves and settings moved to {}", ours.display())));
    }
    if last_saved(&theirs) <= last_saved(&ours) {
        let kept = aside(&theirs, new, "launcher")?;
        return Ok(Some(format!("{} has the newest saves; the launcher's are kept in {}", ours.display(), kept.display())));
    }
    let kept = aside(&ours, new, "inicio-direto")?;
    if let Err(error) = fs::rename(&theirs, &ours) {
        fs::rename(&kept, &ours)?;
        return Err(error);
    }
    Ok(Some(format!("the launcher's saves are the newest and now in {}; the others are kept in {}", ours.display(), kept.display())))
}

/// When the newest file of a slot was written. (Not of the copies made before a start.)
fn last_saved(data: &Path) -> Option<std::time::SystemTime> {
    let slots = files(data).into_iter().filter(|file| file.components().any(|c| c.as_os_str() == "saves"));
    slots.filter_map(|file| fs::metadata(data.join(file)).and_then(|m| m.modified()).ok()).max()
}

fn aside(from: &Path, new: &Path, name: &str) -> io::Result<PathBuf> {
    let dir = new.join(ASIDE);
    fs::create_dir_all(&dir)?;
    let mut names = std::iter::once(name.to_owned()).chain((2..).map(|n| format!("{name}-{n}"))).map(|name| dir.join(name));
    let to = names.find(|to| !to.exists()).ok_or(io::ErrorKind::AlreadyExists)?;
    fs::rename(from, &to).map(|()| to)
}

/// The shaders, moved and not made again.
fn one_cache(old: &Path, new: &Path) -> io::Result<Option<String>> {
    let (theirs, ours) = (old.join("cache"), new.join("cache"));
    if !theirs.is_dir() {
        return Ok(None);
    }
    fs::create_dir_all(new)?;
    absorb(&theirs, &ours)?;
    Ok(Some(format!("shader cache moved to {}", ours.display())))
}

/// Moves `from` to `to`. What `to` has already is the newer one, and stays.
fn absorb(from: &Path, to: &Path) -> io::Result<()> {
    if !to.exists() {
        return fs::rename(from, to);
    }
    if !(from.is_dir() && to.is_dir()) {
        return if from.is_dir() { fs::remove_dir_all(from) } else { fs::remove_file(from) };
    }
    for entry in fs::read_dir(from)? {
        let name = entry?.file_name();
        absorb(&from.join(&name), &to.join(&name))?;
    }
    fs::remove_dir(from)
}

/// The folder of the online client's settings and logs: with a launcher the mods folder that has them, as VI:MP leaves
/// them there; else, and for the copy, `online` in `home`, which begins with the settings there are.
fn online(bundle: &Path, home: Option<&Path>, copy: bool, folders: &[PathBuf]) -> io::Result<Option<PathBuf>> {
    if !bundle.join(larp_hle::vimp::CLIENT_FILE).is_file() {
        return Ok(None);
    }
    let has = |dir: &&PathBuf| dir.join("vimp.ini").is_file();
    if let Some(dir) = folders.iter().find(has).filter(|_| !copy) {
        return Ok(Some(dir.clone()));
    }
    let Some(dir) = home.map(|home| home.join("online")) else { return Ok(None) };
    let ini = dir.join("vimp.ini");
    if !ini.exists() {
        let theirs = local("vodka").map(|dir| dir.join("mods"));
        let known = folders.iter().chain(&theirs).find(has).map(|dir| dir.join("vimp.ini"));
        place(&known.unwrap_or_else(|| bundle.join("vimp.ini.example")), &ini)?;
    }
    Ok(Some(dir))
}

/// The whole command line of a start from the title's folder, without a launcher: this program in `x64` and with no
/// arguments, or the one Steam starts it with. Sets the switches of the launcher's last start that the environment does not.
///
/// # Safety
/// No other thread reads or writes the environment.
pub unsafe fn alone() -> Option<Vec<OsString>> {
    if std::env::args_os().skip(1).any(|a| a != "steam") || std::env::args_os().len() > 2 {
        return None;
    }
    let (me, game) = (std::env::current_exe().ok()?, own_game()?);
    say_in(&game.join(HOME).join(LOG));
    let title = game.join(TITLE);
    let began = Began::parse(&fs::read_to_string(game.join(HOME).join(START)).unwrap_or_default());
    for (name, value) in &began.switches {
        if std::env::var_os(name).is_none() {
            // SAFETY: the caller's promise; a name from a file line without `=` or NUL.
            unsafe { std::env::set_var(name, value) };
        }
    }
    Some(command_line(me.into(), title.into(), began.arguments))
}

/// What this process says from now on goes to `log`: it has no console (`no_console`).
#[cfg(windows)]
fn say_in(log: &Path) {
    use std::os::windows::io::IntoRawHandle;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn SetStdHandle(which: u32, handle: *mut std::ffi::c_void) -> i32;
    }
    const OUTPUT_AND_ERRORS: [i32; 2] = [-11, -12];
    let Ok(file) = fs::File::create(log) else { return };
    let Ok(second) = file.try_clone() else { return };
    for (which, file) in OUTPUT_AND_ERRORS.into_iter().zip([file, second]) {
        // SAFETY: an open file, which is never closed.
        unsafe { SetStdHandle(which as u32, file.into_raw_handle()) };
    }
}

#[cfg(not(windows))]
fn say_in(_: &Path) {}

fn command_line(me: OsString, title: OsString, arguments: Vec<String>) -> Vec<OsString> {
    let mut line = vec![me, "run".into(), title];
    if arguments.iter().any(|a| a == "--execute") {
        line.extend(arguments.into_iter().map(OsString::from));
    } else {
        line.extend(["--console", "series-x", "--execute"].map(OsString::from));
    }
    line
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("gta6-folder-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        fn put(&self, name: &str, text: &str) {
            let path = self.0.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }

        fn read(&self, name: &str) -> Option<String> {
            fs::read_to_string(self.0.join(name)).ok()
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn mods_come_once_and_the_players_choices_stay() {
        let at = Folder::new("mods");
        at.put("own/mods/a.dll", "own");
        at.put("own/mods/a.dll.lib", "x");
        at.put("vodka/mods/A.dll", "vodka");
        at.put("vodka/mods/b.dll.disabled", "b");
        at.put("vodka/mods/Custom/one.character", "1");
        at.put("vodka/mods/b.log", "x");
        at.put("vodka/vise_core.dll", "core");
        at.put("vodka/xinput1_4.dll", "proxy");
        at.put("vodka/vodka.exe", "x");
        at.put("vodka/plugins/.disabled/menu.asi", "menu");
        at.put("game/Mods/c.dll", "mine");
        at.put("vodka/mods/c.dll", "theirs");
        let (own, vodka, mods) = (at.0.join("own"), at.0.join("vodka"), at.0.join("game/Mods"));
        assert_eq!(bring(&mods, &sources(Some(&own), Some(&vodka))).unwrap(), 6);
        assert_eq!(at.read("game/Mods/a.dll").as_deref(), Some("own"));
        assert_eq!(at.read("game/Mods/c.dll").as_deref(), Some("mine"));
        assert_eq!(at.read("game/Mods/VISE/plugins/.disabled/menu.asi").as_deref(), Some("menu"));
        assert!(at.read("game/Mods/VISE/vise_core.dll").is_some() && at.read("game/Mods/VISE/vodka.exe").is_none());
        assert!(at.read("game/Mods/b.log").is_none() && at.read("game/Mods/a.dll.lib").is_none());
        // Deleted, switched on and new.
        fs::remove_file(mods.join("a.dll")).unwrap();
        fs::rename(mods.join("b.dll.disabled"), mods.join("b.dll")).unwrap();
        at.put("vodka/mods/d.dll", "d");
        assert_eq!(bring(&mods, &sources(Some(&own), Some(&vodka))).unwrap(), 1);
        assert!(at.read("game/Mods/a.dll").is_none() && at.read("game/Mods/b.dll.disabled").is_none());
        assert_eq!(at.read("game/Mods/d.dll").as_deref(), Some("d"));
    }

    #[test]
    fn the_online_settings_stay_with_a_launcher_and_begin_with_them_in_the_copy() {
        let at = Folder::new("online");
        let (bundle, home) = (at.0.join("vimp"), at.0.join("gta6"));
        let folders = [at.0.join("own"), at.0.join("theirs")];
        assert_eq!(online(&bundle, Some(&home), true, &folders).unwrap(), None);
        at.put(&format!("vimp/{}", larp_hle::vimp::CLIENT_FILE), "client");
        at.put("vimp/vimp.ini.example", "example");
        assert_eq!(online(&bundle, Some(&home), false, &folders).unwrap(), Some(home.join("online")));
        assert_eq!(at.read("gta6/online/vimp.ini").as_deref(), Some("example"));
        fs::remove_dir_all(&home).unwrap();
        at.put("theirs/vimp.ini", "mine");
        assert_eq!(online(&bundle, Some(&home), false, &folders).unwrap(), Some(folders[1].clone()));
        assert!(!home.exists());
        assert_eq!(online(&bundle, Some(&home), true, &folders).unwrap(), Some(home.join("online")));
        assert_eq!(at.read("gta6/online/vimp.ini").as_deref(), Some("mine"));
    }

    #[test]
    fn a_mod_that_is_built_in_now_leaves_the_folder_and_stays_with_the_launcher() {
        let at = Folder::new("built-in");
        let mods = at.0.join("Mods");
        let from = || [Source { from: at.0.join("theirs"), to: "", only: None }];
        at.put("theirs/larp_exit_game.dll", "exit");
        at.put("theirs/other.dll", "other");
        assert_eq!(bring(&mods, &from()).unwrap(), 1);
        assert!(!mods.join("larp_exit_game.dll").exists());
        at.put("Mods/larp_exit_game.dll", "exit");
        at.put("Mods/Achievements.dll", "achievements");
        // (Not ours: the player put it there.)
        at.put("Mods/vimp_stream.dll", "theirs");
        at.put(&format!("Mods/{BROUGHT}"), "achievements.dll\r\nlarp_exit_game.dll\r\nother.dll\r\n");
        assert_eq!(bring(&mods, &from()).unwrap(), 0);
        assert!(!mods.join("larp_exit_game.dll").exists() && !mods.join("Achievements.dll").exists());
        assert!(mods.join("vimp_stream.dll").exists() && mods.join("other.dll").exists());
        assert_eq!(at.read("theirs/larp_exit_game.dll").as_deref(), Some("exit"));
    }

    /// `one` of `where` as last saved so many seconds into 2001.
    fn saved(at: &Folder, whose: &str, text: &str, seconds: u64) {
        let name = format!("{whose}/data/title/saves/one");
        at.put(&name, text);
        let time = std::time::UNIX_EPOCH + Duration::from_secs(978_307_200 + seconds);
        fs::File::options().write(true).open(at.0.join(name)).unwrap().set_modified(time).unwrap();
    }

    fn united(at: &Folder) -> [bool; 2] {
        unite(&at.0.join(OLD), &at.0.join(NEW), [true; 2], &mut Vec::new())
    }

    #[test]
    fn the_saves_last_played_go_on_and_the_others_are_kept() {
        for (launchers, copies, goes_on, kept) in [(9, 5, "launcher's", "inicio-direto"), (5, 9, "copy's", "launcher"), (5, 5, "copy's", "launcher")] {
            let at = Folder::new("saves");
            saved(&at, OLD, "launcher's", launchers);
            saved(&at, NEW, "copy's", copies);
            // (Newer, but no slot.)
            at.put("larp/data/title/settings.ini", "x");
            assert_eq!(united(&at), [false; 2]);
            assert_eq!(at.read("gta6/data/title/saves/one").as_deref(), Some(goes_on));
            let other = at.read(&format!("gta6/{ASIDE}/{kept}/title/saves/one")).unwrap();
            assert!(other != goes_on && !at.0.join(OLD).exists());
        }
    }

    #[test]
    fn everything_moves_once_and_strangers_stay() {
        let at = Folder::new("one-place");
        saved(&at, OLD, "mine", 1);
        for (name, text) in [
            ("larp/cache/native/pack", "pack"), ("larp/cache/shaders/a", "old"), ("gta6/cache/shaders/a", "new"), ("larp/cache/shaders/b", "b"),
            ("larp/online/vimp.ini", "launcher"), ("gta6/online/vimp.ini", "copy"), ("larp/bindings.ini", "keys"), ("larp/mods/x.dll", "x"),
        ] {
            at.put(name, text);
        }
        assert_eq!(united(&at), [false; 2]);
        for (name, text) in [
            ("data/title/saves/one", "mine"), ("cache/native/pack", "pack"), ("cache/shaders/a", "new"), ("cache/shaders/b", "b"),
            ("online/vimp.ini", "copy"), ("saves-antigos/online/vimp.ini", "launcher"), ("bindings.ini", "keys"),
        ] {
            assert_eq!(at.read(&format!("gta6/{name}")).as_deref(), Some(text), "{name}");
        }
        assert_eq!(files(&at.0.join(OLD)), [Path::new("mods").join("x.dll")]);
        // Another program's, later.
        saved(&at, OLD, "another's", 99);
        assert_eq!(united(&at), [false; 2]);
        assert_eq!(at.read("gta6/data/title/saves/one").as_deref(), Some("mine"));
        assert_eq!(at.read("larp/data/title/saves/one").as_deref(), Some("another's"));
    }

    #[test]
    fn a_place_the_player_named_is_left_alone() {
        let at = Folder::new("named");
        saved(&at, OLD, "mine", 1);
        at.put("larp/cache/a", "a");
        assert_eq!(unite(&at.0.join(OLD), &at.0.join(NEW), [false, true], &mut Vec::new()), [false; 2]);
        assert!(at.0.join("larp/data").is_dir() && at.0.join("gta6/cache/a").is_file() && !at.0.join("gta6/data").exists());
        assert!(same_place(Path::new(r"C:\Users\A\larp\data\"), Path::new("c:/users/a/larp/data")));
    }

    #[cfg(windows)]
    #[test]
    fn what_a_running_game_has_open_is_used_where_it_is() {
        let at = Folder::new("busy");
        saved(&at, OLD, "launcher's", 9);
        saved(&at, NEW, "copy's", 5);
        at.put("larp/cache/a", "a");
        let open = [fs::File::open(at.0.join("larp/data/title/saves/one")).unwrap(), fs::File::open(at.0.join("larp/cache/a")).unwrap()];
        assert_eq!(united(&at), [true; 2]);
        assert_eq!(at.read("gta6/data/title/saves/one").as_deref(), Some("copy's"));
        drop(open);
        assert_eq!(united(&at), [false; 2]);
        assert_eq!(at.read("gta6/data/title/saves/one").as_deref(), Some("launcher's"));
    }

    #[test]
    fn the_copy_follows_the_build_and_keeps_what_is_the_players() {
        let at = Folder::new("copy");
        for (name, text) in [
            ("GTA6.exe", "one"), ("native/GTA6-starter.exe", "old"), ("GTA6.pdb", "x"), ("native/a.exe", "a"), ("native/last.log", "x"),
            ("mfg/ui.ini", "default"), ("bindings.ini", "keys"), ("deps/x.dll", "x"),
        ] {
            at.put(&format!("own/{name}"), text);
        }
        at.put(&format!("game/{TITLE}"), "title");
        let (own, game) = (at.0.join("own"), at.0.join("game"));
        let began = Began::default();
        assert_eq!(publish(&own, &game, &began).unwrap(), 3);
        assert!(!game.join(PROGRAM).exists() && !game.join("x64/native/GTA6-starter.exe").exists());
        assert_eq!(at.read("game/x64/GTA6.exe").as_deref(), Some("one"));
        assert!(!game.join("x64/deps").exists() && !game.join("x64/GTA6.pdb").exists() && !game.join("x64/native/last.log").exists());
        assert_eq!(publish(&own, &game, &began).unwrap(), 0);
        at.put("game/x64/bindings.ini", "mine");
        at.put("game/x64/mfg/ui.ini", "mine");
        at.put("own/GTA6.exe", "second");
        fs::remove_file(own.join("native/a.exe")).unwrap();
        assert_eq!(publish(&own, &game, &began).unwrap(), 1);
        assert_eq!(at.read("game/x64/GTA6.exe").as_deref(), Some("second"));
        assert_eq!(at.read("game/x64/bindings.ini").as_deref(), Some("mine"));
        assert_eq!(at.read("game/x64/mfg/ui.ini").as_deref(), Some("mine"));
        assert!(!game.join("x64/native").exists(), "nor the folder that has nothing left");
        // An earlier build's copy had a folder the game does not need.
        let note = at.read(&format!("game/x64/{FILES}")).unwrap();
        at.put(&format!("game/x64/{FILES}"), &format!("{note}scripts/get.ps1\r\n"));
        at.put("game/x64/scripts/get.ps1", "old");
        at.put("own/scripts/get.ps1", "new");
        assert_eq!(publish(&own, &game, &began).unwrap(), 0);
        assert!(!game.join("x64/scripts").exists());
    }

    #[test]
    fn a_folder_has_mods_when_one_is_no_part_of_the_game() {
        let root = std::env::temp_dir().join(format!("gta6-has-mods-{}", std::process::id()));
        fs::create_dir_all(root.join("sub.dll")).unwrap();
        for name in ["vimp.asi", "larp_exit_game.dll", "Achievements.dll.disabled", "README.md", "x3GPS.log"] {
            fs::write(root.join(name), b"").unwrap();
        }
        assert!(!has_mods(&root) && !has_mods(&root.join("none")));
        fs::write(root.join("x3GPS.dll.disabled"), b"").unwrap();
        assert!(has_mods(&root), "one that is off is a mod as well");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn only_our_old_starter_leaves_the_titles_folder() {
        let at = Folder::new("starter");
        let game = at.0.join("game");
        without_starter(&game).unwrap();
        at.put("game/GTA6.exe", "another program");
        without_starter(&game).unwrap();
        assert!(game.join(PROGRAM).exists());
        at.put("game/GTA6.exe", "x A pasta x64, ao lado deste programa, precisa do GTA6.exe completo. x");
        without_starter(&game).unwrap();
        assert!(!game.join(PROGRAM).exists());
    }

    #[test]
    fn the_copy_opens_no_console_and_the_build_stays() {
        let at = Folder::new("console");
        let mut program = vec![0u8; 0x200];
        program[0x3C] = 0x80;
        program[0x80..0x84].copy_from_slice(b"PE\0\0");
        program[0x80 + 92] = 3;
        fs::create_dir_all(at.0.join("own")).unwrap();
        fs::write(at.0.join("own/GTA6.exe"), &program).unwrap();
        let (own, game) = (at.0.join("own"), at.0.join("game"));
        assert_eq!(publish(&own, &game, &Began::default()).unwrap(), 1);
        assert_eq!(fs::read(own.join(PROGRAM)).unwrap(), program);
        program[0x80 + 92] = 2;
        assert_eq!(fs::read(game.join("x64/GTA6.exe")).unwrap(), program);
        assert_eq!(publish(&own, &game, &Began::default()).unwrap(), 0);
        // What is no program is left alone.
        for text in ["", "MZ", "another file, which is longer than the place where a program says where its header is"] {
            at.put("other", text);
            no_console(&at.0.join("other")).unwrap();
            assert_eq!(at.read("other").as_deref(), Some(text));
        }
    }

    #[test]
    fn the_first_versions_folder_gets_the_new_name() {
        let at = Folder::new("renamed");
        let game = at.0.join("game");
        at.put("game/bin/bindings.ini", "mine");
        renamed(&game).unwrap();
        assert!(game.join(BIN).exists() && !game.join(HOME).exists());
        at.put(&format!("game/bin/{FILES}"), "GTA6.exe\r\n");
        renamed(&game).unwrap();
        assert_eq!(at.read("game/x64/bindings.ini").as_deref(), Some("mine"));
        assert!(!game.join(BIN).exists());
    }

    #[test]
    fn a_start_without_the_launcher_is_the_launchers_last_one() {
        let own = Path::new("/build/release");
        let began = Began {
            arguments: ["--console", "series-s", "--execute", "--", "-skipToIIS"].map(String::from).into(),
            switches: vec![
                ("LARP_FSR_PATH".into(), "/Build/Release/fsr".into()),
                ("LARP_RESOLUTION".into(), "1920x1080".into()),
                ("LARP_X".into(), "/build/release-2".into()),
            ],
            from: Some(own.into()),
        };
        let again = Began::parse(&began.text(own, Path::new("/game/bin")));
        assert_eq!((&again.arguments, &again.from), (&began.arguments, &began.from));
        let values: Vec<_> = again.switches.iter().map(|(_, v)| v.as_str()).collect();
        assert_eq!(values, ["/game/bin/fsr", "1920x1080", "/build/release-2"]);
        let line = command_line("me".into(), "title".into(), again.arguments);
        assert_eq!(line, ["me", "run", "title", "--console", "series-s", "--execute", "--", "-skipToIIS"]);
        let line = command_line("me".into(), "title".into(), Vec::new());
        assert_eq!(line, ["me", "run", "title", "--console", "series-x", "--execute"]);
    }
}
