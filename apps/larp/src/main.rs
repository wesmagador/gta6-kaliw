//! `larp`: the command-line front end.
//!
//! Every command reads the user's own files and writes only to stdout or to
//! the user's cache directory (outside the repository).

mod agility;
mod census;
mod copyback;
mod envfile;
mod evidence;
mod first_person_fov;
mod game_folder;
mod heap_events;
mod hooks;
mod inspect;
mod mips;
mod mods;
mod native;
mod pieces;
mod rain;
mod record_room;
mod run;
mod shader;
mod steam;
mod subrender;
mod shader_manifest;
mod translate;
mod weather;

use std::path::PathBuf;

use anyhow::Result;
use clap::{Parser, Subcommand, ValueEnum};

/// The process's allocator: mimalloc v3 (3.3.2), whose per-thread heaps
/// keep the translation workers and the recording threads from queueing on
/// the system heap's locks. Only Rust's global allocator goes through
/// mimalloc; the title's CRT `malloc`, `XMemVirtualAlloc`, D3D12 and the
/// driver keep the system's heaps and `VirtualAlloc`.
#[cfg(not(feature = "diagnostics"))]
#[global_allocator]
static HEAP: mimalloc::MiMalloc = mimalloc::MiMalloc;

#[cfg(feature = "diagnostics")]
#[global_allocator]
static HEAP: larp_gpu::Counting<mimalloc::MiMalloc> = larp_gpu::Counting(mimalloc::MiMalloc);

/// mimalloc commit tuning, from DarlingLucia `03ad2d8` (on the MiniXS
/// v2.1 base): purge freed pages after 200 ms instead of v3's 1000 ms and
/// commit page memory on demand, part of the lower commit charge of
/// DarlingLucia's v2.1.1 low-spec preset. Enum ids of `mi_option_e` in the mimalloc v3 the
/// `mimalloc` 0.1.52 / `libmimalloc-sys` 0.1.49 crates build (their default;
/// no `v2` feature here), checked against `c_src/mimalloc/v3/include/mimalloc.h`:
/// `mi_option_purge_delay` = 15, `mi_option_page_commit_on_demand` = 40.
/// Recheck both when bumping `libmimalloc-sys` (v2 has no
/// `page_commit_on_demand`; its option list ends at 38).
#[cfg(windows)]
const MI_OPTION_PURGE_DELAY: i32 = 15;
#[cfg(windows)]
const MI_OPTION_PAGE_COMMIT_ON_DEMAND: i32 = 40;

#[cfg(windows)]
unsafe extern "C" {
    // Exported by the mimalloc library the `mimalloc` crate links (without
    // its `extended` feature the binding is not re-exported).
    fn mi_option_set_default(option: i32, value: std::ffi::c_long);
}

/// Sets mimalloc's defaults (DarlingLucia / MiniXS tuning above). Defaults
/// only: a `MIMALLOC_PURGE_DELAY` / `MIMALLOC_PAGE_COMMIT_ON_DEMAND`
/// environment variable marks its option initialised and still wins.
#[cfg(windows)]
fn tune_allocator() {
    // SAFETY: writes mimalloc's option table for valid v3 option ids only.
    unsafe {
        mi_option_set_default(MI_OPTION_PURGE_DELAY, 200);
        mi_option_set_default(MI_OPTION_PAGE_COMMIT_ON_DEMAND, 1);
    }
}

/// The build's identity (`build.rs` `build_id`), kept in the executable as
/// `GTAKALIW-BUILD-ID:<id>;` for verification and logged at start.
#[used]
static BUILD_ID: &str = concat!("GTAKALIW-BUILD-ID:", env!("GTAKALIW_BUILD_ID"), ";");

#[derive(Parser)]
#[command(
    name = "gtakaliw",
    version,
    about = "GTAKaliw — The Kaliw supremacy (Windows + NVIDIA/AMD)"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Replay a private descriptor table trace on the CPU with the title closed.
    #[cfg(feature = "replay")]
    ReplayTables {
        /// Complete .vkt captured with LARP_TABLE_REPLAY_CAPTURE.
        capture: PathBuf,
        /// New directory for the verification report and timing samples.
        #[arg(long)]
        out: PathBuf,
        /// Even number of four-slot control blocks, from 2 through 64.
        #[arg(long, default_value_t = 12)]
        iterations: u32,
        /// Number of worker threads across independent recorded lanes.
        #[arg(long, default_value_t = 1)]
        workers: usize,
    },
    /// Replay one private HDR sharpening capture without starting the title.
    #[cfg(feature = "replay")]
    Replay {
        /// A complete .vkr captured with LARP_REPLAY_CAPTURE.
        capture: PathBuf,
        /// New directory for raw samples, metadata and HLSL.
        #[arg(long)]
        out: PathBuf,
        /// Trusted local compute DXIL. Defaults to the tiled version of the same shader.
        #[arg(long)]
        candidate: Option<PathBuf>,
        /// Even number of ABBA/BAAB blocks in each of A/A and A/B.
        #[arg(long, default_value_t = 24)]
        blocks: u32,
    },
    /// Summarise one PE image: headers, sections, imports, TLS, build id.
    Inspect {
        file: PathBuf,
        /// List every imported function.
        #[arg(long)]
        imports: bool,
        /// List every exported function.
        #[arg(long)]
        exports: bool,
    },
    /// Aggregate the imports of every PE image under the given paths and
    /// show which ones our runtime covers. Defaults to the game directory
    /// (`LARP_GAME_DIR`).
    Census {
        paths: Vec<PathBuf>,
        /// Do not count host pass-through as covered.
        #[arg(long)]
        strict: bool,
        /// List every missing `dll!function`, most used first.
        #[arg(long)]
        missing: bool,
    },
    /// List the `dll!export` pairs an import library describes.
    LibExports {
        lib: PathBuf,
        /// List every export, not just per-DLL counts.
        #[arg(long)]
        list: bool,
    },
    /// Find shader containers in files or directories (also inside engine
    /// archives, if uncompressed) and report their layout.
    ShaderInfo {
        paths: Vec<PathBuf>,
        /// Print one line per container found.
        #[arg(long)]
        verbose: bool,
        /// Also list the decoded native instructions (implies --verbose).
        #[arg(long)]
        disasm: bool,
    },
    /// Run every shader found (containers, SGD5 files) through the
    /// translator and report what it cannot handle yet.
    Translate {
        paths: Vec<PathBuf>,
        /// Measure original translations without loading replacements or a device.
        #[arg(long, requires = "profile", conflicts_with_all = ["pipelines", "list"])]
        digests: Option<PathBuf>,
        #[arg(long, requires = "digests", conflicts_with_all = ["pipelines", "list"])]
        profile: Option<String>,
        #[arg(long, hide = true, requires = "digests")]
        promoted_only: bool,
        #[arg(long, hide = true, requires = "digests")]
        reverse: bool,
        /// Check emitted DXIL with dxil.dll's validator (`LARP_DXIL`,
        /// else the newest Windows SDK's).
        #[arg(long)]
        validate: bool,
        /// Also create a host D3D12 pipeline for each emitted shader.
        #[arg(long)]
        pipelines: bool,
        /// Print one line per program and outcome.
        #[arg(long)]
        list: bool,
        /// Worker threads (default: every logical core; with --pipelines
        /// 3/4 of them, 2 to 24, fewer on low commit headroom).
        #[arg(long)]
        jobs: Option<usize>,
    },
    /// Generate and check all release translation profiles in isolated workers.
    ShaderManifest {
        paths: Vec<PathBuf>,
        #[arg(long)]
        out: PathBuf,
        #[arg(long)]
        check: bool,
        #[arg(long)]
        jobs: Option<usize>,
        /// Reuse successful DXIL checks across runs in a trusted local file
        /// (defaults to LARP_DXIL_VALIDATE_CACHE, otherwise this run only).
        #[arg(long, value_name = "PATH", conflicts_with = "worker")]
        validation_cache: Option<PathBuf>,
        #[arg(long, hide = true)]
        worker: Option<String>,
        #[arg(long, hide = true, requires = "worker")]
        validated_cache: Option<PathBuf>,
    },
    /// Verify the embedded translation manifest and optionally compare a prior set.
    ShaderKey {
        #[arg(long)]
        diff: Option<PathBuf>,
        #[arg(long, requires = "diff")]
        require_equal: bool,
    },
    /// Pre-warm the gameplay disk shader cache (`LARP_CACHE_DIR/shaders`)
    /// using the exact same host device limits and cache key as `gtakaliw run`.
    PrepareShaders {
        paths: Vec<PathBuf>,
        /// Match the console selected for gameplay.
        #[arg(long, value_enum, default_value_t = Console::SeriesX)]
        console: Console,
        /// Also warm host D3D12 pipelines for each translated shader (alias for full).
        #[arg(long, conflicts_with = "prepare_mode")]
        pipelines: bool,
        /// Choose offline preparation. Without either flag, only translate shaders.
        #[arg(long, value_enum)]
        prepare_mode: Option<translate::PrepareMode>,
        /// Worker threads. Pipeline checks default to 3/4 of logical CPUs,
        /// capped at 24 (8 on AMD). Low memory can reduce concurrency.
        #[arg(long)]
        jobs: Option<usize>,
    },
    /// Prepare, map and bind a title executable; with --execute, run it.
    Run {
        exe: PathBuf,
        /// What unimplemented imports do when called.
        #[arg(long, value_enum, default_value_t = Unimplemented::Trap)]
        unimplemented: Unimplemented,
        /// Disable host pass-through (everything must be implemented by us).
        #[arg(long)]
        strict: bool,
        /// Actually start the title. Without it, stop after binding.
        #[arg(long)]
        execute: bool,
        /// The console model the title sees (device type, memory).
        #[arg(long, value_enum, default_value_t = Console::SeriesX)]
        console: Console,
        /// Target in MB for lowering texture and geometry category budgets,
        /// relative to the console's streaming pool. The native total pool
        /// stays available for required loads. The title drops levels to fit
        /// the category targets.
        #[arg(long, value_name = "MB")]
        stream_budget: Option<u64>,
        /// The budget of the card's memory the layer goes by, in MB, in
        /// place of the system's where it is lower: for a card other
        /// programs share, or to run as a smaller card.
        #[arg(long, value_name = "MB")]
        card_budget: Option<u64>,
        /// Arguments for the title, after `--` (it reads the whole command
        /// line; a title that relaunches itself passes some).
        #[arg(last = true)]
        title_args: Vec<String>,
    },
    /// Show the paths the environment gives (`LARP_GAME_DIR`,
    /// `LARP_CACHE_DIR`, `LARP_DATA_DIR`) and check them.
    Config,
    /// Configure the NVIDIA shader heap for GTAKaliw.
    /// Returns 0 on success, 1 on failure, 2 if administrator rights are
    /// required, or 3 if no NVIDIA driver settings are available.
    // VILauncher reports the hyphenated spelling (#668).
    #[command(visible_alias = "nv-profile")]
    Nvprofile,
}

#[derive(Clone, Copy, ValueEnum)]
enum Unimplemented {
    Trap,
    Zero,
}

#[derive(Clone, Copy, ValueEnum)]
enum Console {
    SeriesX,
    SeriesS,
}

fn main() -> std::process::ExitCode {
    use std::process::ExitCode;
    if let Some(ended) = native::started() {
        return ended;
    }
    match run_whole() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("Error: {error:?}");
            ExitCode::FAILURE
        }
    }
}

/// Begun by a game that ends (`native/crates/hustler-pc/src/panels/online_host.rs`): the two must not run at once.
fn after_the_one_before() {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject};
    const AFTER: &str = "GTA6_AFTER_PID";
    let Ok(pid) = std::env::var(AFTER) else { return };
    // SAFETY: nothing ran before this, so no thread of ours is there yet.
    unsafe { std::env::remove_var(AFTER) };
    let Ok(pid) = pid.trim().parse() else { return };
    // SAFETY: a process that is only waited for, and its handle is closed once.
    unsafe {
        let before = OpenProcess(PROCESS_SYNCHRONIZE, 0, pid);
        if !before.is_null() {
            WaitForSingleObject(before, 60_000);
            CloseHandle(before);
        }
    }
}

fn run_whole() -> Result<()> {
    after_the_one_before();
    if steam::waited() {
        return Ok(());
    }
    let began = game_folder::Began::now();
    // SAFETY: nothing ran before this, so no thread of ours is there yet.
    let switches = unsafe { envfile::apply() };
    // SAFETY: as above.
    let alone = unsafe { game_folder::alone() };
    // SAFETY: as above.
    let moved = unsafe { game_folder::one_place() };
    let mut cli = match alone {
        Some(line) => Cli::try_parse_from(line),
        None => Cli::try_parse(),
    };
    // SAFETY: as above.
    let started = unsafe { start_options(&mut cli) };
    #[cfg(windows)]
    tune_allocator();
    larp_gpu::overlay::set_version(env!("CARGO_PKG_VERSION"));
    larp_core::logging::init();
    struct LogFlushGuard;
    impl Drop for LogFlushGuard {
        fn drop(&mut self) {
            larp_core::logging::flush();
        }
    }
    let _log_flush = LogFlushGuard;
    // The baseline launcher inspects this marker before starting a v3 binary
    // on older CPUs. Leave custom builds targeting a lower baseline alone.
    #[cfg(all(
        target_arch = "x86_64",
        target_feature = "avx2",
        target_feature = "bmi1",
        target_feature = "bmi2",
        target_feature = "f16c",
        target_feature = "fma",
        target_feature = "lzcnt",
        target_feature = "movbe",
        target_feature = "popcnt",
        target_feature = "sse4.2",
        target_feature = "cmpxchg16b",
    ))]
    std::hint::black_box("GTAKALIW-CPU:x86-64-v3;");
    // Logs the whole marker so link-time optimisation cannot drop its text.
    tracing::info!(
        version = env!("CARGO_PKG_VERSION"),
        build = std::hint::black_box(BUILD_ID),
        "GTAKaliw build"
    );
    for what in &moved {
        tracing::info!("one place for every start: {what}");
    }
    if !switches.is_empty() {
        tracing::info!(switches = switches.join(" "), "switches from gta6.env");
    }
    larp_tracy::thread_name("larp-main");
    larp_tracy::wait_for_profiler();
    if !started.changed.is_empty() {
        tracing::info!(changed = started.changed.join(", "), "start options from settings.ini");
    }
    let cli = cli.unwrap_or_else(|error| {
        larp_core::logging::flush();
        error.exit()
    });
    match cli.command {
        #[cfg(feature = "replay")]
        Command::ReplayTables { capture, out, iterations, workers } => {
            larp_gpu::tablefill::replay::run(&capture, &out, iterations, workers)
                .map_err(anyhow::Error::msg)
        }
        #[cfg(feature = "replay")]
        Command::Replay { capture, out, candidate, blocks } => {
            larp_gpu::sharpen::replay::run(&capture, &out, candidate.as_deref(), blocks)
                .map_err(anyhow::Error::msg)
        }
        Command::Inspect {
            file,
            imports,
            exports,
        } => inspect::run(&file, imports, exports),
        Command::Census {
            paths,
            strict,
            missing,
        } => census::run(paths, strict, missing),
        Command::LibExports { lib, list } => inspect::lib_exports(&lib, list),
        Command::ShaderInfo {
            paths,
            verbose,
            disasm,
        } => shader::run(paths, verbose || disasm, disasm),
        Command::Translate {
            paths,
            digests,
            profile,
            promoted_only,
            reverse,
            validate,
            pipelines,
            list,
            jobs,
        } => {
            if let (Some(out), Some(profile)) = (digests, profile) {
                let options = translate::digests::CollectOptions {
                    validated_cache: None,
                    validate,
                    jobs: jobs.unwrap_or_else(|| {
                        std::thread::available_parallelism().map_or(4, usize::from)
                    }),
                    promoted_only,
                    reverse,
                };
                return translate::digests::run(paths, &out, &profile, options);
            }
            // `LARP_VIEW_LIMIT=<null slot>`: translate as on a host whose view heap is capped
            // there, with the end of the title's slots that follows from it.
            if let Some(n) = std::env::var("LARP_VIEW_LIMIT").ok().and_then(|v| v.parse().ok()) {
                larp_hle::translate_as_host(n);
            }
            if pipelines {
                larp_loader::report_unhandled_crashes();
            }
            translate::run(paths, validate, pipelines, list, jobs)
        }
        Command::ShaderManifest { paths, out, check, jobs, validation_cache, worker, validated_cache } => {
            if let Some(profile) = worker {
                anyhow::ensure!(check, "worker requires --check");
                return shader_manifest::check_profile(
                    &paths,
                    &profile,
                    jobs.unwrap_or(2),
                    &out,
                    validated_cache.as_deref(),
                )
                .map(|_| ());
            }
            let validation_cache = validation_cache.or_else(|| {
                std::env::var_os("LARP_DXIL_VALIDATE_CACHE")
                    .filter(|path| !path.is_empty())
                    .map(PathBuf::from)
            });
            shader_manifest::run(paths, out, check, jobs, validation_cache)
        }
        Command::ShaderKey { diff, require_equal } => shader_manifest::key(diff, require_equal),
        Command::PrepareShaders {
            paths,
            console,
            pipelines,
            prepare_mode,
            jobs,
        } => {
            use translate::PrepareMode;
            // Include the faulting module in the launcher's current-run diagnostics.
            larp_loader::report_unhandled_crashes();
            let mode = prepare_mode.unwrap_or(if pipelines { PrepareMode::Full } else { PrepareMode::Fast });
            if matches!(console, Console::SeriesS) {
                larp_gpu::console::set(larp_gpu::console::Console::SeriesS);
            }
            translate::prepare_shaders(paths, mode, jobs)
        }
        Command::Run {
            exe,
            unimplemented,
            strict,
            execute,
            console,
            stream_budget,
            card_budget,
            title_args,
        } => {
            if execute {
                game_folder::starts(&exe);
                // SAFETY: no mod is loaded and the title is not there yet; our own threads only write the log.
                unsafe { game_folder::enter(&exe, &began, &mods::mod_dirs()) };
            }
            // The native renderer draws. What follows is for developers and tests: the translating one.
            #[cfg(windows)]
            if execute && std::env::var("LARP_TRANSLATING_RENDERER").map_or(true, |v| v.trim() != "1") {
                let console = match console {
                    Console::SeriesX => "series-x",
                    Console::SeriesS => "series-s",
                };
                let skip_intro = title_args.iter().any(|arg| arg == larp_hle::settings::startup::SKIP_INTRO);
                native::play(&native::Run { exe: &exe, console, stream_budget, settings: &settings_ini(&exe), skip_intro });
                return Ok(());
            }
            // Mods load before the title is mapped and started, as LarpCity's do.
            if execute {
                #[cfg(windows)]
                tune_process_priority();
                mods::start_ultrawide(exe.parent(), &settings_ini(&exe));
                mods::load_mods();
            }
            run::run(&exe, unimplemented, strict, execute, console, stream_budget, card_budget, &title_args)
        }
        Command::Config => show_config(),
        Command::Nvprofile => {
            let status = larp_hle::nvprofile::command();
            larp_core::logging::flush();
            std::process::exit(status)
        }
    }
}

/// The settings file of the title started from `exe`.
fn settings_ini(exe: &std::path::Path) -> PathBuf {
    let dir = exe.parent().filter(|dir| !dir.as_os_str().is_empty()).unwrap_or(std::path::Path::new("."));
    larp_core::Config::load().map(|cfg| translate::settings_path(&cfg, &[dir.to_path_buf()])).unwrap_or_default()
}

/// Puts the player's start options (`larp_hle::settings::startup`) into the
/// environment and the command, for a run of the title and for the shader
/// preparation, whose cache key has to be the one of the run.
///
/// # Safety
/// As `startup::apply`.
unsafe fn start_options(cli: &mut Result<Cli, clap::Error>) -> larp_hle::settings::startup::Started {
    use larp_hle::settings::startup::{self, Arguments};
    let Ok(cli) = cli else { return Default::default() };
    match &mut cli.command {
        Command::Run { exe, execute: true, stream_budget, title_args, .. } => {
            let given = Arguments { stream_budget: *stream_budget, title: std::mem::take(title_args) };
            // SAFETY: the caller's promise.
            let started = unsafe { startup::apply(&settings_ini(exe), given) };
            *stream_budget = started.arguments.stream_budget;
            title_args.clone_from(&started.arguments.title);
            started
        }
        Command::PrepareShaders { paths, .. } => {
            let Ok(cfg) = larp_core::Config::load() else { return Default::default() };
            // SAFETY: as above.
            unsafe { startup::apply(&translate::settings_path(&cfg, paths), Arguments::default()) }
        }
        _ => Default::default(),
    }
}

#[cfg(any(windows, test))]
const ABOVE_NORMAL_PRIORITY_CLASS: u32 = 0x0000_8000;
#[cfg(any(windows, test))]
const HIGH_PRIORITY_CLASS: u32 = 0x0000_0080;

#[cfg(any(windows, test))]
fn parse_process_priority(raw: Option<&str>) -> Option<(&'static str, u32)> {
    let value = raw.map(str::trim).unwrap_or("");
    if value.is_empty() {
        return Some(("above_normal", ABOVE_NORMAL_PRIORITY_CLASS));
    }
    match value.to_ascii_lowercase().as_str() {
        "above_normal" | "above" | "1" | "on" | "true" => {
            Some(("above_normal", ABOVE_NORMAL_PRIORITY_CLASS))
        }
        "high" => Some(("high", HIGH_PRIORITY_CLASS)),
        "normal" | "0" | "off" | "false" => None,
        other => {
            tracing::warn!(
                value = other,
                "process priority: unknown LARP_PROCESS_PRIORITY, falling back to above_normal"
            );
            Some(("above_normal", ABOVE_NORMAL_PRIORITY_CLASS))
        }
    }
}

#[cfg(windows)]
fn tune_process_priority() {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentProcess() -> *mut std::ffi::c_void;
        fn SetPriorityClass(process: *mut std::ffi::c_void, priority_class: u32) -> i32;
    }

    let raw = std::env::var("LARP_PROCESS_PRIORITY").ok();
    let Some((label, class)) = parse_process_priority(raw.as_deref()) else {
        tracing::info!(
            class = "normal",
            "process priority: keeping Windows priority class (LARP_PROCESS_PRIORITY)"
        );
        return;
    };
    let ok = unsafe { SetPriorityClass(GetCurrentProcess(), class) != 0 };
    tracing::info!(
        class = label,
        ok,
        "process priority: set Windows priority class (LARP_PROCESS_PRIORITY)"
    );
}

fn show_config() -> Result<()> {
    let cfg = larp_core::Config::load()?;
    let game = match &cfg.game_dir {
        Some(p) if p.exists() => format!("{}", p.display()),
        Some(p) => format!("{}  (does not exist)", p.display()),
        None => "(not set)".to_owned(),
    };
    println!("game_dir    : {game}");
    println!("cache_dir   : {}", cfg.cache_dir.display());
    println!("data_dir    : {}", cfg.data_dir.display());
    for p in cfg.game_dir.iter().chain([&cfg.cache_dir, &cfg.data_dir]) {
        if let Err(e) = larp_core::ensure_outside_repo(p) {
            println!("POLICY VIOLATION: {e}");
        }
    }
    Ok(())
}

/// Paths given on the command line, or the game directory (`LARP_GAME_DIR`).
pub(crate) fn default_paths(paths: Vec<PathBuf>) -> Result<Vec<PathBuf>> {
    if !paths.is_empty() {
        return Ok(paths);
    }
    let game = larp_core::Config::load()?.game_dir;
    anyhow::ensure!(game.is_some(), "no paths given and LARP_GAME_DIR is not set");
    Ok(game.into_iter().collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::error::ErrorKind;

    #[test]
    fn digest_flags_are_paired() {
        for args in [
            vec!["gtakaliw", "translate", "--profile", "amd"],
            vec!["gtakaliw", "translate", "--promoted-only"],
            vec!["gtakaliw", "translate", "--reverse"],
            vec!["gtakaliw", "translate", "--digests", "out"],
            vec!["gtakaliw", "translate", "--digests", "out", "--profile", "amd", "--list"],
            vec!["gtakaliw", "translate", "--digests", "out", "--profile", "amd", "--pipelines"],
            vec!["gtakaliw", "shader-key", "--require-equal"],
        ] {
            assert!(Cli::try_parse_from(args).is_err());
        }
        let args = ["gtakaliw", "translate", "--digests", "out", "--profile", "amd"];
        assert!(matches!(Cli::try_parse_from(args).unwrap().command, Command::Translate {
            promoted_only: false, reverse: false, ..
        }));
        let child = Cli::try_parse_from(args.into_iter().chain(["--promoted-only", "--reverse"])).unwrap();
        assert!(matches!(child.command, Command::Translate {
            promoted_only: true, reverse: true, validate: false, ..
        }));
    }

    #[test]
    fn legacy_translate_dispatch_is_unchanged() {
        let cli = Cli::try_parse_from(["gtakaliw", "translate", "--list", "--pipelines"]).unwrap();
        assert!(matches!(cli.command, Command::Translate {
            digests: None, profile: None, list: true, pipelines: true, ..
        }));
    }

    #[test]
    fn nvprofile_answers_to_nv_profile_too() {
        for name in ["nvprofile", "nv-profile"] {
            let cli = Cli::try_parse_from(["gtakaliw", name]).unwrap_or_else(|e| panic!("{name}: {e}"));
            assert!(matches!(cli.command, Command::Nvprofile), "{name}");
            let help = Cli::try_parse_from(["gtakaliw", name, "--help"]).err().expect("subcommand help");
            assert_eq!(help.kind(), ErrorKind::DisplayHelp, "{name}");
            assert!(help.to_string().contains("GTAKaliw"), "{help}");
        }
        assert!(Cli::try_parse_from(["gtakaliw", "nv_profile"]).is_err());
    }

    #[test]
    fn nvprofile_alias_is_visible_in_help() {
        let help = Cli::try_parse_from(["gtakaliw", "--help"]).err().expect("top-level help");
        assert_eq!(help.kind(), ErrorKind::DisplayHelp);
        let text = help.to_string();
        assert!(text.split_whitespace().any(|word| word == "nvprofile"), "{text}");
        assert!(text.contains("nv-profile"), "{text}");
    }

    #[test]
    fn process_priority_parser_defaults_to_above_normal_and_supports_overrides() {
        assert_eq!(parse_process_priority(None), Some(("above_normal", ABOVE_NORMAL_PRIORITY_CLASS)));
        assert_eq!(parse_process_priority(Some("")), Some(("above_normal", ABOVE_NORMAL_PRIORITY_CLASS)));
        assert_eq!(parse_process_priority(Some("  ")), Some(("above_normal", ABOVE_NORMAL_PRIORITY_CLASS)));
        for v in ["above_normal", "ABOVE", "1", "on", "true"] {
            assert_eq!(parse_process_priority(Some(v)), Some(("above_normal", ABOVE_NORMAL_PRIORITY_CLASS)), "{v}");
        }
        assert_eq!(parse_process_priority(Some("high")), Some(("high", HIGH_PRIORITY_CLASS)));
        assert_eq!(parse_process_priority(Some("HIGH")), Some(("high", HIGH_PRIORITY_CLASS)));
        for v in ["normal", "0", "off", "false", "OFF"] {
            assert_eq!(parse_process_priority(Some(v)), None, "{v}");
        }
        assert_eq!(
            parse_process_priority(Some("unknown_value")),
            Some(("above_normal", ABOVE_NORMAL_PRIORITY_CLASS))
        );
    }
}
