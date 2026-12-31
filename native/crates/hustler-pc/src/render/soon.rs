//! What the engine creates during play is compiled at once (`docs/PC_RENDER.md`, "Pipelines before play").
//!
//! The engine creates nearly all of its pipelines while it starts. One it creates later it is about to draw with: it leaves the draws out until its own
//! thread has the object, some frames at the most, and then a draw stood still until the driver had compiled it, one pipeline after the other. So these
//! go to the threads that make pipelines when they are created, all at the same time.
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant};

/// `0`: a pipeline the engine creates during play is compiled when a draw wants it, like any other.
const ASKED: &str = "LARP_PC_PIPELINES_SOON";
/// `1`, to try: the engine's call that creates one during play lasts until it is compiled. The engine leaves out what it draws with it meanwhile, as it does
/// where the driver compiles in that call. Not proven for what it draws once and keeps, so it is off.
const STAYS: &str = "LARP_PC_PIPELINES_IN_CALL";

/// With more than this in one stretch the engine loads: it creates thousands then, and draws with few of them.
const MOST: usize = 64;
const STRETCH: Duration = Duration::from_secs(1);

pub(super) fn on() -> bool {
    !std::env::var(ASKED).is_ok_and(|v| v.trim() == "0")
}

pub(super) fn in_call() -> bool {
    std::env::var(STAYS).is_ok_and(|v| v.trim() == "1")
}

#[derive(Default)]
pub(super) struct Soon {
    of: Mutex<Of>,
    told: Condvar,
}

#[derive(Default)]
struct Of {
    /// When this stretch began, how many were created in it, and whether there were too many in it or the one before.
    since: Option<Instant>,
    count: usize,
    loads: bool,
    waiting: Vec<Arc<[u8]>>,
}

impl Of {
    /// One is created. Whether it is during play.
    fn one(&mut self, now: Instant) -> bool {
        let over = self.since.map(|since| now.saturating_duration_since(since)).filter(|&t| t < STRETCH);
        if over.is_none() {
            // (The first of all are the start's. Behind a stretch with too many comes one that is waited out, unless there was a pause.)
            let paused = self.since.is_some_and(|since| now.saturating_duration_since(since) >= 2 * STRETCH);
            self.loads = !paused && (self.since.is_none() || self.count > MOST);
            (self.since, self.count) = (Some(now), 0);
        }
        self.count += 1;
        if self.count > MOST {
            self.loads = true;
            self.waiting.clear();
        }
        !self.loads
    }
}

impl Soon {
    /// The engine created a pipeline with these words. Whether it is one it is about to draw with.
    pub(super) fn created(&self, words: &Arc<[u8]>) -> bool {
        let mut of = self.of.lock().unwrap_or_else(PoisonError::into_inner);
        let soon = of.one(Instant::now());
        if soon {
            of.waiting.push(words.clone());
            drop(of);
            self.told.notify_one();
        }
        soon
    }

    /// Those created since the last call; waits for one.
    pub(super) fn next(&self) -> Vec<Arc<[u8]>> {
        let of = self.of.lock().unwrap_or_else(PoisonError::into_inner);
        let mut of = self.told.wait_while(of, |of| of.waiting.is_empty()).unwrap_or_else(PoisonError::into_inner);
        std::mem::take(&mut of.waiting)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_created_during_play_is_told_from_what_a_start_creates() {
        let (mut of, start) = (Of::default(), Instant::now());
        let at = |ms: u64| start + Duration::from_millis(ms);
        // A start: thousands, for some seconds.
        assert!((0..4000).all(|ms| !of.one(at(ms))));
        // What comes right behind belongs to it; later ones do not, and there may be some at once.
        assert!(!of.one(at(4100)));
        assert!((0..10).all(|n| of.one(at(9000 + n))));
        assert!(of.one(at(10_500)) && of.one(at(11_600)));
        // The world is loaded anew: the first few cannot be told from the others, and what still waits of them is dropped.
        let soon = (0..3000).filter(|n| of.one(at(60_000 + n))).count();
        assert_eq!(soon, MOST);
        assert!(of.waiting.is_empty() && of.one(at(90_000)));
    }

    #[test]
    fn whoever_waits_gets_all_that_came() {
        let soon = Soon::default();
        let words: Arc<[u8]> = vec![1u8, 2].into();
        assert!(!soon.created(&words), "the first of all is the start's");
        soon.of.lock().unwrap().since = Some(Instant::now() - 3 * STRETCH);
        std::thread::scope(|s| {
            let got = s.spawn(|| soon.next());
            assert!(soon.created(&words));
            assert!(Arc::ptr_eq(&got.join().unwrap()[0], &words));
        });
    }
}
