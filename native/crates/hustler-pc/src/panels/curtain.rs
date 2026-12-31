// Kaliw, 2026-12-30: GPL-3.0-or-later.
//! The picture is black while the client of a server asks for it: it has the game begin a story of its own, and the story begins with its prologue. So it is while the
//! start screen is up, which goes by itself.
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::{Pane, lock};

/// A client that no longer says anything does not keep the picture.
const MOST: Duration = Duration::from_secs(30);
/// So long the world takes to show.
const LIFTS: Duration = Duration::from_millis(400);

#[derive(Default)]
struct Curtain {
    /// Since when it is asked for, and when that ended.
    since: Option<Instant>,
    lifted: Option<Instant>,
    /// It fell, and is asked for still.
    given_up: bool,
    pane: Option<Arc<Pane>>,
}

impl Curtain {
    /// How much of the picture it hides: 0 to 255.
    fn hides(&mut self, asked: bool, now: Instant) -> u8 {
        if !asked {
            self.given_up = false;
        }
        if asked && !self.given_up {
            self.lifted = None;
            if now.duration_since(*self.since.get_or_insert(now)) < MOST {
                return 255;
            }
            tracing::warn!("the picture is kept black for too long; it is shown");
            self.given_up = true;
        }
        if self.since.take().is_some() {
            self.lifted = Some(now);
        }
        let Some(lifted) = self.lifted else { return 0 };
        let left = 1.0 - now.duration_since(lifted).as_secs_f32() / LIFTS.as_secs_f32();
        if left <= 0.0 {
            self.lifted = None;
            return 0;
        }
        (left * 255.0) as u8
    }

    fn over(&mut self, size: [u32; 2], asked: bool, now: Instant) -> Option<Arc<Pane>> {
        let hides = self.hides(asked, now);
        if hides == 0 {
            self.pane = None;
            return None;
        }
        let texel = u32::from(hides) << 24;
        if self.pane.as_ref().is_none_or(|pane| pane.covers != size || pane.texels[0] != texel) {
            self.pane = Some(Arc::new(Pane { at: [0; 2], size: [1; 2], covers: size, texels: vec![texel] }));
        }
        self.pane.clone()
    }
}

/// What lies over a picture of this size.
pub(super) fn over(size: [u32; 2], asked: bool, now: Instant) -> Option<Arc<Pane>> {
    static CURTAIN: Mutex<Option<Curtain>> = Mutex::new(None);
    let mut curtain = lock(&CURTAIN);
    if !asked && curtain.is_none() {
        return None;
    }
    curtain.get_or_insert_default().over(size, asked, now)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_falls_at_once_lifts_softly_and_does_not_stay() {
        let (mut curtain, t) = (Curtain::default(), Instant::now());
        let at = |ms| t + Duration::from_millis(ms);
        let mut hides = |asked, ms| curtain.over([1920, 1080], asked, at(ms)).map_or(0, |pane| pane.texels[0] >> 24);
        assert_eq!([hides(false, 0), hides(true, 10), hides(true, 6000)], [0, 255, 255]);
        assert_eq!([hides(false, 6010), hides(false, 6210), hides(false, 6420), hides(false, 9000)], [255, 127, 0, 0]);
        assert_eq!([hides(true, 10_000), hides(true, 39_999)], [255, 255]);
        assert!(hides(true, 40_100) == 255 && hides(true, 40_600) == 0 && hides(true, 90_000) == 0, "the client says no more");
        assert_eq!([hides(false, 90_010), hides(true, 90_020)], [0, 255], "the next server");
    }

    #[test]
    fn one_texel_covers_the_picture_and_stays_the_same_pane() {
        let (mut curtain, t) = (Curtain::default(), Instant::now());
        let first = curtain.over([1920, 1080], true, t).unwrap();
        assert_eq!((first.at, first.size, first.covers, first.texels.len()), ([0; 2], [1; 2], [1920, 1080], 1));
        assert!(Arc::ptr_eq(&first, &curtain.over([1920, 1080], true, t).unwrap()));
        assert_eq!(curtain.over([1280, 720], true, t).unwrap().covers, [1280, 720]);
    }
}
