// SPDX-License-Identifier: GPL-3.0-or-later
// VODKA Continued, 2026-12-26. Learned pipeline warmup inspired by Nyutt, Hustler PR 2 (GPL-3.0-or-later).
// https://git.gtahub.st/skodar/CoinTosser/pulls/2 at 5bf114b3874421cdaf37449dabb40c0758f8686b
//! Opt-in Windows launcher. It never starts the default renderer or writes into the installation.
use std::env;
use std::ffi::OsStr;
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::time::{SystemTime, UNIX_EPOCH};

#[cfg(windows)]
mod family;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const PROGRAM: &str = "game_scarlett_master.exe";
const USAGE: &str = "gta6-native plan|prepare|play <game folder> [--nvidia] [--resolution auto|<width>x<height>] [--fetch] [--allow-nvidia-profile] [--warmup-learned]\nVODKA's launcher adds --hosted: its variables stay, and Direct3D and NVIDIA files come from its installation.\nOnly prepare --fetch may download Microsoft Direct3D and optional NVIDIA components.";
const TOOLS: [&str; 4] = [
    "hustler.exe",
    "hustler_game.dll",
    "shadermaker.exe",
    "packtool.exe",
];

#[derive(Debug, PartialEq, Eq)]
enum Action {
    Plan,
    Prepare,
    Play,
}

struct Session {
    action: Action,
    bin: PathBuf,
    game: PathBuf,
    root: PathBuf,
    resolution: String,
    nvidia: bool,
    fetch: bool,
    profile: bool,
    warmup: bool,
    /// Started by VODKA's launcher, with the player's settings in its variables.
    hosted: bool,
}

/// The launcher reads these two: until the second one it shows the preparation, not a running game (`native.rs` there).
const PREPARING: &str = "Preparing now.";
const STARTING: &str = "Starting the game.";

/// What the runtime keeps in case the card stops. The full record costs speed, so it is only for a player or a launcher that asks for it (after
/// a run that ended that way). Otherwise it is the address the card could not read, which costs next to nothing.
fn card_record(hosted: bool, asked: Option<&str>) -> &str {
    match asked.map(str::trim) {
        Some(asked) if hosted && !["", "0", "off"].contains(&asked) => asked,
        _ => "faults",
    }
}

fn child(exe: &Path, cwd: &Path, hosted: bool) -> Command {
    let mut cmd = Command::new(exe);
    cmd.current_dir(cwd);
    for (key, _) in env::vars_os() {
        if isolated(&key) && !(hosted && is_launchers(&key)) {
            cmd.env_remove(key);
        }
    }
    cmd
}

/// Without a console window of its own: Kaliw's program has none its children could share.
fn quiet(_cmd: &mut Command) {
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(_cmd, windows_sys::Win32::System::Threading::CREATE_NO_WINDOW);
}

/// How many shaders are made at a time while the player waits, of so many processors: three quarters of them.
fn threads(processors: usize) -> usize {
    (processors * 3).div_ceil(4).clamp(1, 256)
}

/// "auto", or a size: the game says what it makes of one it does not have.
fn is_size(text: &str) -> bool {
    let number = |n: &str, least: u32, most: u32| n.parse().is_ok_and(|n: u32| (least..=most).contains(&n));
    text == "auto" || text.split_once('x').is_some_and(|(w, h)| number(w, 640, 7680) && number(h, 360, 4320))
}

/// Kaliw names the folders of its mods here. They are loaded then, in the game and not in the check of what was prepared.
/// (VODKA's launcher does not, and the game runs without any there.)
const MODS: &str = "KALIW_MODS_DIRS";

/// Kaliw says here whether the player goes past the opening videos: `0` plays them. Without a word they are left out, as upstream does.
const INTRO: &str = "KALIW_SKIP_INTRO";

fn skips_intro(hosted: bool, told: Option<&str>) -> bool {
    !hosted || told != Some("0")
}

fn with_mods(hosted: bool, check: bool, folders: Option<&OsStr>) -> bool {
    hosted && !check && folders.is_some_and(|f| !f.is_empty())
}

/// Switches of the renderer a player may set in `kaliw.env`: its clock, and what is to try out or to leave out.
const TOLD: [&str; 8] = ["LARP_PC_RENDER_TIMES", "LARP_PC_RENDER_TIMES_NAMED", "LARP_PC_IDLE_TARGETS", "LARP_PC_PIPELINES_KIN", "LARP_PC_WIDE_READS", "LARP_PC_JOB_LOOK", "LARP_PC_BUSY", "LARP_PC_CARD_FIRST"];

/// What the player chose in VODKA's launcher. (Not what steers a renderer: those are other switches here.)
fn is_launchers(key: &OsStr) -> bool {
    let key = key.to_string_lossy().to_ascii_uppercase();
    TOLD.contains(&key.as_str()) || key.starts_with("LARP_") && !["LARP_PC_", "LARP_D3D12_", "LARP_CACHE_DIR", "LARP_GAME_DIR", "LARP_MODS_DIR"].iter().any(|p| key.starts_with(p))
}

fn isolated(key: &OsStr) -> bool {
    let key = key.to_string_lossy().to_ascii_uppercase();
    ["LARP_", "HUSTLER_", "VODKA_NATIVE_", "GTA6_NATIVE_"]
        .iter()
        .any(|prefix| key.starts_with(prefix))
}

// Keep the original launcher, offline environment and job alive across recovery.
const STORY_EXIT: i32 = 0x4b535452;

fn story_requested(hosted: bool, code: Option<i32>) -> bool {
    hosted && code == Some(STORY_EXIT)
}

fn play_session(game: &mut Command, hosted: bool) -> Result<()> {
    if hosted {
        game.env("KALIW_STORY_EXIT", STORY_EXIT.to_string());
    }
    loop {
        let status = game.status().map_err(|err| format!("Cannot start {:?}: {err}", game.get_program()))?;
        if !story_requested(hosted, status.code()) {
            return if status.success() { Ok(()) } else { Err(format!("{:?} exited with {status}", game.get_program()).into()) };
        }
        println!("Online: returning to the story in the same launcher.");
        for (name, _) in env::vars_os() {
            if name.to_string_lossy().to_ascii_uppercase().starts_with("VIMP_") {
                game.env_remove(name);
            }
        }
    }
}

#[test]
fn only_explicit_hosted_story_requests_restart() {
    assert!(story_requested(true, Some(STORY_EXIT)));
    assert!(!story_requested(false, Some(STORY_EXIT)));
    for code in [None, Some(0), Some(1), Some(-1)] {
        assert!(!story_requested(true, code));
    }
}

fn run(cmd: &mut Command) -> Result<()> {
    let status = cmd
        .status()
        .map_err(|err| format!("Cannot start {:?}: {err}", cmd.get_program()))?;
    if !status.success() {
        return Err(format!("{:?} exited with {status}", cmd.get_program()).into());
    }
    Ok(())
}

fn digest(paths: &[PathBuf], extra: &[u8]) -> Result<String> {
    let mut sum = blake3::Hasher::new();
    sum.update(extra);
    for path in paths {
        let mut file = File::open(path).map_err(|err| format!("{}: {err}", path.display()))?;
        let size = file.metadata()?.len();
        if size == 0 {
            return Err(format!("{} is empty", path.display()).into());
        }
        sum.update(&size.to_le_bytes());
        if io::copy(&mut file, &mut sum)? != size {
            return Err("File changed during validation".into());
        }
    }
    Ok(sum.finalize().to_hex().to_string())
}

fn lock(root: &Path) -> Result<File> {
    let file = File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(root.join("session.lock"))?;
    file.try_lock()
        .map_err(|e| format!("Another native session may be running ({e})"))?;
    Ok(file)
}

/// Kaliw, 2026-12-29: what the game's PC program is called, which is what Windows shows the player.
const NAME: &str = "GTA6.exe";
/// ... and what it was called before. Its generation still has a pack worth taking over ([`inherit`]).
const BEFORE: &str = "larp.exe";

fn output_hash(dir: &Path) -> Result<String> {
    let program = if dir.join(NAME).is_file() { NAME } else { BEFORE };
    digest(
        &[program, "hustler_game.dll", "render.pack"].map(|f| dir.join(f)),
        b"vodka-native-v1",
    )
}

// Each preparation writes a new generation. This file is the only publication point.
fn publish(root: &Path, id: &str, key: &str, output: &str) -> Result<()> {
    let path = root.join("current.new");
    fs::write(&path, format!("{id}\n{key}\n{output}\n"))?;
    File::options().write(true).open(&path)?.sync_all()?;
    fs::rename(path, root.join("current"))?;
    Ok(())
}

fn selected(root: &Path, key: &str) -> Result<PathBuf> {
    let note = fs::read_to_string(root.join("current")).map_err(|_| "Run native prepare first")?;
    let mut lines = note.lines();
    let id = lines.next().ok_or("Missing generation")?;
    if id.len() != 32 || !id.bytes().all(|b| b.is_ascii_hexdigit()) || lines.next() != Some(key) {
        return Err("Native inputs or settings changed. Run prepare again.".into());
    }
    let dir = root.join(id);
    if lines.next() != Some(output_hash(&dir)?.as_str()) || lines.next().is_some() {
        return Err("Native files are incomplete or damaged. Run prepare again.".into());
    }
    Ok(dir)
}

/// `canonicalize` answers in the verbatim form (`\\?\C:\...`), where Windows no longer tidies a path up. With such a game folder the title does not
/// find data\ttdb\graphics\ttdb_graphics.ttpf and stops itself after its first seconds (0x80000003 at +0x3e42541). With the usual form it goes on.
fn plain(path: PathBuf) -> PathBuf {
    let usual = path.to_str().and_then(|p| p.strip_prefix(r"\\?\")).filter(|p| {
        let p = p.as_bytes();
        p.len() > 2 && p[0].is_ascii_alphabetic() && p[1..3] == *br":\"
    });
    usual.map(PathBuf::from).unwrap_or(path)
}

/// The generation the last preparation published, whatever it was made from.
fn last(root: &Path) -> Option<String> {
    let note = fs::read_to_string(root.join("current")).ok()?;
    let id = note.lines().next()?;
    (id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit())).then(|| id.to_owned())
}

/// Kaliw, 2026-12-29. Lays the pack of the last generation, with the note that says what it was made of, into the new one's folder.
///
/// `shadermaker make` compares that note with the game's programs, the card and the translator, and makes only what is new. Without it every new
/// version of Kaliw translated the same 26,000 programs again, ten minutes on fourteen threads. A pack that is not as it was published is left.
fn inherit(root: &Path, new: &Path) -> bool {
    let Some(old) = last(root).map(|last| root.join(last)) else { return false };
    let whole = || {
        let published = fs::read_to_string(root.join("current")).ok()?;
        (published.lines().nth(2)? == output_hash(&old).ok()?).then_some(())
    };
    let (pack, note) = ("render.pack", "render.pack.txt");
    if !old.join(note).is_file() || whole().is_none() {
        return false;
    }
    // (A second name for the same bytes: `make` puts a new pack in its place and writes into none.)
    let laid = fs::hard_link(old.join(pack), new.join(pack)).or_else(|_| fs::copy(old.join(pack), new.join(pack)).map(|_| ()));
    if laid.and_then(|()| fs::copy(old.join(note), new.join(note))).is_err() {
        // (All of it or nothing.)
        let _ = fs::remove_file(new.join(pack));
        let _ = fs::remove_file(new.join(note));
        return false;
    }
    true
}

/// Kaliw, 2026-12-28. Puts a finished generation where the last one was, and says under which name it is there.
///
/// Windows and the graphics driver keep what they have compiled for the program's path. With a new folder for each new version of Kaliw, all of the
/// game's pipelines were compiled anew each time, twenty minutes on fourteen threads. In the same place only those that changed are.
///
/// When the last one cannot be moved away (somebody has a file of it open), the new one stays where it is, which only costs that time.
fn settle(root: &Path, last: Option<String>, id: String) -> String {
    let Some(last) = last.filter(|last| *last != id) else { return id };
    let (old, new, aside) = (root.join(&last), root.join(&id), root.join(format!("{last}.old")));
    if !old.is_dir() {
        // (It was deleted: its name is as good as ever.)
        return if fs::rename(&new, &old).is_ok() { last } else { id };
    }
    // (What a stop in the middle of this left.)
    let _ = fs::remove_dir_all(&aside);
    // What is the player's own beside the program: the keys, and the choices in the MFG Unlocker's menu.
    for file in ["bindings.ini", "RTX40MFG-UI.ini", "RTX40MFG-UI-layout.ini"] {
        if old.join(file).is_file() && !new.join(file).exists() {
            let _ = fs::copy(old.join(file), new.join(file));
        }
    }
    if fs::rename(&old, &aside).is_err() {
        return id;
    }
    if fs::rename(&new, &old).is_err() {
        let _ = fs::rename(&aside, &old);
        return id;
    }
    let _ = fs::remove_dir_all(&aside);
    last
}

impl Session {
    fn parse(args: &[String], bin: PathBuf, root: PathBuf) -> Result<Self> {
        let [action, game, options @ ..] = args else {
            return Err(USAGE.into());
        };
        let action = match action.as_str() {
            "plan" => Action::Plan,
            "prepare" => Action::Prepare,
            "play" => Action::Play,
            _ => return Err(USAGE.into()),
        };
        let mut resolution = None;
        let mut profile = false;
        let mut warmup = false;
        let (mut nvidia, mut fetch, mut hosted) = (false, false, false);
        let mut args = options.iter().map(String::as_str);
        while let Some(arg) = args.next() {
            match arg {
                "--fetch" if !fetch && action == Action::Prepare => fetch = true,
                "--warmup-learned" if !warmup && action != Action::Prepare => warmup = true,
                "--nvidia" if !nvidia => nvidia = true,
                "--hosted" if !hosted => hosted = true,
                "--allow-nvidia-profile" if !profile && action != Action::Prepare => profile = true,
                "--resolution" if resolution.is_none() => match args.next() {
                    Some(value) if is_size(value) => resolution = Some(value),
                    _ => return Err(USAGE.into()),
                },
                _ => return Err(USAGE.into()),
            }
        }
        if (profile && !nvidia) || (hosted && fetch) || game.is_empty() || !root.is_absolute() || !bin.is_absolute() {
            return Err(USAGE.into());
        }
        let game = plain(fs::canonicalize(game)?);
        Ok(Self {
            action,
            bin,
            root,
            game,
            resolution: resolution.unwrap_or("auto").into(),
            nvidia,
            profile,
            warmup,
            fetch,
            hosted,
        })
    }

    fn packages(&self) -> &'static [&'static str] {
        if self.nvidia {
            &["direct3d", "nvidia"]
        } else {
            &["direct3d"]
        }
    }

    fn tool(&self, name: &str) -> Command {
        let mut cmd = child(&self.bin.join(name), &self.root, false);
        if self.hosted {
            quiet(&mut cmd);
            cmd.env("VODKA_NATIVE_PROGRESS", "1");
        }
        cmd
    }

    /// Where the files of Microsoft's and NVIDIA's are: VODKA's own installation has them in the same folders.
    fn sdk(&self) -> PathBuf {
        match self.bin.parent() {
            Some(installation) if self.hosted => installation.to_path_buf(),
            _ => self.root.join("sdk"),
        }
    }

    fn has(&self, folder: &Path, package: &str) -> bool {
        self.tool("shadermaker.exe").arg("has").arg(folder).arg(package).status().is_ok_and(|s| s.success())
    }

    fn runtime(&self, dir: &Path, check: bool) -> Command {
        let mut cmd = child(&dir.join(NAME), &self.root, self.hosted);
        if self.hosted {
            quiet(&mut cmd);
        }
        cmd.env("LARP_GAME_DIR", &self.game)
            .env("LARP_CACHE_DIR", self.root.join("cache"));
        if skips_intro(self.hosted, env::var(INTRO).ok().as_deref()) {
            cmd.arg("-skipToIIS");
        }
        // (With them, a `LARP_NO_MODS` of the player's own stays.)
        if !with_mods(self.hosted, check, env::var_os(MODS).as_deref()) {
            cmd.env("LARP_NO_MODS", "1");
        }
        // The launcher's choice where it made one.
        let ours = [
            ("LARP_DATA_DIR", self.root.join("data").into_os_string()),
            ("LARP_DSTORAGE_CACHE_GB", "15".into()),
            ("LARP_RESOLUTION", self.resolution.clone().into()),
        ];
        for (name, value) in ours {
            if !self.hosted || env::var_os(name).is_none_or(|v| v.is_empty()) {
                cmd.env(name, value);
            }
        }
        cmd.env("LARP_D3D12_DRED", card_record(self.hosted, env::var("LARP_D3D12_DRED").ok().as_deref()));
        if self.nvidia {
            cmd.env("LARP_PC_DLSS", "1").env("LARP_PC_STREAMLINE", "1");
        }
        // (AMD's, for every card: Kaliw has it beside its program. The player's own folder wins.)
        let fsr = self.sdk().join("fsr");
        if env::var_os("LARP_FSR_PATH").is_none_or(|p| p.is_empty() || !self.hosted) && fsr.is_dir() {
            cmd.env("LARP_FSR_PATH", fsr);
        }
        if self.warmup && !check {
            cmd.env("VODKA_NATIVE_WARMUP_LEARNED", "1");
        }
        if check {
            cmd.env("VODKA_NATIVE_VALIDATE", "1");
        } else if self.profile {
            cmd.env("VODKA_NATIVE_ALLOW_PROFILE", "1");
        }
        cmd
    }

    fn key(&self) -> Result<(String, String)> {
        let settings = self
            .tool("shadermaker.exe")
            .arg("settings")
            .arg(&self.game)
            .arg("render.pack")
            .output()?;
        if !settings.status.success() || settings.stdout.is_empty() {
            return Err(format!(
                "Cannot query graphics settings. {}",
                String::from_utf8_lossy(&settings.stderr)
            )
            .into());
        }
        let mut inputs = vec![self.game.join(PROGRAM), self.game.join("shaders.rpf")];
        inputs.extend(TOOLS.map(|name| self.bin.join(name)));
        // The adapter LUID identifies one device on this boot. Pass it to
        // every worker and game process, but key persistent files by settings.
        let text = std::str::from_utf8(&settings.stdout)?.trim();
        let (adapter, options) = text.split_once(' ').ok_or("Missing graphics adapter")?;
        if adapter.len() != 16
            || !adapter.bytes().all(|b| b.is_ascii_hexdigit())
            || options.is_empty()
        {
            return Err("Invalid graphics adapter or shader settings".into());
        }
        let mut extra = options.as_bytes().to_vec();
        extra.push(self.nvidia.into());
        Ok((digest(&inputs, &extra)?, adapter.to_owned()))
    }

    fn prepare(&self, key: &str, adapter: &str) -> Result<()> {
        let id = format!(
            "{:032x}",
            SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos()
        );
        let dir = self.root.join(&id);
        fs::create_dir(&dir)?;
        let sdk = self.sdk();
        run(self
            .tool("hustler.exe")
            .arg("pc-program")
            .arg(self.game.join(PROGRAM))
            .arg(dir.join(NAME))
            .arg("d137"))?;
        fs::copy(
            self.bin.join("hustler_game.dll"),
            dir.join("hustler_game.dll"),
        )?;
        for package in self.packages() {
            if self.fetch {
                run(self
                    .tool("shadermaker.exe")
                    .arg("fetch")
                    .arg(&sdk)
                    .arg(package))?;
            }
            run(self
                .tool("shadermaker.exe")
                .arg("stage")
                .arg(&sdk)
                .arg(&dir)
                .arg(package))
            .map_err(|e| format!("{e}. Install the pinned SDK files or use prepare --fetch."))?;
        }
        let pack = dir.join("render.pack");
        inherit(&self.root, &dir);
        let mut make = self.tool("shadermaker.exe");
        make.env("VODKA_NATIVE_ADAPTER", adapter).arg("make").arg(&self.game).arg(&pack);
        if self.hosted {
            // The player waits for it, so it may have more than the half it takes by itself. (It gives way to all else that runs.)
            make.arg("--threads").arg(threads(std::thread::available_parallelism().map_or(1, |n| n.get())).to_string());
        }
        run(make
            .arg("--cache")
            .arg(self.root.join("cache")))?;
        // created.bin includes speculative pipelines with no usable plain shader.
        // The native validator checks actual drawn.bin dependencies.
        run(self.tool("packtool.exe").arg("check").arg(&pack))?;
        run(self
            .runtime(&dir, true)
            .env("VODKA_NATIVE_ADAPTER", adapter))?;
        let (new_key, new_adapter) = self.key()?;
        if key != new_key || adapter != new_adapter {
            return Err("Inputs changed during preparation. Retry prepare.".into());
        }
        let output = output_hash(&dir)?;
        let id = settle(&self.root, last(&self.root), id);
        publish(&self.root, &id, key, &output)
    }

    fn execute(&mut self) -> Result<()> {
        for path in [self.game.join(PROGRAM), self.game.join("shaders.rpf")]
            .into_iter()
            .chain(TOOLS.map(|f| self.bin.join(f)))
        {
            if !path.is_file() {
                return Err(format!("Missing {}", path.display()).into());
            }
        }
        if self.action == Action::Plan {
            println!(
                "Game folder: {}\nIsolated files: {}\nPackages: {:?}\nPlay: {:?}",
                self.game.display(),
                self.root.display(),
                self.packages(),
                self.runtime(&self.root.join("<generation>"), false)
            );
            return Ok(());
        }
        fs::create_dir_all(&self.root)?;
        let _held = lock(&self.root)?;
        #[cfg(windows)]
        if self.hosted {
            family::begin()?;
        }
        if self.hosted && self.nvidia && !self.has(&self.sdk(), "nvidia") {
            println!("DLSS is off: the installation does not have the versions of DLSS and Streamline that this renderer was tested with.");
            self.nvidia = false;
        }
        let (key, adapter) = self.key()?;
        if self.action == Action::Prepare {
            return self.prepare(&key, &adapter);
        }
        let dir = match selected(&self.root, &key) {
            Err(why) if self.hosted => {
                println!("{why} {PREPARING}");
                self.prepare(&key, &adapter)?;
                selected(&self.root, &key)?
            }
            found => found?,
        };
        for package in self.packages() {
            run(self
                .tool("shadermaker.exe")
                .arg("has")
                .arg(&dir)
                .arg(package))
            .map_err(|_| format!("Missing or changed {package} runtime. Run prepare again."))?;
        }
        let mut game = self.runtime(&dir, false);
        game.env("VODKA_NATIVE_ADAPTER", adapter);
        // (The launcher reads along and keeps the log.)
        if self.hosted {
            println!("{STARTING}");
        } else {
            let log = File::create(self.root.join(format!("play-{}.log", std::process::id())))?;
            game.stdout(log.try_clone()?).stderr(log);
        }
        let played = play_session(&mut game, self.hosted);
        #[cfg(windows)]
        if let Some(family) = family::ours() {
            family.until_alone();
        }
        played
    }
}

fn start(args: &[String], bin: Option<PathBuf>) -> Result<()> {
    let bin = bin.ok_or("Missing executable directory")?;
    // VODKA's launcher keeps this beside its own shader cache, on the drive the player chose for that.
    // (`VODKA_NATIVE_ROOT` is the name it has upstream.)
    let root = match env::var_os("GTA6_NATIVE_ROOT").or_else(|| env::var_os("VODKA_NATIVE_ROOT")) {
        Some(root) if !root.is_empty() => PathBuf::from(root),
        _ => PathBuf::from(env::var_os("LOCALAPPDATA").ok_or("Missing LOCALAPPDATA")?)
            .join("VodkaContinued")
            .join("Native"),
    };
    let mut session = Session::parse(args, bin, root)?;
    session.execute()
}

fn main() -> ExitCode {
    let bin = env::current_exe().ok().and_then(|exe| Some(exe.parent()?.to_path_buf()));
    run_with(&env::args().skip(1).collect::<Vec<_>>(), bin)
}

/// Kaliw, 2026-12-29: `bin` has the programs. Kaliw's `GTA6.exe` has this file as a module and is this program itself (`apps/larp/src/native.rs`
/// of the workspace around this one).
pub fn run_with(args: &[String], bin: Option<PathBuf>) -> ExitCode {
    match start(args, bin) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!(
                "{e}\nNative launch stopped. Start the game with the default renderer."
            );
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests;
