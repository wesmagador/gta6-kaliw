//! Kaliw, 2026-12-31. Reads of the game's packed files on a drive that is slow at small ones (docs/PC_SYSTEM.md, "Files").
//!
//! Some drives take as long for 32 KiB as for four times that, and no more of them at once: one SATA drive gave 940 reads a second, 30 MiB, whether 7 or
//! 32 waited, but 260 MiB a second in pieces of 1 MiB. A car at speed asks for 3,400 a second, and textures came late. So a small read there takes the
//! whole [`BLOCK`] around it along. Windows keeps that in memory nobody else needs, and what is asked for next to it is there already.
//!
//! It is only done while small reads are seen to take long ([`SLOW`]), and it ends for good if too little of what was taken along is asked for.
use std::cell::RefCell;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::time::Instant;

pub(super) const BLOCK: u64 = 256 << 10;
/// A longer read is no small one.
const SMALL: usize = 128 << 10;
/// Smaller files are none the world is streamed from.
const LEAST: u64 = 64 << 20;
/// Microseconds: what took less came out of Windows' memory, and what takes longer on average comes from a slow drive.
const FROM_MEMORY: u32 = 120;
const SLOW: u32 = 700;
/// After so many blocks it is looked whether they were worth it: six small reads must have found their bytes there for ten blocks.
const TRIAL: u64 = 1024;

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
#[derive(Default)]
pub(super) struct Wide {
    small: Mean,
    whole: Mean,
    blocks: AtomicU64,
    found: AtomicU64,
    /// Blocks Windows had given up by the time somebody came for them.
    gone: AtomicU64,
    over: AtomicBool,
}

impl Wide {
    fn on(&self) -> bool {
        // (Once whole blocks are fast the drive is, whatever held up the small ones.)
        !self.over.load(Relaxed) && self.small.is_slow() && (self.whole.0.load(Relaxed) == 0 || self.whole.is_slow())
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
            let all = self.blocks.fetch_add(blocks.end - blocks.start, Relaxed) + blocks.end - blocks.start;
            if all >= TRIAL && self.found.load(Relaxed) * 10 < all * 6 && !self.over.swap(true, Relaxed) {
                tracing::info!("files: whole blocks are read no longer: of {all} too few were asked for again");
            }
            Ok(())
        })
    }

    pub(super) fn line(&self) -> String {
        let [blocks, found, gone] = [&self.blocks, &self.found, &self.gone].map(|n| n.load(Relaxed));
        let [small, whole] = [&self.small, &self.whole].map(|m| m.0.load(Relaxed));
        format!("{blocks} whole blocks read, {found} small reads found theirs there and {gone} no longer; a small read takes the drive {small} us, a block {whole}")
    }
}

/// The game's drive. `LARP_PC_WIDE_READS=0`: every read is as long as it was asked for.
pub(super) fn ours() -> &'static Wide {
    static OURS: OnceLock<Wide> = OnceLock::new();
    OURS.get_or_init(|| Wide { over: AtomicBool::new(std::env::var("LARP_PC_WIDE_READS").is_ok_and(|v| v.trim() == "0")), ..Wide::default() })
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
        let (wide, of) = (Wide::default(), Blocks::of(FILE));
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
    fn it_ends_when_nobody_wants_the_rest_of_the_blocks() {
        let run = |again: u64| {
            let wide = Wide::default();
            wide.small.add(3000);
            let read = |at: u64, took: u32, of: &Blocks| wide.read(of, FILE, at, &mut [0; 100], |_, _| Ok::<_, ()>(()), |_| took).unwrap();
            for _ in 0..5 {
                let of = Blocks::of(FILE);
                for n in 0..250 {
                    read(n * BLOCK, 3000, &of);
                    (0..again).for_each(|k| read(n * BLOCK + 1000 * (k + 1), 10, &of));
                }
            }
            wide.on()
        };
        assert_eq!([0, 1, 3].map(run), [false, true, true]);
    }

    #[test]
    fn a_block_that_cannot_be_read_costs_nobody_his_bytes() {
        let (wide, of) = (Wide::default(), Blocks::of(FILE));
        wide.small.add(3000);
        let mut out = [0; 10];
        wide.read(&of, FILE, 50, &mut out, |_, out| if out.len() > 10 { Err(()) } else { out.fill(7); Ok(()) }, |_| 3000).unwrap();
        assert_eq!((out, of.has(0)), ([7; 10], false));
        assert!(wide.read(&of, FILE, 50, &mut out, |_, _| Err(()), |_| 3000).is_err());
        // Small files are read as ever.
        assert!(Blocks::of(LEAST - 1).0.is_empty());
    }
}
