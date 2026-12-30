//! Pause-menu mod inventory. Only the runner knows which search roots it actually uses.
mod bindings;
mod list;
mod panel;
pub(in crate::settings) use panel::Panel;
pub(in crate::settings::menu) use panel::TABS;
pub(crate) use bindings::poll_shortcuts;
pub(in crate::settings::menu) use bindings::{modify, value};
pub(crate) use list::configure;
pub(in crate::settings::menu) use list::native_roots;
use list::{Entry, Kind, inventory};

/// What the shared files ask of this program.
mod host {
    use std::path::{Path, PathBuf};

    pub(super) use crate::built_in::is as built_in;

    /// The program's own folder.
    pub(super) fn home() -> Option<PathBuf> {
        std::env::current_exe().ok()?.parent().map(Path::to_path_buf)
    }

    pub(super) fn save(path: &Path, previous: Option<&str>, text: &str) -> std::io::Result<()> {
        super::super::super::save(path, previous, text)
    }

    pub(super) fn vk_name(vk: u8) -> String {
        crate::modules::gameinput::mnk::vk_name(vk)
    }

    pub(super) fn in_a_menu() -> bool {
        crate::mouselook::menu_or_paused().is_some()
    }
}
