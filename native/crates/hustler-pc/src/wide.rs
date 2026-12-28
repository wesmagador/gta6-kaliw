//! Pictures of any size and shape: 21:9, 32:9, 16:10.
//!
//! The title has five sizes, all 16:9. What it takes to draw others is VI-Ultrawide v0.1.9 by outcome
//! (<https://github.com/outcome/VI-Ultrawide>), which `larp-ultrawide` has: the list of sizes, the camera's shape, the interface's, the pause map's.
//! The other renderer writes it from a thread that waits for the title; here the title is mapped and waits for us, so all of it goes in before
//! anything runs, or nothing does, and then the picture gets the largest of the title's own sizes that fits.
//!
//! `LARP_RESOLUTION` (or `resolution` in the file) with a size the title does not have asks for it. `LARP_ULTRAWIDE=1` does with the options of
//! `uw-options.ini`, whose size is the screen's own unless it says another: the file is in `LARP_ULTRAWIDE_DIR`, else in `ultrawide` beside the program.
use std::path::{Path, PathBuf};

use larp_game::settings::title_lists;

/// The sizes `larp-ultrawide` takes, of an even number of pixels each way: many of the title's targets are half as large.
pub(crate) fn can_be(w: u32, h: u32) -> bool {
    (640..=7680).contains(&w) && (360..=4320).contains(&h) && w % 2 == 0 && h % 2 == 0
}

/// The size it is asked for by name, if the title does not have it.
fn of_its_own(given: Option<(u32, u32)>) -> Option<(u32, u32)> {
    given.filter(|&(w, h)| !title_lists(w, h) && can_be(w, h))
}

fn folder(program: &Path) -> PathBuf {
    std::env::var_os("LARP_ULTRAWIDE_DIR").filter(|dir| !dir.is_empty()).map_or_else(|| program.join("ultrawide"), PathBuf::from)
}

/// Makes the title draw the size asked for, if that is not one of its own. `program`: the folder of ours.
///
/// # Safety
/// The program of this build is mapped at `base` and nothing of it runs yet; the settings are loaded and not installed.
pub unsafe fn install(base: usize, program: &Path) {
    let own = of_its_own(crate::settings::size_given());
    let switched_on = std::env::var("LARP_ULTRAWIDE").is_ok_and(|v| v.trim() == "1");
    if own.is_none() && !switched_on {
        return;
    }
    // SAFETY: the caller's; every byte is compared before the first is written.
    match unsafe { larp_ultrawide::install(base, &folder(program), own) } {
        Ok(Some(done)) => {
            if let Some(size) = done.res {
                crate::settings::draws(size, done.ui.unwrap_or(size));
            }
            tracing::info!("wide: VI-Ultrawide by outcome: {:?}, the interface laid out at {:?}, {} places changed", done.res, done.ui, done.patches);
        }
        Ok(None) => tracing::info!("wide: uw-options.ini asks for nothing"),
        Err(why) => tracing::error!("wide: the title keeps its own sizes: {why}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_size_the_title_does_not_have_is_asked_for() {
        assert_eq!(of_its_own(None), None);
        assert_eq!(of_its_own(Some((3840, 2160))), None);
        assert_eq!(of_its_own(Some((3440, 1440))), Some((3440, 1440)));
        assert_eq!(of_its_own(Some((1920, 1200))), Some((1920, 1200)));
        assert_eq!(of_its_own(Some((320, 200))), None);
        assert_eq!(of_its_own(Some((3440, 1441))), None);
    }
}
