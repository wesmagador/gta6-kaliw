// Kaliw, 2026-12-30: GPL-3.0-or-later.
//! Mods that are a part of the game: their files among the mods, which a launcher or VISE may still have, are neither loaded nor listed.
//! The native renderer compiles this file too (`native/crates/hustler-pc/src/mods.rs`).
use super::vimp;

/// `exit_game` and `skip_start`.
const ALWAYS: [&str; 2] = ["larp_exit_game.dll", "larp_skip_player_inputs.dll"];
/// VI:MP's, which come with the program in `vimp`, and what started the game anew once it had left a server: it stays open now. (A build made
/// without a network has none.)
const ONLINE: [&str; 3] = ["vimp.asi", "vimp_stream.dll", "vimp_disconnect_story.dll"];

fn is_with(name: &str, online: bool) -> bool {
    let one_of = |names: &[&str]| names.iter().any(|n| n.eq_ignore_ascii_case(name));
    one_of(&ALWAYS) || online && one_of(&ONLINE)
}

/// Whether the mod of this file name is a part of this program.
pub fn is(name: &str) -> bool {
    is_with(name, vimp::own().is_some())
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_online_ones_only_where_the_program_has_its_own() {
        assert!(super::is_with("Larp_Skip_Player_Inputs.dll", false) && super::is_with("VIMP.asi", true));
        assert!(!super::is_with("vimp_stream.dll", false) && !super::is_with("ViceHook.dll", true));
    }
}
