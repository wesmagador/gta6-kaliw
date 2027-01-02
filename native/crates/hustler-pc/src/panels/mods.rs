//! Kaliw's mods: which of them there are, whether each is on, the key that opens its own menu, and a combination of a pad for that key.
//!
//! All of it is Kaliw's own (`crates/larp-hle/src/settings/menu/mods`), the same files: a mod switched off here is off there.
#[path = "../../../../../crates/larp-hle/src/settings/menu/mods/bindings.rs"]
mod bindings;
#[path = "../../../../../crates/larp-hle/src/settings/menu/mods/list.rs"]
mod list;
#[path = "../../../../../crates/larp-hle/src/settings/menu/mods/panel.rs"]
mod panel;

use std::path::PathBuf;

use hustler_input::pad::PadState;

pub(super) use bindings::{modify, value};
use list::{Entry, Kind, inventory};
pub(super) use list::native_roots;
pub(super) use panel::{Panel, TABS};

/// What the shared files ask of this program.
mod host {
    use std::path::{Path, PathBuf};

    pub(super) use crate::mods::built_in;

    /// Kaliw's own folder.
    pub(super) fn home() -> Option<PathBuf> {
        super::super::kaliw().and_then(|exe| exe.parent().map(Path::to_path_buf)).or_else(|| Some(std::env::current_exe().ok()?.parent()?.to_path_buf()))
    }

    pub(super) fn save(path: &Path, previous: Option<&str>, text: &str) -> std::io::Result<()> {
        crate::settings::write(path, previous, text)
    }

    pub(super) fn vk_name(vk: u8) -> String {
        hustler_input::mnk::vk_name(vk)
    }

    pub(super) fn in_a_menu() -> bool {
        hustler_input::in_a_menu()
    }
}

/// The folders of this run; the combinations of a pad count from now on.
pub(super) fn begin() {
    let vise = std::env::var_os("KALIW_VISE").map(PathBuf::from).and_then(|proxy| Some(proxy.parent()?.to_path_buf()));
    list::configure(crate::mods::mod_dirs(), vise.filter(|dir| !dir.as_os_str().is_empty()));
}

const LEFT_TRIGGER: u32 = 1 << 14;
const RIGHT_TRIGGER: u32 = 1 << 15;
/// From here on a trigger is a button.
const PULLED: f32 = 0.55;

/// The buttons of a pad as a combination has them: the triggers are two of them.
pub(super) fn buttons(pad: &PadState) -> u32 {
    let one = |pulled: f32, bit| if pulled >= PULLED { bit } else { 0 };
    pad.buttons | one(pad.left_trigger, LEFT_TRIGGER) | one(pad.right_trigger, RIGHT_TRIGGER)
}

/// The pad of a frame on its way to the game: a combination for a mod presses that mod's key and stays from the game.
pub(crate) fn shortcuts(pad: &mut PadState, focused: bool) {
    let mut left = buttons(pad);
    bindings::poll_shortcuts(&mut left, focused, super::open() || crate::mods::vimp::server_only());
    pad.buttons &= left;
    for (trigger, bit) in [(&mut pad.left_trigger, LEFT_TRIGGER), (&mut pad.right_trigger, RIGHT_TRIGGER)] {
        if *trigger >= PULLED && left & bit == 0 {
            *trigger = 0.0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_trigger_is_a_button_of_a_combination() {
        let pad = PadState { buttons: 0x400, right_trigger: 0.6, left_trigger: 0.5, ..Default::default() };
        assert_eq!(buttons(&pad), 0x400 | RIGHT_TRIGGER);
    }
}
