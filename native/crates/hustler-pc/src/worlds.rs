// Kaliw, 2026-12-31: GPL-3.0-or-later.
//! What world the game was asked for, and what it does about it. Read in its program of [`crate::title::BUILD`].
//!
//! "New game" and "continue" are requests to one object of the engine's. It has the request it is at, one that waits, and a latch, which a request that a
//! script made leaves on until a script says that it was done with. While the latch is on, the engine refuses the next request, and tells nobody; while
//! only the request is there, another one waits for good. So a story asked for after a server's world whose scripts never said so does not load: the
//! client of a server ends the story's scripts as soon as that world is up.
use std::sync::atomic::{AtomicUsize, Ordering::*};

/// Where the engine has that object.
const REQUESTS: usize = 0x07bb_4f18;
/// The script function that says so (`0x160F24D0D535E0F7`): it lets go of the request the engine is at, and of the latch.
const IS_DONE_WITH: usize = 0x03cd_8820;

static BASE: AtomicUsize = AtomicUsize::new(0);

/// # Safety
/// `base` is where the program of [`crate::title::BUILD`] is mapped.
pub(crate) unsafe fn install(base: usize) {
    BASE.store(base, Release);
}

/// The title's kind-1 pause requests, also observed by VI:MP's pausekeep.
/// The visible menu can go away before the game releases its request.
pub(crate) fn pause_requests() -> u32 {
    let base = BASE.load(Acquire);
    if base == 0 {
        return 0;
    }
    // SAFETY: aligned frame counter in the mapped image of title::BUILD.
    unsafe { ((base + 0x0744_62f0) as *const u32).read_volatile() }
}

/// The object. (Requests are addresses of the engine's; only whether they are there is of interest.)
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Requests {
    at: usize,
    waits: usize,
    latched: bool,
    ready: bool,
}

/// What a script function is called with.
#[repr(C)]
struct Call {
    arguments: *mut u64,
    answer: *mut u64,
    count: i32,
    _more: [u64; 8],
}

impl Requests {
    pub(crate) fn now() -> Option<Requests> {
        let base = BASE.load(Acquire);
        if base == 0 {
            return None;
        }
        // SAFETY: the engine's pointer in its mapped program: nought, or the object, which stays. The two bytes are read as such.
        unsafe {
            let object = ((base + REQUESTS) as *const usize).read_volatile();
            (object != 0).then(|| Requests {
                at: (object as *const usize).read_volatile(),
                waits: ((object + 8) as *const usize).read_volatile(),
                latched: ((object + 0x10) as *const u8).read_volatile() != 0,
                ready: ((object + 0x11) as *const u8).read_volatile() != 0,
            })
        }
    }

    /// It would not take another one.
    fn is_taken(&self) -> bool {
        self.latched || self.at != 0
    }
}

impl std::fmt::Display for Requests {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        let is = |there: usize| if there != 0 { "one" } else { "none" };
        write!(f, "at {}, waiting {}, latch {}, ready {}", is(self.at), is(self.waits), self.latched, self.ready)
    }
}

/// Has the engine take the next request, in case the last one still stands.
///
/// # Safety
/// On a thread that runs one of the game's scripts just now, as if the script called it.
pub(crate) unsafe fn free() {
    let Some(before) = Requests::now() else { return };
    if !before.is_taken() {
        return tracing::info!("worlds: free for the next one ({before})");
    }
    let (mut arguments, mut answer) = ([0u64; 32], [0u64; 4]);
    let mut call = Call { arguments: arguments.as_mut_ptr(), answer: answer.as_mut_ptr(), count: 0, _more: [0; 8] };
    // SAFETY: by contract; the function of this build, with what a script calls it with and more room than it needs.
    unsafe {
        let is_done_with: unsafe extern "system" fn(*mut Call) = std::mem::transmute(BASE.load(Acquire) + IS_DONE_WITH);
        is_done_with(&mut call);
    }
    match Requests::now() {
        Some(after) => tracing::info!("worlds: the last one still stood ({before}); let go of it: {after}"),
        None => tracing::warn!("worlds: nothing is there any more"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn either_the_latch_or_a_request_keeps_the_next_one_out() {
        let none = Requests { ready: true, ..Requests::default() };
        assert!(!none.is_taken());
        assert!(Requests { latched: true, ..none }.is_taken() && Requests { at: 0x1000, ..none }.is_taken());
        assert!(!Requests { waits: 0x1000, ..none }.is_taken(), "one that waits is replaced");
        assert_eq!(Requests { at: 5, ..none }.to_string(), "at one, waiting none, latch false, ready true");
        assert_eq!((std::mem::offset_of!(Call, answer), std::mem::offset_of!(Call, count)), (8, 0x10));
    }
}
