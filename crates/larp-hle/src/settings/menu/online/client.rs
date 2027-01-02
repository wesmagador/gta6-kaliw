//! `vimp.exe` and the loaded client: where they are, the server list, and the
//! switch to another server. Everything slow runs on a thread of its own.
use std::ffi::{OsStr, OsString};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use super::servers::{self, Server};
use super::{Status, host, value};

/// `vimp.exe` asks every server itself. It is given up on after this.
const ANSWER_WITHIN: Duration = Duration::from_secs(20);

#[derive(Default)]
struct Inner {
    list: Option<Vec<Server>>,
    loading: bool,
    joining: bool,
    missing: bool,
    /// It turned out that this server takes another start of the game.
    anew: bool,
    /// How long ago the story was last saved, when the list was read.
    story: Option<Duration>,
    error: Option<String>,
    /// The screen was closed when that came: the next one says it.
    unsaid: bool,
}

#[derive(Default)]
struct Shared {
    inner: Mutex<Inner>,
    generation: AtomicU64,
    /// The screen was closed: a switch still being checked must not go on.
    closed: AtomicBool,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn update(&self, change: impl FnOnce(&mut Inner)) {
        change(&mut self.lock());
        self.generation.fetch_add(1, Ordering::Release);
    }
}

/// The panel's side of the worker threads.
pub(super) struct Link(Arc<Shared>);

/// The last switch to a server. It goes on when the screen is closed, and a screen opened meanwhile has to know of it.
static SWITCH: Mutex<Option<Arc<Shared>>> = Mutex::new(None);

impl Default for Link {
    fn default() -> Self {
        let last = SWITCH.lock().unwrap_or_else(|e| e.into_inner()).clone();
        match last.filter(|shared| { let inner = shared.lock(); inner.joining || inner.unsaid }) {
            Some(shared) => {
                shared.closed.store(false, Ordering::Release);
                Self(shared)
            }
            None => Self(Arc::default()),
        }
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        self.0.closed.store(true, Ordering::Release);
    }
}

impl Link {
    pub(super) fn generation(&self) -> u64 {
        self.0.generation.load(Ordering::Acquire)
    }

    pub(super) fn take(&self) -> Option<Vec<Server>> {
        self.0.lock().list.take()
    }

    pub(super) fn loading(&self) -> bool {
        self.0.lock().loading
    }

    pub(super) fn joining(&self) -> bool {
        self.0.lock().joining
    }

    pub(super) fn launcher_missing(&self) -> bool {
        self.0.lock().missing
    }

    pub(super) fn story_saved(&self) -> Option<Duration> {
        self.0.lock().story
    }

    pub(super) fn clear_error(&self) {
        self.0.lock().error = None;
    }

    pub(super) fn status(&self) -> Option<Status> {
        let inner = self.0.lock();
        let working = if inner.joining {
            Some(if inner.anew {
                "Este servidor exige reabrir o jogo. Ele será fechado e reaberto."
            } else if host::with_mods() {
                "Verificando o servidor e desativando os mods…"
            } else { "Verificando o servidor…" })
        } else if inner.loading {
            Some("Atualizando a lista de servidores…")
        } else {
            None
        };
        match working {
            Some(text) => Some(Status { text: text.into(), problem: false }),
            None => inner.error.clone().map(|text| Status { text, problem: true }),
        }
    }

    /// Reads the list again, unless it is being read.
    pub(super) fn refresh(&self, ini: &str) {
        let program = program(ini);
        {
            let mut inner = self.0.lock();
            if inner.loading || inner.joining {
                return;
            }
            if !std::mem::take(&mut inner.unsaid) {
                inner.error = None;
            }
            inner.missing = program.is_none();
            inner.loading = program.is_some();
        }
        self.0.generation.fetch_add(1, Ordering::Release);
        let Some(program) = program else { return };
        let shared = self.0.clone();
        worker(&self.0, move || {
            let result = run(&program, ["servers", "--public", "--tsv"].map(OsString::from).into());
            let list = result.and_then(|(ok, text)| {
                let mut list = servers::parse(&text);
                if list.is_empty() && !ok {
                    return Err(complaint(&text).unwrap_or("O VI:MP não conseguiu ler a lista de servidores.").into());
                }
                mark_current(&mut list, host::current().as_deref());
                Ok(list)
            });
            let story = host::in_place().then(host::story_saved).flatten();
            shared.update(|inner| {
                inner.loading = false;
                inner.story = story;
                match list {
                    Ok(list) => inner.list = Some(list),
                    Err(why) => inner.error = Some(why),
                }
            });
        });
    }

    /// Has `vimp.exe` check that it can start the game on `addr`, starts it
    /// for real, then closes this game. It waits for this process to end.
    /// Where the game can go there as it is, the check says what the client
    /// needs, and nothing is closed.
    pub(super) fn join(&self, addr: &str, title: &str, ini: &str) {
        let Some(program) = program(ini) else {
            self.0.update(|inner| inner.error = Some("O vimp.exe não foi encontrado.".into()));
            return;
        };
        let Some(layer) = host::layer() else {
            self.0.update(|inner| inner.error = Some("O executável do jogo não foi encontrado.".into()));
            return;
        };
        let name = std::env::var("VIMP_NAME").ok().or_else(|| value(ini, "name").map(str::to_owned));
        let game = host::game();
        // Said outright: VI:MP would look for them beside the game, whose `data` is not ours.
        let given = |var: &str, dir: Option<PathBuf>| dir.filter(|_| host::var(var).is_none());
        let data = given("LARP_DATA_DIR", host::data());
        let cache = given("LARP_CACHE_DIR", host::cache());
        let folders = [("--data", data.as_deref()), ("--cache", cache.as_deref())];
        let args = play_args(addr, &layer, name.as_deref(), game.as_deref(), folders, host::pid());
        self.0.update(|inner| {
            inner.error = None;
            inner.joining = true;
            inner.anew = !host::in_place();
        });
        *SWITCH.lock().unwrap_or_else(|e| e.into_inner()) = Some(self.0.clone());
        let (shared, title) = (self.0.clone(), title.to_owned());
        worker(&self.0, move || {
            let (in_place, clicked) = (host::in_place(), Instant::now());
            tracing::info!(in_place, "online: a server was chosen");
            // Start the loading screen now. The callback prepares the game after the server check.
            let ready = in_place.then(|| host::enter(&title));
            let mut check = args.clone();
            check.push("--dry-run".into());
            let result = run(&program, check).and_then(|(ok, text)| {
                if ok { Ok(variables(&text)) } else {
                    Err(complaint(&text).unwrap_or("O VI:MP não conseguiu preparar o jogo para este servidor.").to_owned())
                }
            });
            tracing::info!(ms = clicked.elapsed().as_millis() as u64, "online: the server was asked");
            // Where the game closes for it, backing out of the screen while it checks keeps the player here.
            let result = if !in_place && shared.closed.load(Ordering::Acquire) { Ok(false) } else {
                result.and_then(|vars| {
                    let mut clean = false;
                    if let Some(ready) = ready && no_files(&program, &vars) {
                        tracing::info!(ms = clicked.elapsed().as_millis() as u64, "online: it has no files of its own for the game");
                        match after_check(ready(), || host::join_here(&vars))? {
                            Route::Joined => return Ok(false),
                            Route::Clean => clean = true,
                            Route::Restart => {}
                        }
                    }
                    shared.update(|inner| inner.anew = true);
                    start(&program, &args, clean).map(|()| true)
                })
            };
            match result {
                Ok(true) => {
                    tracing::info!("online: switching servers");
                    host::end();
                }
                Ok(false) => shared.update(|inner| inner.joining = false),
                Err(why) => {
                    tracing::warn!(%why, "online: could not switch servers");
                    if in_place {
                        host::stay();
                    }
                    let closed = shared.closed.load(Ordering::Acquire);
                    shared.update(|inner| {
                        inner.unsaid = closed;
                        inner.joining = false;
                        inner.error = Some(why);
                    });
                }
            }
        });
    }

    /// Back to the story, in a game that joined as it was.
    pub(super) fn leave(&self) {
        self.0.update(|inner| inner.error = None);
        let shared = self.0.clone();
        worker(&self.0, move || {
            if !host::leave_here() {
                shared.update(|inner| inner.error = Some("O jogo ainda está trocando de sessão.".into()));
            }
        });
    }
}

/// What `vimp play --dry-run` would set for the client. What it does not show in full stays out.
fn variables(text: &str) -> Vec<(String, String)> {
    let line = |line: &str| {
        let (name, value) = line.strip_prefix("  ")?.split_once('=')?;
        let plain = name.starts_with("VIMP_") && name.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_');
        (plain && !value.contains("***")).then(|| (name.to_owned(), value.trim_end().to_owned()))
    };
    text.lines().filter_map(line).collect()
}

/// The server has no files of its own for the game, which takes them only as it starts.
fn no_files(program: &Path, vars: &[(String, String)]) -> bool {
    let mut ask = command(program, &["stream-fetch"], 0);
    ask.env_remove("VIMP_PASSWORD").envs(vars.iter().map(|(name, value)| (name, value)));
    answer(ask).is_ok_and(|(_, text)| text.lines().any(|line| line.trim() == "none"))
}

fn worker(shared: &Shared, work: impl FnOnce() + Send + 'static) {
    if std::thread::Builder::new().name("gta6: online".into()).spawn(work).is_err() {
        shared.update(|inner| {
            inner.loading = false;
            inner.joining = false;
            inner.error = Some("O Windows não permitiu iniciar a consulta.".into());
        });
    }
}

fn play_args(addr: &str, layer: &Path, name: Option<&str>, game: Option<&Path>, folders: [(&str, Option<&Path>); 2], pid: u32) -> Vec<OsString> {
    // The client is the game's own (`crates/larp-hle/src/vimp.rs`).
    let mut args: Vec<OsString> = vec!["play".into(), addr.into(), "--no-install".into(), "--larp".into(), layer.into()];
    if let Some(name) = name.map(str::trim).filter(|n| !n.is_empty()) {
        args.extend(["--name".into(), name.into()]);
    }
    if let Some(game) = game {
        args.extend(["--game".into(), game.into()]);
    }
    for (option, dir) in folders {
        if let Some(dir) = dir {
            args.extend([option.into(), dir.into()]);
        }
    }
    args.extend(["--after-pid".into(), pid.to_string().into()]);
    args
}

/// The VI:MP that comes with the game: `vimp` beside its program.
fn bundled(file: &str) -> Option<PathBuf> {
    host::layer().and_then(|exe| Some(exe.parent()?.join("vimp").join(file))).filter(|p| p.is_file())
}

/// Ours, else the one that started this game or wrote its place in
/// `vimp.ini`, else the copy a launcher keeps or VI:MP's own installer put on
/// the PC.
fn program(ini: &str) -> Option<PathBuf> {
    if let Some(ours) = bundled("vimp.exe") {
        return Some(ours);
    }
    let told = std::env::var("VIMP_NUI_HOST").ok().or_else(|| value(ini, "nui_host").map(str::to_owned));
    let local = std::env::var_os("LOCALAPPDATA").filter(|v| !v.is_empty()).map(PathBuf::from);
    let usual = local.iter().flat_map(|dir| ["AmericasLauncher", "Programs"].map(|sub| dir.join(sub).join("VI-MP").join("vimp.exe")));
    told.filter(|p| !p.is_empty()).map(PathBuf::from).into_iter().chain(usual).find(|p| p.is_file())
}

/// The game's own client. In a build without it, the loaded one, else the
/// first one a mod folder has.
pub(super) fn installed() -> Option<PathBuf> {
    bundled("gta6-online.dll")
        .or_else(loaded)
        .or_else(|| host::roots().iter().map(|dir| dir.join("vimp.asi")).find(|p| p.is_file()))
}

/// The client's settings: where the program put them (`apps/larp/src/game_folder.rs`), else beside it.
pub(super) fn settings(client: &Path) -> Option<PathBuf> {
    let told = std::env::var_os("GTA6_ONLINE_DIR").map(|dir| PathBuf::from(dir).join("vimp.ini"));
    told.into_iter().chain([client.with_file_name("vimp.ini")]).find(|p| p.is_file())
}

/// The folders looked in, for the player to read.
pub(super) fn folders() -> Vec<String> {
    host::roots().iter().map(|dir| dir.display().to_string()).collect()
}

#[cfg(windows)]
fn loaded() -> Option<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::System::LibraryLoader::{GetModuleFileNameW, GetModuleHandleW};
    let name: Vec<u16> = "vimp.asi\0".encode_utf16().collect();
    let mut path = [0u16; 1024];
    // SAFETY: a NUL-terminated name, and a buffer of the length given. Mods
    // stay loaded until the process ends.
    let n = unsafe {
        let module = GetModuleHandleW(name.as_ptr());
        if module.is_null() {
            return None;
        }
        GetModuleFileNameW(module, path.as_mut_ptr(), path.len() as u32) as usize
    };
    (n > 0 && n < path.len()).then(|| OsString::from_wide(&path[..n]).into())
}

#[cfg(not(windows))]
fn loaded() -> Option<PathBuf> {
    None
}

/// Whether this client reads `hud_badge` and `hud_players`.
pub(super) fn has_hud_switches(asi: &Path) -> bool {
    let Ok(data) = std::fs::read(asi) else { return false };
    let has = |key: &[u8]| data.windows(key.len()).any(|w| w == key);
    has(b"hud_badge") && has(b"hud_players")
}

fn command(program: &Path, args: &[impl AsRef<OsStr>], flags: u32) -> Command {
    let mut command = Command::new(program);
    command.args(args).stdin(Stdio::null());
    host::prepare(&mut command);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW | flags);
    }
    #[cfg(not(windows))]
    let _ = flags;
    command
}

/// What the program printed (errors last), and whether it succeeded.
fn run(program: &Path, args: Vec<OsString>) -> Result<(bool, String), String> {
    answer(command(program, &args, 0))
}

fn answer(mut command: Command) -> Result<(bool, String), String> {
    let mut child = command
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("O vimp.exe não iniciou: {e}"))?;
    // Both pipes are drained while it runs: a full one would stop it.
    fn drain(pipe: Option<impl Read + Send + 'static>) -> std::thread::JoinHandle<Vec<u8>> {
        std::thread::spawn(move || {
            let mut data = Vec::new();
            if let Some(pipe) = pipe {
                let _ = pipe.take(1 << 20).read_to_end(&mut data);
            }
            data
        })
    }
    let (out, err) = (drain(child.stdout.take()), drain(child.stderr.take()));
    let until = Instant::now() + ANSWER_WITHIN;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < until => std::thread::sleep(Duration::from_millis(50)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("O VI:MP demorou demais para responder.".into());
            }
        }
    };
    let mut text = String::new();
    for pipe in [out, err] {
        text.push_str(&String::from_utf8_lossy(&pipe.join().unwrap_or_default()));
        text.push('\n');
    }
    Ok((status.success(), text))
}

#[derive(Debug, PartialEq)]
enum Route {
    Joined,
    Restart,
    Clean,
}

// A failed suspension has already rolled back. Never connect this process
// or turn an unrelated connection failure into a restart.
fn after_check(suspended: Result<(), String>, join: impl FnOnce() -> Result<bool, String>) -> Result<Route, String> {
    if let Err(why) = suspended {
        tracing::warn!(why, "online: mods still active, switching to a clean game");
        return Ok(Route::Clean);
    }
    join().map(|joined| if joined { Route::Joined } else { Route::Restart })
}

/// Starts the program apart from this process, which is about to end.
fn start(program: &Path, args: &[OsString], clean: bool) -> Result<(), String> {
    const NEW_GROUP: u32 = 0x200;
    const BREAKAWAY: u32 = 0x0100_0000;
    let spawn = |flags| {
        let mut child = command(program, args, flags);
        child.env_remove("KALIW_CLEAN_JOIN");
        if clean {
            child.env("KALIW_CLEAN_JOIN", "1");
        }
        child.stdout(Stdio::null()).stderr(Stdio::null()).spawn()
    };
    // A launcher's job object may forbid leaving it.
    let mut child = spawn(NEW_GROUP | BREAKAWAY).or_else(|_| spawn(NEW_GROUP))
        .map_err(|e| format!("O vimp.exe não iniciou: {e}"))?;
    // It has to be waiting for us by now. If it ended, this game stays open.
    std::thread::sleep(Duration::from_millis(1500));
    match child.try_wait() {
        Ok(None) => Ok(()),
        _ => Err("O VI:MP fechou antes de iniciar o jogo.".into()),
    }
}

/// The last line that says what went wrong ("vimp: ...").
fn complaint(text: &str) -> Option<&str> {
    text.lines().rev().find_map(|line| line.trim().strip_prefix("vimp: ")).filter(|why| !why.is_empty())
}

/// Marks the server this game was started on. It may be listed by name and
/// joined by address, or the other way round.
fn mark_current(list: &mut [Server], current: Option<&str>) {
    use std::net::ToSocketAddrs;
    let Some(current) = current.map(str::trim).filter(|c| !c.is_empty()) else { return };
    if let Some(same) = list.iter_mut().find(|s| s.addr.eq_ignore_ascii_case(current)) {
        same.here = true;
        return;
    }
    let port = |addr: &str| addr.rsplit_once(':').map(|(_, port)| port.to_owned());
    let resolve = |addr: &str| addr.to_socket_addrs().map(|a| a.collect::<Vec<_>>()).unwrap_or_default();
    let ours = resolve(current);
    if ours.is_empty() {
        return;
    }
    let wanted = port(current);
    if let Some(same) = list.iter_mut().filter(|s| port(&s.addr) == wanted).find(|s| resolve(&s.addr).iter().any(|a| ours.contains(a))) {
        same.here = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_live_mod_requires_a_clean_process_and_never_calls_join() {
        assert_eq!(after_check(Err("VIronMan".into()), || panic!("unsafe join")), Ok(Route::Clean));
        assert_eq!(after_check(Ok(()), || Ok(true)), Ok(Route::Joined));
        assert_eq!(after_check(Ok(()), || Ok(false)), Ok(Route::Restart));
        assert_eq!(after_check(Ok(()), || Err("offline".into())), Err("offline".into()));
    }

    #[test]
    fn switch_passes_what_vimp_needs() {
        let args = play_args("203.0.113.1:7757", Path::new("GTA6.exe"), Some(" Alex "), Some(Path::new("game.exe")), [("--data", Some(Path::new("saves"))), ("--cache", None)], 42);
        let args: Vec<_> = args.iter().map(|a| a.to_str().unwrap()).collect();
        assert_eq!(args, [
            "play", "203.0.113.1:7757", "--no-install", "--larp", "GTA6.exe", "--name", "Alex", "--game", "game.exe",
            "--data", "saves", "--after-pid", "42",
        ]);
        assert!(!play_args("a:1", Path::new("x"), Some(" "), None, [("--data", None), ("--cache", None)], 1).contains(&"--name".into()));
    }

    #[test]
    fn the_check_says_what_the_client_needs() {
        let text = "server a:1 as Alex (freeroam)\n  LARP_X=1\n  VIMP_SERVER=a:1\r\n  VIMP_PASSWORD=***\n  VIMP_DISCORD_PASS=a:1|***\n  VIMP_NAME=A=B\n  streamed files: VIMP_X=1\nVIMP_Y=2\n";
        assert_eq!(variables(text), [("VIMP_SERVER".into(), "a:1".into()), ("VIMP_NAME".into(), "A=B".to_owned())]);
    }

    #[test]
    fn current_server_is_found_by_text_or_address() {
        let mut list = servers::parse("public\tA\tlocalhost:7757\t1\tA\npublic\tB\t127.0.0.1:7758\t1\tB\n");
        mark_current(&mut list, Some("127.0.0.1:7758"));
        assert!(list.iter().find(|s| s.title() == "B").unwrap().here);
        assert_eq!(list.iter().filter(|s| s.here).count(), 1);
        mark_current(&mut list, None);
        assert_eq!(complaint("ok\nvimp: no game found\r\n"), Some("no game found"));
    }
}
