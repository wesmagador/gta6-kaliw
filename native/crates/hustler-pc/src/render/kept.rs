// VODKA Continued, 2026-12-26. Isolate tests sharing the renderer device and counters.
//! Constants the card cannot take where they lie, copied once (`docs/PC_RENDER.md`, "Constants").
//!
//! Blocks of constants in the game's files begin on 16 bytes, which was enough for the console; a card of a PC takes them from multiples of
//! 256 only. They lie in memory of the card, which the processor reads a thousand times slower than its own, and change seldom: a copy
//! serves every list until the memory behind it is written again ([`Space::stamp`]).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex, MutexGuard};

use super::fast::Map;
use super::space::Space;
use super::views::Mapped;

const SHARDS: usize = 64;
/// Frames without use after which a copy goes. (No list in flight is that old.)
const IDLE: u64 = 600;
/// Memory is taken in pieces of this.
const CHUNK: u64 = 4 << 20;
/// How much of a copy is compared when one is looked at again.
const LOOK: usize = 1024;

#[derive(Clone, Copy)]
struct Place {
    block: Block,
    va: u64,
    short: u64,
    cpu: usize,
}

struct Copy {
    at: Place,
    room: u32,
    stamp: u64,
    used: u64,
}

/// The mappings never move or retire. Even if two addresses happen to touch,
/// a copy must fit in one mapping.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
struct Block {
    chunk: u32,
    offset: u32,
}

/// Index each free stretch by size for best fit and by location for joining
/// neighbours. A stretch can include the unused tail of any chunk.
#[derive(Default)]
struct Free {
    by_size: BTreeSet<(u32, Block)>,
    by_start: BTreeMap<Block, u32>,
}

impl Free {
    fn insert(&mut self, at: Block, len: u32) {
        self.by_start.insert(at, len);
        self.by_size.insert((len, at));
    }

    fn remove(&mut self, at: Block, len: u32) {
        self.by_start.remove(&at);
        self.by_size.remove(&(len, at));
    }

    fn take(&mut self, bytes: u32, grow: impl FnOnce() -> Option<u32>) -> Option<Block> {
        debug_assert!(bytes.is_power_of_two() && bytes >= 256 && u64::from(bytes) <= CHUNK);
        let (len, at) = if let Some(&(len, at)) = self.by_size.range((bytes, Block::default())..).next() {
            self.remove(at, len);
            (len, at)
        } else {
            (CHUNK as u32, Block { chunk: grow()?, offset: 0 })
        };
        if len > bytes {
            self.insert(Block { offset: at.offset + bytes, ..at }, len - bytes);
        }
        Some(at)
    }

    fn give(&mut self, mut at: Block, mut bytes: u32) {
        let end = Block { offset: at.offset + bytes, ..at };
        if let Some((&left, &len)) = self.by_start.range(..at).next_back()
            && left.chunk == at.chunk && left.offset + len == at.offset
        {
            self.remove(left, len);
            at = left;
            bytes += len;
        }
        if let Some(&len) = self.by_start.get(&end) {
            self.remove(end, len);
            bytes += len;
        }
        self.insert(at, bytes);
    }
}

#[derive(Default)]
struct Rooms {
    free: Free,
    chunks: Vec<Mapped>,
}

/// Keep each request counter alongside its own lock. Recording threads
/// working on different shards used to write the same counter on every lookup.
#[derive(Default)]
#[repr(align(64))]
struct Shard {
    copies: Mutex<Map<(u64, u32), Copy>>,
    asked: AtomicU64,
}

impl Shard {
    fn request(&self) -> MutexGuard<'_, Map<(u64, u32), Copy>> {
        let copies = locked(&self.copies);
        // This lock serializes all writers. The log can still read without taking any shard locks.
        self.asked.store(self.asked.load(Relaxed).wrapping_add(1), Relaxed);
        copies
    }
}

/// A live report can straddle concurrent requests. After the workers finish, every request counts exactly once.
fn requests(shards: &[Shard]) -> u64 {
    shards.iter().fold(0u64, |total, shard| total.wrapping_add(shard.asked.load(Relaxed)))
}

pub(crate) struct Kept {
    space: Arc<Space>,
    shards: [Shard; SHARDS],
    rooms: Mutex<Rooms>,
    frame: AtomicU64,
    /// Copies made, refreshed, retired, checked and found stale despite no recorded write.
    made: AtomicU64,
    again: AtomicU64,
    gone: AtomicU64,
    looked: AtomicU64,
    stale: AtomicU64,
}

// SAFETY: the places are addresses in memory that is mapped for good; everything else is behind locks or atomic.
unsafe impl Send for Kept {}
// SAFETY: as above.
unsafe impl Sync for Kept {}

fn locked<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// The room a copy of `size` bytes takes.
fn room(size: u32) -> u32 {
    size.max(1).next_multiple_of(256).next_power_of_two()
}

impl Kept {
    pub(crate) fn new(space: Arc<Space>) -> Kept {
        let n = || AtomicU64::new(0);
        Kept {
            space,
            shards: std::array::from_fn(|_| Shard::default()),
            rooms: Mutex::default(),
            frame: n(),
            made: n(),
            again: n(),
            gone: n(),
            looked: n(),
            stale: n(),
        }
    }

    fn shard(&self, address: u64) -> usize {
        ((address >> 4).wrapping_mul(0x9e37_79b9_7f4a_7c15) >> 58) as usize % SHARDS
    }

    /// # Safety
    /// As for `get`: nobody writes the source while it is being read.
    unsafe fn make(&self, address: u64, size: u32, stamp: u64, used: u64) -> Option<Copy> {
        if u64::from(size) > CHUNK {
            return None;
        }
        let room = room(size);
        let at = {
            let Rooms { free, chunks } = &mut *locked(&self.rooms);
            let block = free.take(room, || {
                let index = u32::try_from(chunks.len()).ok()?;
                chunks.push(self.space.near(CHUNK).ok()?);
                Some(index)
            })?;
            let chunk = &chunks[block.chunk as usize];
            let offset = u64::from(block.offset);
            Place { block, va: chunk.va + offset, short: chunk.short + offset, cpu: chunk.cpu + offset as usize }
        };
        // SAFETY: the caller's; the room is as long.
        if !unsafe { self.space.read(address, at.cpu as *mut u8, u64::from(size)) } {
            locked(&self.rooms).free.give(at.block, room);
            return None;
        }
        Some(Copy { at, room, stamp, used })
    }

    /// The card's address of a copy of the constants at a title address, a multiple of 256, and its short one. `None`: nobody sees when their
    /// memory is written, or there is none.
    ///
    /// # Safety
    /// Nobody writes the bytes meanwhile: they are constants a draw is about to use.
    pub(crate) unsafe fn get(&self, address: u64, size: u32) -> Option<(u64, u64)> {
        // (Asked before the bytes are read: what is written meanwhile makes the copy one to be made again.)
        let stamp = self.space.stamp(address, u64::from(size))?;
        let now = self.frame.load(Relaxed);
        let mut shard = self.shards[self.shard(address)].request();
        if let Some(c) = shard.get_mut(&(address, size)) {
            c.used = now;
            if c.stamp != stamp {
                // The engine does not write what a list in flight reads: so none reads the copy of it either.
                // SAFETY: the caller's; the room is as long.
                if !unsafe { self.space.read(address, c.at.cpu as *mut u8, u64::from(size)) } {
                    return None;
                }
                c.stamp = stamp;
                self.again.fetch_add(1, Relaxed);
            }
            return Some((c.at.va, c.at.short));
        }
        // SAFETY: the caller's.
        let copy = unsafe { self.make(address, size, stamp, now) }?;
        let at = copy.at;
        shard.insert((address, size), copy);
        self.made.fetch_add(1, Relaxed);
        Some((at.va, at.short))
    }

    /// A frame ended: some copies nobody uses any more go, and one is looked at again.
    pub(crate) fn frame(&self) {
        let now = self.frame.fetch_add(1, Relaxed) + 1;
        let mut shard = locked(&self.shards[now as usize % SHARDS].copies);
        let mut gone = Vec::new();
        shard.retain(|_, c| {
            let stays = c.used + IDLE > now;
            if !stays {
                gone.push((c.room, c.at.block));
            }
            stays
        });
        if !shard.is_empty() {
            let which = now as usize / SHARDS % shard.len();
            if let Some((&(address, size), c)) = shard.iter_mut().nth(which) {
                self.look(address, size, c);
            }
        }
        drop(shard);
        if !gone.is_empty() {
            self.gone.fetch_add(gone.len() as u64, Relaxed);
            let mut r = locked(&self.rooms);
            for (room, at) in gone {
                r.free.give(at, room);
            }
        }
    }

    fn look(&self, address: u64, size: u32, c: &mut Copy) {
        let (mut there, mut here) = ([0u8; LOOK], [0u8; LOOK]);
        let n = LOOK.min(size as usize);
        // SAFETY: the memory behind the address is mapped while it has a stamp; the copy's is for good.
        unsafe {
            if self.space.stamp(address, u64::from(size)) != Some(c.stamp) || !self.space.read(address, there.as_mut_ptr(), n as u64) {
                return;
            }
            std::ptr::copy_nonoverlapping(c.at.cpu as *const u8, here.as_mut_ptr(), n);
        }
        self.looked.fetch_add(1, Relaxed);
        if there[..n] != here[..n] && self.space.stamp(address, u64::from(size)) == Some(c.stamp) {
            if self.stale.fetch_add(1, Relaxed) < 24 {
                let i = (0..n / 4).find(|i| there[4 * i..4 * i + 4] != here[4 * i..4 * i + 4]).unwrap_or(0);
                let word = |of: &[u8]| u32::from_le_bytes([of[4 * i], of[4 * i + 1], of[4 * i + 2], of[4 * i + 3]]);
                tracing::info!(
                    "PC renderer: kept constants are old: {size} bytes at {address:#x}, word {i}: {:08x} was {:08x}",
                    word(&there),
                    word(&here)
                );
            }
            // (Made again at its next use.)
            c.stamp = u64::MAX;
        }
    }

    /// Made, made again, and stale.
    #[cfg(test)]
    pub(crate) fn numbers(&self) -> (u64, u64, u64) {
        (self.made.load(Relaxed), self.again.load(Relaxed), self.stale.load(Relaxed))
    }

    pub(crate) fn line(&self) -> String {
        let n = |v: &AtomicU64| v.load(Relaxed);
        let asked = requests(&self.shards);
        let r = locked(&self.rooms);
        format!(
            "constants off 256 bytes: {} copies made, {} made again, {} gone, asked for {} times; {} MiB; {} looked at again, {} not the same though nobody wrote them",
            n(&self.made),
            n(&self.again),
            n(&self.gone),
            asked,
            r.chunks.len() as u64 * CHUNK >> 20,
            n(&self.looked),
            n(&self.stale)
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::testgpu::Gpu;

    #[test]
    fn mixed_sizes_split_a_retired_room_without_growing() {
        let mut free = Free::default();
        let rooms: Vec<_> = (0..CHUNK / 65536).map(|_| free.take(65536, || Some(0)).unwrap()).collect();
        let old = rooms[17];
        free.give(old, 65536);
        let mut offset = old.offset;
        for size in [1, 192, 257, 768, 2048, 4096, 8192, 16384, 32768] {
            let at = free.take(room(size), || None).expect("space in the old room");
            assert_eq!(at, Block { chunk: 0, offset });
            assert_eq!(at.offset % 256, 0);
            offset += room(size);
        }
        assert_eq!(offset, rooms[18].offset);
        assert!(free.take(256, || None).is_none());
    }

    #[test]
    fn small_copies_leave_the_only_large_hole_intact() {
        let mut free = Free::default();
        let unit = CHUNK as u32 / 8;
        let large = free.take(4 * unit, || Some(0)).unwrap();
        free.take(unit, || None).unwrap();
        let small = free.take(2 * unit, || None).unwrap();
        free.take(unit, || None).unwrap();
        free.give(large, 4 * unit);
        free.give(small, 2 * unit);
        assert_eq!(free.take(256, || None), Some(small));
        assert_eq!(free.take(4 * unit, || None), Some(large));
    }

    #[test]
    fn every_order_of_frees_reassembles_the_chunk() {
        let sizes = [256, 512, 256, 1024];
        for a in 0..4 {
            for b in 0..4 {
                for c in 0..4 {
                    if a == b || a == c || b == c {
                        continue;
                    }
                    let mut free = Free::default();
                    let blocks = sizes.map(|n| free.take(n, || Some(0)).unwrap());
                    for i in [a, b, c, 6 - a - b - c] {
                        free.give(blocks[i], sizes[i]);
                    }
                    assert_eq!(free.take(CHUNK as u32, || None), Some(blocks[0]));
                    assert!(free.by_size.is_empty() && free.by_start.is_empty());
                }
            }
        }
    }

    #[test]
    fn late_frees_rejoin_only_their_own_chunk() {
        let mut free = Free::default();
        let half = CHUNK as u32 / 2;
        let first = free.take(half, || Some(0)).unwrap();
        let last = free.take(half, || None).unwrap();
        let next = free.take(half, || Some(1)).unwrap();
        free.give(last, half);
        assert!(free.take(half * 2, || None).is_none());
        free.give(next, half);
        assert_eq!(free.take(half * 2, || None), Some(next));
        free.give(first, half);
        assert_eq!(free.take(half * 2, || None), Some(first));
        assert!(free.take(256, || None).is_none());
    }

    #[test]
    fn request_counts_include_shared_and_independent_shards() {
        let shards: [Shard; 5] = std::array::from_fn(|_| Shard::default());
        std::thread::scope(|scope| {
            for own in &shards[1..] {
                scope.spawn(|| {
                    for _ in 0..512 {
                        drop(shards[0].request());
                        drop(own.request());
                    }
                });
            }
        });
        assert_eq!(shards[0].asked.load(Relaxed), 2048);
        assert!(shards[1..].iter().all(|s| s.asked.load(Relaxed) == 512));
        assert_eq!(requests(&shards), 4096);
    }

    #[test]
    fn a_copy_serves_until_its_memory_is_written_again() {
        let _card_test = crate::d3d::tests::one_at_a_time();
        let Some(gpu) = Gpu::get() else { return };
        let space = Arc::new(Space::new(&gpu.device).expect("the space"));
        let kept = Kept::new(space.clone());
        let address = (7u64 << 30) + 65536 - 32;
        space.hold(address, 4096).expect("held");
        let write = |to: u64, value: u32, words: usize| {
            let bytes = vec![value; words];
            // SAFETY: our own words.
            unsafe { space.write(to, bytes.as_ptr().cast(), 4 * words as u64) }.expect("written");
        };
        // (Over the end of a piece of 64 KiB.)
        write(address, 5, 48);
        // SAFETY: nobody else writes here.
        let get = |size: u32| unsafe { kept.get(address, size) };
        // Simulate a source disappearing between stamp and read. A failed copy
        // must restore the entire chunk before the next, smaller allocation.
        // SAFETY: this address is unmapped, with no concurrent writers.
        assert!(unsafe { kept.make(9 << 30, 65536, 0, 0) }.is_none());
        assert_eq!(locked(&kept.rooms).free.by_size.first(), Some(&(CHUNK as u32, Block::default())));
        let first = get(192).expect("a copy");
        assert!(first.0 % 256 == 0 && first.1 % 256 == 0 && first.1 < super::super::space::SHORT);
        let chunk = |at: u64| {
            let r = locked(&kept.rooms);
            let c = r.chunks.iter().find(|c| (c.va..c.va + c.bytes).contains(&at)).expect("a chunk");
            (c.resource.clone(), at - c.va)
        };
        let words = |at: u64| {
            let (buffer, place) = chunk(at);
            let bytes = gpu.read_buffer(&buffer, place, 192);
            (u32::from_le_bytes(bytes[..4].try_into().unwrap()), u32::from_le_bytes(bytes[188..].try_into().unwrap()))
        };
        assert_eq!(words(first.0), (5, 5));
        for _ in 0..3 {
            assert_eq!(get(192), Some(first));
        }
        assert_eq!(kept.numbers(), (1, 0, 0));
        assert_eq!(requests(&kept.shards), 4);
        // Written in the second piece alone: the copy is made again, in its place. Another length is another copy.
        write(address + 188, 6, 1);
        assert_eq!((get(192), words(first.0), kept.numbers()), (Some(first), (5, 6), (1, 1, 0)));
        let second = get(64).expect("another copy");
        assert_eq!(second, (first.0 + 256, first.1 + 256));
        let (buffer, place) = chunk(second.0);
        assert_eq!(gpu.read_buffer(&buffer, place, 4), 5u32.to_le_bytes());
        assert_eq!(kept.numbers(), (2, 1, 0));
        // What changes behind the engine's back is found by looking, and put right.
        // SAFETY: mapped memory of the card's.
        unsafe { space.pointer(address).unwrap().cast::<u32>().write_unaligned(9) };
        for _ in 0..8 * SHARDS {
            kept.frame();
            assert!(get(192).is_some());
        }
        assert_eq!((words(first.0), kept.numbers().2 >= 1), ((9, 6), true));
        // Unused for long it goes, and its room serves the next.
        for _ in 0..IDLE as usize + SHARDS {
            kept.frame();
        }
        assert_eq!(locked(&kept.shards[kept.shard(address)].copies).len(), 0);
        assert!(get(192).is_some() && locked(&kept.rooms).chunks.len() == 1);
        let asked = requests(&kept.shards);
        // No memory, or memory nobody sees written: no copy.
        // SAFETY: as above.
        unsafe { assert!(kept.get(9 << 30, 64).is_none() && kept.get(address, 0).is_none()) };
        let line = kept.line();
        assert!(line.contains(&format!("asked for {asked} times")));
        println!("{line}");
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }
}
