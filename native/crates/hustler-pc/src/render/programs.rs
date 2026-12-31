// VODKA Continued, 2026-12-26. Reuse programs on native pipeline objects.
//! The pipelines of the engine's pipeline objects ([`super::pipelines`] has them by description).
//!
//! The engine draws with an object of its device's; what it described when it created the object was written down then
//! ([`super::device::program`]). An object's address is used again when it is gone, so the description decides: another one at the same address
//! is another pipeline.
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex, OnceLock, RwLock, Weak};
use std::time::{Duration, Instant};

use super::ahead::{Drawn, Wanted};
use super::{collect, created};
use super::desc::Pipeline;
use super::fast::Map;
use super::pipelines::{LONG, Made, Pipelines};
use super::slow::{self, On};
use crate::system::window;

/// After so many turns what was drawn with in them is written down ([`Drawn::lately`]).
const LATELY: u32 = 120;

/// What the engine's object stands for.
pub(crate) struct Program {
    of: Pipeline,
    /// The engine's words for it.
    words: Arc<[u8]>,
    /// As drawn as a rule, and the form that leaves out pixels of each four ([`super::engine::quad_pixels`]).
    whole: Arc<Made>,
    quad: OnceLock<Arc<Made>>,
    pub(crate) samples: u32,
    pub(crate) sample_mask: u32,
}

/// Look up the engine's object while the engine holds it.
pub(crate) type Describe = Box<dyn Fn(&Programs, usize) -> Option<Arc<Program>> + Send + Sync>;

/// Each new object starts empty, including one created at a recycled address.
pub(super) struct Description {
    pub(super) words: Arc<[u8]>,
    found: OnceLock<(Arc<()>, Weak<Program>)>,
}

impl Description {
    pub(super) fn new(words: Arc<[u8]>) -> Self {
        Self { words, found: OnceLock::new() }
    }

    pub(super) fn program(&self, programs: &Programs, object: usize) -> Option<Arc<Program>> {
        remembered(&self.found, &programs.owner, || programs.resolve(object, self.words.clone()))
    }
}

/// The renderer still owns the programs. Neither its state nor the device should be kept alive by the engine's object.
fn remembered<T>(slot: &OnceLock<(Arc<()>, Weak<T>)>, owner: &Arc<()>, resolve: impl FnOnce() -> Option<Arc<T>>) -> Option<Arc<T>> {
    if let Some((from, program)) = slot.get() {
        if Arc::ptr_eq(from, owner)
            && let Some(p) = program.upgrade()
        {
            return Some(p);
        }
        return resolve();
    }
    let p = resolve()?;
    // Racing first uses resolve as before. Any subsequent miss still goes through the description check.
    let _ = slot.set((owner.clone(), Arc::downgrade(&p)));
    Some(p)
}

type Known<T = Program> = (Arc<[u8]>, Option<Arc<T>>);

/// Two recorders can resolve the same object before either publishes it. Both must remember the program the map keeps.
fn publish<T>(known: &mut Map<usize, Known<T>>, object: usize, words: Arc<[u8]>, program: Option<Arc<T>>) -> Option<Arc<T>> {
    use std::collections::hash_map::Entry;

    match known.entry(object) {
        Entry::Occupied(entry) if Arc::ptr_eq(&entry.get().0, &words) => entry.get().1.clone(),
        entry => {
            entry.insert_entry((words, program.clone()));
            program
        }
    }
}

pub(crate) struct Programs {
    pub(crate) pipelines: Pipelines,
    describe: Describe,
    /// Stable across moves and distinct even when another renderer reuses this address.
    owner: Arc<()>,
    by_object: RwLock<Map<usize, Known>>,
    /// Draws wait this long for a pipeline that is not made yet; then they are left out.
    wait: Duration,
    /// The list of what is drawn with, for the next start.
    drawn: Option<Drawn>,
    pub(crate) counts: Counts,
    failed: Mutex<Vec<String>>,
}

#[derive(Default)]
pub(crate) struct Counts {
    objects: AtomicU64,
    /// Objects nobody described, or whose description says something new.
    unknown: AtomicU64,
    /// Draws and dispatches left out because their pipeline was not there yet, and because there never will be one.
    pub(crate) late: AtomicU64,
    pub(crate) without: AtomicU64,
    waited_us: AtomicU64,
    /// Asked for when the engine created them during play, and those of them a draw had to wait for all the same.
    soon: AtomicU64,
    soon_late: AtomicU64,
}

impl Program {
    /// Its programs' hashes, for people.
    pub(crate) fn names(&self) -> String {
        let of = &self.of;
        let mut names: Vec<String> = Vec::new();
        for (stage, hash) in [("cs", of.compute), ("ms", of.mesh), ("vs", of.vertex), ("ps", of.pixel)] {
            names.extend(hash.map(|h| format!("{stage}={h:016x}")));
        }
        names.join(" ")
    }
}

impl Programs {
    pub(crate) fn new(pipelines: Pipelines, describe: Describe, wait: Duration) -> Programs {
        Programs { pipelines, describe, owner: Arc::new(()), by_object: RwLock::default(), wait, drawn: None, counts: Counts::default(), failed: Mutex::default() }
    }

    /// Writes down from now on what is drawn with.
    pub(crate) fn noted_in(self, drawn: Option<Drawn>) -> Programs {
        Programs { drawn, ..self }
    }

    /// Makes what was drawn with in earlier runs, the first of `before` first, and leaves room for what is new. (Behind what a draw waits for.)
    pub(crate) fn ahead(&self, before: &[Wanted]) {
        before.iter().take(self.pipelines.most() * 3 / 4).for_each(|(of, quad)| drop(self.pipelines.prepare(of, *quad)));
    }

    /// The engine created an object with these words during play: its pipeline is made at once, before a draw waits for it.
    pub(crate) fn soon(&self, words: &[u8]) -> Option<Arc<Made>> {
        let of = created::pipeline(words).ok()?;
        self.counts.soon.fetch_add(1, Relaxed);
        Some(self.pipelines.soon(&of, false))
    }

    /// The same, and it is there afterwards, or as long as a draw would have waited is over.
    pub(crate) fn soon_and_wait(&self, words: &[u8]) {
        self.soon(words).iter().for_each(|made| _ = made.wait(self.wait));
    }

    /// Has the driver compile what is in this PC's own list ([`super::met`]) and not kept yet: some pipelines more after each run. How many that were.
    pub(crate) fn keep(&self, list: &Path) -> usize {
        let all = created::pipelines(list).unwrap_or_default();
        all.iter().filter(|of| self.pipelines.keep(of, false) == Ok(true)).count()
    }

    /// A turn of the pipelines is over ([`Pipelines::turn`]). Now and then it is written down what was drawn with lately.
    ///
    /// # Safety
    /// As there.
    pub(crate) unsafe fn turn(&self, through: &dyn Fn(Instant) -> bool) {
        // SAFETY: the caller's.
        let now = unsafe { self.pipelines.turn(through) };
        if now.is_multiple_of(LATELY)
            && let Some(d) = &self.drawn
        {
            d.lately(&self.pipelines.wanted_since(now - LATELY));
        }
    }

    fn note(&self, of: &Pipeline, quad: bool, words: &[u8]) {
        if let Some(d) = &self.drawn {
            d.note(of, quad, words);
        }
    }

    /// What an API object of the engine's draws with. `None`: nobody knows it.
    pub(crate) fn of(&self, object: usize) -> Option<Arc<Program>> {
        (self.describe)(self, object)
    }

    fn resolve(&self, object: usize, words: Arc<[u8]>) -> Option<Arc<Program>> {
        if let Some((w, p)) = self.by_object.read().unwrap_or_else(|e| e.into_inner()).get(&object)
            && Arc::ptr_eq(w, &words)
        {
            return p.clone();
        }
        let program = match created::pipeline(&words) {
            Ok(of) => {
                let whole = self.pipelines.get(&of, false);
                self.note(&of, false, &words);
                let (samples, sample_mask) = of.graphics.as_ref().map_or((1, 1), |g| (g.samples.Count.max(1), g.sample_mask));
                self.counts.objects.fetch_add(1, Relaxed);
                Some(Arc::new(Program { of, words: words.clone(), whole, quad: OnceLock::new(), samples, sample_mask }))
            }
            Err(why) => {
                self.counts.unknown.fetch_add(1, Relaxed);
                self.say(&format!("a pipeline's description: {why}"));
                None
            }
        };
        publish(&mut self.by_object.write().unwrap_or_else(|e| e.into_inner()), object, words, program)
    }

    /// The pipeline to draw with now. `None`: not yet, or never (counted).
    pub(crate) fn ready<'a>(&self, p: &'a Program, quad: bool) -> Option<&'a Arc<Made>> {
        let with_mask = || {
            self.note(&p.of, true, &p.words);
            self.pipelines.get(&p.of, true)
        };
        let made = if quad { p.quad.get_or_init(with_mask) } else { &p.whole };
        if self.pipelines.want(made) {
            return Some(made);
        }
        if let Some(why) = made.failed() {
            self.counts.without.fetch_add(1, Relaxed);
            self.say(why);
            return None;
        }
        // (It may only have been asked for ahead of its time, or its state went because nobody wanted it for long: now it is wanted.)
        let _ = self.pipelines.get(&p.of, quad);
        let began = Instant::now();
        let there = self.comes(made);
        self.counts.waited_us.fetch_add(began.elapsed().as_micros() as u64, Relaxed);
        slow::spent(On::Programs, began.elapsed());
        if let Some(asked) = made.asked_soon() {
            self.counts.soon_late.fetch_add(1, Relaxed);
            if began.elapsed() >= LONG {
                let (before, waited) = (began.saturating_duration_since(asked), began.elapsed());
                let [before, waited] = [before, waited].map(|t| t.as_secs_f64() * 1000.0);
                tracing::info!("PC renderer: {}: created during play {before:.0} ms before its first draw, which waited {waited:.0} ms more", p.names());
            }
        }
        if !there {
            self.counts.late.fetch_add(1, Relaxed);
        }
        there.then_some(made)
    }

    /// Whether it is there within the time a draw waits. The engine takes a frame of half a minute for the end of all things, and the first one of the world
    /// may well wait that long for its pipelines, one after the other: meanwhile it is told that somebody works.
    fn comes(&self, made: &Made) -> bool {
        const SAYS_SO: Duration = Duration::from_secs(1);
        let mut left = if collect::all_is_named() { Duration::ZERO } else { self.wait };
        while !left.is_zero() {
            window::goes_on();
            let (began, time) = (Instant::now(), left.min(SAYS_SO));
            if made.wait(time).is_some() {
                return true;
            }
            // (Sooner than that: there will be none.)
            if began.elapsed() < time {
                return false;
            }
            left -= time;
        }
        false
    }

    fn say(&self, why: &str) {
        let mut f = self.failed.lock().unwrap_or_else(|e| e.into_inner());
        if f.len() < 40 && !f.iter().any(|w| w == why) {
            tracing::warn!(why, "PC renderer: a pipeline that will not draw");
            f.push(why.to_owned());
        }
    }

    pub(crate) fn waiting(&self) -> u64 {
        self.pipelines.stats().waiting
    }

    pub(crate) fn line(&self) -> String {
        let (c, s) = (&self.counts, self.pipelines.stats());
        let n = |v: &AtomicU64| v.load(Relaxed);
        format!(
            "pipelines: {} objects of the engine's ({} not understood), {} made in {:.0} ms of threads (longest {:.0} ms), {} of them from disk in {:.0} ms, {} gone again and {} of those wanted once more ({} \
             may stay), {} waiting, {} failed; \
             {} draws left out until theirs is there, {} for good; waited {} ms; {} created during play and made at once, {} draws waited for one of them; {} root signatures; {}; {} drawn with so far, in all runs",
            n(&c.objects),
            n(&c.unknown),
            s.made,
            s.milliseconds,
            s.longest_milliseconds,
            s.from_disk,
            s.from_disk_milliseconds,
            s.gone,
            s.again,
            self.pipelines.most(),
            s.waiting,
            s.failed,
            n(&c.late),
            n(&c.without),
            n(&c.waited_us) / 1000,
            n(&c.soon),
            n(&c.soon_late),
            s.signatures,
            self.pipelines.kept(),
            self.drawn.as_ref().map_or(0, Drawn::len)
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reuse_is_limited_to_a_live_program_in_the_same_renderer() {
        let slot = OnceLock::new();
        let owner = Arc::new(());
        assert!(remembered(&slot, &owner, || None).is_none());
        let first = remembered(&slot, &owner, || Some(Arc::new(1))).unwrap();
        assert!(Arc::ptr_eq(&first, &remembered(&slot, &owner, || panic!("resolved twice")).unwrap()));
        let other = Arc::new(());
        assert_eq!(*remembered(&slot, &other, || Some(Arc::new(2))).unwrap(), 2);
        let gone = Arc::downgrade(&first);
        drop(first);
        assert!(gone.upgrade().is_none());
        assert!(remembered(&slot, &owner, || None).is_none());
        assert_eq!(*remembered(&slot, &owner, || Some(Arc::new(3))).unwrap(), 3);
    }

    #[test]
    fn competing_misses_keep_the_same_program_until_the_address_is_reused() {
        let mut known = Map::default();
        let words: Arc<[u8]> = Arc::from([1]);
        let owner = Arc::new(());
        let slot = OnceLock::new();
        let first = remembered(&slot, &owner, || publish(&mut known, 1, words.clone(), Some(Arc::new(42)))).unwrap();
        let other = publish(&mut known, 1, words, Some(Arc::new(42))).unwrap();
        assert!(Arc::ptr_eq(&first, &other));
        drop((first, other));
        assert_eq!(*remembered(&slot, &owner, || panic!("lost winner")).unwrap(), 42);
        let next = publish(&mut known, 1, Arc::from([2]), Some(Arc::new(43))).unwrap();
        assert_eq!(*next, 43);
        assert!(remembered(&slot, &owner, || None).is_none());
    }

    #[test]
    fn recorders_share_the_first_live_result() {
        let slot = OnceLock::new();
        let owner = Arc::new(());
        let first = Arc::new(42);
        let start = std::sync::Barrier::new(4);
        std::thread::scope(|scope| {
            for _ in 0..4 {
                scope.spawn(|| {
                    start.wait();
                    let p = remembered(&slot, &owner, || Some(first.clone())).unwrap();
                    assert!(Arc::ptr_eq(&p, &first));
                    assert!(Arc::ptr_eq(&p, &remembered(&slot, &owner, || panic!("miss")).unwrap()));
                });
            }
        });
        assert_eq!(Arc::strong_count(&first), 1);
    }
}
