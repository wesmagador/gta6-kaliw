// Kaliw, 2026-12-29: GPL-3.0-or-later.
//! Whether the screen still takes the window's pictures.
//!
//! Every present can say that all is well while the desktop goes on showing one old picture: the game is played and saved behind it. DXGI
//! counts which present reached the screen last. When that number stands still, although it moved before and presents go on in front of
//! the player, the window gets its buffers anew: first the same chain's, then another chain. `LARP_SCREEN_WATCH=0` leaves this out.
use std::time::{Duration, Instant};

/// What is to be made anew.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Anew {
    Buffers,
    Chain,
}

pub(super) struct Watch {
    off: bool,
    looked: Option<Instant>,
    /// The present that was on the screen, and since when it is.
    on_screen: Option<(u32, Instant)>,
    /// It has moved since the window has these buffers: the number can be relied on.
    moves: bool,
    /// Presents since then.
    sent: u32,
    pub(super) tries: u32,
}

impl Watch {
    /// (More often than this nobody asks DXGI.)
    const EVERY: Duration = Duration::from_millis(250);
    const LONG: Duration = Duration::from_secs(3);
    const MANY: u32 = 30;
    /// What did not help so often does not help.
    const TRIES: u32 = 4;

    pub(super) fn new() -> Watch {
        let off = std::env::var("LARP_SCREEN_WATCH").is_ok_and(|v| v.trim() == "0");
        Watch { off, looked: None, on_screen: None, moves: false, sent: 0, tries: 0 }
    }

    /// A picture was presented `now`. `last`: the present that was on the screen last, by DXGI, if it says so and the player has the window
    /// in front.
    pub(super) fn presented(&mut self, now: Instant, last: impl FnOnce() -> Option<u32>) -> Option<Anew> {
        self.sent = self.sent.saturating_add(1);
        if self.off || self.looked.is_some_and(|then| now.saturating_duration_since(then) < Self::EVERY) {
            return None;
        }
        self.looked = Some(now);
        let Some(last) = last() else {
            self.on_screen = None;
            return None;
        };
        match self.on_screen {
            Some((before, since)) if before == last => {
                let stands = self.moves && self.sent >= Self::MANY && now.saturating_duration_since(since) >= Self::LONG;
                if !stands || self.tries >= Self::TRIES {
                    return None;
                }
                self.tries += 1;
                (self.on_screen, self.sent) = (None, 0);
                Some(if self.tries % 2 == 1 { Anew::Buffers } else { Anew::Chain })
            }
            before => {
                self.moves |= before.is_some();
                (self.on_screen, self.sent) = (Some((last, now)), 0);
                None
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Presents 60 a second for so many; `last` says what is on the screen at which one. What was to be made anew.
    fn play(watch: &mut Watch, from: Instant, seconds: u32, last: impl Fn(u32) -> Option<u32>) -> Vec<Anew> {
        (0..seconds * 60).filter_map(|n| watch.presented(from + Duration::from_millis(16) * n, || last(n))).collect()
    }

    #[test]
    fn a_picture_that_stays_is_noticed_and_not_for_ever() {
        let (mut watch, start) = (Watch::new(), Instant::now());
        assert_eq!(play(&mut watch, start, 5, Some), []);
        assert_eq!(play(&mut watch, start + Duration::from_secs(10), 60, |_| Some(300)), [Anew::Buffers, Anew::Chain, Anew::Buffers, Anew::Chain]);
    }

    #[test]
    fn what_goes_on_or_says_nothing_is_left_alone() {
        let start = Instant::now();
        // A number that never moved says nothing.
        assert_eq!(play(&mut Watch::new(), start, 30, |_| Some(0)), []);
        assert_eq!(play(&mut Watch::new(), start, 30, |_| None), []);
        // Two seconds of standing still, again and again.
        assert_eq!(play(&mut Watch::new(), start, 30, |n| Some(n / 120)), []);
        // In the background for a while, with the number standing still.
        let mut watch = Watch::new();
        assert_eq!(play(&mut watch, start, 5, Some), []);
        assert_eq!(play(&mut watch, start + Duration::from_secs(5), 30, |_| None), []);
        assert_eq!(play(&mut watch, start + Duration::from_secs(35), 2, |_| Some(300)), []);
        // A game that stands still itself presents nothing.
        let mut watch = Watch::new();
        assert_eq!(play(&mut watch, start, 5, Some), []);
        assert_eq!(watch.presented(start + Duration::from_secs(60), || Some(295)), None);
    }
}
