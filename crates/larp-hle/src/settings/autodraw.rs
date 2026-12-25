//! Shortens the draw distance while the title misses its frame time and gives
//! it back once there is room (`LARP_AUTO_DRAW_DISTANCE=1`, opt-in).
//!
//! In Vice City the title's frame grows with what it draws: on a Ryzen 7 5700X
//! about 33 ms at 5000 draws a frame, 37 ms at 7000 and 44 ms above 10000. Only
//! the draw distance changes, never the resolution, ray tracing or textures. It
//! starts from the player's own `draw_scale` and stops at 50%.
//!
//! Opt-in since it did not pay: at 50% for three minutes the median frame there
//! stayed at 36 ms (2026-12-25).

use std::sync::atomic::{AtomicU32, AtomicU8, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

/// Parts of the chosen draw distance, from the player's own down.
const PARTS: [f64; 4] = [1.0, 0.875, 0.75, 0.625];
const LEAST: f64 = 0.5;
/// Frames a decision is made on.
const WINDOW: usize = 45;
/// A longer frame is a loading screen or a pause: it says nothing of the scene.
const BREAK_US: u32 = 250_000;
/// Time for a change to show in the frame times.
const SETTLE_US: u64 = 2_000_000;
/// Calm time before a step back up, doubled each time the step does not hold.
const WAIT_US: u64 = 20_000_000;
const MOST_WAIT_US: u64 = 160_000_000;
/// A step up that lasts this long held.
const HELD_US: u64 = 60_000_000;
/// The base frame rate looked after: a higher cap is not bought with distance.
const BASE_US: u32 = 33_333;

static STEP: AtomicU8 = AtomicU8::new(0);
static CAP: AtomicU32 = AtomicU32::new(0);

struct Auto {
    step: usize,
    times: Vec<u32>,
    since_change: u64,
    calm: u64,
    wait: u64,
    raised: bool,
}

impl Auto {
    const fn new() -> Self {
        Auto { step: 0, times: Vec::new(), since_change: 0, calm: 0, wait: WAIT_US, raised: false }
    }

    /// One frame of `us`. The median frame time in ms when the step changes.
    fn frame(&mut self, us: u32, target: u32) -> Option<f64> {
        if us > BREAK_US {
            self.times.clear();
            return None;
        }
        self.since_change += u64::from(us);
        self.times.push(us);
        if self.times.len() < WINDOW {
            return None;
        }
        let whole: u64 = self.times.iter().map(|&t| u64::from(t)).sum();
        self.times.sort_unstable();
        let median = self.times[WINDOW / 2];
        self.times.clear();
        if self.raised && self.since_change >= HELD_US {
            self.raised = false;
            self.wait = WAIT_US;
        }
        if u64::from(median) * 100 > u64::from(target) * 105 {
            self.calm = 0;
            if self.since_change < SETTLE_US || self.step + 1 == PARTS.len() {
                return None;
            }
            if std::mem::take(&mut self.raised) {
                self.wait = (self.wait * 2).min(MOST_WAIT_US);
            }
            self.step += 1;
        } else {
            self.calm += whole;
            if self.step == 0 || self.calm < self.wait {
                return None;
            }
            self.step -= 1;
            self.raised = true;
        }
        self.calm = 0;
        self.since_change = 0;
        Some(f64::from(median) / 1000.0)
    }
}

fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        std::env::var("LARP_AUTO_DRAW_DISTANCE")
            .is_ok_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "on" | "true" | "yes"))
    })
}

fn target_us(cap: u32) -> u32 {
    if cap == 0 { BASE_US } else { (1_000_000 / cap).max(BASE_US) }
}

/// The title's frame cap, 0 for none.
pub(super) fn note_cap(fps: Option<f64>) {
    CAP.store(fps.map_or(0, |v| v.round().max(0.0) as u32), Relaxed);
}

/// Called once a frame on the title's thread. The median frame time in ms
/// when the draw distance has to change.
pub(super) fn frame() -> Option<f64> {
    if !on() {
        return None;
    }
    static AUTO: Mutex<(Auto, Option<Instant>)> = Mutex::new((Auto::new(), None));
    let mut guard = AUTO.lock().unwrap_or_else(|e| e.into_inner());
    let now = Instant::now();
    let last = guard.1.replace(now)?;
    let us = u32::try_from(now.duration_since(last).as_micros()).unwrap_or(u32::MAX);
    let median = guard.0.frame(us, target_us(CAP.load(Relaxed)))?;
    STEP.store(guard.0.step as u8, Relaxed);
    Some(median)
}

fn at_step(chosen: f64, step: usize) -> f64 {
    (chosen * PARTS[step.min(PARTS.len() - 1)]).max(LEAST.min(chosen))
}

/// The draw distance in use for the `chosen` one. Without a choice the title's
/// own values stay untouched.
pub(super) fn in_use(chosen: Option<f64>) -> Option<f64> {
    chosen.map(|c| at_step(c, usize::from(STEP.load(Relaxed))))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(auto: &mut Auto, us: u32, seconds: u64) {
        let mut left = seconds * 1_000_000;
        while left >= u64::from(us) {
            auto.frame(us, BASE_US);
            left -= u64::from(us);
        }
    }

    #[test]
    fn slow_scenes_step_down_and_calm_ones_step_back() {
        let mut auto = Auto::new();
        run(&mut auto, 33_400, 30);
        assert_eq!(auto.step, 0);
        run(&mut auto, 40_000, 4);
        assert_eq!(auto.step, 1);
        run(&mut auto, 40_000, 30);
        assert_eq!(auto.step, 3);
        run(&mut auto, 33_400, 15);
        assert_eq!(auto.step, 3);
        run(&mut auto, 33_400, 10);
        assert_eq!(auto.step, 2);
    }

    #[test]
    fn a_step_up_that_does_not_hold_waits_longer() {
        let mut auto = Auto::new();
        run(&mut auto, 40_000, 4);
        run(&mut auto, 33_400, 23);
        assert_eq!(auto.step, 0);
        run(&mut auto, 40_000, 4);
        assert_eq!((auto.step, auto.wait), (1, 2 * WAIT_US));
        run(&mut auto, 33_400, 30);
        assert_eq!(auto.step, 1);
    }

    #[test]
    fn single_hitches_and_loading_do_not_count() {
        let mut auto = Auto::new();
        for i in 0..900 {
            auto.frame(if i % 10 == 0 { 120_000 } else { 33_333 }, BASE_US);
        }
        for _ in 0..200 {
            auto.frame(400_000, BASE_US);
        }
        assert_eq!(auto.step, 0);
    }

    #[test]
    fn the_distance_starts_at_the_choice_and_stops_at_half() {
        assert_eq!(at_step(0.8, 0), 0.8);
        assert!((at_step(0.8, 1) - 0.7).abs() < 1e-9);
        assert!((at_step(0.8, 3) - 0.5).abs() < 1e-9);
        assert_eq!(at_step(0.5, 3), 0.5);
        assert_eq!(at_step(0.3, 3), 0.3);
        assert_eq!(in_use(None), None);
        assert_eq!(target_us(60), BASE_US);
        assert_eq!(target_us(0), BASE_US);
        assert_eq!(target_us(20), 50_000);
    }
}
