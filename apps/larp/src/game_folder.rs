// Kaliw, 2026-12-29: GPL-3.0-or-later.
//! What this program has in the title's own folder: a small starter beside the title, so that the game starts without a
//! launcher too, and the mods of such a start (`Mods`). What it starts is a whole copy of this program in
//! `%LOCALAPPDATA%\gta6\programa`, which draws with the native renderer alone (`crate::native`).
//!
//! A start from a launcher keeps the mods folders and the saves launchers know (`mods` beside the program, the folder
//! of a VODKA installed for the player, `%LOCALAPPDATA%\larp\data`) and renews the copy. Only the copy reads `Mods`,
//! and its saves are in `%LOCALAPPDATA%\gta6\data`, which begins with the launcher's. A file that is new in a
//! launcher's mods folder is copied into `Mods` once; what is there already is never written over, and what the player
//! deletes from `Mods` does not come back. `LARP_VODKA_MODS=0` leaves the second folder alone. `LARP_GAME_COPY=0`: no
//! copy of the program. What is made again when it is missing (`cache`) is shared: it takes many minutes.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;

pub const TITLE: &str = "game_scarlett_master.exe";
const MODS: &str = "Mods";
/// Where the copy was at first, beside the title.
const BIN: &str = "bin";
/// Where it is, in the player's `gta6`. Not beside the title: that folder has C++ libraries of the console under the
/// names of Windows' own, and a `data`.
const HOME: &str = "programa";
/// The starter says here which folder it is in.
const FOLDER: &str = "GTA6_FOLDER";
/// What a start of the copy says.
const LOG: &str = "GTA6.log";
/// VISE, whole, inside `Mods`.
const VISE: &str = "VISE";
const PROGRAM: &str = "GTA6.exe";
/// Built by `build.rs` from `starter.rs`; it is `GTA6.exe` beside the title.
const STARTER: &str = "native/GTA6-starter.exe";
/// What was brought into `Mods`, one a line.
const BROUGHT: &str = "gta6-mods-copiados.txt";
/// The files of ours in the copy, one a line: those a newer build no longer has are deleted.
const FILES: &str = "gta6-arquivos.txt";
/// How the launcher last started the title: its arguments and switches.
const START: &str = "gta6-inicio.txt";

const FOLDERS: [&str; 13] = [
    "D3D12", "dlss", "dlss-int8", "dlss-nr-compat", "fsr", "mfg", "native", "scripts", "shader-replace", "streamline",
    "ultrawide", "vimp", "xess",
];
const LOOSE: [&str; 5] = ["SDL3.dll", "nvngx_dlss.dll", "nvngx_dlssd.dll", "sdl3-license.txt", "shader-replace.sha256"];
/// The player's own: copied when it is not there yet.
const PLAYERS: [&str; 4] = ["bindings.ini", "gta6.env", "kaliw.env", "kaliw-mods.ini"];

fn home() -> Option<PathBuf> {
    local("gta6").map(|dir| dir.join(HOME))
}

/// The launcher's last start, as the copy knows it.
fn last(program: &Path) -> Began {
    Began::parse(&fs::read_to_string(program.join(START)).unwrap_or_default())
}

/// The title's folder, when this is the copy.
pub fn own_game() -> Option<&'static Path> {
    static GAME: OnceLock<Option<PathBuf>> = OnceLock::new();
    GAME.get_or_init(|| {
        let me = std::env::current_exe().ok()?;
        let own = me.parent()?;
        if own.canonicalize().ok()? != home()?.canonicalize().ok()? {
            return None;
        }
        let told = std::env::var_os(FOLDER).filter(|v| !v.is_empty()).map(PathBuf::from);
        told.into_iter().chain(last(own).game).find(|game| game.join(TITLE).is_file())
    })
    .as_deref()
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
    let build = if copy { last(&own).from } else { Some(own.clone()) };
    // (A launcher's start does it as well, so that everything is there before the copy is first opened.)
    let wanted = copy || !off("LARP_GAME_COPY");
    match if wanted { bring(&mods, &sources(build.as_deref(), vodka.as_deref())) } else { Ok(0) } {
        Ok(0) => {}
        Ok(n) => tracing::info!(files = n, folder = %mods.display(), "mods copied into the game's folder"),
        Err(error) => tracing::warn!(%error, folder = %mods.display(), "not every mod was copied into the game's folder"),
    }
    let server = std::env::var("VIMP_SERVER").is_ok_and(|v| !v.is_empty());
    match online(&own.join("vimp"), local(if copy { "gta6" } else { "larp" }).as_deref(), copy, folders) {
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
    if copy || server || std::env::var_os("LARP_RELAUNCHED_FROM").is_some() || off("LARP_GAME_COPY") || !own.join(STARTER).is_file() {
        return;
    }
    let Some(home) = home() else { return };
    if let Err(error) = retire(&game.join(BIN), &home) {
        tracing::warn!(%error, "the old copy in the game's folder is still there");
    }
    match publish(&own, &game, &home, began) {
        Ok(0) => {}
        Ok(n) => tracing::info!(files = n, folder = %home.display(), "the copy that starts from the game's folder is renewed"),
        Err(error) => tracing::warn!(%error, folder = %home.display(), "no copy that starts from the game's folder"),
    }
}

/// The mods and our old copy in the title's folder, which are no files of the title.
pub fn is_ours(name: &std::ffi::OsStr) -> bool {
    name.eq_ignore_ascii_case(MODS) || name.eq_ignore_ascii_case(BIN)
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

/// A mod that is a part of the game now (`larp_hle::exit_game`).
const BUILT_IN: &str = "larp_exit_game.dll";

/// Notes and leftovers of a run or a compiler, which no mod needs, and what the game has itself.
fn leftover(name: &str) -> bool {
    ["lock", "vimp.asi", "vimp.ini", BUILT_IN].contains(&name) || [".log", ".pdb", ".lib", ".exp", ".part"].iter().any(|end| name.ends_with(end))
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
    // (Our copy of it, made before the game had it. The launcher's stays.)
    if known.contains(BUILT_IN) {
        match fs::remove_file(mods.join(BUILT_IN)) {
            Ok(()) => tracing::info!("{BUILT_IN} is a part of the game now and left the mods folder"),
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
    if let Some(dir) = to.parent() {
        fs::create_dir_all(dir)?;
    }
    let part = beside(to, "part");
    let done = fs::copy(from, &part).and_then(|_| {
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

/// Takes the copy out of the title's folder: what the player changed goes to `home`, and only files that are known to
/// be ours are deleted.
fn retire(old: &Path, home: &Path) -> io::Result<()> {
    let Ok(note) = fs::read_to_string(old.join(FILES)) else { return Ok(()) };
    let gone = |name: &str| match fs::remove_file(old.join(name)) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    };
    let ours = note.lines().map(str::trim).filter(|l| !l.is_empty() && Path::new(l).components().all(|c| matches!(c, Component::Normal(_))));
    let ours: Vec<&str> = ours.collect();
    for name in PLAYERS.iter().chain(ours.iter().filter(|name| name.to_ascii_lowercase().ends_with(".ini"))) {
        let (from, to) = (old.join(name), home.join(name));
        if from.is_file() && !to.exists() {
            place(&from, &to)?;
        }
    }
    // (First what cannot be deleted while a game runs from there; then nothing is.)
    gone(PROGRAM)?;
    let written = [START, LOG, "native/ultima-abertura.log"];
    for name in ours.iter().chain(&PLAYERS).chain(&written) {
        gone(name)?;
    }
    gone(FILES)?;
    without_empty(old);
    Ok(())
}

fn without_empty(dir: &Path) {
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        if entry.file_type().is_ok_and(|t| t.is_dir()) {
            without_empty(&entry.path());
        }
    }
    // (It refuses while anything is in it.)
    let _ = fs::remove_dir(dir);
}

/// Brings the copy in `bin` up to this program's folder. `GTA6.exe` beside the title comes last: it is there only
/// with everything it starts.
fn publish(own: &Path, game: &Path, bin: &Path, began: &Began) -> io::Result<usize> {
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
    fs::create_dir_all(bin)?;
    let mut copied = 0;
    // The program itself first: it cannot be replaced while a game runs from there, and then nothing is.
    for file in std::iter::once(Path::new(PROGRAM)).chain(all.values().map(PathBuf::as_path).filter(|f| *f != Path::new(PROGRAM))) {
        let (from, to) = (own.join(file), bin.join(file));
        // What a tool wrote for the player beside its library (`mfg\*.ini`) is the player's.
        let ini = file.extension().is_some_and(|e| e.eq_ignore_ascii_case("ini"));
        if if ini { to.exists() } else { unchanged(&from, &to) } {
            continue;
        }
        place(&from, &to)?;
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
        }
    }
    let new = lines(all.keys());
    if new != old {
        write(&note, &new)?;
    }
    let start = began.text(own, bin, game);
    if fs::read_to_string(bin.join(START)).ok().as_deref() != Some(start.as_str()) {
        write(&bin.join(START), &start)?;
    }
    let (from, to) = (own.join(STARTER), game.join(PROGRAM));
    if !unchanged(&from, &to) {
        place(&from, &to)?;
        copied += 1;
    }
    Ok(copied)
}

/// How this program was started: the title's arguments and the switches, as they came.
#[derive(Default)]
pub struct Began {
    arguments: Vec<String>,
    switches: Vec<(String, String)>,
    /// The launcher's saves, and its program's folder.
    saves: Option<PathBuf>,
    from: Option<PathBuf>,
    /// The title's folder.
    game: Option<PathBuf>,
}

/// These name a place or a run and not what the player chose.
const NOT_KEPT: [&str; 5] = ["LARP_DATA_DIR", "LARP_GAME_DIR", "LARP_MODS_DIR", "LARP_GAME_COPY", "LARP_BUILD_ID"];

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
        let saves = larp_core::Config::load().ok().map(|cfg| cfg.data_dir);
        let from = std::env::current_exe().ok().and_then(|exe| exe.parent().map(Path::to_path_buf));
        Self { arguments, switches, saves, from, game: None }
    }

    /// As a file for the copy in `bin`; places inside this program's folder are the copy's there.
    fn text(&self, own: &Path, bin: &Path, game: &Path) -> String {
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
        let places = [("saves", self.saves.as_deref()), ("build", self.from.as_deref()), ("jogo", Some(game))];
        let places = places.into_iter().filter_map(|(name, dir)| Some(format!("{name} {}\r\n", dir?.display())));
        places.chain(arguments).chain(self.switches.iter().map(|(name, value)| format!("{name}={}\r\n", moved(value)))).collect()
    }

    fn parse(text: &str) -> Self {
        let mut began = Self::default();
        for line in text.lines() {
            if let Some(argument) = line.strip_prefix("argumento ") {
                began.arguments.push(argument.to_owned());
            } else if let Some(dir) = line.strip_prefix("saves ") {
                began.saves = Some(dir.into());
            } else if let Some(dir) = line.strip_prefix("build ") {
                began.from = Some(dir.into());
            } else if let Some(dir) = line.strip_prefix("jogo ") {
                began.game = Some(dir.into());
            } else if let Some((name, value)) = line.split_once('=').filter(|(name, _)| name.starts_with("LARP_")) {
                began.switches.push((name.to_owned(), value.to_owned()));
            }
        }
        began
    }
}

/// Names the saves of the copy; the first time, they are a copy of the launcher's. VI:MP names
/// others for a game on a server.
///
/// # Safety
/// No other thread reads or writes the environment.
pub unsafe fn saves() -> Result<(), String> {
    let (Some(_), Some(program), Some(ours)) = (own_game(), home(), local("gta6").map(|dir| dir.join("data"))) else { return Ok(()) };
    if std::env::var_os("LARP_DATA_DIR").is_some_and(|dir| !dir.is_empty()) {
        return Ok(());
    }
    let theirs = last(&program).saves.or_else(|| local("larp").map(|dir| dir.join("data")));
    if let Some(theirs) = theirs {
        first_saves(&theirs, &ours).map_err(|e| format!("Os saves não foram copiados de {} para {}: {e}", theirs.display(), ours.display()))?;
    }
    // SAFETY: the caller's promise.
    unsafe { std::env::set_var("LARP_DATA_DIR", ours) };
    Ok(())
}

/// Copies `theirs` when `ours` is not there; under its name only once it is whole.
fn first_saves(theirs: &Path, ours: &Path) -> io::Result<()> {
    if ours.exists() || !theirs.is_dir() {
        return Ok(());
    }
    let part = beside(ours, "part");
    if part.exists() {
        fs::remove_dir_all(&part)?;
    }
    fs::create_dir_all(&part)?;
    for file in files(theirs) {
        // (The native renderer's copies of older saves stay with the launcher's.)
        if !file.components().any(|c| c.as_os_str() == "saves-before-native") {
            place(&theirs.join(&file), &part.join(&file))?;
        }
    }
    fs::rename(&part, ours)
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

/// The whole command line of a start from the title's folder, without a launcher: the copy, with no arguments. Sets the switches of the launcher's last start that the environment does not.
///
/// # Safety
/// No other thread reads or writes the environment.
pub unsafe fn alone() -> Option<Vec<OsString>> {
    if std::env::args_os().len() > 1 {
        return None;
    }
    let (me, game) = (std::env::current_exe().ok()?, own_game()?);
    let title = game.join(TITLE);
    let began = last(me.parent()?);
    for (name, value) in &began.switches {
        if std::env::var_os(name).is_none() {
            // SAFETY: the caller's promise; a name from a file line without `=` or NUL.
            unsafe { std::env::set_var(name, value) };
        }
    }
    Some(command_line(me.into(), title.into(), began.arguments))
}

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
        assert!(!mods.join(BUILT_IN).exists());
        at.put("Mods/larp_exit_game.dll", "exit");
        at.put(&format!("Mods/{BROUGHT}"), "larp_exit_game.dll\r\nother.dll\r\n");
        assert_eq!(bring(&mods, &from()).unwrap(), 0);
        assert!(!mods.join(BUILT_IN).exists() && mods.join("other.dll").exists());
        assert_eq!(at.read("theirs/larp_exit_game.dll").as_deref(), Some("exit"));
    }

    #[test]
    fn the_first_saves_are_a_copy_and_later_ones_are_left_alone() {
        let at = Folder::new("saves");
        let (theirs, ours) = (at.0.join("larp/data"), at.0.join("gta6/data"));
        first_saves(&theirs, &ours).unwrap();
        assert!(!ours.exists());
        at.put("larp/data/title/saves/one", "1");
        at.put("larp/data/title/saves-before-native/9/one", "0");
        first_saves(&theirs, &ours).unwrap();
        assert_eq!(files(&ours), [Path::new("title").join("saves").join("one")]);
        at.put("larp/data/title/saves/one", "2");
        first_saves(&theirs, &ours).unwrap();
        assert_eq!(at.read("gta6/data/title/saves/one").as_deref(), Some("1"));
        assert_eq!(at.read("larp/data/title/saves/one").as_deref(), Some("2"));
    }

    #[test]
    fn the_copy_follows_the_build_and_keeps_what_is_the_players() {
        let at = Folder::new("copy");
        for (name, text) in [
            ("GTA6.exe", "one"), (STARTER, "starter"), ("GTA6.pdb", "x"), ("native/a.exe", "a"), ("native/last.log", "x"),
            ("mfg/ui.ini", "default"), ("bindings.ini", "keys"), ("deps/x.dll", "x"),
        ] {
            at.put(&format!("own/{name}"), text);
        }
        at.put(&format!("game/{TITLE}"), "title");
        let (own, game, bin) = (at.0.join("own"), at.0.join("game"), at.0.join("gta6/programa"));
        let began = Began::default();
        assert_eq!(publish(&own, &game, &bin, &began).unwrap(), 5);
        assert_eq!(at.read("game/GTA6.exe").as_deref(), Some("starter"));
        assert_eq!(at.read("gta6/programa/GTA6.exe").as_deref(), Some("one"));
        assert!(!bin.join("deps").exists() && !bin.join("GTA6.pdb").exists() && !bin.join("native/last.log").exists());
        assert_eq!(publish(&own, &game, &bin, &began).unwrap(), 0);
        at.put("gta6/programa/bindings.ini", "mine");
        at.put("gta6/programa/mfg/ui.ini", "mine");
        at.put("own/GTA6.exe", "second");
        fs::remove_file(own.join("native/a.exe")).unwrap();
        assert_eq!(publish(&own, &game, &bin, &began).unwrap(), 1);
        assert_eq!(at.read("gta6/programa/GTA6.exe").as_deref(), Some("second"));
        assert_eq!(at.read("gta6/programa/bindings.ini").as_deref(), Some("mine"));
        assert_eq!(at.read("gta6/programa/mfg/ui.ini").as_deref(), Some("mine"));
        assert!(!bin.join("native/a.exe").exists());
    }

    #[test]
    fn the_old_copy_leaves_the_titles_folder_with_nothing_of_the_players_lost() {
        let at = Folder::new("retire");
        let (old, home) = (at.0.join("game/bin"), at.0.join("gta6/programa"));
        retire(&old, &home).unwrap();
        for name in ["GTA6.exe", "native/a.exe", "mfg/ui.ini", "bindings.ini", "GTA6.log", "native/ultima-abertura.log", START] {
            at.put(&format!("game/bin/{name}"), name);
        }
        // Without our list it is no folder of ours.
        retire(&old, &home).unwrap();
        assert!(old.join("GTA6.exe").exists());
        at.put(&format!("game/bin/{FILES}"), "GTA6.exe\r\nmfg/ui.ini\r\nnative/a.exe\r\n../title\r\n");
        at.put("game/title", "title");
        at.put("game/bin/notes/mine.txt", "mine");
        retire(&old, &home).unwrap();
        assert_eq!(files(&old), [Path::new("notes").join("mine.txt")]);
        assert_eq!(at.read("game/title").as_deref(), Some("title"));
        assert_eq!(at.read("gta6/programa/bindings.ini").as_deref(), Some("bindings.ini"));
        assert_eq!(at.read("gta6/programa/mfg/ui.ini").as_deref(), Some("mfg/ui.ini"));
        fs::remove_file(old.join("notes/mine.txt")).unwrap();
        at.put(&format!("game/bin/{FILES}"), "GTA6.exe\r\n");
        retire(&old, &home).unwrap();
        assert!(!old.exists());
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
            saves: Some("/saves of mine".into()),
            from: Some(own.into()),
            game: Some("/the game".into()),
        };
        let again = Began::parse(&began.text(own, Path::new("/game/bin"), Path::new("/the game")));
        assert_eq!((&again.arguments, &again.saves, &again.from, &again.game), (&began.arguments, &began.saves, &began.from, &began.game));
        let values: Vec<_> = again.switches.iter().map(|(_, v)| v.as_str()).collect();
        assert_eq!(values, ["/game/bin/fsr", "1920x1080", "/build/release-2"]);
        let line = command_line("me".into(), "title".into(), again.arguments);
        assert_eq!(line, ["me", "run", "title", "--console", "series-s", "--execute", "--", "-skipToIIS"]);
        let line = command_line("me".into(), "title".into(), Vec::new());
        assert_eq!(line, ["me", "run", "title", "--console", "series-x", "--execute"]);
    }
}
