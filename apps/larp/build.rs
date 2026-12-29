//! Exports the two data symbols the D3D12 loader reads to pick the Agility
//! SDK's runtime (`src/agility.rs`), and compiles the replacement shaders.
//!
//! The replacement shaders (`shaders/replace/`, its `README.md`) are loaded
//! by the layer from `target/shader-replace/`, compiled. They are compiled
//! here so that no build of the program leaves them out or behind their
//! sources: each `<16 hex>.<stage>.hlsl` into `<16 hex>.<stage>.dxil` when
//! that is missing or older than the source or than any include (`*.hlsli`,
//! `*.h` under `shaders/`); and a `.views` or `.interface` file beside a
//! source is copied beside the output. A file that fails, or is misnamed,
//! fails the build.
//!
//! The compiler is dxc: the one `DXC` names, else on a Windows host the
//! newest of the Windows Kits, else `dxc` on the path. Flags: `-O3` (dxc's
//! default, stated), plus a separate -Od tiled-shadow variant for affected
//! Blackwell drivers. Validation is on and also writes the container's hash
//! (native D3D12 refuses a container without one outside developer mode);
//! `-Qstrip_reflect` drops the reflection part, which no runtime reads.
//!
//! The script runs again when anything under `shaders/` changes, and when
//! the output folder does: a compiled file taken out of it (to see a fault
//! go with a replacement) is put back by the next build. A build that
//! wrote into that folder is therefore followed by one more run of the
//! script, which writes nothing.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::SystemTime;

#[path = "build_support/shader_output.rs"]
mod shader_output;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=build_support/shader_output.rs");
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        println!("cargo:rustc-link-arg-bins=/EXPORT:D3D12SDKVersion,DATA");
        println!("cargo:rustc-link-arg-bins=/EXPORT:D3D12SDKPath,DATA");
        embed_icon();
    }
    set_old_name_aside();
    replacements();
    ensure_runtimes();
    stage_setup_tool();
    vimp();
    starter();
    native_renderer();
    build_id();
}

/// The program was `gtakaliw.exe` until 2026-12-29. AmericasLauncher goes on starting the program it
/// found at first as long as that file is there, and looks for a new one only when it is not. So the
/// old one gets another name, and what starts is what was built.
fn set_old_name_aside() {
    let Some(old) = profile_dir().map(|dir| dir.join("gtakaliw.exe")).filter(|old| old.is_file()) else {
        return;
    };
    let aside = old.with_extension("exe.old");
    let _ = std::fs::remove_file(&aside);
    if let Err(e) = std::fs::rename(&old, &aside) {
        println!(
            "cargo:warning=GTAKaliw: {} is the last version, and a launcher may start it instead of GTA6.exe. Close the game and delete it ({e}).",
            old.display()
        );
    }
}

fn rc_exe() -> PathBuf {
    if let Some(named) = std::env::var_os("RC").filter(|d| !d.is_empty()) {
        return named.into();
    }
    #[cfg(windows)]
    {
        let kits = Path::new(r"C:\Program Files (x86)\Windows Kits\10\bin");
        let mut found: Vec<PathBuf> = std::fs::read_dir(kits)
            .into_iter()
            .flatten()
            .flatten()
            .map(|version| version.path().join("x64").join("rc.exe"))
            .filter(|exe| exe.is_file())
            .collect();
        found.sort();
        if let Some(newest) = found.pop() {
            return newest;
        }
    }
    "rc.exe".into()
}

/// Compiles and links the GTAKaliw icon and PE version metadata into
/// `GTA6.exe` on MSVC builds without adding external build dependencies.
fn embed_icon() {
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().nth(2).unwrap();
    let icon = repo.join("assets").join("gtakaliw.ico");
    println!("cargo:rerun-if-changed={}", icon.display());
    println!("cargo:rerun-if-env-changed=RC");
    if !icon.is_file() {
        return;
    }
    let out_dir = PathBuf::from(std::env::var_os("OUT_DIR").expect("Cargo sets OUT_DIR"));
    let rc_path = out_dir.join("gtakaliw.rc");
    let res_path = out_dir.join("gtakaliw.res");
    let icon_escaped = icon.display().to_string().replace('\\', "\\\\");
    let ver = env!("CARGO_PKG_VERSION");
    let mut parts = ver.split('.').map(|p| p.parse::<u32>().unwrap_or(0));
    let (maj, min, pat) = (
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
    );
    let rc_src = format!(
        "1 ICON \"{icon_escaped}\"\n\
         1 VERSIONINFO\n\
         FILEVERSION {maj},{min},{pat},0\n\
         PRODUCTVERSION {maj},{min},{pat},0\n\
         FILEFLAGSMASK 0x3fL\n\
         FILEFLAGS 0x0L\n\
         FILEOS 0x40004L\n\
         FILETYPE 0x1L\n\
         FILESUBTYPE 0x0L\n\
         BEGIN\n\
           BLOCK \"StringFileInfo\"\n\
           BEGIN\n\
             BLOCK \"040904B0\"\n\
             BEGIN\n\
               VALUE \"CompanyName\", \"Kaliw\\0\"\n\
               VALUE \"FileDescription\", \"Grand Theft Auto VI\\0\"\n\
               VALUE \"FileVersion\", \"{ver}\\0\"\n\
               VALUE \"InternalName\", \"GTA6\\0\"\n\
               VALUE \"OriginalFilename\", \"GTA6.exe\\0\"\n\
               VALUE \"ProductName\", \"Grand Theft Auto VI\\0\"\n\
               VALUE \"ProductVersion\", \"{ver}\\0\"\n\
             END\n\
           END\n\
           BLOCK \"VarFileInfo\"\n\
           BEGIN\n\
             VALUE \"Translation\", 0x0409, 1200\n\
           END\n\
         END\n"
    );
    if let Err(e) = std::fs::write(&rc_path, rc_src) {
        println!("cargo:warning=GTAKaliw: could not write icon resource script ({e})");
        return;
    }
    let compiler = rc_exe();
    match Command::new(&compiler)
        .args(["/nologo", "/fo"])
        .arg(&res_path)
        .arg(&rc_path)
        .output()
    {
        Ok(out) if out.status.success() && res_path.is_file() => {
            println!("cargo:rustc-link-arg-bins={}", res_path.display());
        }
        Ok(out) => {
            let err = String::from_utf8_lossy(&out.stderr);
            let out_txt = String::from_utf8_lossy(&out.stdout);
            println!(
                "cargo:warning=GTAKaliw: rc.exe failed ({} {})",
                err.trim(),
                out_txt.trim()
            );
        }
        Err(e) => {
            println!(
                "cargo:warning=GTAKaliw: could not run {} to embed exe icon ({e})",
                compiler.display()
            );
        }
    }
}

/// Embeds `GTAKALIW_BUILD_ID` (falling back to `VODKA_BUILD_ID`, then `dev`)
/// as `BUILD_ID` in `main.rs`.
fn build_id() {
    println!("cargo:rerun-if-env-changed=GTAKALIW_BUILD_ID");
    println!("cargo:rerun-if-env-changed=VODKA_BUILD_ID");
    let id = std::env::var("GTAKALIW_BUILD_ID")
        .ok()
        .filter(|v| !v.is_empty())
        .or_else(|| std::env::var("VODKA_BUILD_ID").ok().filter(|v| !v.is_empty()));
    println!("cargo:rustc-env=GTAKALIW_BUILD_ID={}", id.as_deref().unwrap_or("dev"));
}

/// A replacement's stage names and dxc's target profiles.
const STAGES: [(&str, &str); 4] = [("compute", "cs_6_6"), ("pixel", "ps_6_6"), ("vertex", "vs_6_6"), ("mesh", "ms_6_6")];

/// The target profile of a file named `<16 hex>.<stage>` (without its
/// extension); `None` for any other name.
fn profile(name: &str) -> Option<&'static str> {
    let (hash, stage) = name.split_once('.')?;
    if hash.len() != 16 || !hash.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) {
        return None;
    }
    STAGES.iter().find(|(s, _)| *s == stage).map(|(_, p)| *p)
}

fn modified(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

/// The newest include under `dir`, by modification time.
fn newest_include(dir: &Path, newest: &mut Option<SystemTime>) {
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() {
            newest_include(&path, newest);
        } else if matches!(path.extension().and_then(|e| e.to_str()), Some("hlsli" | "h")) {
            *newest = (*newest).max(modified(&path));
        }
    }
}

fn dxc() -> PathBuf {
    if let Some(named) = std::env::var_os("DXC").filter(|d| !d.is_empty()) {
        return named.into();
    }
    #[cfg(windows)]
    {
        let kits = Path::new(r"C:\Program Files (x86)\Windows Kits\10\bin");
        let mut found: Vec<PathBuf> = std::fs::read_dir(kits)
            .into_iter()
            .flatten()
            .flatten()
            .map(|version| version.path().join("x64").join("dxc.exe"))
            .filter(|exe| exe.is_file())
            .collect();
        found.sort();
        if let Some(newest) = found.pop() {
            return newest;
        }
    }
    "dxc".into()
}

/// One file compiled; written beside the output and renamed, so a reader
/// never sees half a file, and on failure the old output stays.
fn compile(dxc: &Path, from: &Path, to: &Path, profile: &str, opt: &str) -> Result<(), String> {
    let part = to.with_extension("dxil.part");
    let run = Command::new(dxc)
        .args(["-nologo", "-T", profile, "-E", "main", "-HV", "2021", opt, "-Qstrip_reflect"])
        .arg(from)
        .arg("-Fo")
        .arg(&part)
        .output()
        .map_err(|e| format!("dxc ({}) did not start: {e}; name the compiler in DXC", dxc.display()))?;
    if !run.status.success() {
        return Err(format!("{}:\n{}", from.display(), String::from_utf8_lossy(&run.stderr)));
    }
    std::fs::rename(&part, to).map_err(|e| format!("{}: {e}", to.display()))
}

/// Locates `<profile>` (`target\release`, `target\debug`, etc.) from `OUT_DIR`.
fn profile_dir() -> Option<PathBuf> {
    let cargo_out = PathBuf::from(std::env::var_os("OUT_DIR").expect("Cargo sets OUT_DIR"));
    // Classic Cargo: <profile>/build/larp-<hash>/out
    // Newer Cargo build-dir layout: <profile>/build/larp/<hash>/out
    cargo_out
        .ancestors()
        .skip(1)
        .find(|p| p.ends_with("build"))
        .and_then(Path::parent)
        .map(Path::to_path_buf)
}

/// Downloads and verifies the required Windows runtime DLLs beside
/// `GTA6.exe` on release builds when missing.
fn ensure_runtimes() {
    println!("cargo:rerun-if-env-changed=GTAKALIW_SKIP_RUNTIMES");
    if !cfg!(windows)
        || std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows")
        || std::env::var("PROFILE").as_deref() != Ok("release")
        || std::env::var("GTAKALIW_SKIP_RUNTIMES").as_deref() == Ok("1")
    {
        return;
    }
    let Some(bin) = profile_dir() else {
        return;
    };
    const SENTINELS: [&str; 9] = [
        "D3D12/D3D12Core.dll",
        "SDL3.dll",
        "dlss/nvngx_dlss.dll",
        "dlss/nvngx_dlssd.dll",
        "dlss/nvngx_latewarp.dll",
        "streamline/sl.interposer.dll",
        "mfg/MFGUnlocker.dll",
        "fsr/amd_fidelityfx_loader_dx12.dll",
        "xess/libxess.dll",
    ];
    if SENTINELS.iter().all(|rel| bin.join(rel).is_file()) {
        return;
    }
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().nth(2).unwrap();
    let script = repo.join("scripts").join("get-runtimes.ps1");
    if !script.is_file() {
        return;
    }
    let run = Command::new("powershell.exe")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-File",
        ])
        .arg(&script)
        .arg("-Destination")
        .arg(&bin)
        .args(["-Components", "D3D12,DLSS,DLSSRR,DLSSLATEWARP,Streamline,MFG,FSR,XeSS,SDL3"])
        .output();
    match run {
        Ok(out) if out.status.success() => {}
        Ok(out) => {
            let err = String::from_utf8_lossy(&out.stderr);
            let detail = err.lines().next().unwrap_or("see scripts/get-runtimes.ps1");
            println!(
                "cargo:warning=GTAKaliw: automatic runtime download failed ({detail}). Run `scripts\\get-runtimes.ps1 -Destination \"{}\"` manually.",
                bin.display()
            );
        }
        Err(e) => {
            println!(
                "cargo:warning=GTAKaliw: could not start powershell.exe to download runtimes ({e}). Run `scripts\\get-runtimes.ps1 -Destination \"{}\"` manually.",
                bin.display()
            );
        }
    }
}

/// Copies the pre-launch configurator (`GTAKaliw-Setup.cmd` and helper scripts)
/// beside `GTA6.exe` on Windows release builds so users can pick resolution
/// and manage runtimes before opening the game.
fn stage_setup_tool() {
    if !cfg!(windows)
        || std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows")
        || std::env::var("PROFILE").as_deref() != Ok("release")
    {
        return;
    }
    let Some(bin) = profile_dir() else {
        return;
    };
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().nth(2).unwrap();
    let files = [
        ("GTAKaliw-Setup.cmd", "GTAKaliw-Setup.cmd"),
        ("scripts/gtakaliw-setup.ps1", "scripts/gtakaliw-setup.ps1"),
        ("scripts/get-runtimes.ps1", "scripts/get-runtimes.ps1"),
    ];
    for (src_rel, dst_rel) in files {
        let src = repo.join(src_rel);
        println!("cargo:rerun-if-changed={}", src.display());
        if !src.is_file() {
            continue;
        }
        let dst = bin.join(dst_rel);
        if let Some(parent) = dst.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Err(e) = std::fs::copy(&src, &dst) {
            println!("cargo:warning=GTAKaliw: could not stage {} ({e})", dst.display());
        }
    }
}

/// The loader checks beside the executable and two directories above it.
/// Only the usual `target/<triple>/<profile>` layout reaches the packager's
/// shader folder that way. Stage the same files beside other Cargo builds.
fn stage_replacements(out: &Path, built: &[PathBuf]) {
    let Some(bin) = profile_dir() else {
        println!("cargo:warning=Cannot locate the profile folder from OUT_DIR");
        return;
    };
    if bin.ancestors().nth(2) == out.parent() {
        return;
    }
    let dir = bin.join("shader-replace");
    println!("cargo:rerun-if-changed={}", dir.display());
    let stage = |dir: &Path, files: &[PathBuf]| {
        if !shader_output::stage(dir, files).unwrap_or_else(|e| panic!("{}: {e}", dir.display())) {
            println!("cargo:warning=Leaving custom shader folder intact: {}", dir.display());
            return false;
        }
        true
    };
    if stage(&dir, built) {
        let sidecar = out.join("nvidia-od").join("191ecaed66eea3b1.compute.dxil");
        if sidecar.is_file() {
            stage(&dir.join("nvidia-od"), &[sidecar]);
        }
    }
}

// The output directory is locked across builds. Within a build every job
// owns a distinct destination (and staging file). Limit parallel DXC memory
// use even on large machines, and keep cargo -j1 serial.
fn compile_pending(jobs: Vec<(&Path, PathBuf, &str, &str)>, failed: &mut Vec<String>) {
    if jobs.is_empty() {
        return;
    }
    let compiler = dxc();
    let workers = std::env::var("NUM_JOBS")
        .ok()
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(1)
        .clamp(1, 4)
        .min(jobs.len());
    let queue = std::sync::Mutex::new(jobs.into_iter());
    let worker = || {
        std::iter::from_fn(|| queue.lock().unwrap().next())
            .filter_map(|(from, to, profile, opt)| compile(&compiler, from, &to, profile, opt).err())
            .collect::<Vec<_>>()
    };
    std::thread::scope(|scope| {
        let others: Vec<_> = (1..workers).map(|_| scope.spawn(worker)).collect();
        failed.extend(worker());
        for handle in others {
            failed.extend(handle.join().unwrap());
        }
    });
    failed.sort_unstable();
}

fn replacements() {
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().nth(2).unwrap();
    let shaders = repo.join("shaders");
    let sources = shaders.join("replace");
    let out = repo.join("target").join("shader-replace");
    println!("cargo:rerun-if-changed={}", shaders.display());
    println!("cargo:rerun-if-changed={}", out.display());
    println!("cargo:rerun-if-env-changed=DXC");
    let Ok(entries) = std::fs::read_dir(&sources) else {
        return;
    };
    let mut files: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    files.sort();
    std::fs::create_dir_all(&out).unwrap_or_else(|e| panic!("{}: {e}", out.display()));
    // Debug, release and cross-target builds share this output, even with
    // separate Cargo target directories. Serialize the freshness check and
    // publication so another build cannot rename the same DXC staging file.
    let guard = std::fs::File::options().create(true).truncate(false).read(true).write(true)
        .open(repo.join("target").join("shader-replace.lock"))
        .expect("open shader replacement build lock");
    guard.lock().expect("lock shader replacement outputs");
    let mut include = None;
    newest_include(&shaders, &mut include);
    let mut jobs = Vec::new();
    let mut failed: Vec<String> = Vec::new();
    let mut built = Vec::new();
    for path in &files {
        let (Some(name), Some(kind)) =
            (path.file_stem().and_then(|s| s.to_str()), path.extension().and_then(|e| e.to_str()))
        else {
            continue;
        };
        if !matches!(kind, "hlsl" | "views" | "interface" | "cbvs" | "srvs" | "tsrvs" | "tuavs") {
            continue;
        }
        let Some(profile) = profile(name) else {
            failed.push(format!("{}: not named <16 hex digits>.<compute|pixel|vertex|mesh>.{kind}", path.display()));
            continue;
        };
        let from = modified(path);
        let extension = if kind == "hlsl" { "dxil" } else { kind };
        let to = out.join(format!("{name}.{extension}"));
        built.push(to.clone());
        if kind != "hlsl" {
            if modified(&to) < from
                && let Err(e) = std::fs::copy(path, &to)
            {
                failed.push(format!("{}: {e}", to.display()));
            }
            continue;
        }
        let fresh = |to: &Path| modified(to).is_some_and(|made| Some(made) >= from && Some(made) >= include);
        if !fresh(&to) {
            jobs.push((path.as_path(), to, profile, "-O3"));
        }
        if name == "191ecaed66eea3b1.compute" {
            let dir = out.join("nvidia-od");
            std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("{}: {e}", dir.display()));
            println!("cargo:rerun-if-changed={}", dir.display());
            let od = dir.join(format!("{name}.dxil"));
            if !fresh(&od) {
                jobs.push((path.as_path(), od, profile, "-Od"));
            }
        }
    }
    compile_pending(jobs, &mut failed);
    assert!(failed.is_empty(), "replacement shaders:\n{}", failed.join("\n"));
    stage_replacements(&out, &built);
}

/// The native renderer's programs (`native/README.md`), and what goes along
/// with them.
const NATIVE_PROGRAMS: [&str; 5] =
    ["gta6-native.exe", "hustler.exe", "hustler_game.dll", "shadermaker.exe", "packtool.exe"];
const NATIVE_NOTICES: [&str; 6] =
    ["LICENSE", "NOTICE.md", "CREDITS.md", "THIRD-PARTY-LICENSES.txt", "README.md", "KALIW.md"];

/// Builds the native renderer, a workspace of its own, and puts it into
/// `native\` beside `GTA6.exe` on release builds. Kaliw is whole without
/// it (the option then says what is missing), so a failure is a warning.
fn native_renderer() {
    const TARGET: &str = "x86_64-pc-windows-msvc";
    println!("cargo:rerun-if-env-changed=GTAKALIW_SKIP_NATIVE");
    if !cfg!(windows)
        || std::env::var("TARGET").as_deref() != Ok(TARGET)
        || std::env::var("PROFILE").as_deref() != Ok("release")
        || std::env::var("GTAKALIW_SKIP_NATIVE").as_deref() == Ok("1")
    {
        return;
    }
    let Some(bin) = profile_dir() else {
        return;
    };
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().nth(2).unwrap();
    let source = repo.join("native");
    let folder = bin.join("native");
    println!("cargo:rerun-if-changed={}", source.display());
    // It has these from the workspace around it.
    for shared in ["crates/larp-ultrawide/src", "crates/larp-overlay/src", "crates/larp-overlay/assets", "assets/gtakaliw.ico", "crates/larp-hle/src/settings/menu", "crates/larp-hle/src/pause_sidebar.rs", "crates/larp-hle/src/exit_game.rs", "crates/larp-hle/src/vimp.rs", "crates/larp-gpu/src/mfg_menu.rs"] {
        println!("cargo:rerun-if-changed={}", repo.join(shared).display());
    }
    // One that is missing makes the next build try again.
    println!("cargo:rerun-if-changed={}", folder.join(NATIVE_PROGRAMS[0]).display());
    // Its own target folder: this build holds the lock of the other one.
    let target = repo.join("target").join("native");
    let mut cargo = Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()));
    cargo
        .current_dir(&source)
        .args(["build", "--release", "--locked", "--target", TARGET, "--target-dir"])
        .arg(&target)
        .args(["-p", "hustler-game", "-p", "hustler-shadermaker", "-p", "hustler-packtool", "-p", "vodka-native"])
        .env("DXC", dxc());
    // What the build around this one says about itself is not for this one.
    for (name, _) in std::env::vars_os() {
        let text = name.to_string_lossy();
        if ["CARGO_ENCODED_", "CARGO_FEATURE_", "CARGO_CFG_", "CARGO_PKG_", "CARGO_BUILD_", "CARGO_PROFILE_"].iter().any(|p| text.starts_with(p)) {
            cargo.env_remove(&name);
        }
    }
    let built = cargo.output().map_err(|e| format!("cargo did not start: {e}")).and_then(|out| {
        if out.status.success() {
            return Ok(());
        }
        let said = String::from_utf8_lossy(&out.stderr);
        let errors: Vec<&str> = said.lines().filter(|l| l.trim_start().starts_with("error")).take(4).collect();
        Err(errors.join(" | "))
    });
    let staged = built.and_then(|()| {
        let programs = target.join(TARGET).join("release");
        let files = NATIVE_PROGRAMS.map(|name| programs.join(name)).into_iter().chain(NATIVE_NOTICES.map(|name| source.join(name)));
        std::fs::create_dir_all(&folder).map_err(|e| format!("{}: {e}", folder.display()))?;
        // (Its name until 2026-12-29.)
        let _ = std::fs::remove_file(folder.join("vodka-native.exe"));
        for from in files {
            let to = folder.join(from.file_name().unwrap());
            std::fs::copy(&from, &to).map_err(|e| format!("{}: {e}", to.display()))?;
        }
        Ok(())
    });
    if let Err(why) = staged {
        println!(
            "cargo:warning=GTAKaliw: the native renderer was not built ({why}). Everything else works. To see it all, run `cargo build --release --locked --target {TARGET}` in {}",
            source.display()
        );
    }
}

/// `GTA6.exe` for the title's own folder (`starter.rs`, `src/game_folder.rs`), in `native` until the game starts.
/// Compiled here and alone: no other program of this build has the C++ library inside.
fn starter() {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("starter.rs");
    println!("cargo:rerun-if-changed={}", source.display());
    if !cfg!(windows)
        || std::env::var("CARGO_CFG_TARGET_ENV").as_deref() != Ok("msvc")
        || std::env::var("PROFILE").as_deref() != Ok("release")
    {
        return;
    }
    let (Some(bin), Some(out)) = (profile_dir(), std::env::var_os("OUT_DIR").map(PathBuf::from)) else {
        return;
    };
    let made = out.join("GTA6-starter.exe");
    let mut rustc = Command::new(std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into()));
    rustc
        .current_dir(&out)
        .args(["--edition", "2024", "--crate-name", "gta6_starter", "--crate-type", "bin"])
        .args(["-C", "opt-level=z", "-C", "panic=abort", "-C", "strip=symbols", "-C", "target-feature=+crt-static"])
        .arg("--target")
        .arg(std::env::var_os("TARGET").unwrap_or_default());
    let icon = out.join("gtakaliw.res");
    if icon.is_file() {
        rustc.arg("-C").arg(format!("link-arg={}", icon.display()));
    }
    let done = rustc.arg("-o").arg(&made).arg(&source).output().and_then(|out| {
        if !out.status.success() {
            let said = String::from_utf8_lossy(&out.stderr);
            return Err(std::io::Error::other(said.lines().find(|l| l.starts_with("error")).unwrap_or("rustc failed").to_owned()));
        }
        // (Not beside GTA6.exe, where a launcher may look for the program to start.)
        std::fs::create_dir_all(bin.join("native"))?;
        std::fs::copy(&made, bin.join("native").join("GTA6-starter.exe"))
    });
    if let Err(why) = done {
        println!("cargo:warning=GTAKaliw: no GTA6.exe for the game's own folder ({why}). Starting it from a launcher works.");
    }
}

/// VI:MP, the online mode (`scripts/get-runtimes.ps1` has its files and their hashes), into `vimp` beside `GTA6.exe`.
/// Apart from the other runtimes: the pinned shader options in `crates/larp-gpu/tests` hold that function.
fn vimp() {
    if !cfg!(windows)
        || std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows")
        || std::env::var("PROFILE").as_deref() != Ok("release")
        || std::env::var("GTAKALIW_SKIP_RUNTIMES").as_deref() == Ok("1")
    {
        return;
    }
    let Some(bin) = profile_dir() else {
        return;
    };
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().nth(2).unwrap();
    // (Checked against its hashes each time this runs: another version of it may be there.)
    let run = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-File"])
        .arg(repo.join("scripts").join("get-runtimes.ps1"))
        .arg("-Destination")
        .arg(&bin)
        .args(["-Components", "VIMP,ONLINE"])
        .output();
    let why = match run {
        Ok(out) if out.status.success() => return,
        Ok(out) => String::from_utf8_lossy(&out.stderr).lines().next().unwrap_or("see scripts/get-runtimes.ps1").to_owned(),
        Err(e) => e.to_string(),
    };
    println!("cargo:warning=GTAKaliw: VI:MP was not downloaded ({why}). The Online page uses an installed one, if there is any. Build again to retry.");
}
