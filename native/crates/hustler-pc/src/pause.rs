// Kaliw, 2026-12-29: GPL-3.0-or-later.
//! "Configurações Avançadas", "Mods", "Online" and "Sair do jogo" in the game's own pause menu. They open the pages of the F10 menu ([`crate::panels`]).
//!
//! The entries are Kaliw's (`crates/larp-hle/src/pause_sidebar.rs`), the same file as in its normal renderer. This is what it asks for here.
#[path = "../../../../crates/larp-hle/src/pause_sidebar.rs"]
mod pause_sidebar;
/// The menu's own "Exit Game", in the same way.
#[path = "../../../../crates/larp-hle/src/exit_game.rs"]
mod exit_game;
/// From the start screen to the game without a key.
#[path = "../../../../crates/larp-hle/src/skip_start/mod.rs"]
mod skip_start;

mod pause_host {
    use crate::panels;
    pub(super) fn sidebar_visible() -> (bool, bool) {
        let (mods, online) = panels::sidebar_visible();
        (mods && !crate::mods::vimp::server_only(), online)
    }

    /// Mods are done with their first look at the menu. (Nobody pauses before the world is there.)
    pub(super) fn ready() -> bool {
        crate::render::frames::world_drawn()
    }

    pub(super) fn f10_open() -> bool {
        panels::open()
    }

    pub(super) fn open_settings() {
        panels::open_at("");
    }

    pub(super) fn open_mods() {
        if !crate::mods::vimp::server_only() {
            panels::open_at("Mods");
        }
    }

    pub(super) fn open_online() {
        panels::open_at("Online");
    }

    pub(super) fn open_exit() {
        panels::open_at(panels::EXIT);
    }

    pub(super) const MODS_RUN_BEFORE: bool = true;

    pub(super) fn end(why: &'static str) {
        crate::system::end(why);
    }
}

/// # Safety
/// `base` is where the program of [`crate::title::BUILD`] is mapped, and nothing of it runs yet.
pub(crate) unsafe fn install(base: usize) {
    // SAFETY: by contract.
    unsafe {
        skip_start::install(crate::title::BUILD, base);
        crate::worlds::install(base);
    }
    // (Without Kaliw there are no such pages.)
    if std::env::var_os("KALIW_EXE").is_some_and(|exe| !exe.is_empty()) {
        pause_sidebar::install_for(crate::title::BUILD, base);
        // SAFETY: by contract.
        unsafe { exit_game::install(crate::title::BUILD, base) };
    }
}

/// The start screen is on its way out, and the picture stays black meanwhile.
pub(crate) fn start_screen() -> bool {
    skip_start::hides()
}

/// What a frame's input is, as the game gets it: it confirms, it goes back or belongs to a panel, it opens the pause menu.
pub(crate) fn pressed(confirms: bool, not_for_it: bool, pauses: bool) {
    pause_sidebar::maybe_chain(pauses);
    pause_sidebar::sample_confirmation(confirms, not_for_it);
}
