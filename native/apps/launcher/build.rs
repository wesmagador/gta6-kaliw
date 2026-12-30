// Kaliw, 2026-12-29: GPL-3.0-or-later.
//! What the program says of itself in Windows: its name, whose it is, its version, and the icon. Without them it is a small unknown program
//! that starts others, which Windows' antivirus took for a harmful one. As for `GTA6.exe` (`apps/larp/build.rs` of the workspace around this
//! one), a build without the resource compiler goes on without them.
use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=RC");
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() != Ok("msvc") {
        return;
    }
    match resource() {
        Ok(file) => println!("cargo:rustc-link-arg-bins={}", file.display()),
        Err(why) => println!("cargo:warning=gta6-native.exe has no icon and no version: {why}"),
    }
}

fn resource() -> Result<PathBuf, String> {
    let out = PathBuf::from(std::env::var_os("OUT_DIR").ok_or("no OUT_DIR")?);
    let icon = Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().nth(3).ok_or("no folder")?.join("assets").join("gtakaliw.ico");
    println!("cargo:rerun-if-changed={}", icon.display());
    let icon = if icon.is_file() { format!("1 ICON \"{}\"\n", icon.display().to_string().replace('\\', "\\\\")) } else { String::new() };
    let version = env!("CARGO_PKG_VERSION");
    let mut numbers = version.split(['.', '-']).map(|n| n.parse::<u16>().unwrap_or(0)).chain([0; 3]);
    let numbers = [(); 3].map(|()| numbers.next().unwrap_or(0).to_string()).join(",");
    let says = [
        ("CompanyName", "Kaliw"),
        ("FileDescription", "Kaliw: starts the game with the native renderer"),
        ("FileVersion", version),
        ("InternalName", "gta6-native"),
        ("LegalCopyright", "GPL-3.0-or-later"),
        ("OriginalFilename", "gta6-native.exe"),
        ("ProductName", "Kaliw"),
        ("ProductVersion", version),
    ]
    .map(|(name, value)| format!("VALUE \"{name}\", \"{value}\\0\"\n"))
    .concat();
    let text = format!(
        "{icon}1 VERSIONINFO\nFILEVERSION {numbers},0\nPRODUCTVERSION {numbers},0\nFILEOS 0x40004L\nFILETYPE 0x1L\nBEGIN\n\
         BLOCK \"StringFileInfo\"\nBEGIN\nBLOCK \"040904B0\"\nBEGIN\n{says}END\nEND\n\
         BLOCK \"VarFileInfo\"\nBEGIN\nVALUE \"Translation\", 0x0409, 1200\nEND\nEND\n"
    );
    let (script, file) = (out.join("starter.rc"), out.join("starter.res"));
    std::fs::write(&script, text).map_err(|e| e.to_string())?;
    let compiler = compiler();
    let made = Command::new(&compiler).args(["/nologo", "/fo"]).arg(&file).arg(&script).output();
    let made = made.map_err(|e| format!("{}: {e}", compiler.display()))?;
    if made.status.success() && file.is_file() {
        return Ok(file);
    }
    Err(format!("{} {}", String::from_utf8_lossy(&made.stderr).trim(), String::from_utf8_lossy(&made.stdout).trim()))
}

fn compiler() -> PathBuf {
    if let Some(named) = std::env::var_os("RC").filter(|v| !v.is_empty()) {
        return named.into();
    }
    let kits = std::fs::read_dir(r"C:\Program Files (x86)\Windows Kits\10\bin").into_iter().flatten().flatten();
    let mut found: Vec<PathBuf> = kits.map(|kit| kit.path().join("x64").join("rc.exe")).filter(|exe| exe.is_file()).collect();
    found.sort();
    found.pop().unwrap_or_else(|| "rc.exe".into())
}
