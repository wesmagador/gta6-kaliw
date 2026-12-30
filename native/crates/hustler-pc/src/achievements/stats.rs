// SumoNoir Achievements. Copyright (c) 2026 SumoNoir (github.com/Sumo1433). MIT License, see LICENSE.txt.
// From version 3.2.1 (4c599f6); what Kaliw changed is said in mod.rs.
//! The game's 100% checklist as it stands right now, read from its stat tables in memory.
//!
//! The game keeps its stats the way its saves store them: name tables of joaat hashes (stat
//! names, qualifiers) and groups of four arrays of one length (name index, qualifier index,
//! owner index, value). Every array sits in a block whose 16-byte header starts with the low
//! half of the header's own address, then the size of what follows (`n * 4 + 8`). The arrays
//! move when they grow and nothing found points at them, so they are looked up by those headers.
//! The checklist is the stat `totalprogressmade`: one row per line, owner 0 (the total), the
//! value the line's share done in percent. Names from NotHGM/gta6-hash-database (MIT).
use std::collections::HashMap;

/// joaat("totalprogressmade")
pub const TOTAL_PROGRESS: u32 = 0xd352_6971;
/// joaat("totalplayingtimems")
pub const PLAYING_TIME: u32 = 0xfcf3_7417;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct PlayTime {
    pub total: Option<u64>,
    pub jason: Option<u64>,
    pub lucia: Option<u64>,
    pub together: Option<u64>,
}

#[derive(Default)]
pub struct Snapshot {
    pub shares: HashMap<u32, f32>,
    #[allow(dead_code)]
    pub time: PlayTime,
}

/// Name tables are read no further than this many entries.
const TABLE_MAX: usize = 8192;

struct Block {
    off: usize,
    data: usize,
    /// Its size, when the header gives one that fits.
    size: Option<usize>,
    n: usize,
}

fn word(m: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([m[at], m[at + 1], m[at + 2], m[at + 3]])
}

fn blocks(m: &[u8], base: u64) -> Vec<Block> {
    let mut out = vec![];
    let mut off = (16 - (base % 16) as usize) % 16;
    while off + 16 <= m.len() {
        if word(m, off) == (base + off as u64) as u32 {
            let size = word(m, off + 4) as usize;
            let data = off + 16;
            if size >= 8 {
                // the big name tables carry something else there: read them up to TABLE_MAX
                let fits = data + size <= m.len();
                let n = if fits {
                    (size - 8) / 4
                } else {
                    TABLE_MAX.min((m.len() - data) / 4)
                };
                out.push(Block {
                    off,
                    data,
                    size: fits.then_some(size),
                    n,
                });
            }
        }
        off += 16;
    }
    out
}

fn entry(m: &[u8], b: &Block, i: usize) -> u32 {
    word(m, b.data + i * 4)
}

// Index columns have equal capacities. The allocator rounds the i64 buffer
// separately, so it can have more than twice the space of one index column.
fn groups(bs: &[Block], wide: bool) -> impl Iterator<Item = [&Block; 4]> {
    bs.iter().enumerate().filter_map(move |(i, first)| {
        let size = first.size?;
        if first.n == 0 || (size - 8) % 4 != 0 {
            return None;
        }
        let mut run = [first; 4];
        let mut pos = 1;
        for b in &bs[i + 1..] {
            if b.off > run[pos - 1].data + size + 0x80 {
                break;
            }
            if pos == 3 && wide {
                // Only accept an adjacent value buffer, never a later heap region.
                if b.off < run[2].data + first.n * 4 {
                    continue;
                }
                if b.size.is_none() || !(2 * first.n.max(2) - 2..=3 * first.n).contains(&b.n) {
                    return None;
                }
            } else if b.size != Some(size) {
                continue;
            }
            run[pos] = b;
            pos += 1;
            if pos == 4 {
                return Some(run);
            }
        }
        None
    })
}

fn playing_time(m: &[u8], bs: &[Block], quals: &Block, index: usize) -> PlayTime {
    let mut best = PlayTime::default();
    let mut score = 0;
    for [name, qual, owner, value] in groups(bs, true) {
        let mut times = PlayTime::default();
        let mut count = 0;
        // Each column can end in alignment padding (one fewer i64 in some heaps).
        for r in 0..name.n.min(value.n / 2) {
            if entry(m, name, r) as usize != index {
                continue;
            }
            let q = entry(m, qual, r) as usize;
            if q >= quals.n || entry(m, quals, q) != 0 {
                continue;
            }
            let slot = match entry(m, owner, r) {
                0 => &mut times.total,
                2 => &mut times.jason,
                1 => &mut times.lucia,
                238 => &mut times.together,
                _ => continue,
            };
            let pos = value.data + r * 8;
            let ms = i64::from_le_bytes(m[pos..pos + 8].try_into().unwrap());
            if ms >= 0 && slot.is_none() {
                *slot = Some(ms as u64);
                count += 1;
            }
        }
        if count > score {
            score = count;
            best = times;
        }
    }
    best
}

/// The checklist from a copy of the memory at `base`: each line's qualifier hash and its share
/// done in percent (qualifier 0 is the whole 100%). `known` are qualifier hashes of the
/// checklist, to tell the qualifier table from the others. `None` when the tables are not there.
#[cfg(test)]
pub fn shares(m: &[u8], base: u64, known: &[u32]) -> Option<HashMap<u32, f32>> {
    snapshot(m, base, known).map(|s| s.shares)
}

pub fn snapshot(m: &[u8], base: u64, known: &[u32]) -> Option<Snapshot> {
    let bs = blocks(m, base);
    let table = |b: &Block| 0..b.n.min(TABLE_MAX);
    let quals = bs.iter().max_by_key(|b| {
        table(b)
            .filter(|i| known.contains(&entry(m, b, *i)))
            .count()
    })?;
    let mut best: Option<Snapshot> = None;
    for names in &bs {
        let Some(base_idx) = table(names).find(|i| entry(m, names, *i) == TOTAL_PROGRESS) else {
            continue;
        };
        for [name, qual, owner, value] in groups(&bs, false) {
            let mut found = HashMap::new();
            for r in 0..name.n {
                if entry(m, name, r) as usize == base_idx && entry(m, owner, r) == 0 {
                    let q = entry(m, qual, r) as usize;
                    let pct = f32::from_bits(entry(m, value, r));
                    if q < quals.n && (0.0..=100.5).contains(&pct) {
                        found.insert(entry(m, quals, q), pct);
                    }
                }
            }
            if found.keys().filter(|q| known.contains(q)).count() >= known.len() / 2
                && best.as_ref().is_none_or(|b| found.len() > b.shares.len())
            {
                let time = table(names)
                    .find(|i| entry(m, names, *i) == PLAYING_TIME)
                    .map(|idx| playing_time(m, &bs, quals, idx))
                    .unwrap_or_default();
                best = Some(Snapshot {
                    shares: found,
                    time,
                });
            }
        }
    }
    best
}

/// Reading the running game's memory: the stat heap is one private read-write region.
#[cfg(windows)]
pub mod live {
    use super::*;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use windows_sys::Win32::System::Diagnostics::Debug::ReadProcessMemory;
    use windows_sys::Win32::System::Memory::{MEMORY_BASIC_INFORMATION, VirtualQuery};
    use windows_sys::Win32::System::Threading::GetCurrentProcess;

    static BUSY: AtomicBool = AtomicBool::new(false);
    /// Where the tables were last found, to look there first.
    static LAST: AtomicUsize = AtomicUsize::new(0);
    static RESULT: Mutex<Option<Snapshot>> = Mutex::new(None);

    /// Private read-write regions of 1 to 128 MB: where the game keeps its heaps.
    fn regions() -> Vec<(usize, usize)> {
        let mut out = vec![];
        let mut m = MEMORY_BASIC_INFORMATION::default();
        let mut a = 0x10000usize;
        // SAFETY: a question about this process, with a record of its own.
        while unsafe { VirtualQuery(a as *const _, &mut m, std::mem::size_of_val(&m)) }
            != 0
            && m.RegionSize > 0
        {
            if m.State == 0x1000
                && m.Type == 0x20000
                && m.Protect == 4
                && (1 << 20..=128 << 20).contains(&m.RegionSize)
            {
                out.push((m.BaseAddress as usize, m.RegionSize));
            }
            a = m.BaseAddress as usize + m.RegionSize;
        }
        out
    }

    /// `len` bytes of this process at `at`, or `None` where they cannot be read.
    fn read_memory(at: usize, len: usize) -> Option<Vec<u8>> {
        let mut buf = vec![0u8; len];
        let mut got = 0;
        // SAFETY: Windows copies them, and fails where it cannot; the room is as large as it is told.
        let ok = unsafe { ReadProcessMemory(GetCurrentProcess(), at as *const _, buf.as_mut_ptr().cast(), len, &mut got) };
        (ok != 0 && got == len).then_some(buf)
    }

    fn find(known: &[u32]) -> Option<Snapshot> {
        let last = LAST.load(Ordering::Relaxed);
        let mut all = regions();
        all.sort_by_key(|r| r.0 != last);
        let needle = TOTAL_PROGRESS.to_le_bytes();
        for (base, size) in all {
            let Some(m) = read_memory(base, size) else {
                continue;
            };
            if !m.as_chunks::<4>().0.contains(&needle) {
                continue;
            }
            if let Some(s) = snapshot(&m, base as u64, known) {
                LAST.store(base, Ordering::Relaxed);
                return Some(s);
            }
        }
        None
    }

    /// Reads the checklist again in the background; `take` hands it over when it is done.
    pub fn request(known: &'static [u32]) {
        if BUSY.swap(true, Ordering::AcqRel) {
            return;
        }
        std::thread::spawn(move || {
            let s = find(known);
            *RESULT.lock().unwrap_or_else(|e| e.into_inner()) = Some(s.unwrap_or_default());
            BUSY.store(false, Ordering::Release);
        });
    }

    /// The last reading, once, when a new one is ready (empty when the tables were not found).
    pub fn take() -> Option<Snapshot> {
        RESULT.lock().unwrap_or_else(|e| e.into_inner()).take()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A block at `at` with its header, in a buffer that starts at address `base`.
    fn put(m: &mut Vec<u8>, base: u64, at: usize, words: &[u32]) {
        let end = at + 16 + words.len() * 4;
        if m.len() < end + 16 {
            m.resize(end + 16, 0);
        }
        m[at..at + 4].copy_from_slice(&((base + at as u64) as u32).to_le_bytes());
        m[at + 4..at + 8].copy_from_slice(&((words.len() * 4 + 8) as u32).to_le_bytes());
        for (i, w) in words.iter().enumerate() {
            m[at + 16 + i * 4..at + 20 + i * 4].copy_from_slice(&w.to_le_bytes());
        }
    }

    #[test]
    fn reads_time_and_checklist_from_one_heap() {
        let base = 0x2_5500_0000;
        let mut m = vec![];
        let stunts = 0x0a1a_8fe7;
        put(&mut m, base, 0x100, &[0, TOTAL_PROGRESS, PLAYING_TIME]);
        put(&mut m, base, 0x200, &[0, stunts, 0x1c85_7fcb]);
        put(&mut m, base, 0x300, &[1, 1]);
        put(&mut m, base, 0x320, &[0, 1]);
        put(&mut m, base, 0x340, &[0, 0]);
        put(&mut m, base, 0x360, &[100f32.to_bits(), 2f32.to_bits()]);
        // full-SARC0001, including a second owner 0 with a different qualifier.
        put(&mut m, base, 0x500, &[2, 2, 2, 2, 2, 2]);
        put(&mut m, base, 0x530, &[0, 0, 0, 0, 2, 0]);
        put(&mut m, base, 0x560, &[2, 0, 25, 1, 0, 238]);
        put(
            &mut m,
            base,
            0x590,
            &[
                202053835, 0, 310306611, 0, 1881382, 0, 108128804, 0, 1040240, 0, 71288236, 0, 0, 0,
            ],
        );
        let read = |m: &[u8]| snapshot(m, base, &[stunts]).unwrap();
        let s = read(&m);
        assert_eq!(s.shares[&0], 100.0);
        assert_eq!(
            s.time,
            PlayTime {
                total: Some(310306611),
                jason: Some(202053835),
                lucia: Some(108128804),
                together: Some(71288236)
            }
        );
        m[0x5ac] = 1;
        m[0x5a7] = 0xff;
        assert_eq!(read(&m).time.total, Some(310306611 + (1u64 << 32)));
        assert_eq!(read(&m).time.jason, None);
        assert_eq!(read(&m[..0x5c0]).time, PlayTime::default());
    }

    #[test]
    fn reads_the_checklist_rows() {
        let base = 0x2_5500_0000u64;
        let (stunts, animals, other) = (0x0a1a_8fe7u32, 0xe759_c3f0u32, 0x1234_5678u32);
        let mut m = vec![];
        put(
            &mut m,
            base,
            0x100,
            &[0xdead_beef, TOTAL_PROGRESS, 0x1111_1111],
        );
        put(&mut m, base, 0x200, &[0, stunts, animals, other]);
        // rows: (total, stunts, Lucia), (total, stunts, all), (other stat, animals, all), (total, animals, all)
        let rows = 4;
        let col = 0x300;
        let stride = (16 + rows * 4 + 0xf) & !0xf;
        put(&mut m, base, col, &[1, 1, 2, 1]);
        put(&mut m, base, col + stride, &[1, 1, 2, 2]);
        put(&mut m, base, col + 2 * stride, &[1, 0, 0, 0]);
        put(
            &mut m,
            base,
            col + 3 * stride,
            &[
                9.0f32.to_bits(),
                2.0f32.to_bits(),
                50.0f32.to_bits(),
                8.0f32.to_bits(),
            ],
        );
        let s = shares(&m, base, &[stunts, animals]).unwrap();
        assert_eq!(s.get(&stunts), Some(&2.0));
        assert_eq!(s.get(&animals), Some(&8.0));
        assert_eq!(s.len(), 2);
        // the same bytes at another address are not a table
        assert!(shares(&m, base + 0x10, &[stunts, animals]).is_none());
    }
}
