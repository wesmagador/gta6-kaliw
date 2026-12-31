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

/// Joining a server without another start is the native renderer's (`native/crates/hustler-pc/src/online.rs`).
pub(super) fn in_place() -> bool {
    false
}

/// Said only where the game could else go there as it is.
pub(super) fn with_mods() -> bool {
    false
}

/// Nothing is done ahead here.
pub(super) fn enter(_: &str) -> Box<dyn FnOnce() -> Result<(), String> + Send> {
    Box::new(|| Ok(()))
}

pub(super) fn stay() {}

pub(super) fn join_here(_: &[(String, String)]) -> Result<bool, String> {
    Ok(false)
}

pub(super) fn leave_here() -> bool {
    false
}

/// The server the game was started on.
pub(super) fn current() -> Option<String> {
    std::env::var("VIMP_SERVER").ok().filter(|server| !server.is_empty())
}

/// The corner of one of the panels, as the settings file names it; none: this program has no such option.
pub(super) fn corner(_: &str) -> Option<String> {
    None
}

pub(super) fn set_corner(_: &str, _: &str) -> Result<(), String> {
    Err("Só o renderizador nativo tem esta opção.".into())
}

pub(super) fn phase() -> i32 {
    0
}

pub(super) fn story_saved() -> Option<std::time::Duration> {
    None
}

pub(super) fn end() {
    crate::modules::lifecycle::end_title("switching servers", Box::new(|| {}));
}
