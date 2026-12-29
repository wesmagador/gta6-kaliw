// Kaliw, 2026-12-29: GPL-3.0-or-later.
//! `GTA6.exe` in the title's folder: starts the program in `%LOCALAPPDATA%\gta6\programa`, which has everything it needs
//! around it (`src/game_folder.rs`), and tells it which folder this is. `build.rs` compiles this file alone, with the
//! C++ library inside: the title's folder has the console's own under the same names.
#![windows_subsystem = "windows"]

use std::os::windows::ffi::OsStrExt;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};

const NO_WINDOW: u32 = 0x0800_0000;

fn tell(text: &str) {
    #[link(name = "user32")]
    unsafe extern "system" {
        fn MessageBoxW(window: *mut std::ffi::c_void, text: *const u16, title: *const u16, kind: u32) -> i32;
    }
    let wide = |s: &str| std::ffi::OsStr::new(s).encode_wide().chain(Some(0)).collect::<Vec<u16>>();
    // SAFETY: two texts that end in a zero.
    unsafe { MessageBoxW(std::ptr::null_mut(), wide(text).as_ptr(), wide("Grand Theft Auto VI").as_ptr(), 0x10) };
}

fn start(bin: &Path, game: &Path) -> std::io::Result<()> {
    let log = std::fs::File::create(bin.join("GTA6.log"))?;
    Command::new(bin.join("GTA6.exe"))
        .args(std::env::args_os().skip(1))
        .current_dir(bin)
        .env("GTA6_FOLDER", game)
        .stdin(Stdio::null())
        .stderr(log.try_clone()?)
        .stdout(log)
        .creation_flags(NO_WINDOW)
        .spawn()
        .map(drop)
}

fn main() -> ExitCode {
    let bin = std::env::var_os("LOCALAPPDATA").map(|dir| PathBuf::from(dir).join("gta6").join("programa"));
    let game = std::env::current_exe().ok().and_then(|exe| exe.parent().map(Path::to_path_buf));
    let done = match (bin, game) {
        (Some(bin), Some(game)) => start(&bin, &game),
        _ => Err(std::io::ErrorKind::NotFound.into()),
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            tell(&format!("O jogo não abriu: {e}.\n\nAbra o jogo uma vez pelo launcher, que põe de volta o que falta."));
            ExitCode::FAILURE
        }
    }
}
