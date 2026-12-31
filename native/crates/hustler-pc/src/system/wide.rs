//! Kaliw, 2026-12-31. Reads of the game's packed files on a drive that is slow at small ones (docs/PC_SYSTEM.md, "Files").
//!
//! Some drives take as long for 32 KiB as for four times that, and no more of them at once: one SATA drive gave 940 reads a second, 30 MiB, whether 7 or
//! 32 waited, but 260 MiB a second in pieces of 1 MiB. A car at speed asks for 3,400 a second, and textures came late. So a small read there takes the
//! whole [`BLOCK`] around it along. Windows keeps that in memory nobody else needs, and what is asked for next to it is there already.
//!
//! It is only done while small reads are seen to take long ([`SLOW`]), and it rests for a while when too little of what
//! was taken along is asked for. (It ended for good at first. Then the title's start, which reads here and there, ended it before there was a world.)
use std::cell::RefCell;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::Relaxed};
use std::time::Instant;

pub(super) const BLOCK: u64 = 256 << 10;
/// A longer read is no small one.
const SMALL: usize = 128 << 10;
/// Smaller files are none the world is streamed from.
const LEAST: u64 = 64 << 20;
/// Microseconds: what took less came out of Windows' memory, and what takes longer on average comes from a slow drive.
const FROM_MEMORY: u32 = 120;
const SLOW: u32 = 700;
/// Every so many blocks it is looked whether they were worth it: six small reads must have found their bytes there for ten blocks. The first so many after
/// a rest are not judged, since who wants the rest of a block comes later than the block.
const TRIAL: u64 = 1024;
/// If they were not, so many small reads go by before the next blocks, and twice as many every further time up to the second number.
const REST: (u64, u64) = (8 << 10, 64 << 10);

/// The blocks of a file that were read as a whole.
pub(super) struct Blocks(Box<[AtomicU64]>);

impl Blocks {
    pub(super) fn of(bytes: u64) -> Blocks {
        let n = if bytes < LEAST { 0 } else { bytes.div_ceil(BLOCK).div_ceil(64) };
        Blocks((0..n).map(|_| AtomicU64::new(0)).collect())
    }

    fn has(&self, n: u64) -> bool {
        self.0[(n / 64) as usize].load(Relaxed) & 1 << (n % 64) != 0
    }

    fn set(&self, n: u64, there: bool) {
        let (word, bit) = (&self.0[(n / 64) as usize], 1 << (n % 64));
        if there { word.fetch_or(bit, Relaxed) } else { word.fetch_and(!bit, Relaxed) };
    }
}

/// How long reads from the drive take on average, in microseconds.
#[derive(Default)]
struct Mean(AtomicU32);

impl Mean {
    /// (Two threads at once may lose one. It is an average.)
    fn add(&self, took: u32) {
        if took >= FROM_MEMORY {
            let (was, took) = (self.0.load(Relaxed), took.min(50_000));
            self.0.store(if was == 0 { took } else { (was * 31 + took) / 32 }, Relaxed);
        }
    }

    fn is_slow(&self) -> bool {
        self.0.load(Relaxed) > SLOW
    }
}

/// What is known of the drive, and what was done.
pub(super) struct Wide {
    small: Mean,
    whole: Mean,
    blocks: AtomicU64,
    found: AtomicU64,
    /// Blocks Windows had given up by the time somebody came for them.
    gone: AtomicU64,
    /// `found` when the blocks being judged began, or `u64::MAX` for those that are not.
    from: AtomicU64,
    /// Small reads until there are blocks again, and how many it was the last time.
    rest: AtomicU64,
    rested: AtomicU64,
    rests: AtomicU64,
    off: bool,
}

impl Wide {
    fn new(off: bool) -> Wide {
        let [blocks, found, gone, rest, rested, rests] = [const { AtomicU64::new(0) }; 6];
        Wide { small: Mean::default(), whole: Mean::default(), blocks, found, gone, from: AtomicU64::new(u64::MAX), rest, rested, rests, off }
    }

    /// `TRIAL` more blocks were read.
    fn judge(&self) {
        let found = self.found.load(Relaxed);
        let from = self.from.swap(found, Relaxed);
        if from == u64::MAX {
            return;
        }
        if found.saturating_sub(from) * 10 >= TRIAL * 6 {
            self.rested.store(0, Relaxed);
            return;
        }
        let rest = (self.rested.load(Relaxed) * 2).clamp(REST.0, REST.1);
        self.rested.store(rest, Relaxed);
        self.from.store(u64::MAX, Relaxed);
        self.rest.store(rest, Relaxed);
        self.rests.fetch_add(1, Relaxed);
    }

    fn on(&self) -> bool {
        // (Once whole blocks are fast the drive is, whatever held up the small ones.)
        !self.off && self.rest.load(Relaxed) == 0 && self.small.is_slow() && (self.whole.0.load(Relaxed) == 0 || self.whole.is_slow())
    }

    /// Reads `out` from `at` on. `read` is how the file is read, `took` how long something took.
    pub(super) fn read<E>(
        &self, of: &Blocks, bytes: u64, at: u64, out: &mut [u8], mut read: impl FnMut(u64, &mut [u8]) -> Result<(), E>, micros: impl Fn(Instant) -> u32,
    ) -> Result<(), E> {
        let end = at.saturating_add(out.len() as u64);
        if of.0.is_empty() || out.is_empty() || out.len() > SMALL || end > bytes {
            return read(at, out);
        }
        let blocks = at / BLOCK..(end - 1) / BLOCK + 1;
        let known = blocks.clone().all(|n| of.has(n));
        let began = Instant::now();
        if known || !self.on() {
            read(at, out)?;
            let took = micros(began);
            if !known {
                self.small.add(took);
                let _ = self.rest.fetch_update(Relaxed, Relaxed, |n| n.checked_sub(1));
            } else if took < FROM_MEMORY {
                self.found.fetch_add(1, Relaxed);
            } else {
                self.gone.fetch_add(1, Relaxed);
                blocks.for_each(|n| of.set(n, false));
            }
            return Ok(());
        }
        thread_local!(static ROOM: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) });
        ROOM.with_borrow_mut(|room| {
            let (from, to) = (blocks.start * BLOCK, (blocks.end * BLOCK).min(bytes));
            room.resize(room.len().max((to - from) as usize), 0);
            let whole = &mut room[..(to - from) as usize];
            // (Who comes for the same block meanwhile reads his own bytes, and does not take it a second time.)
            blocks.clone().for_each(|n| of.set(n, true));
            if read(from, whole).is_err() {
                blocks.clone().for_each(|n| of.set(n, false));
                return read(at, out);
            }
            self.whole.add(micros(began));
            out.copy_from_slice(&whole[(at - from) as usize..(end - from) as usize]);
            let n = blocks.end - blocks.start;
            let was = self.blocks.fetch_add(n, Relaxed);
            if was / TRIAL != (was + n) / TRIAL {
                self.judge();
            }
            Ok(())
        })
    }

    pub(super) fn line(&self) -> String {
        let [blocks, found, gone, rests] = [&self.blocks, &self.found, &self.gone, &self.rests].map(|n| n.load(Relaxed));
        let [small, whole] = [&self.small, &self.whole].map(|m| m.0.load(Relaxed));
        format!("{blocks} whole blocks read, {found} small reads found theirs there and {gone} no longer, {rests} rests; a small read takes the drive {small} us, a block {whole}")
    }
}

/// The game's drive. `LARP_PC_WIDE_READS=0`: every read is as long as it was asked for.
pub(super) fn ours() -> &'static Wide {
    static OURS: OnceLock<Wide> = OnceLock::new();
    OURS.get_or_init(|| Wide::new(std::env::var("LARP_PC_WIDE_READS").is_ok_and(|v| v.trim() == "0")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    const FILE: u64 = LEAST + 1000;

    fn byte(at: u64) -> u8 {
        (at ^ at >> 8 ^ at >> 16) as u8
    }

    /// Reads, checks the bytes, and says from where and how much was read.
    fn one(wide: &Wide, of: &Blocks, at: u64, bytes: usize, took: u32) -> (u64, usize) {
        let (mut out, asked) = (vec![0; bytes], Cell::new((0, 0)));
        let read = |at: u64, out: &mut [u8]| {
            asked.set((at, out.len()));
            out.iter_mut().zip(at..).for_each(|(b, at)| *b = byte(at));
            Ok::<_, ()>(())
        };
        wide.read(of, FILE, at, &mut out, read, |_| took).unwrap();
        assert!(out.iter().zip(at..).all(|(&b, at)| b == byte(at)), "{bytes} from {at}");
        asked.get()
    }

    #[test]
    fn a_slow_drive_is_read_by_the_block_and_a_fast_one_is_not() {
        let (wide, of) = (Wide::new(false), Blocks::of(FILE));
        for n in 0..100 {
            assert_eq!(one(&wide, &of, n * BLOCK + 5, 1000, 300), (n * BLOCK + 5, 1000));
        }
        // It becomes slow. (What Windows had in memory says nothing of the drive.)
        for n in 0..200 {
            one(&wide, &of, n * 7, 1000, if n % 2 == 0 { 2000 } else { 20 });
        }
        assert!(wide.on());
        let before = [&wide.found, &wide.gone].map(|n| n.load(Relaxed));
        let whole = BLOCK as usize;
        assert_eq!(one(&wide, &of, 3 * BLOCK + 70, 1000, 2500), (3 * BLOCK, whole));
        assert_eq!(one(&wide, &of, 3 * BLOCK + 9000, 500, 10), (3 * BLOCK + 9000, 500), "it is there");
        // Over a seam, at the end of the file, and what is no small read.
        assert_eq!(one(&wide, &of, 6 * BLOCK - 10, 20, 2500), (5 * BLOCK, 2 * whole));
        assert_eq!(one(&wide, &of, FILE - 10, 10, 2500), (LEAST, 1000));
        assert_eq!(one(&wide, &of, 9 * BLOCK, SMALL + 1, 2500), (9 * BLOCK, SMALL + 1));
        // What Windows gave up is read as a whole again.
        assert_eq!(one(&wide, &of, 3 * BLOCK, 500, 2500).1, 500);
        assert_eq!(one(&wide, &of, 3 * BLOCK, 500, 2500).1, whole);
        assert_eq!([&wide.found, &wide.gone].map(|n| n.load(Relaxed)), before.map(|n| n + 1));
        // Blocks that come fast: the drive is not slow.
        for n in 20..160 {
            one(&wide, &of, n * BLOCK, 100, 200);
        }
        assert!(!wide.on());
    }

    #[test]
    fn it_rests_while_nobody_wants_the_rest_of_the_blocks() {
        let wide = Wide::new(false);
        wide.small.add(3000);
        // So many blocks, and small reads that find theirs in each of them, until it rests or there were enough.
        let run = |blocks: u64, again: u64| {
            let read = |of: &Blocks, at: u64, took: u32| wide.read(of, FILE, at, &mut [0; 100], |_, _| Ok::<_, ()>(()), |_| took).unwrap();
            let mut of = Blocks::of(FILE);
            for n in 0..blocks {
                if n % 250 == 0 {
                    of = Blocks::of(FILE);
                }
                read(&of, n % 250 * BLOCK, 3000);
                (0..again).for_each(|k| read(&of, n % 250 * BLOCK + 1000 * (k + 1), 10));
            }
            wide.on()
        };
        // The first are not judged, the next are.
        assert!(run(2 * TRIAL - 1, 0));
        assert!(!run(1, 0));
        // It begins again after a while, and the next rest is longer.
        assert!(!run(REST.0 - 1, 0));
        assert!(run(1, 0));
        assert!(!run(2 * TRIAL, 0));
        assert!(!run(2 * REST.0 - 1, 0));
        assert!(run(1, 0));
        // Now they are wanted, late but in number. That is not held against later ones either.
        assert!(run(5 * TRIAL, 1));
        assert_eq!((wide.rests.load(Relaxed), wide.rested.load(Relaxed)), (2, 0));
        assert!(!Wide::new(true).on());
    }

    #[test]
    fn a_block_that_cannot_be_read_costs_nobody_his_bytes() {
        let (wide, of) = (Wide::new(false), Blocks::of(FILE));
        wide.small.add(3000);
        let mut out = [0; 10];
        wide.read(&of, FILE, 50, &mut out, |_, out| if out.len() > 10 { Err(()) } else { out.fill(7); Ok(()) }, |_| 3000).unwrap();
        assert_eq!((out, of.has(0)), ([7; 10], false));
        assert!(wide.read(&of, FILE, 50, &mut out, |_, _| Err(()), |_| 3000).is_err());
        // Small files are read as ever.
        assert!(Blocks::of(LEAST - 1).0.is_empty());
    }
}
