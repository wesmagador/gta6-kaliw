// Kaliw, 2026-12-28. Ported from Kaliw's `larp-hle/src/settings.rs` (`hdr_step`), GPL-3.0-or-later.
//! The engine sometimes misses its HDR settings when it starts, and the picture stays dim until one of them changes. So one of them changes for a
//! frame, once the world is there: its black level goes one step up, and back. `LARP_HDR_REFRESH=0` leaves that out.
use std::sync::atomic::{AtomicU8, AtomicU32, Ordering::*};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use larp_game::hooks::SettingsManager;
use larp_game::settings::{BLOCK_SIZE, HDR_BLACK_LEVEL, Kind};

use super::Block;

/// So long the world has been there.
const SETTLED: Duration = Duration::from_secs(2);

static AT: AtomicU8 = AtomicU8::new(WAITS);
const WAITS: u8 = 0;
/// The engine was given the other level.
const GIVEN: u8 = 1;
const DONE: u8 = 2;
/// The level it had.
static HAD: AtomicU32 = AtomicU32::new(0);

/// One step from this level, within 0 to 100.
fn beside(level: u32) -> u32 {
    if level < 100 { level + 1 } else { level - 1 }
}

/// Settings are about to be made current: what the player set would undo the step.
///
/// # Safety
/// As for [`Block::put`].
pub(super) unsafe fn applying(block: Block) {
    if AT.load(Acquire) != GIVEN {
        return;
    }
    let had = HAD.load(Relaxed);
    // SAFETY: by contract; a field of the table's.
    unsafe {
        if block.get(HDR_BLACK_LEVEL, Kind::U32) == f64::from(had) {
            block.put(HDR_BLACK_LEVEL, Kind::U32, beside(had).into());
        }
    }
}

fn wanted() -> bool {
    static WANTED: OnceLock<bool> = OnceLock::new();
    *WANTED.get_or_init(|| !std::env::var("LARP_HDR_REFRESH").is_ok_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no")))
}

/// The world has been there for a while.
fn settled() -> bool {
    static SINCE: Mutex<Option<Instant>> = Mutex::new(None);
    let mut since = SINCE.lock().unwrap_or_else(PoisonError::into_inner);
    if !crate::render::frames::world_drawn() {
        *since = None;
        return false;
    }
    since.get_or_insert_with(Instant::now).elapsed() >= SETTLED
}

/// Once a frame, before the engine asks whether there are new settings.
///
/// # Safety
/// `manager` is the engine's keeper of its settings, as `m` has it, and nobody else is at it.
pub(super) unsafe fn frame(manager: usize, m: &SettingsManager) {
    use crate::render::hdr;
    let at = AT.load(Acquire);
    if at == DONE {
        return;
    }
    if at == WAITS {
        if !wanted() || hdr::screen().is_none() {
            return AT.store(DONE, Release);
        }
        if !hdr::shown() || !settled() {
            return;
        }
    }
    // SAFETY: by contract.
    let Some(mut copy) = (unsafe { super::current(manager, m) }) else { return };
    let block = Block(copy.as_mut_ptr().cast());
    // SAFETY: a copy of ours, as large as the engine's; a field of the table's.
    let level = unsafe { block.get(HDR_BLACK_LEVEL, Kind::U32) } as u32;
    let to = if at == WAITS {
        HAD.store(level, Relaxed);
        AT.store(GIVEN, Release);
        beside(level)
    } else {
        // (From here on the player's own counts again.)
        AT.store(DONE, Release);
        let had = HAD.load(Relaxed);
        if level != beside(had) {
            tracing::info!("settings: the HDR black level is {level} by now and stays");
            return;
        }
        had
    };
    // SAFETY: as above; the keeper copies the block.
    let took = unsafe {
        block.put(HDR_BLACK_LEVEL, Kind::U32, to.into());
        super::give(manager, m, block)
    };
    if !took {
        AT.store(DONE, Release);
    }
    tracing::info!("settings: the HDR black level goes from {level} to {to}, so that the engine takes its HDR settings{}", if took { "" } else { " (it did not)" });
}

const _: () = assert!(HDR_BLACK_LEVEL + 4 <= BLOCK_SIZE);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_step_stays_within_the_slider() {
        assert_eq!([0, 50, 99, 100].map(beside), [1, 51, 100, 99]);
        assert!((0..=100).all(|level| beside(level) != level && beside(level) <= 100));
    }
}
