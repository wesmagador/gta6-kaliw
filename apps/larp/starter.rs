// Kaliw, 2026-12-29: GPL-3.0-or-later.
//! `GTA6.exe` in the title's folder: starts the one in `x64`, which has everything it needs around it. `build.rs`
//! compiles this file alone, with the C++ library inside: the title's folder has the console's own under the same names.
#![windows_subsystem = "windows"]

use std::os::windows::ffi::OsStrExt;
use std::os::windows::process::CommandExt;
use std::path::Path;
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

fn start(bin: &Path) -> std::io::Result<()> {
    let log = std::fs::File::create(bin.join("GTA6.log"))?;
    Command::new(bin.join("GTA6.exe"))
        .args(std::env::args_os().skip(1))
        .current_dir(bin)
        .stdin(Stdio::null())
        .stderr(log.try_clone()?)
        .stdout(log)
        .creation_flags(NO_WINDOW)
        .spawn()
        .map(drop)
}

fn main() -> ExitCode {
    let bin = std::env::current_exe().ok().and_then(|exe| Some(exe.parent()?.join("x64")));
    let done = bin.ok_or(std::io::ErrorKind::NotFound.into()).and_then(|bin| start(&bin));
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            tell(&format!("O jogo não abriu: {e}.\n\nA pasta x64, ao lado deste programa, precisa do GTA6.exe completo. Abra o jogo uma vez pelo launcher para refazê-la."));
            ExitCode::FAILURE
        }
    }
}
