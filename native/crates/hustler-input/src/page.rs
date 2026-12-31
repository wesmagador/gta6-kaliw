//! The pads for a page of a server's: its client reads what they read from us, since only we read every kind of them, and keeps them from the game
//! while such a page is a menu.

use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

use crate::pad::{A, B, DOWN, LEFT, PadState, RIGHT, UP};
use crate::{frame, playstation, xinput};

/// A pad's state in the layout of XInput's (`XINPUT_GAMEPAD`), which is also ViceHook's: buttons, the two triggers, the left and the right stick.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Told {
    pub buttons: u16,
    pub triggers: [u8; 2],
    pub left: [i16; 2],
    pub right: [i16; 2],
}

/// What moves through a menu.
pub(crate) const MOVES: u32 = UP | DOWN | LEFT | RIGHT | A | B;
/// The client says so again every frame. If it says nothing for this long (milliseconds), the pads are the game's again: nothing can keep them.
const LASTS: u64 = 500;

/// What a page keeps from the game.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Keeps {
    /// The buttons that move through a menu.
    Moves = 1,
    All = 2,
}

/// Until when by [`frame::clock`], and what in the lowest two bits.
static KEPT: AtomicU64 = AtomicU64::new(0);

/// A page keeps this from now on for [`LASTS`]; `None`: nothing any more.
pub fn keep(what: Option<Keeps>) {
    KEPT.store(what.map_or(0, |what| ((frame::clock() + LASTS) << 2) | what as u64), Relaxed);
}

fn kept_at(kept: u64, now: u64) -> Option<Keeps> {
    if kept >> 2 <= now {
        return None;
    }
    match kept & 3 {
        1 => Some(Keeps::Moves),
        2 => Some(Keeps::All),
        _ => None,
    }
}

pub(crate) fn kept() -> Option<Keeps> {
    kept_at(KEPT.load(Relaxed), frame::clock())
}

/// What all pads together read, as XInput tells it, and whether a PlayStation pad is the only kind there. `None` without a pad, without the focus,
/// or while a panel of ours has them.
pub fn pads() -> Option<(Told, bool)> {
    let (xbox, playstation) = (xinput::connected(), playstation::connected());
    if !(xbox || playstation) || !frame::focused() || crate::held_out() {
        return None;
    }
    Some((told(&frame::pads_now()), !xbox))
}

fn told(pad: &PadState) -> Told {
    let stick = |v: f32| (v.clamp(-1.0, 1.0) * 32767.0) as i16;
    let trigger = |v: f32| (v.clamp(0.0, 1.0) * 255.0) as u8;
    Told {
        buttons: xinput::buttons(pad.buttons),
        triggers: [trigger(pad.left_trigger), trigger(pad.right_trigger)],
        left: [stick(pad.left_x), stick(pad.left_y)],
        right: [stick(pad.right_x), stick(pad.right_y)],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::UI::Input::XboxController::{XINPUT_GAMEPAD_A, XINPUT_GAMEPAD_DPAD_RIGHT, XINPUT_GAMEPAD_LEFT_SHOULDER};

    #[test]
    fn a_page_reads_a_pad_as_xinput_tells_it() {
        let pad = PadState { buttons: A | RIGHT | crate::pad::LEFT_SHOULDER, right_trigger: 1.0, left_x: -1.0, right_y: 0.5, ..PadState::REST };
        let told = told(&pad);
        assert_eq!(told.buttons, XINPUT_GAMEPAD_A | XINPUT_GAMEPAD_DPAD_RIGHT | XINPUT_GAMEPAD_LEFT_SHOULDER);
        assert_eq!(told.triggers, [0, 255]);
        assert_eq!((told.left, told.right), ([-32767, 0], [0, 16383]));
    }

    #[test]
    fn a_page_that_falls_silent_keeps_nothing() {
        let kept = (700 << 2) | Keeps::All as u64;
        assert_eq!((kept_at(kept, 699), kept_at(kept, 700)), (Some(Keeps::All), None));
        assert_eq!(kept_at((700 << 2) | Keeps::Moves as u64, 0), Some(Keeps::Moves));
        assert_eq!(kept_at(0, 0), None);
    }
}
