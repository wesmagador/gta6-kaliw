//! What the player achieved, as the game says it ("Achievements" in docs/PC_SYSTEM.md).
//!
//! Kaliw, 2026-12-30. On the console the game hands each achievement to the online service's library, which sends it as a request. Here that library is
//! never begun, so nothing was ever sent. So we take what the game has waiting, and keep it ourselves ([`crate::achievements`]).
use std::sync::Mutex;

use super::tasks::lock;

/// How many achievements the game knows, and what it keeps of each: here only its number at the service.
const MOST: usize = 0x37;
const KNOWN: usize = 0x713_4028;
const KNOWN_SIZE: usize = 0x28;
const KNOWN_NUMBER: usize = 0x10;
/// What waits to be sent: how many, and where they are.
const WAITING: usize = 0x7EF_FF24;
const WAITING_AT: usize = 0x7EF_FF28;
/// Whether so many milliseconds have gone by since a time of the engine's.
const GONE_BY: usize = 0x512_A7D0;

/// One that waits.
#[repr(C)]
#[derive(Clone, Copy)]
struct Waiting {
    which: i32,
    percent: u32,
    _count: [u32; 2],
    since: u32,
    delay: u16,
    _saved: u8,
}
const _: () = assert!(size_of::<Waiting>() == 0x18);

/// Of those waiting, the ones to tell now, each with its percent; `list` keeps the others, in their order. `told` is what was said of each last.
fn take(list: &mut Vec<Waiting>, told: &mut [u32; MOST], due: impl Fn(&Waiting) -> bool) -> Vec<(usize, u32)> {
    let mut now = Vec::new();
    list.retain(|one| {
        if !due(one) {
            return true;
        }
        let which = usize::try_from(one.which).ok().filter(|&which| which < MOST);
        if let Some(which) = which.filter(|&which| (1..=100).contains(&one.percent) && told[which] != one.percent) {
            told[which] = one.percent;
            now.push((which, one.percent));
        }
        false
    });
    now
}

/// In place of what begins a request for all that wait. The game calls it once a frame and holds the list's lock. While nobody listens they wait on.
pub(super) extern "system" fn send() {
    static TOLD: Mutex<[u32; MOST]> = Mutex::new([0; MOST]);
    if !crate::achievements::kept_here() {
        return;
    }
    let base = super::base();
    // SAFETY: the build's own count and list, which only change under the lock the caller holds; its function reads a clock.
    let now = unsafe {
        let count = (base + WAITING) as *mut u32;
        let list = ((base + WAITING_AT) as *const *mut Waiting).read();
        let waiting = count.read() as usize;
        if waiting == 0 || waiting > MOST || list.is_null() {
            return;
        }
        let gone_by = std::mem::transmute::<usize, extern "system" fn(u32, u32) -> bool>(base + GONE_BY);
        let mut left = std::slice::from_raw_parts(list, waiting).to_vec();
        let now = take(&mut left, &mut lock(&TOLD), |one| one.delay == 0 || gone_by(one.since, one.delay.into()));
        list.copy_from_nonoverlapping(left.as_ptr(), left.len());
        count.write(left.len() as u32);
        now
    };
    for (which, percent) in now {
        // SAFETY: inside the build's own table.
        let number = unsafe { ((base + KNOWN + which * KNOWN_SIZE + KNOWN_NUMBER) as *const i32).read() };
        if let Ok(number) = u32::try_from(number) {
            tracing::debug!("achievement {number}: {percent} %");
            crate::achievements::told(number, percent);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn waiting(which: i32, percent: u32, delay: u16) -> Waiting {
        Waiting { which, percent, _count: [0; 2], since: 0, delay, _saved: 0 }
    }

    #[test]
    fn each_is_told_once_and_when_it_is_due() {
        let mut told = [0; MOST];
        let mut list = vec![waiting(3, 100, 0), waiting(5, 100, 9), waiting(7, 40, 0), waiting(-1, 100, 0), waiting(MOST as i32, 100, 0)];
        assert_eq!(take(&mut list, &mut told, |one| one.delay == 0), [(3, 100), (7, 40)]);
        assert_eq!(list.iter().map(|one| one.which).collect::<Vec<_>>(), [5]);
        list.extend([waiting(3, 100, 0), waiting(7, 41, 0), waiting(8, 0, 0), waiting(9, 101, 0)]);
        assert_eq!(take(&mut list, &mut told, |_| true), [(5, 100), (7, 41)]);
        assert!(list.is_empty());
    }

    #[test]
    fn while_nobody_listens_nothing_is_taken() {
        // (It would look for the game's list, and there is no game.)
        send();
    }
}
