//! The native PC renderer (`native/` in the repository, `native\` beside the
//! executable): another program that draws the title itself. It reads the same
//! settings file, saves and `LARP_*` variables. Every run of the title is
//! handed over to it.
//!
//! Its starter is this program again, `GTA6.exe native-start play <folder> --hosted`.
//! (It was a small program beside the others, and antivirus programs took it away.) It prepares what is missing (minutes, the first time) and then starts the title. What goes wrong
//! before that is said in a window, and nothing else draws instead. The integration
//! follows VODKA Continued's launcher (`process/native.rs`, GPL-3.0-or-later).

use std::io::{BufRead, BufReader, Read, Write};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Mutex, mpsc};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use larp_hle::settings::startup;

mod window;
pub use window::ask;

/// What the last start of it said, beside its programs. The launcher's log is
/// written anew by the next start, with the normal renderer too.
const LOG: &str = "ultima-abertura.log";
const LOG_MOST: usize = 8 << 20;

struct Log {
    file: std::fs::File,
    since: Instant,
    left: usize,
}

static KEPT: Mutex<Option<Log>> = Mutex::new(None);

// A recovery launch otherwise truncates the only record of the disconnect.
fn next_log(programs: &Path) -> std::io::Result<std::fs::File> {
    let path = programs.join(LOG);
    match std::fs::rename(&path, programs.join("abertura-anterior.log")) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    std::fs::File::create_new(path)
}

fn begin_log(programs: &Path) {
    let file = next_log(programs).map_err(|e| tracing::warn!(%e, "native: could not rotate the log")).ok();
    *KEPT.lock().unwrap_or_else(|e| e.into_inner()) = file.map(|file| Log { file, since: Instant::now(), left: LOG_MOST });
}

fn note(line: &str) {
    let mut kept = KEPT.lock().unwrap_or_else(|e| e.into_inner());
    let Some(log) = kept.as_mut() else { return };
    let text = format!("{:9.3} {line}\n", log.since.elapsed().as_secs_f64());
    let Some(left) = log.left.checked_sub(text.len()) else { return };
    log.left = left;
    let _ = log.file.write_all(text.as_bytes());
}

/// The folder of its programs, beside this one, and one of them.
const FOLDER: &str = "native";
const PROGRAM: &str = "hustler.exe";
/// The argument that makes this program the starter.
const STARTS: &str = "native-start";

#[allow(dead_code)]
#[path = "../../../native/apps/launcher/src/main.rs"]
mod starter;

/// Is this process the starter, it does its work; the caller then ends with this code. Call it before anything else.
pub fn started() -> Option<std::process::ExitCode> {
    let mut args = std::env::args_os().skip(1);
    if args.next()? != STARTS {
        return None;
    }
    let args: Vec<String> = args.map(|a| a.to_string_lossy().into_owned()).collect();
    Some(starter::run_with(&args, std::env::current_exe().ok().map(|exe| exe.with_file_name(FOLDER))))
}

/// What the starter says (`native/apps/launcher/src/main.rs`).
const PREPARING: &str = "Preparing now.";
const STARTING: &str = "Starting the game.";
const BUSY: &str = "Another native session may be running";

/// Lets a tester start it on a Radeon card, as in VODKA Continued.
const ANY_RADEON: &str = "LARP_NATIVE_RADEON";

/// Windows 10 2004. What it needs of Windows and the card is checked by its own
/// preparation, which names what is missing before the title opens.
const FIRST_WINDOWS: u32 = 19041;
/// Windows 11 24H2: the one upstream tests with.
const TESTED_WINDOWS: u32 = 26100;
const NVIDIA: u32 = 0x10de;
const AMD: u32 = 0x1002;

pub struct Run<'a> {
    pub exe: &'a Path,
    /// `LARP_CONSOLE`'s word.
    pub console: &'static str,
    pub stream_budget: Option<u64>,
    pub settings: &'a Path,
    /// Past the opening videos.
    pub skip_intro: bool,
}

/// Why this PC does not run it, in the player's words.
fn refused(build: u32, vendor: Option<u32>, any_radeon: bool) -> Option<&'static str> {
    if build < FIRST_WINDOWS {
        return Some("Ele precisa do Windows 10 2004 ou mais novo.");
    }
    (vendor == Some(AMD) && !any_radeon)
        .then_some("Ele ainda não é confiável em placas Radeon: a placa pode parar de responder logo após o início. Para tentar mesmo assim, ponha GTA6_NATIVE_RADEON=1 no gta6.env, junto do programa.")
}

fn windows_build() -> u32 {
    #[repr(C)]
    struct Version {
        size: u32,
        major: u32,
        minor: u32,
        build: u32,
        platform: u32,
        service_pack: [u16; 128],
    }
    #[link(name = "ntdll")]
    unsafe extern "system" {
        fn RtlGetVersion(version: *mut Version) -> i32;
    }
    let mut v = Version {
        size: size_of::<Version>() as u32,
        major: 0,
        minor: 0,
        build: 0,
        platform: 0,
        service_pack: [0; 128],
    };
    // SAFETY: our own OSVERSIONINFOW with its size set.
    unsafe { RtlGetVersion(&mut v) };
    v.build
}

/// The maker of the card Windows names first for games.
/// The vendor's number and the card's own.
fn card() -> Option<(u32, u32)> {
    use windows::Win32::Graphics::Dxgi::{
        CreateDXGIFactory1, DXGI_GPU_PREFERENCE_HIGH_PERFORMANCE, IDXGIAdapter1, IDXGIFactory6,
    };
    // SAFETY: plain DXGI queries; the interfaces are released on drop.
    unsafe {
        let factory: IDXGIFactory6 = CreateDXGIFactory1().ok()?;
        let adapter: IDXGIAdapter1 =
            factory.EnumAdapterByGpuPreference(0, DXGI_GPU_PREFERENCE_HIGH_PERFORMANCE).ok()?;
        let about = adapter.GetDesc1().ok()?;
        Some((about.VendorId, about.DeviceId))
    }
}

/// The chips of the RTX 40, AD102 to AD107.
fn rtx_40(card: Option<(u32, u32)>) -> bool {
    matches!(card, Some((NVIDIA, 0x2600..=0x28ff)))
}

/// How far the starter is, by one line of its output.
#[derive(Debug, PartialEq, Eq)]
enum Stage {
    Preparing,
    Progress(u32, u32),
    Started,
}

fn stage(line: &str) -> Option<Stage> {
    let line = line.trim();
    if line.ends_with(PREPARING) {
        return Some(Stage::Preparing);
    }
    if line == STARTING {
        return Some(Stage::Started);
    }
    let (done, total) = line.strip_prefix("PROGRESS ")?.split_once('/')?;
    Some(Stage::Progress(done.parse().ok()?, total.parse().ok()?))
}

/// How a run handed to the starter went.
#[derive(Debug, PartialEq, Eq)]
enum End {
    /// The title ran, and ended well or not.
    Played(bool),
    /// Another one runs already.
    Busy,
    /// The player closed the window of the preparation.
    Cancelled,
    /// It never came to the title; the last of what it said.
    Failed(String),
}

fn end(started: bool, success: bool, errors: &[String]) -> End {
    if started {
        return End::Played(success);
    }
    if errors.iter().any(|line| line.contains(BUSY)) {
        return End::Busy;
    }
    // Its last two lines say what stopped it and that the other renderer is the way out.
    let said: Vec<&str> = errors.iter().map(|l| l.trim()).filter(|l| !l.is_empty() && !l.starts_with("Native launch stopped")).collect();
    End::Failed(said[said.len().saturating_sub(3)..].join("\n"))
}

/// Everything in it ends with this process (the starter ends its own).
struct Job(OwnedHandle);

impl Job {
    fn new() -> std::io::Result<Job> {
        use windows_sys::Win32::System::JobObjects::{
            CreateJobObjectW, JOB_OBJECT_LIMIT_BREAKAWAY_OK, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
            JobObjectExtendedLimitInformation, SetInformationJobObject,
        };
        // SAFETY: plain calls; the handle is ours, the structure as long as said.
        unsafe {
            let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            if job.is_null() {
                return Err(std::io::Error::last_os_error());
            }
            let job = Job(OwnedHandle::from_raw_handle(job));
            let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_BREAKAWAY_OK;
            let set = SetInformationJobObject(
                job.0.as_raw_handle(),
                JobObjectExtendedLimitInformation,
                (&raw const limits).cast(),
                size_of_val(&limits) as u32,
            );
            if set == 0 { Err(std::io::Error::last_os_error()) } else { Ok(job) }
        }
    }

    fn take(&self, child: &std::process::Child) -> std::io::Result<()> {
        use windows_sys::Win32::System::JobObjects::AssignProcessToJobObject;
        // SAFETY: both handles are live.
        let taken = unsafe { AssignProcessToJobObject(self.0.as_raw_handle(), child.as_raw_handle()) };
        if taken == 0 { Err(std::io::Error::last_os_error()) } else { Ok(()) }
    }

    /// A program in it shows a window.
    fn shows(&self) -> bool {
        use windows_sys::Win32::Foundation::{CloseHandle, HWND, LPARAM};
        use windows_sys::Win32::System::JobObjects::IsProcessInJob;
        use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
        use windows_sys::Win32::UI::WindowsAndMessaging::{EnumWindows, GetWindowRect, GetWindowThreadProcessId, IsWindowVisible};
        struct Look {
            job: *mut std::ffi::c_void,
            found: bool,
        }
        unsafe extern "system" fn each(window: HWND, look: LPARAM) -> i32 {
            // SAFETY: `look` is the caller's, for the call; the rest are plain questions.
            unsafe {
                let look = &mut *(look as *mut Look);
                let mut r = std::mem::zeroed();
                if IsWindowVisible(window) == 0 || GetWindowRect(window, &mut r) == 0 || r.right - r.left < 320 || r.bottom - r.top < 200 {
                    return 1;
                }
                let mut id = 0;
                GetWindowThreadProcessId(window, &mut id);
                let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, id);
                if !process.is_null() {
                    let mut inside = 0;
                    look.found = IsProcessInJob(process, look.job, &mut inside) != 0 && inside != 0;
                    CloseHandle(process);
                }
                i32::from(!look.found)
            }
        }
        let mut look = Look { job: self.0.as_raw_handle(), found: false };
        // SAFETY: the function above with what it expects.
        unsafe { EnumWindows(Some(each), (&raw mut look) as LPARAM) };
        look.found
    }

    fn stop(&self) {
        use windows_sys::Win32::System::JobObjects::TerminateJobObject;
        // SAFETY: a live handle of ours.
        unsafe { TerminateJobObject(self.0.as_raw_handle(), 1) };
    }
}

fn command(starter: &Path, run: &Run, cfg: &larp_core::Config, card: Option<(u32, u32)>) -> Command {
    let nvidia = card.is_some_and(|(vendor, _)| vendor == NVIDIA);
    let mut child = Command::new(starter);
    child.arg(STARTS).arg("play").arg(run.exe.parent().unwrap_or(Path::new("."))).arg("--hosted");
    if nvidia {
        child.arg("--nvidia");
    }
    child
        .env("LARP_DATA_DIR", &cfg.data_dir)
        .env("GTA6_NATIVE_ROOT", cfg.cache_dir.join("native"))
        .env("KALIW_CACHE", &cfg.cache_dir)
        .env("LARP_CONSOLE", run.console)
        .env("KALIW_SKIP_INTRO", if run.skip_intro { "1" } else { "0" });
    if let Some(mb) = run.stream_budget {
        child.env("LARP_STREAM_BUDGET_MB", mb.to_string());
    }
    if std::env::var("LARP_RESOLUTION").map_or(true, |v| v.trim().is_empty()) {
        // It takes the size from the variable alone, and else the screen's own.
        let size = crate::mods::settings_ini_resolution(run.settings);
        child.env("LARP_RESOLUTION", size.as_deref().unwrap_or("1920x1080"));
    }
    if let Ok(exe) = std::env::current_exe() {
        // The options of the built-in VI-Ultrawide, for `LARP_ULTRAWIDE=1`.
        if let Some(dir) = exe.parent() {
            child.env("LARP_ULTRAWIDE_DIR", dir.join("ultrawide"));
        }
        // For its Mods and Online pages: who we are, and how we were started,
        // to be started so again on another server.
        child.env("KALIW_EXE", exe).env("KALIW_PID", std::process::id().to_string()).env("KALIW_ENV", began_with());
    }
    let (folders, vise) = crate::mods::for_native();
    if nvidia && let Some(unlocker) = unlocker(run.settings, rtx_40(card)) {
        child.env("KALIW_FG_HELPER", unlocker);
        if let Some(ini) = vise.as_ref().map(|proxy| proxy.with_file_name("vise.ini")) {
            match vise_gives_way(&ini) {
                Ok(false) => {}
                Ok(true) => tracing::info!(file = %ini.display(), "VISE's overlay gives way to frame generation (frame_gen_compat = safe)"),
                Err(error) => tracing::warn!(file = %ini.display(), %error, "VISE's overlay may stop the picture while frames are generated"),
            }
        }
    }
    child.env("KALIW_MODS_DIRS", folders);
    if let Some(proxy) = vise {
        child.env("KALIW_VISE", proxy);
    }
    child.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    // (The copy in the title's folder has no console, and Windows would open one for this.)
    child.creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW);
    child
}

/// The MFG Unlocker, without which an RTX 40 has 2x and no more. It has to be there before Streamline, so such a card has
/// it from every start on, and 3x to 6x count at once in the menu. Another card has it when 3x or more was chosen before.
/// `LARP_MFG_UNLOCKER` names another one, or `0` for none, as in the normal renderer.
fn unlocker(settings: &Path, always: bool) -> Option<PathBuf> {
    let var = |name: &str| std::env::var(name).ok().map(|v| v.trim().to_owned()).filter(|v| !v.is_empty());
    if let Some(named) = var("LARP_MFG_UNLOCKER") {
        let none = ["0", "off", "false", "none"].iter().any(|no| named.eq_ignore_ascii_case(no));
        return (!none).then(|| std::path::absolute(named).ok()).flatten();
    }
    let rate = || var("LARP_FRAME_GENERATION").or_else(|| startup::written(settings, "frame_generation"));
    if !always && !rate().is_some_and(|rate| over_twice(&rate)) {
        return None;
    }
    let file = std::env::current_exe().ok()?.with_file_name("mfg").join("MFGUnlocker.dll");
    file.is_file().then_some(file)
}

/// VISE's overlay draws in every present. Beside Streamline and the unlocker the screen kept one old picture from the moment
/// that began, with the game running behind it. VISE has an option for this; a player who wrote it has chosen. Whether it was
/// written now.
fn vise_gives_way(ini: &Path) -> std::io::Result<bool> {
    let old = match std::fs::read(ini) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
        read => read?,
    };
    let Some(new) = giving_way(&old) else { return Ok(false) };
    let beside = |end: &str| ini.with_file_name(format!("vise.ini.{end}"));
    if !old.is_empty() && !beside("antes-do-kaliw").exists() {
        std::fs::write(beside("antes-do-kaliw"), &old)?;
    }
    std::fs::write(beside("part"), new)?;
    std::fs::rename(beside("part"), ini).map(|()| true)
}

/// `ini` with the option in `[vise]`; nothing when it has one. (By bytes: whatever else is in it stays as it is.)
fn giving_way(ini: &[u8]) -> Option<Vec<u8>> {
    const OPTION: &str = "frame_gen_compat";
    let end = if ini.windows(2).any(|two| two == b"\r\n") { "\r\n" } else { "\n" };
    let line = format!("{OPTION} = safe{end}");
    let (mut at, mut section) = (0, None);
    for row in ini.split_inclusive(|&b| b == b'\n') {
        at += row.len();
        let text = String::from_utf8_lossy(row).trim_start_matches('\u{feff}').trim().to_ascii_lowercase();
        if text.split_once('=').is_some_and(|(name, _)| name.trim() == OPTION) {
            return None;
        }
        if text == "[vise]" && section.is_none() {
            section = Some((at, row.ends_with(b"\n")));
        }
    }
    let (at, added) = match section {
        Some((at, true)) => (at, line),
        Some((at, false)) => (at, format!("{end}{line}")),
        None => (ini.len(), format!("{}[vise]{end}{line}", if ini.is_empty() || ini.ends_with(b"\n") { "" } else { end })),
    };
    Some([&ini[..at], added.as_bytes(), &ini[at..]].concat())
}

fn over_twice(rate: &str) -> bool {
    rate.trim_end_matches(['x', 'X']).parse().is_ok_and(|n: u32| (3..=6).contains(&n))
}

/// Our own variables, one a line, as `native/crates/hustler-pc/src/panels/online.rs` reads them.
fn began_with() -> String {
    let ours = |name: &str| ["LARP_", "VODKA_"].iter().any(|of| name.to_ascii_uppercase().starts_with(of));
    std::env::vars_os()
        .filter_map(|(name, value)| Some((name.into_string().ok()?, value.into_string().ok()?)))
        .filter(|(name, value)| ours(name) && !value.contains(['\r', '\n']))
        .map(|(name, value)| format!("{name}={value}\n"))
        .collect()
}

enum Said {
    Out(String),
    Error(String),
}

fn read(from: impl Read + Send + 'static, to: mpsc::Sender<Said>, wrap: fn(String) -> Said) {
    std::thread::spawn(move || {
        let mut from = BufReader::new(from);
        let mut line = Vec::new();
        while from.read_until(b'\n', &mut line).is_ok_and(|n| n > 0) {
            // A pipe left full would stop the title: read on whatever happens.
            let _ = to.send(wrap(String::from_utf8_lossy(&line).trim_end().to_owned()));
            line.clear();
        }
    });
}

/// The game's window should be there by then.
const COVERED: Duration = Duration::from_secs(90);

/// `covers`: with the window of the start.
fn follow(mut command: Command, covers: bool) -> std::io::Result<End> {
    let job = Job::new()?;
    let mut child = command.spawn()?;
    if let Err(e) = job.take(&child) {
        tracing::warn!(%e, "native renderer: it would outlive this process");
    }
    let (to, said) = mpsc::channel();
    read(child.stdout.take().expect("piped"), to.clone(), Said::Out);
    read(child.stderr.take().expect("piped"), to, Said::Error);
    let mut started = false;
    let mut errors = Vec::new();
    // Over the whole start, so that no desktop shows between the launcher and the game.
    let mut window = covers.then(window::Window::open);
    let mut covered = None;
    loop {
        match said.recv_timeout(Duration::from_millis(200)) {
            Ok(Said::Out(line)) => {
                note(&line);
                match stage(&line) {
                    Some(Stage::Preparing) => {
                        println!("{line}");
                        if let Some(window) = &window {
                            window.prepares();
                        }
                    }
                    Some(Stage::Progress(done, total)) => {
                        if let Some(window) = &window {
                            window.progress(done, total);
                        }
                    }
                    Some(Stage::Started) => {
                        println!("{line}");
                        started = true;
                        covered = Some(Instant::now());
                        if let Some(window) = &window {
                            window.begins();
                        }
                    }
                    None => println!("{line}"),
                }
            }
            Ok(Said::Error(line)) => {
                note(&line);
                eprintln!("{line}");
                if !started {
                    errors.push(line);
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
        if window.is_some() && covered.is_some_and(|since| since.elapsed() >= COVERED || job.shows()) {
            window = None;
        }
        if !started && window.as_ref().is_some_and(window::Window::closed) {
            job.stop();
            child.wait()?;
            return Ok(End::Cancelled);
        }
    }
    drop(window);
    Ok(end(started, child.wait()?.success(), &errors))
}

/// How many copies of the saves stay.
const BACKUPS: usize = 5;

/// Copies the saves aside before each start, unless the last copy is the same.
fn back_up(title: &Path) -> std::io::Result<()> {
    let saves = title.join("saves");
    if !saves.is_dir() {
        return Ok(());
    }
    let all = title.join("saves-before-native");
    std::fs::create_dir_all(&all)?;
    let mut old: Vec<(u128, PathBuf)> = std::fs::read_dir(&all)?
        .flatten()
        .filter_map(|e| Some((e.file_name().to_str()?.parse().ok()?, e.path())))
        .collect();
    old.sort();
    if old.last().is_some_and(|(_, last)| same(&saves, last).unwrap_or(false)) {
        return Ok(());
    }
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    // Under its name only once it is whole.
    let part = all.join("part");
    if part.exists() {
        std::fs::remove_dir_all(&part)?;
    }
    copy(&saves, &part)?;
    std::fs::rename(&part, all.join(now.to_string()))?;
    for (_, path) in old.iter().take((old.len() + 1).saturating_sub(BACKUPS)) {
        std::fs::remove_dir_all(path)?;
    }
    Ok(())
}

fn copy(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let to = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy(&entry.path(), &to)?;
        } else {
            std::fs::copy(entry.path(), to)?;
        }
    }
    Ok(())
}

fn same(a: &Path, b: &Path) -> std::io::Result<bool> {
    let names = |dir: &Path| -> std::io::Result<std::collections::BTreeMap<_, _>> {
        std::fs::read_dir(dir)?.map(|e| e.and_then(|e| Ok((e.file_name(), e.file_type()?.is_dir())))).collect()
    };
    let all = names(a)?;
    if all != names(b)? {
        return Ok(false);
    }
    for (name, dir) in all {
        let (a, b) = (a.join(&name), b.join(&name));
        let equal = if dir { same(&a, &b)? } else { std::fs::read(&a)? == std::fs::read(&b)? };
        if !equal {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Tells why the game did not start.
fn give_up(why: &str) {
    note(&format!("não iniciado: {why}"));
    tracing::warn!(why, "native renderer: not started");
    eprintln!("O jogo não abriu: {why}");
    window::tell(&format!("O jogo não abriu.\n\n{why}\n\nO registro fica em native\\{LOG}, junto do programa."));
}

/// Runs the title, or tells why it does not start.
pub fn play(run: &Run) {
    // A title that relaunched itself: the old process must be gone first.
    larp_hle::modules::lifecycle::wait_for_previous();
    let own = std::env::current_exe().ok().map(|exe| (exe.with_file_name(FOLDER), exe));
    let Some((programs, own)) = own.filter(|(programs, _)| programs.join(PROGRAM).is_file()) else {
        give_up("Os arquivos dele não estão na pasta native, ao lado do GTA6.exe. Compile o Kaliw de novo.");
        return;
    };
    begin_log(&programs);
    let card = card();
    let vendor = card.map(|(vendor, _)| vendor);
    let any_radeon = std::env::var(ANY_RADEON).is_ok_and(|v| v.trim() == "1");
    let build = windows_build();
    note(&format!("Kaliw {}, Windows {build}, placa {vendor:x?}", env!("CARGO_PKG_VERSION")));
    if (FIRST_WINDOWS..TESTED_WINDOWS).contains(&build) {
        tracing::warn!(build, "native renderer: older than the Windows it is tested with");
        eprintln!("Testado só no Windows 11 24H2 ou mais novo. O que faltar será dito antes de o jogo abrir.");
    }
    if let Some(why) = refused(build, vendor, any_radeon) {
        give_up(why);
        return;
    }
    let cfg = match larp_core::Config::load() {
        Ok(cfg) => cfg,
        Err(e) => {
            give_up(&format!("{e:#}"));
            return;
        }
    };
    if let Err(e) = run.settings.parent().map_or(Ok(()), back_up) {
        give_up(&format!("A cópia de segurança dos seus saves falhou: {e}"));
        return;
    }
    let playing = crate::steam::playing(run.settings, run.exe.parent().unwrap_or(Path::new(".")));
    let command = command(&own, run, &cfg, card);
    tracing::info!(?command, "native renderer: starting");
    let end = follow(command, true).unwrap_or_else(|e| End::Failed(e.to_string()));
    drop(playing);
    note(&format!("fim: {end:?}"));
    tracing::info!(?end, "native renderer: ended");
    match end {
        End::Played(true) => {}
        End::Played(false) => window::tell(&format!("O jogo fechou com erro.\n\nO registro fica em native\\{LOG}, junto do programa.")),
        End::Busy => window::tell("O jogo já está aberto ou sendo preparado."),
        End::Cancelled => eprintln!("Preparação cancelada."),
        End::Failed(why) => give_up(&why),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recovery_launch_keeps_the_previous_session() {
        let dir = std::env::temp_dir().join(format!("kaliw-log-{}-{}", std::process::id(), SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()));
        std::fs::create_dir(&dir).unwrap();
        for line in ["first", "online", "story"] {
            next_log(&dir).unwrap().write_all(line.as_bytes()).unwrap();
        }
        assert_eq!(std::fs::read_to_string(dir.join(LOG)).unwrap(), "story");
        assert_eq!(std::fs::read_to_string(dir.join("abertura-anterior.log")).unwrap(), "online");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn it_is_refused_where_it_cannot_run() {
        for vendor in [None, Some(NVIDIA), Some(0x8086)] {
            assert_eq!(refused(26100, vendor, false), None);
            assert_eq!(refused(22631, vendor, false), None);
            assert!(refused(18363, vendor, true).unwrap().contains("2004"));
        }
        assert!(refused(26200, Some(AMD), false).unwrap().contains("Radeon"));
        assert_eq!(refused(26200, Some(AMD), true), None);
        assert!(windows_build() >= 10240);
    }

    #[test]
    fn the_unlocker_is_for_more_than_twice() {
        for (rate, wants) in [("off", false), ("0", false), ("2x", false), ("3x", true), ("6x", true), ("6", true), ("60", false), ("default", false)] {
            assert_eq!(over_twice(rate), wants, "{rate}");
        }
    }

    #[test]
    fn vise_gives_way_unless_the_player_chose() {
        let given = |ini: &str| giving_way(ini.as_bytes()).map(|new| String::from_utf8(new).unwrap());
        assert_eq!(given("; a\n[vise]\nenable_overlay = true\n[x]\n").unwrap(), "; a\n[vise]\nframe_gen_compat = safe\nenable_overlay = true\n[x]\n");
        assert_eq!(given("\u{feff}[VISE]\r\na=1\r\n").unwrap(), "\u{feff}[VISE]\r\nframe_gen_compat = safe\r\na=1\r\n");
        assert_eq!(given("[vise]").unwrap(), "[vise]\nframe_gen_compat = safe\n");
        assert_eq!(given("[x]\na=1").unwrap(), "[x]\na=1\n[vise]\nframe_gen_compat = safe\n");
        assert_eq!(given("").unwrap(), "[vise]\nframe_gen_compat = safe\n");
        assert_eq!(given("[vise]\n Frame_Gen_Compat=auto\n"), None);
        // (What is commented out is no choice.)
        assert!(given("[vise]\n; frame_gen_compat = auto\n").is_some());

        let dir = std::env::temp_dir().join(format!("kaliw-vise-ini-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let ini = dir.join("vise.ini");
        std::fs::write(&ini, "[vise]\na = 1\n").unwrap();
        assert!(vise_gives_way(&ini).unwrap() && !vise_gives_way(&ini).unwrap());
        assert_eq!(std::fs::read_to_string(dir.join("vise.ini.antes-do-kaliw")).unwrap(), "[vise]\na = 1\n");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn an_rtx_40_is_known_by_its_chip() {
        // 4060, 4090 and 4050 for laptops; 5090, 3090, and another vendor's.
        for id in [0x2882, 0x2684, 0x28a1] {
            assert!(rtx_40(Some((NVIDIA, id))), "{id:x}");
        }
        assert!(![Some((NVIDIA, 0x2b85)), Some((NVIDIA, 0x2204)), Some((AMD, 0x2882)), None].into_iter().any(rtx_40));
    }

    #[test]
    fn the_starters_words_are_known() {
        assert_eq!(stage("Run native prepare first Preparing now."), Some(Stage::Preparing));
        assert_eq!(stage("PROGRESS 64/25905"), Some(Stage::Progress(64, 25905)));
        assert_eq!(stage("Starting the game."), Some(Stage::Started));
        assert_eq!(stage("PROGRESS x/y"), None);
        let starter = include_str!("../../../native/apps/launcher/src/main.rs");
        for text in [PREPARING, STARTING] {
            assert!(starter.contains(&format!(": &str = \"{text}\";")), "{text}");
        }
        assert!(starter.contains(BUSY));
        assert!(include_str!("../../../native/apps/shadermaker/src/main.rs").contains("println!(\"PROGRESS {n}/{total}\")"));
    }

    #[test]
    fn a_run_that_never_began_says_why() {
        let errors = |lines: &[&str]| lines.iter().map(|l| (*l).to_owned()).collect::<Vec<_>>();
        assert_eq!(end(true, true, &[]), End::Played(true));
        assert_eq!(end(true, false, &errors(&["crashed"])), End::Played(false));
        assert_eq!(end(false, false, &errors(&["Another native session may be running (x)", "Native launch stopped. y"])), End::Busy);
        let said = errors(&["one", "two", "", "three", "four", "Native launch stopped. Start the game with the default renderer."]);
        assert_eq!(end(false, false, &said), End::Failed("two\nthree\nfour".into()));
        assert_eq!(end(false, false, &[]), End::Failed(String::new()));
    }

    #[test]
    fn a_program_is_followed_to_its_end() {
        let say = |script: &str| {
            let mut cmd = Command::new("cmd");
            cmd.args(["/d", "/c", script]).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
            follow(cmd, false).unwrap()
        };
        assert_eq!(say("echo Starting the game."), End::Played(true));
        assert_eq!(say("echo Starting the game.&exit 3"), End::Played(false));
        assert_eq!(say("echo no card 1>&2&exit 1"), End::Failed("no card".into()));
    }

    #[test]
    fn the_starter_gets_kaliws_folders_and_the_players_choices() {
        let dir = std::env::temp_dir().join(format!("kaliw-native-command-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let settings = dir.join("settings.ini");
        std::fs::write(&settings, "[picture]\nresolution = 2560x1440\n").unwrap();
        let cfg = larp_core::Config { data_dir: dir.join("data"), cache_dir: dir.join("cache"), ..Default::default() };
        let exe = dir.join("game").join("game.exe");
        let run = Run { exe: &exe, console: "series-x", stream_budget: Some(4096), settings: &settings, skip_intro: false };
        let child = command(Path::new("starter"), &run, &cfg, Some((NVIDIA, 0x2b85)));
        let args: Vec<_> = child.get_args().collect();
        assert_eq!(args, [STARTS.as_ref(), "play".as_ref(), dir.join("game").as_os_str(), "--hosted".as_ref(), "--nvidia".as_ref()]);
        let envs: std::collections::HashMap<_, _> = child.get_envs().collect();
        let has = |name: &str| envs[std::ffi::OsStr::new(name)].unwrap().to_owned();
        assert_eq!(has("LARP_DATA_DIR"), dir.join("data"));
        assert_eq!(has("GTA6_NATIVE_ROOT"), dir.join("cache").join("native"));
        assert_eq!(has("KALIW_SKIP_INTRO"), "0");
        assert_eq!((has("LARP_CONSOLE"), has("LARP_STREAM_BUDGET_MB")), ("series-x".into(), "4096".into()));
        if std::env::var_os("LARP_RESOLUTION").is_none() {
            assert_eq!(has("LARP_RESOLUTION"), "2560x1440");
        }
        let own = std::env::current_exe().unwrap().with_file_name("mods");
        assert!(std::env::split_paths(&has("KALIW_MODS_DIRS")).any(|d| d == own));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn saves_are_copied_once_per_change_and_the_newest_copies_stay() {
        let title = std::env::temp_dir().join(format!("kaliw-native-saves-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&title);
        back_up(&title).unwrap();
        assert!(!title.exists());
        let slot = title.join("saves").join("slot");
        std::fs::create_dir_all(&slot).unwrap();
        let copies = || {
            let mut all: Vec<_> = std::fs::read_dir(title.join("saves-before-native")).unwrap().map(|e| e.unwrap().path()).collect();
            all.sort();
            all
        };
        for n in 0..BACKUPS + 2 {
            std::fs::write(slot.join("a"), [n as u8]).unwrap();
            back_up(&title).unwrap();
            back_up(&title).unwrap();
            assert_eq!(copies().len(), (n + 1).min(BACKUPS));
        }
        let last = copies().pop().unwrap();
        assert_eq!(std::fs::read(last.join("slot").join("a")).unwrap(), [BACKUPS as u8 + 1]);
        std::fs::remove_dir_all(title).unwrap();
    }
}
