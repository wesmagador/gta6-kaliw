// Kaliw, 2026-12-29: GPL-3.0-or-later.
//! What this program has in the title's own folder: the mods (`Mods`), and a whole copy of itself (`bin`) with a small
//! starter beside the title, so that the game starts without a launcher too.
//!
//! Launchers put mods where they always did (`mods` beside the program, and the folder of a VODKA installed for the
//! player). A file that is new there is copied into `Mods` once; what is there already is never written over, and what
//! the player deletes from `Mods` does not come back. `LARP_VODKA_MODS=0` leaves the second folder alone.
//! `LARP_GAME_COPY=0`: no copy of the program.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;

pub const TITLE: &str = "game_scarlett_master.exe";
const MODS: &str = "Mods";
/// Not beside the title: its folder has C++ libraries of the console under the names of Windows' own, and a `data`.
const BIN: &str = "bin";
/// VISE, whole, inside `Mods`.
const VISE: &str = "VISE";
const PROGRAM: &str = "GTA6.exe";
/// Built by `build.rs` from `starter.rs`; it is `GTA6.exe` beside the title.
const STARTER: &str = "native/GTA6-starter.exe";
/// What was brought into `Mods`, one a line.
const BROUGHT: &str = "gta6-mods-copiados.txt";
/// The files of ours in `bin`, one a line: those a newer build no longer has are deleted.
const FILES: &str = "gta6-arquivos.txt";
/// How the launcher last started the title: its arguments and switches.
const START: &str = "gta6-inicio.txt";

const FOLDERS: [&str; 13] = [
    "D3D12", "dlss", "dlss-int8", "dlss-nr-compat", "fsr", "mfg", "native", "scripts", "shader-replace", "streamline",
    "ultrawide", "vimp", "xess",
];
const LOOSE: [&str; 5] = ["SDL3.dll", "nvngx_dlss.dll", "nvngx_dlssd.dll", "sdl3-license.txt", "shader-replace.sha256"];
/// The player's own: copied when it is not there yet.
const PLAYERS: [&str; 3] = ["bindings.ini", "gta6.env", "kaliw.env"];

static MODS_DIR: OnceLock<PathBuf> = OnceLock::new();

/// The mods folder of this run, once [`enter`] was called.
pub fn mods() -> Option<&'static Path> {
    MODS_DIR.get().map(PathBuf::as_path)
}

/// VISE's folder inside it.
pub fn vise() -> Option<PathBuf> {
    mods().map(|dir| dir.join(VISE))
}

/// Before the mods load, for the title at `exe`: takes in new mods, and renews the copy in its folder.
pub fn enter(exe: &Path, began: &Began) {
    let Some(game) = std::path::absolute(exe).ok().and_then(|exe| exe.parent().map(Path::to_path_buf)) else { return };
    if !game.join(TITLE).is_file() {
        return;
    }
    let Some(own) = std::env::current_exe().ok().and_then(|exe| exe.parent().map(Path::to_path_buf)) else { return };
    let mods = existing(&game, MODS);
    let _ = MODS_DIR.set(mods.clone());
    let off = |name: &str| std::env::var(name).is_ok_and(|v| v.trim() == "0");
    let vodka = std::env::var_os("LOCALAPPDATA")
        .filter(|v| !v.is_empty() && !off("LARP_VODKA_MODS"))
        .map(|dir| PathBuf::from(dir).join("vodka"));
    match bring(&mods, &sources(&own, vodka.as_deref())) {
        Ok(0) => {}
        Ok(n) => tracing::info!(files = n, folder = %mods.display(), "mods copied into the game's folder"),
        Err(error) => tracing::warn!(%error, folder = %mods.display(), "not every mod was copied into the game's folder"),
    }
    let server = std::env::var("VIMP_SERVER").is_ok_and(|v| !v.is_empty());
    // (An installed VI:MP stands in for ours, which is downloaded with the build.)
    let bundle = std::iter::once(own.join("vimp"))
        .chain(std::env::var_os("LOCALAPPDATA").map(|dir| PathBuf::from(dir).join("AmericasLauncher").join("VI-MP")))
        .find(|dir| dir.join("vimp.asi").is_file());
    if let Some(Err(error)) = bundle.map(|bundle| vimp_client(&bundle, &mods, server)) {
        tracing::warn!(%error, "VI:MP's client is not in the mods folder");
    }
    // (On a server the saves and switches are VI:MP's for that game, and a title that starts itself anew has its own arguments.)
    if server || std::env::var_os("LARP_RELAUNCHED_FROM").is_some() || off("LARP_GAME_COPY") || same_folder(&own, &game.join(BIN)) || !own.join(STARTER).is_file() {
        return;
    }
    match publish(&own, &game, began) {
        Ok(0) => {}
        Ok(n) => tracing::info!(files = n, folder = %game.display(), "copy of the program in the game's folder renewed"),
        Err(error) => tracing::warn!(%error, folder = %game.display(), "no copy of the program in the game's folder"),
    }
}

/// The mods and our copy in the title's folder, which are no files of the title.
pub fn is_ours(name: &std::ffi::OsStr) -> bool {
    name.eq_ignore_ascii_case(MODS) || name.eq_ignore_ascii_case(BIN)
}

fn same_folder(a: &Path, b: &Path) -> bool {
    matches!((a.canonicalize(), b.canonicalize()), (Ok(a), Ok(b)) if a == b)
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

fn sources(own: &Path, vodka: Option<&Path>) -> Vec<Source> {
    let mut all = vec![Source { from: own.join("mods"), to: "", only: None }];
    if let Some(vodka) = vodka {
        all.push(Source { from: vodka.join("mods"), to: "", only: None });
    }
    for base in [Some(own), vodka].into_iter().flatten() {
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

/// Notes and leftovers of a run or a compiler, which no mod needs.
fn leftover(name: &str) -> bool {
    name == "lock" || [".log", ".pdb", ".lib", ".exp", ".part"].iter().any(|end| name.ends_with(end))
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

/// Puts what VI:MP's client lacks into `mods`: its settings always, for the Online page, and its files for a game on a
/// server. A client that is there stays, whichever version it is; one switched off is switched on.
fn vimp_client(bundle: &Path, mods: &Path, server: bool) -> io::Result<()> {
    if !bundle.join("vimp.asi").is_file() {
        return Ok(());
    }
    let ini = mods.join("vimp.ini");
    if !ini.exists() && bundle.join("vimp.ini.example").is_file() {
        place(&bundle.join("vimp.ini.example"), &ini)?;
    }
    if server {
        for name in ["ViceHook.dll", "vimp_stream.dll", "vimp.asi"] {
            let to = mods.join(name);
            if to.exists() {
                continue;
            }
            match [".disabled", ".off"].map(|end| mods.join(format!("{name}{end}"))).into_iter().find(|off| off.is_file()) {
                Some(off) => fs::rename(off, &to)?,
                None => place(&bundle.join(name), &to)?,
            }
        }
    }
    Ok(())
}

/// Whether `to` is `from` already, by size and time (which some drives keep to two seconds).
fn unchanged(from: &Path, to: &Path) -> bool {
    let (Ok(a), Ok(b)) = (fs::metadata(from), fs::metadata(to)) else { return false };
    let (Ok(x), Ok(y)) = (a.modified(), b.modified()) else { return false };
    a.len() == b.len() && x.duration_since(y).unwrap_or_else(|e| e.duration()) <= Duration::from_secs(2)
}

/// Brings the copy in `game` up to this program's folder. `GTA6.exe` beside the title comes last: it is there only
/// with everything it starts.
fn publish(own: &Path, game: &Path, began: &Began) -> io::Result<usize> {
    let bin = game.join(BIN);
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
    let start = began.text(own, &bin);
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
}

/// These name a place or a run and not what the player chose.
const NOT_KEPT: [&str; 4] = ["LARP_GAME_DIR", "LARP_MODS_DIR", "LARP_GAME_COPY", "LARP_BUILD_ID"];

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
        Self { arguments, switches }
    }

    /// As a file for the copy in `bin`; places inside this program's folder are the copy's there.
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
        arguments.chain(self.switches.iter().map(|(name, value)| format!("{name}={}\r\n", moved(value)))).collect()
    }

    fn parse(text: &str) -> Self {
        let mut began = Self::default();
        for line in text.lines() {
            if let Some(argument) = line.strip_prefix("argumento ") {
                began.arguments.push(argument.to_owned());
            } else if let Some((name, value)) = line.split_once('=').filter(|(name, _)| name.starts_with("LARP_")) {
                began.switches.push((name.to_owned(), value.to_owned()));
            }
        }
        began
    }
}

/// The whole command line of a start from the title's folder, without a launcher: this program in `bin` and with no
/// arguments. Sets the switches of the launcher's last start that the environment does not.
///
/// # Safety
/// No other thread reads or writes the environment.
pub unsafe fn alone() -> Option<Vec<OsString>> {
    let me = std::env::current_exe().ok()?;
    if std::env::args_os().len() > 1 {
        return None;
    }
    let bin = me.parent()?;
    let title = bin.parent()?.join(TITLE);
    if !title.is_file() {
        return None;
    }
    let began = Began::parse(&fs::read_to_string(bin.join(START)).unwrap_or_default());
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
        assert_eq!(bring(&mods, &sources(&own, Some(&vodka))).unwrap(), 6);
        assert_eq!(at.read("game/Mods/a.dll").as_deref(), Some("own"));
        assert_eq!(at.read("game/Mods/c.dll").as_deref(), Some("mine"));
        assert_eq!(at.read("game/Mods/VISE/plugins/.disabled/menu.asi").as_deref(), Some("menu"));
        assert!(at.read("game/Mods/VISE/vise_core.dll").is_some() && at.read("game/Mods/VISE/vodka.exe").is_none());
        assert!(at.read("game/Mods/b.log").is_none() && at.read("game/Mods/a.dll.lib").is_none());
        // Deleted, switched on and new.
        fs::remove_file(mods.join("a.dll")).unwrap();
        fs::rename(mods.join("b.dll.disabled"), mods.join("b.dll")).unwrap();
        at.put("vodka/mods/d.dll", "d");
        assert_eq!(bring(&mods, &sources(&own, Some(&vodka))).unwrap(), 1);
        assert!(at.read("game/Mods/a.dll").is_none() && at.read("game/Mods/b.dll.disabled").is_none());
        assert_eq!(at.read("game/Mods/d.dll").as_deref(), Some("d"));
    }

    #[test]
    fn the_client_is_added_for_a_server_and_one_there_stays() {
        let at = Folder::new("client");
        let (bundle, mods) = (at.0.join("vimp"), at.0.join("Mods"));
        vimp_client(&bundle, &mods, true).unwrap();
        assert!(!mods.exists());
        for name in ["ViceHook.dll", "vimp_stream.dll", "vimp.asi", "vimp.ini.example"] {
            at.put(&format!("vimp/{name}"), "official");
        }
        vimp_client(&bundle, &mods, false).unwrap();
        assert_eq!(files(&mods), [PathBuf::from("vimp.ini")]);
        at.put("Mods/vimp.asi.disabled", "mine");
        vimp_client(&bundle, &mods, true).unwrap();
        assert_eq!(at.read("Mods/vimp.asi").as_deref(), Some("mine"));
        assert_eq!(at.read("Mods/ViceHook.dll").as_deref(), Some("official"));
        assert_eq!(files(&mods).len(), 4);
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
        let (own, game) = (at.0.join("own"), at.0.join("game"));
        let began = Began::default();
        assert_eq!(publish(&own, &game, &began).unwrap(), 5);
        assert_eq!(at.read("game/GTA6.exe").as_deref(), Some("starter"));
        assert_eq!(at.read("game/bin/GTA6.exe").as_deref(), Some("one"));
        assert!(!game.join("bin/deps").exists() && !game.join("bin/GTA6.pdb").exists() && !game.join("bin/native/last.log").exists());
        assert_eq!(publish(&own, &game, &began).unwrap(), 0);
        at.put("game/bin/bindings.ini", "mine");
        at.put("game/bin/mfg/ui.ini", "mine");
        at.put("own/GTA6.exe", "second");
        fs::remove_file(own.join("native/a.exe")).unwrap();
        assert_eq!(publish(&own, &game, &began).unwrap(), 1);
        assert_eq!(at.read("game/bin/GTA6.exe").as_deref(), Some("second"));
        assert_eq!(at.read("game/bin/bindings.ini").as_deref(), Some("mine"));
        assert_eq!(at.read("game/bin/mfg/ui.ini").as_deref(), Some("mine"));
        assert!(!game.join("bin/native/a.exe").exists());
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
        };
        let again = Began::parse(&began.text(own, Path::new("/game/bin")));
        assert_eq!(again.arguments, began.arguments);
        let values: Vec<_> = again.switches.iter().map(|(_, v)| v.as_str()).collect();
        assert_eq!(values, ["/game/bin/fsr", "1920x1080", "/build/release-2"]);
        let line = command_line("me".into(), "title".into(), again.arguments);
        assert_eq!(line, ["me", "run", "title", "--console", "series-s", "--execute", "--", "-skipToIIS"]);
        let line = command_line("me".into(), "title".into(), Vec::new());
        assert_eq!(line, ["me", "run", "title", "--console", "series-x", "--execute"]);
    }
}
