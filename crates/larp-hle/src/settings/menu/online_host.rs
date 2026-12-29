//! What the "Online" screen (`online.rs`) asks of this program.
use std::path::PathBuf;

pub(super) fn roots() -> Vec<PathBuf> {
    super::mods::native_roots().to_vec()
}

/// The program VI:MP starts the game with.
pub(super) fn layer() -> Option<PathBuf> {
    std::env::current_exe().ok()
}

/// The title's own program.
pub(super) fn game() -> Option<PathBuf> {
    crate::runtime::main_image().and_then(crate::runtime::image_path)
}

/// The process whose end VI:MP waits for.
pub(super) fn pid() -> u32 {
    std::process::id()
}

pub(super) fn var(name: &str) -> Option<std::ffi::OsString> {
    std::env::var_os(name).filter(|v| !v.is_empty())
}

/// Where the saves and the settings are, and what may be made again.
pub(super) fn data() -> Option<PathBuf> {
    larp_core::Config::load().ok().map(|cfg| cfg.data_dir)
}

pub(super) fn cache() -> Option<PathBuf> {
    larp_core::Config::load().ok().map(|cfg| cfg.cache_dir)
}

pub(super) fn prepare(_: &mut std::process::Command) {}

pub(super) fn end() {
    crate::modules::lifecycle::end_title("switching servers", Box::new(|| {}));
}
