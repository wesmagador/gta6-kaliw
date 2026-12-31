// VODKA Continued, 2026-12-26. Reuse the newest matching file texture without scanning its queue.
// VODKA Continued, 2026-12-26. Drain spare textures in arrival order under memory pressure.
// VODKA Continued, 2026-12-26. Account for file textures released before placement.
// VODKA Continued, 2026-12-27. Empty a heap only when each of its textures has a stretch in the others (awwab12).
// VODKA Continued, 2026-12-26. Isolate tests sharing the renderer device and counters.
//! The card's side of the files' textures (`docs/PC_RENDER.md`, "The files' textures"): memory for them, the textures ([`Tex`]), room in which the
//! processor lays their rows out ([`Card::lay`]), and the queue that copies those ([`Worker`]).
//!
//! Nobody writes to such a texture once it can be seen. So it lies in the layout COMMON for good: the copying queue writes it there and every
//! program reads it there, without a barrier. Its memory is a stretch of a heap, in steps of 4 KiB for small textures and of 64 KiB for all
//! others. The fullest heap with a long enough stretch gets the texture, so that the emptier ones can go. When much of the heaps is free and none is
//! empty, the textures of the emptiest move into the others ([`Card::choose`]): a texture is the same one wherever it lies ([`Tex`], [`Made`]).
//!
//! To make a texture takes the driver a twentieth of a millisecond, and play makes up to a thousand in a second: whenever levels come or go, and at
//! every change of the pictures the title draws in memory of its own. So one that nobody has any more stays for a while where it is, and serves as the
//! next one that would be made by the same description ([`Spares`]).

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::mem::ManuallyDrop;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::time::{Duration, Instant};

use larp_formats::texture::Layout;
use windows::Win32::Foundation::{E_OUTOFMEMORY, HANDLE};
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory2, DXGI_CREATE_FACTORY_FLAGS, DXGI_MEMORY_SEGMENT_GROUP_LOCAL, DXGI_QUERY_VIDEO_MEMORY_INFO, IDXGIAdapter3, IDXGIFactory4};
use windows::Win32::System::Threading::{CreateEventW, SetEvent, WaitForMultipleObjects};
use windows::core::Interface;

use super::decode::{self, family, members, pc_format, typeless};
use super::files_tiles::{self as tiles, Key, Read, Rows};
use super::slow::{self, On};
use super::space::buffer_desc;
use crate::d3d::err;

/// Steps in which memory is dealt out: to textures whose finest level is small, and to all others.
const STEP: [u64; 2] = [4 << 10, 64 << 10];
/// Bytes of a heap for either. (A larger texture gets one of its own size.)
const HEAP: [u64; 2] = [4 << 20, 16 << 20];
/// A heap with nothing in it stays so long.
const KEPT: Duration = Duration::from_secs(5);
/// Textures that move at a time, and their bytes; the same when the card is short of memory.
const MOVES: [(usize, u64); 2] = [(48, 8 << 20), (256, 48 << 20)];
/// A heap that is not empty after so long is used again, and left alone for a while.
const STUBBORN: Duration = Duration::from_secs(3);
const REST: Duration = Duration::from_secs(20);
/// The card is short of memory when Windows lets us have less than so much more.
const SHORT: u64 = 768 << 20;
/// Textures nobody has any more stay for the next ones of their kind: so many bytes of them, for so long. (None while the card is short.)
const SPARE: u64 = 192 << 20;
const SPARE_FOR: Duration = Duration::from_secs(5);
/// Rows are laid out in buffers of so many bytes, of which there are so many while the card is busy with some.
const CHUNK: u64 = 16 << 20;
const CHUNKS: usize = 16;
/// Buffers for rows that nobody has used for a while go, but for these.
const CHUNKS_KEPT: usize = 2;
/// Bytes of rows the card gets in one go.
const AT_ONCE: u64 = 64 << 20;
/// Where the card wants a level's rows to begin.
const PLACEMENT: u64 = D3D12_TEXTURE_DATA_PLACEMENT_ALIGNMENT as u64;
const PITCH: u32 = D3D12_TEXTURE_DATA_PITCH_ALIGNMENT;
/// A texture the card has no room for waits so long for some, and so many bytes of rows wait so at the most.
const PATIENCE: Duration = Duration::from_secs(10);
const WAITING: u64 = 128 << 20;
/// How long the worker sleeps when there is nothing to do, and how often it tidies up.
const NAP: Duration = Duration::from_millis(100);
const TIDY: Duration = Duration::from_millis(250);

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// What nobody has of a heap, in stretches that do not touch.
#[derive(Clone, Default)]
struct Stretches {
    free: BTreeMap<u64, u64>,
    longest: u64,
}

impl Stretches {
    fn of(bytes: u64) -> Stretches {
        Stretches { free: BTreeMap::from([(0, bytes)]), longest: bytes }
    }

    /// The shortest one that is long enough, or its beginning.
    fn take(&mut self, bytes: u64) -> Option<u64> {
        if self.longest < bytes {
            return None;
        }
        let (&at, &len) = self.free.iter().filter(|(_, len)| **len >= bytes).min_by_key(|(at, len)| (**len, **at))?;
        self.free.remove(&at);
        if len > bytes {
            self.free.insert(at + bytes, len - bytes);
        }
        if len == self.longest {
            self.longest = self.free.values().copied().max().unwrap_or(0);
        }
        Some(at)
    }

    fn give(&mut self, at: u64, bytes: u64) {
        let (mut at, mut len) = (at, bytes);
        if let Some((&before, &its)) = self.free.range(..at).next_back()
            && before + its == at
        {
            self.free.remove(&before);
            (at, len) = (before, its + len);
        }
        if let Some(its) = self.free.remove(&(at + len)) {
            len += its;
        }
        self.free.insert(at, len);
        self.longest = self.longest.max(len);
    }
}

/// Of the heaps that fit, prefer the fullest, then the most recently emptied. Break ties by size and index.
fn destination(available: impl Iterator<Item = (usize, u64, u64, Option<Instant>)>) -> Option<usize> {
    use std::cmp::Reverse;
    available.max_by_key(|&(n, used, bytes, empty)| (used, empty.is_none(), empty, Reverse(bytes), Reverse(n))).map(|(n, ..)| n)
}

/// Only the placement state is needed when trying a move.
#[derive(Clone)]
struct TrialHeap {
    bytes: u64,
    used: u64,
    empty: Option<Instant>,
    stretches: Stretches,
}

impl TrialHeap {
    fn of(h: &Heap) -> Self {
        Self { bytes: h.bytes, used: h.used, empty: h.empty, stretches: h.stretches.clone() }
    }
}

/// Whether there is a stretch for each of these in the heaps `others`, dealt out as [`Card::take`] does. (That enough is free in all says little: it
/// may lie in short stretches. What finds none gets a new heap, which is the emptiest then and is chosen next, and so on for good.)
fn all_fit(sizes: &[u64], mut others: Vec<Option<TrialHeap>>) -> bool {
    Card::reserve(&mut others, sizes)
}

/// What a texture is made by. One object is as good as another made by the same.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct Like {
    dimension: i32,
    width: u64,
    height: u32,
    depth: u16,
    levels: u16,
    format: i32,
    /// Whether it may lie in the steps for small ones.
    small: bool,
}

/// Textures nobody has any more, with their memory, by what they were made by. (Each has a number: they go up in the order they came.)
struct Spares {
    all: HashMap<Like, VecDeque<(u64, ID3D12Resource)>>,
    came: BTreeMap<u64, (Like, Place, Instant)>,
    next: u64,
    bytes: u64,
    most: u64,
}

impl Spares {
    fn put(&mut self, like: Like, resource: ID3D12Resource, place: Place) {
        self.next += 1;
        self.bytes += place.bytes;
        self.came.insert(self.next, (like, place, Instant::now()));
        self.all.entry(like).or_default().push_back((self.next, resource));
    }

    fn remove(&mut self, number: u64) -> Option<(ID3D12Resource, Place)> {
        let (like, place, _) = self.came.remove(&number)?;
        self.bytes -= place.bytes;
        let its = self.all.get_mut(&like)?;
        let at = its.iter().position(|(n, _)| *n == number)?;
        let (_, resource) = its.remove(at)?;
        if its.is_empty() {
            self.all.remove(&like);
        }
        Some((resource, place))
    }

    /// The last that came of a kind, if its place is `good`.
    fn take(&mut self, like: &Like, good: impl FnOnce(&Place) -> bool) -> Option<(ID3D12Resource, Place)> {
        let queue = self.all.get_mut(like)?;
        let number = queue.back()?.0;
        let std::collections::btree_map::Entry::Occupied(entry) = self.came.entry(number) else { return None };
        if !good(&entry.get().1) {
            return None;
        }
        // Only this spare can be reused. Leave both indexes intact until its heap is accepted.
        let (_, resource) = queue.pop_back()?;
        let (_, place, _) = entry.remove();
        self.bytes -= place.bytes;
        if queue.is_empty() {
            self.all.remove(like);
        }
        Some((resource, place))
    }

    /// The oldest, if there are more than there may be.
    fn too_many(&mut self) -> Option<(ID3D12Resource, Place)> {
        let number = *self.came.first_key_value().filter(|_| self.bytes > self.most)?.0;
        self.remove(number)
    }

    /// All spares in arrival order. Each description's queue has the same order as its entries
    /// in `came`, even after individual removals. Release the resources outside the lock.
    fn drain(&mut self) -> Vec<(ID3D12Resource, Place)> {
        // An empty map can still have storage for the next spare.
        if self.came.is_empty() {
            return Vec::new();
        }
        let mut over = Vec::with_capacity(self.came.len());
        for (number, (like, place, _)) in std::mem::take(&mut self.came) {
            let queue = self.all.get_mut(&like).expect("a queue for every spare");
            let (n, resource) = queue.pop_front().expect("a queued spare");
            if queue.is_empty() {
                self.all.remove(&like);
            }
            debug_assert_eq!(n, number);
            over.push((resource, place));
        }
        self.bytes = 0;
        over
    }

    /// Those that have been here for so long, and those whose place is not `good`.
    fn over(&mut self, long: Duration, good: impl Fn(&Place) -> bool) -> Vec<(ID3D12Resource, Place)> {
        let over: Vec<u64> = self.came.iter().filter(|(_, (_, place, since))| since.elapsed() >= long || !good(place)).map(|(&n, _)| n).collect();
        over.into_iter().filter_map(|n| self.remove(n)).collect()
    }
}

struct Heap {
    heap: ID3D12Heap,
    bytes: u64,
    used: u64,
    stretches: Stretches,
    /// What lies in it, by where it begins.
    of: BTreeMap<u64, Weak<Tex>>,
    /// Nobody has anything of it since then.
    empty: Option<Instant>,
    /// It is to become empty, since then: nothing new goes into it.
    closing: Option<Instant>,
    /// That came to nothing, then.
    rests: Option<Instant>,
}

impl Heap {
    /// How long the stretches of its textures are: up to where the next one or a free one begins. (What nobody has any more does not move.)
    fn taken(&self) -> Vec<u64> {
        let ends = |at: u64| {
            let next = self.of.range(at + 1..).next().map_or(self.bytes, |(&n, _)| n);
            self.stretches.free.range(at..).next().map_or(next, |(&f, _)| f.min(next))
        };
        self.of.iter().filter(|(_, t)| t.strong_count() > 0).map(|(&at, _)| ends(at) - at).collect()
    }
}

/// A stretch of a heap: of which kind and number, where, and how long.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Place {
    kind: usize,
    heap: usize,
    at: u64,
    bytes: u64,
}

/// Where a texture lies. Its memory goes back when the last who holds this lets go: whoever shows the resource, or has it in a list, does.
pub(super) struct Made {
    card: Arc<Card>,
    pub(super) resource: ID3D12Resource,
    place: Place,
    like: Like,
}

impl Drop for Made {
    fn drop(&mut self) {
        // (Letting go of many takes a while: the worker does.)
        lock(&self.card.graves).push((self.resource.clone(), self.place, self.like));
    }
}

enum Stand {
    /// Not made yet, or there was no memory for it: it is tried again.
    New,
    There(Arc<Made>),
    /// The card has no such texture.
    Never,
}

/// A texture of the files' on the card, with the levels from one on.
pub(super) struct Tex {
    /// The original file name, even if its handle has gone by the time the copy finishes.
    pub(super) name: Option<super::files::Name>,
    me: Weak<Tex>,
    card: Arc<Card>,
    desc: D3D12_RESOURCE_DESC1,
    casts: Vec<DXGI_FORMAT>,
    /// Bytes of its finest level.
    finest: u64,
    /// The file's level that is its first one, the first of the file's that is filled, and how many it has.
    pub(super) base: u32,
    pub(super) held: u32,
    pub(super) levels: u32,
    made: Mutex<Stand>,
    /// What fills it was given to the card. (It has its place before that. Only the [`Worker`] says so.)
    filled: AtomicBool,
    /// The books: nothing is missing in it.
    pub(super) whole: AtomicBool,
    /// Handles that have shown it. (Some do not any more.)
    pub(super) by: Mutex<Vec<u64>>,
}

impl Tex {
    /// For the levels of `key` from `first` on. The card is asked for it when somebody needs it.
    pub(super) fn new(card: &Arc<Card>, key: &Key, layout: &Layout, first: u32) -> Arc<Tex> {
        Self::with_name(card, key, layout, first, None)
    }

    pub(super) fn with_name(card: &Arc<Card>, key: &Key, layout: &Layout, first: u32, name: Option<super::files::Name>) -> Arc<Tex> {
        let l = &layout.desc;
        let held = first.min(l.mips - 1);
        let top = |n: u32| (n >> held).max(1);
        // (Some cards want whole blocks in the first level.)
        let broken = l.block > 1 && (!top(l.width).is_multiple_of(l.block) || !top(l.height).is_multiple_of(l.block));
        let base = if broken && !card.broken_blocks { 0 } else { held };
        let format = pc_format(key[8]);
        let casts = if typeless(format) { Vec::new() } else { members(format).filter(|&m| m != format).map(|m| DXGI_FORMAT(m as i32)).collect() };
        let depth = if tiles::volume(layout) { (l.depth >> base).max(1) } else { l.depth.max(1) };
        let desc = D3D12_RESOURCE_DESC1 {
            Dimension: D3D12_RESOURCE_DIMENSION(key[0] as i32),
            Width: u64::from((l.width >> base).max(1)),
            Height: (l.height >> base).max(1),
            DepthOrArraySize: depth as u16,
            MipLevels: (l.mips - base) as u16,
            Format: DXGI_FORMAT(format as i32),
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Layout: D3D12_TEXTURE_LAYOUT_UNKNOWN,
            ..Default::default()
        };
        let finest = Rows::of(layout, base, 1).bytes();
        Arc::new_cyclic(|me| Tex {
            name,
            me: me.clone(),
            card: card.clone(),
            desc,
            casts,
            finest,
            base,
            held,
            levels: l.mips - base,
            made: Mutex::new(Stand::New),
            filled: AtomicBool::new(false),
            whole: AtomicBool::new(false),
            by: Mutex::default(),
        })
    }

    /// Where it lies now; it is made if it was not. `None`: the card would not (for want of memory, or [never](Tex::is_never)).
    pub(super) fn there(&self) -> Option<Arc<Made>> {
        let mut made = lock(&self.made);
        if let Stand::New = *made {
            *made = self.make().map_or_else(|stand| stand, Stand::There);
        }
        if let Stand::There(m) = &*made { Some(m.clone()) } else { None }
    }

    /// The card has no such texture, however much memory it has.
    pub(super) fn is_never(&self) -> bool {
        matches!(*lock(&self.made), Stand::Never)
    }

    /// Whether the card was given what fills it.
    pub(super) fn is_filled(&self) -> bool {
        self.filled.load(Relaxed)
    }

    /// Bytes of its memory (0 while it has none).
    pub(super) fn bytes(&self) -> u64 {
        if let Stand::There(m) = &*lock(&self.made) { m.place.bytes } else { 0 }
    }

    /// One in a new place, or how it stands without.
    fn make(&self) -> Result<Arc<Made>, Stand> {
        let began = Instant::now();
        let made = self.placed().map_err(|(stand, why)| {
            self.card.failed(&format!("a texture of a file's: {why}"));
            stand
        });
        let c = &self.card.counts;
        c.making.fetch_add(began.elapsed().as_micros() as u64, Relaxed);
        slow::spent(On::Making, began.elapsed());
        if let Ok(m) = &made {
            c.made.fetch_add(1, Relaxed);
            c.alive.fetch_add(1, Relaxed);
            c.alive_bytes.fetch_add(m.place.bytes, Relaxed);
        }
        made.map(Arc::new)
    }

    fn like(&self) -> Like {
        let d = &self.desc;
        let (dimension, format, small) = (d.Dimension.0, d.Format.0, self.finest <= STEP[1]);
        Like { dimension, width: d.Width, height: d.Height, depth: d.DepthOrArraySize, levels: d.MipLevels, format, small }
    }

    fn placed(&self) -> Result<Made, (Stand, String)> {
        let like = self.like();
        if let Some((resource, place)) = self.card.spare(&like, &self.me) {
            self.card.counts.again.fetch_add(1, Relaxed);
            return Ok(Made { card: self.card.clone(), resource, place, like });
        }
        let device = &self.card.device;
        let ask = |alignment: u64| {
            let desc = D3D12_RESOURCE_DESC1 { Alignment: alignment, ..self.desc };
            // SAFETY: a plain query.
            (unsafe { device.GetResourceAllocationInfo2(0, 1, &desc, None) }, desc)
        };
        let small = like.small.then(|| ask(STEP[0])).filter(|(i, _)| i.Alignment == STEP[0] && i.SizeInBytes < HEAP[0]);
        let kind = usize::from(small.is_none());
        let (info, desc) = small.unwrap_or_else(|| ask(0));
        if info.SizeInBytes == u64::MAX {
            return Err((Stand::Never, format!("{:?}: no texture of a card's", self.desc)));
        }
        let (heap, place) = self.card.take(kind, info.SizeInBytes, &self.me).map_err(|why| (Stand::New, why))?;
        let mut made: Option<ID3D12Resource> = None;
        let casts = (!self.casts.is_empty()).then_some(&self.casts[..]);
        // SAFETY: a stretch of a heap of ours that nobody else has; the description and the list live for the call.
        let created = unsafe { device.CreatePlacedResource2(&heap, place.at, &desc, D3D12_BARRIER_LAYOUT_COMMON, None, casts, &mut made) };
        match (created, made) {
            (Ok(()), Some(resource)) => Ok(Made { card: self.card.clone(), resource, place, like }),
            (created, _) => {
                self.card.give(place);
                let short = created.as_ref().is_err_and(|e| e.code() == E_OUTOFMEMORY);
                self.card.full.fetch_or(short, Relaxed);
                Err((if short { Stand::New } else { Stand::Never }, format!("{:?}: {created:?}", self.desc)))
            }
        }
    }

    /// The number the card has for a level (the file's) of a slice.
    fn part(&self, level: u32, slice: u32) -> Option<u32> {
        let own = level.checked_sub(self.base).filter(|&l| l < self.levels)?;
        let slices = if self.desc.Dimension == D3D12_RESOURCE_DIMENSION_TEXTURE3D { 1 } else { u32::from(self.desc.DepthOrArraySize) };
        (slice < slices).then_some(own + slice * self.levels)
    }

    /// A view's words (`None`: of all there is) with the levels as this texture has them. `None`: the card has no such view of it.
    pub(super) fn view(&self, words: Option<&[u32; 10]>) -> Option<[u32; 10]> {
        let (dimension, depth) = (self.desc.Dimension, u32::from(self.desc.DepthOrArraySize));
        let volume = dimension == D3D12_RESOURCE_DIMENSION_TEXTURE3D;
        let own = self.desc.Format.0 as u32;
        let mut w = words.copied().unwrap_or_else(|| {
            let mut w = [0u32; 10];
            (w[2], w[5]) = (D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING, u32::MAX);
            w[1] = match dimension {
                D3D12_RESOURCE_DIMENSION_TEXTURE1D => 2,
                D3D12_RESOURCE_DIMENSION_TEXTURE3D => 8,
                _ => 4,
            };
            if depth > 1 && !volume {
                (w[1], w[7]) = (w[1] + 1, depth);
            }
            w
        });
        // (A view with other dimensions than the texture's takes the card down.)
        let clamp = match (dimension, w[1]) {
            (D3D12_RESOURCE_DIMENSION_TEXTURE1D, 2) | (D3D12_RESOURCE_DIMENSION_TEXTURE3D, 8) => 6,
            (D3D12_RESOURCE_DIMENSION_TEXTURE1D, 3) => 8,
            (D3D12_RESOURCE_DIMENSION_TEXTURE2D, 4) => 7,
            (D3D12_RESOURCE_DIMENSION_TEXTURE2D, 5) => 9,
            (D3D12_RESOURCE_DIMENSION_TEXTURE2D, 9) if depth >= 6 => 6,
            (D3D12_RESOURCE_DIMENSION_TEXTURE2D, 10) if depth >= 6 => 8,
            _ => return None,
        };
        let asked = match pc_format(w[0]) {
            0 => own,
            f => f,
        };
        w[0] = (!typeless(asked) && family(asked) == family(own)).then_some(asked)?;
        let (first, count) = (w[4], w[5]);
        let begin = first.max(self.held).saturating_sub(self.base).min(self.levels - 1);
        if count != u32::MAX {
            w[5] = first.saturating_add(count).saturating_sub(self.base).saturating_sub(begin).clamp(1, self.levels - begin);
        }
        w[4] = begin;
        w[clamp] = (f32::from_bits(w[clamp]) - self.base as f32).max(0.0).to_bits();
        decode::part(&w, false, self.levels, depth, volume)?;
        Some(w)
    }
}

/// A buffer rows are laid out in: ordinary memory the card can read.
struct Chunk {
    resource: ID3D12Resource,
    cpu: usize,
    bytes: u64,
}

#[derive(Default)]
struct Room {
    /// (Whoever has rows in one holds it: one only this list holds is free.)
    all: Vec<Arc<Chunk>>,
    /// The one rows are laid out in just now, and how much of it is taken.
    now: Option<(Arc<Chunk>, u64)>,
    used: Option<Instant>,
}

/// Rows for some levels and slices of a texture, kept until the card has copied them.
pub(super) struct Upload {
    chunk: Arc<Chunk>,
    parts: Vec<(u32, D3D12_PLACED_SUBRESOURCE_FOOTPRINT)>,
    bytes: u64,
}

/// A texture to be filled, for a handle that shows it when it is.
pub(super) struct Job {
    pub(super) handle: u64,
    pub(super) into: Arc<Tex>,
    pub(super) uploads: Vec<Upload>,
    /// Levels it has in common with an older one: that, and the parts (its, ours).
    pub(super) kept: Option<(Arc<Tex>, Vec<(u32, u32)>)>,
    /// When its first bytes were there.
    pub(super) since: Instant,
}

struct Event(HANDLE);
// SAFETY: an event's handle, which any thread may use.
unsafe impl Send for Event {}
// SAFETY: as above.
unsafe impl Sync for Event {}

impl Event {
    fn new() -> Result<Event, String> {
        // SAFETY: a plain creation.
        unsafe { CreateEventW(None, false, false, None) }.map(Event).map_err(err("an event"))
    }
}

#[derive(Default)]
pub(super) struct Counts {
    /// (Of these, those that are one nobody had any more.)
    made: AtomicU64,
    again: AtomicU64,
    /// Microseconds.
    making: AtomicU64,
    failed: AtomicU32,
    alive: AtomicU64,
    alive_bytes: AtomicU64,
    lists: AtomicU64,
    uploaded: AtomicU64,
    parts: AtomicU64,
    parts_kept: AtomicU64,
    /// Times somebody had to wait for room to lay rows out in.
    waits: AtomicU64,
    read_back: AtomicU64,
    /// Textures that moved, their bytes, and heaps that were to become empty: did, did not.
    moved: AtomicU64,
    moved_bytes: AtomicU64,
    emptied: AtomicU64,
    stubborn: AtomicU64,
}

/// See the module.
pub(super) struct Card {
    device: ID3D12Device10,
    queue: ID3D12CommandQueue,
    fence: ID3D12Fence,
    /// The fence's last value. (Held while a list is sent: the values go up in the lists' order.)
    sent: Mutex<u64>,
    /// Textures in blocks may begin with a level that ends within one.
    broken_blocks: bool,
    /// (Whoever wants both takes this before the heaps.)
    spares: Mutex<Spares>,
    heaps: Mutex<[Vec<Option<Heap>>; 2]>,
    graves: Mutex<Vec<(ID3D12Resource, Place, Like)>>,
    /// Textures that are to lie elsewhere.
    moves: Mutex<VecDeque<Weak<Tex>>>,
    /// Windows lets us have little more than we have.
    short: AtomicBool,
    /// It gave us no memory for a heap: nobody asks for another before the worker says so ([`Worker::next`]).
    full: AtomicBool,
    /// How long a texture waits for memory.
    patience: Mutex<Duration>,
    /// It has no memory at all.
    #[cfg(test)]
    none: AtomicBool,
    room: Mutex<Room>,
    /// What is to be done, and how many of the first ones somebody waits for.
    jobs: Mutex<(VecDeque<Job>, usize)>,
    /// Set when there is something to do; set when the card has come so far.
    woken: [Event; 2],
    adapter: Option<IDXGIAdapter3>,
    failures: Mutex<Vec<String>>,
    pub(super) counts: Counts,
}

impl Drop for Card {
    fn drop(&mut self) {
        let sent = *lock(&self.sent);
        if sent > 0 {
            // SAFETY: our fence; without an event the call returns when it has come so far.
            let _ = unsafe { self.fence.SetEventOnCompletion(sent, HANDLE::default()) };
        }
    }
}

impl Card {
    pub(super) fn new(device: &ID3D12Device) -> Result<Arc<Card>, String> {
        // SAFETY: plain creations and queries.
        unsafe {
            let desc = D3D12_COMMAND_QUEUE_DESC { Type: D3D12_COMMAND_LIST_TYPE_COPY, ..Default::default() };
            let queue: ID3D12CommandQueue = device.CreateCommandQueue(&desc).map_err(err("the files' queue"))?;
            let mut o = D3D12_FEATURE_DATA_D3D12_OPTIONS8::default();
            let asked = device.CheckFeatureSupport(D3D12_FEATURE_D3D12_OPTIONS8, (&raw mut o).cast(), size_of_val(&o) as u32);
            let adapter = CreateDXGIFactory2::<IDXGIFactory4>(DXGI_CREATE_FACTORY_FLAGS(0)).and_then(|f| f.EnumAdapterByLuid(device.GetAdapterLuid())).ok();
            Ok(Arc::new(Card {
                queue,
                fence: device.CreateFence(0, D3D12_FENCE_FLAG_NONE).map_err(err("the files' fence"))?,
                sent: Mutex::new(0),
                broken_blocks: asked.is_ok() && o.UnalignedBlockTexturesSupported.as_bool(),
                spares: Mutex::new(Spares { all: HashMap::new(), came: BTreeMap::new(), next: 0, bytes: 0, most: SPARE }),
                heaps: Mutex::default(),
                graves: Mutex::default(),
                moves: Mutex::default(),
                short: AtomicBool::new(false),
                full: AtomicBool::new(false),
                patience: Mutex::new(PATIENCE),
                #[cfg(test)]
                none: AtomicBool::new(false),
                room: Mutex::default(),
                jobs: Mutex::default(),
                woken: [Event::new()?, Event::new()?],
                adapter,
                failures: Mutex::default(),
                counts: Counts::default(),
                device: device.cast().map_err(err("the device is no ID3D12Device10"))?,
            }))
        }
    }

    /// Counts what the card would not do, and says the first few.
    fn failed(&self, why: &str) {
        self.counts.failed.fetch_add(1, Relaxed);
        let mut all = lock(&self.failures);
        if all.len() < 12 && !all.iter().any(|w| w == why) {
            tracing::warn!(why, "PC renderer: a file's texture");
            all.push(why.to_owned());
        }
    }

    /// A texture nobody has any more that was made by the same, with its place. (Not one in a heap that is to become empty.)
    fn spare(&self, like: &Like, of: &Weak<Tex>) -> Option<(ID3D12Resource, Place)> {
        let mut spares = lock(&self.spares);
        let mut heaps = lock(&self.heaps);
        let (resource, place) = spares.take(like, |p| heaps[p.kind].get(p.heap).is_some_and(|h| h.as_ref().is_some_and(|h| h.closing.is_none())))?;
        heaps[place.kind][place.heap].as_mut()?.of.insert(place.at, of.clone());
        Some((resource, place))
    }

    /// A texture goes for good, the resource before its place.
    fn free(&self, (resource, place): (ID3D12Resource, Place)) {
        drop(resource);
        self.give(place);
    }

    /// A stretch of a heap of this kind for a texture, and the heap.
    fn take(&self, kind: usize, bytes: u64, of: &Weak<Tex>) -> Result<(ID3D12Heap, Place), String> {
        #[cfg(test)]
        if self.none.load(Relaxed) {
            self.full.store(true, Relaxed);
            return Err("none, for a test".into());
        }
        let bytes = bytes.max(1).next_multiple_of(STEP[kind]);
        let mut heaps = lock(&self.heaps);
        let pick = destination(heaps[kind].iter().enumerate().filter_map(|(n, h)| {
            let h = h.as_ref()?;
            (h.closing.is_none() && h.stretches.longest >= bytes).then_some((n, h.used, h.bytes, h.empty))
        }));
        if let Some(n) = pick
            && let Some(h) = &mut heaps[kind][n]
            && let Some(at) = h.stretches.take(bytes)
        {
            h.empty = None;
            h.used += bytes;
            h.of.insert(at, of.clone());
            return Ok((h.heap.clone(), Place { kind, heap: n, at, bytes }));
        }
        if self.full.load(Relaxed) {
            return Err("no memory for another heap".into());
        }
        let size = HEAP[kind].max(bytes);
        let desc = D3D12_HEAP_DESC {
            SizeInBytes: size,
            Properties: D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() },
            Flags: D3D12_HEAP_FLAG_ALLOW_ONLY_NON_RT_DS_TEXTURES | D3D12_HEAP_FLAG_CREATE_NOT_ZEROED,
            ..Default::default()
        };
        let mut heap: Option<ID3D12Heap> = None;
        // SAFETY: a plain creation.
        unsafe { self.device.CreateHeap(&desc, &mut heap) }.inspect_err(|_| self.full.store(true, Relaxed)).map_err(err("a heap for textures"))?;
        let heap = heap.ok_or("no heap for textures")?;
        super::card::priority(&self.device, &heap, D3D12_RESIDENCY_PRIORITY_LOW);
        let mut stretches = Stretches::of(size);
        let at = stretches.take(bytes).ok_or("a heap too short")?;
        let of = BTreeMap::from([(at, of.clone())]);
        let new = Some(Heap { heap: heap.clone(), bytes: size, used: bytes, stretches, of, empty: None, closing: None, rests: None });
        let n = match heaps[kind].iter().position(Option::is_none) {
            Some(n) => {
                heaps[kind][n] = new;
                n
            }
            None => {
                heaps[kind].push(new);
                heaps[kind].len() - 1
            }
        };
        Ok((heap, Place { kind, heap: n, at, bytes }))
    }

    fn give(&self, p: Place) {
        let mut heaps = lock(&self.heaps);
        if let Some(Some(h)) = heaps[p.kind].get_mut(p.heap) {
            h.stretches.give(p.at, p.bytes);
            h.of.remove(&p.at);
            h.used -= p.bytes;
            if h.used == 0 {
                h.empty = Some(Instant::now());
            }
        }
    }

    /// It has little room for anything, or none.
    fn is_short(&self) -> bool {
        self.short.load(Relaxed) || self.full.load(Relaxed)
    }

    /// The card has no memory for another texture from now on, or has some again; and so long one waits for it.
    #[cfg(test)]
    pub(super) fn has_none(&self, none: bool, patience: Duration) {
        self.none.store(none, Relaxed);
        *lock(&self.patience) = patience;
    }

    /// Somebody got no memory a moment ago.
    pub(super) fn is_full(&self) -> bool {
        self.full.load(Relaxed)
    }

    fn reserve(open: &mut [Option<TrialHeap>], sizes: &[u64]) -> bool {
        sizes.iter().all(|&bytes| {
            let pick = destination(open.iter().enumerate().filter_map(|(n, h)| {
                let h = h.as_ref()?;
                (h.stretches.longest >= bytes).then_some((n, h.used, h.bytes, h.empty))
            }));
            let Some(h) = pick.and_then(|n| open[n].as_mut()) else { return false };
            if h.stretches.take(bytes).is_none() {
                return false;
            }
            h.used += bytes;
            h.empty = None;
            true
        })
    }

    /// Repack earlier moves only when their destination would itself close. A failed trial leaves every reservation intact.
    fn try_close(
        open: &mut Vec<Option<TrialHeap>>,
        outgoing: &mut Vec<u64>,
        n: usize,
        taken: Vec<u64>,
        original: impl Fn(usize) -> Option<TrialHeap>,
    ) -> bool {
        let Some((remaining, before)) = open[n].as_ref().zip(original(n)) else { return false };
        let repack = remaining.used != before.used;
        let mut trial = if repack {
            open.iter().enumerate().map(|(i, s)| s.as_ref().and_then(|_| original(i))).collect()
        } else {
            open.clone()
        };
        trial[n] = None;
        if (repack && !Self::reserve(&mut trial, outgoing)) || !Self::reserve(&mut trial, &taken) {
            return false;
        }
        *open = trial;
        outgoing.extend(taken);
        true
    }

    /// Chooses the emptiest heaps of either kind to become empty, if much of the heaps is free and the others have room for what is in them. Then all of
    /// their textures are to move.
    fn choose(&self) {
        const HIGH_SLACK: u64 = 256 << 20;
        const BURST_CLOSING: usize = 4;
        let short = self.is_short();
        let mut moves = Vec::new();
        let mut all_heaps = lock(&self.heaps);
        let now = Instant::now();
        let mut stranded = 0u64;
        for h in all_heaps.iter_mut().flatten().flatten() {
            if h.closing.is_some_and(|c| c.elapsed() >= STUBBORN) {
                (h.closing, h.rests) = (None, Some(now));
                self.counts.stubborn.fetch_add(1, Relaxed);
            }
            if h.used > 0 {
                stranded += h.bytes.saturating_sub(h.used);
            }
        }
        let burst = stranded > HIGH_SLACK;
        let limit = if burst { BURST_CLOSING } else if short { 3 } else { 1 };
        let mut budget = if burst { BURST_CLOSING } else { usize::MAX };
        for kind in (0..all_heaps.len()).rev() {
            if budget == 0 {
                break;
            }
            let heaps = &mut all_heaps[kind];
            let (mut all, mut open_free, mut moving, mut closing) = (0u64, 0u64, 0u64, 0usize);
            for h in heaps.iter().flatten().filter(|h| h.used > 0) {
                all += h.bytes;
                if h.closing.is_some() {
                    closing += 1;
                    moving += h.used + h.used / 4;
                } else {
                    open_free += h.bytes.saturating_sub(h.used);
                }
            }
            let mut room = open_free.saturating_sub(moving);
            if closing >= limit || room < (2 * HEAP[kind]).max(all / if short { 32 } else { 8 }) {
                continue;
            }
            // (Some is lost where the others have it in short stretches.)
            let full = if short { 7 } else { 6 };
            let rested = |h: &Heap| h.rests.is_none_or(|r| r.elapsed() >= REST);
            let open = |h: &Heap| h.closing.is_none();
            let per_kind = if burst { budget.min(limit - closing) } else { 1 };
            let mut outgoing: Vec<_> = heaps.iter().flatten().filter(|h| h.closing.is_some()).flat_map(Heap::taken).collect();
            let mut remaining = (per_kind > 1 || closing > 0).then(|| {
                heaps.iter().map(|h| h.as_ref().filter(|h| open(h)).map(TrialHeap::of)).collect::<Vec<_>>()
            });
            if let Some(remaining) = &mut remaining
                && !Self::reserve(remaining, &outgoing)
            {
                continue;
            }
            for _ in 0..per_kind {
                let mut some: Vec<(u64, usize)> = heaps
                    .iter()
                    .enumerate()
                    .filter_map(|(n, h)| {
                        let h = h.as_ref()?;
                        let own_free = h.bytes.saturating_sub(h.used);
                        (open(h)
                            && h.used > 0
                            && h.used <= h.bytes / 8 * full
                            && h.used + h.used / 4 <= room.saturating_sub(own_free)
                            && rested(h))
                        .then_some((h.used, n))
                    })
                    .collect();
                some.sort_unstable();
                let Some(n) = some.into_iter().map(|(_, n)| n).find(|&n| {
                    let taken = heaps[n].as_ref().expect("an open heap").taken();
                    let original = |i: usize| heaps[i].as_ref().filter(|h| open(h)).map(TrialHeap::of);
                    if let Some(remaining) = &mut remaining {
                        Self::try_close(remaining, &mut outgoing, n, taken, original)
                    } else {
                        let others = (0..heaps.len()).filter(|&i| i != n).map(original);
                        all_fit(&taken, others.collect())
                    }
                }) else {
                    break;
                };
                let h = heaps[n].as_mut().expect("just found");
                let own_free = h.bytes.saturating_sub(h.used);
                room = room.saturating_sub(own_free + h.used + h.used / 4);
                h.closing = Some(now);
                moves.extend(h.of.values().cloned());
                budget -= 1;
            }
        }
        drop(all_heaps);
        lock(&self.moves).extend(moves);
    }

    /// Some of the textures that are to move.
    fn next_moves(&self) -> Vec<Arc<Tex>> {
        let (most, mut bytes) = MOVES[usize::from(self.is_short())];
        let mut moves = lock(&self.moves);
        let mut some = Vec::new();
        while some.len() < most
            && bytes > 0
            && let Some(t) = moves.pop_front()
        {
            if let Some(t) = t.upgrade() {
                bytes = bytes.saturating_sub(t.bytes());
                some.push(t);
            }
        }
        some
    }

    /// Bytes of the heaps, and how many of them nobody has.
    pub(super) fn memory(&self) -> (u64, u64) {
        let spares = lock(&self.spares);
        let heaps = lock(&self.heaps);
        heaps.iter().flatten().flatten().fold((0, spares.bytes), |(all, free), h| (all + h.bytes, free + h.bytes - h.used))
    }

    /// What Windows lets us have of the card's memory, and what we have.
    pub(super) fn budget(&self) -> Option<(u64, u64)> {
        let mut info = DXGI_QUERY_VIDEO_MEMORY_INFO::default();
        // SAFETY: a plain query into our own structure.
        unsafe { self.adapter.as_ref()?.QueryVideoMemoryInfo(0, DXGI_MEMORY_SEGMENT_GROUP_LOCAL, &mut info) }.ok()?;
        let room = super::card::pretended(info.Budget);
        self.short.store(info.CurrentUsage + SHORT > room, Relaxed);
        Some((room, info.CurrentUsage))
    }

    fn chunk(&self, bytes: u64) -> Result<Arc<Chunk>, String> {
        // (Ordinary memory in the processor's caches: rows are laid out in no order the other kinds would like.)
        let props = D3D12_HEAP_PROPERTIES {
            Type: D3D12_HEAP_TYPE_CUSTOM,
            CPUPageProperty: D3D12_CPU_PAGE_PROPERTY_WRITE_BACK,
            MemoryPoolPreference: D3D12_MEMORY_POOL_L0,
            ..Default::default()
        };
        let mut made: Option<ID3D12Resource> = None;
        let mut cpu = std::ptr::null_mut();
        // SAFETY: a plain creation, mapped for as long as it lives.
        unsafe {
            let desc = buffer_desc(bytes, D3D12_RESOURCE_FLAG_NONE);
            self.device.CreateCommittedResource(&props, D3D12_HEAP_FLAG_CREATE_NOT_ZEROED, &desc, D3D12_RESOURCE_STATE_COMMON, None, &mut made).map_err(err("room for rows"))?;
            let resource = made.ok_or("no room for rows")?;
            resource.Map(0, None, Some(&mut cpu)).map_err(err("its mapping"))?;
            Ok(Arc::new(Chunk { resource, cpu: cpu as usize, bytes }))
        }
    }

    /// Room for rows: a buffer and where in it. `patient`: if there is none, it is waited for until the card has done some of its work. (Not by
    /// whoever has something the worker needs for that.)
    fn room(&self, bytes: u64, patient: bool) -> Result<(Arc<Chunk>, u64), String> {
        if bytes > CHUNK / 2 {
            return Ok((self.chunk(bytes)?, 0));
        }
        let mut waited = false;
        loop {
            {
                let mut room = lock(&self.room);
                room.used = Some(Instant::now());
                if let Some((chunk, taken)) = &mut room.now {
                    let at = taken.next_multiple_of(PLACEMENT);
                    if at + bytes <= chunk.bytes {
                        *taken = at + bytes;
                        return Ok((chunk.clone(), at));
                    }
                }
                room.now = None;
                let free = room.all.iter().find(|c| Arc::strong_count(c) == 1).cloned();
                // (Only for the card, and only while it has something to do.)
                let next = match free {
                    Some(c) => Some(c),
                    None if room.all.len() < CHUNKS || !patient || !self.busy() => {
                        let c = self.chunk(CHUNK)?;
                        room.all.push(c.clone());
                        Some(c)
                    }
                    None => None,
                };
                if let Some(c) = next {
                    room.now = Some((c.clone(), bytes));
                    return Ok((c, 0));
                }
            }
            if !waited {
                self.counts.waits.fetch_add(1, Relaxed);
                waited = true;
            }
            std::thread::sleep(Duration::from_micros(300));
        }
    }

    /// Whether the card, or the worker, has something of ours to do.
    fn busy(&self) -> bool {
        // SAFETY: a plain query.
        !lock(&self.jobs).0.is_empty() || unsafe { self.fence.GetCompletedValue() } < *lock(&self.sent)
    }

    /// Lays pieces (level, slice) of a read out for `to`. Also which of them could be.
    pub(super) fn lay(&self, to: &Tex, read: &Read<'_>, pieces: &[(u32, u32)]) -> Option<(Upload, Vec<(u32, u32)>)> {
        let mut bytes = 0u64;
        let rows: Vec<(u64, Rows)> = pieces
            .iter()
            .map(|&(level, _)| {
                let r = Rows::of(read.image, level - read.shift, PITCH);
                let at = bytes.next_multiple_of(PLACEMENT);
                bytes = at + r.bytes();
                (at, r)
            })
            .collect();
        let (chunk, at) = self.room(bytes, true).map_err(|why| self.failed(&why)).ok()?;
        // SAFETY: a stretch of a mapped buffer that is this call's alone.
        let memory = unsafe { std::slice::from_raw_parts_mut((chunk.cpu + at as usize) as *mut u8, bytes as usize) };
        let laid = read.lay(pieces, &rows, memory);
        let (mut parts, mut done) = (Vec::with_capacity(pieces.len()), Vec::with_capacity(pieces.len()));
        for ((&(level, slice), (from, r)), ok) in pieces.iter().zip(&rows).zip(laid) {
            if ok && let Some(part) = to.part(level, slice) {
                parts.push((part, r.footprint(to.desc.Format, at + from)));
                done.push((level, slice));
            }
        }
        Some((Upload { chunk, parts, bytes }, done))
    }

    /// Rows of nothing, for pieces whose bytes never came.
    pub(super) fn blank(&self, to: &Tex, layout: &Layout, pieces: &[(u32, u32)]) -> Option<Upload> {
        let most = pieces.iter().map(|&(level, _)| Rows::of(layout, level, PITCH).bytes()).max()?;
        let (chunk, at) = self.room(most, false).map_err(|why| self.failed(&why)).ok()?;
        // SAFETY: as in `lay`.
        unsafe { std::ptr::write_bytes((chunk.cpu + at as usize) as *mut u8, 0, most as usize) };
        let part = |&(level, slice): &(u32, u32)| Some((to.part(level, slice)?, Rows::of(layout, level, PITCH).footprint(to.desc.Format, at)));
        Some(Upload { chunk, parts: pieces.iter().filter_map(part).collect(), bytes: most })
    }

    /// The parts of two textures of one file that hold the same level of the same slice.
    pub(super) fn common(old: &Tex, new: &Tex, level: u32, slice: u32) -> Option<(u32, u32)> {
        (level >= old.held).then(|| Some((old.part(level, slice)?, new.part(level, slice)?))).flatten()
    }

    /// Asks for a texture to be filled. Those of one handle are done in the order they were asked for.
    pub(super) fn send(&self, job: Job) {
        lock(&self.jobs).0.push_back(job);
        // SAFETY: our event.
        let _ = unsafe { SetEvent(self.woken[0].0) };
    }

    /// Somebody waits for those of these handles: they go before all others, and by themselves. What one of them shows or takes levels over from may
    /// have been sent for another handle and wait here, too: that goes along, with all that handle was to have before it.
    pub(super) fn first(&self, its: &mut dyn FnMut(u64) -> bool) {
        let mut jobs = lock(&self.jobs);
        let (mut handles, mut textures) = (Vec::new(), Vec::new());
        let mut first = vec![false; jobs.0.len()];
        for (j, first) in jobs.0.iter().zip(&mut first).rev() {
            *first = handles.contains(&j.handle) || textures.contains(&Arc::as_ptr(&j.into)) || its(j.handle);
            if *first {
                handles.push(j.handle);
                textures.push(Arc::as_ptr(&j.into));
                textures.extend(j.kept.iter().map(|(old, _)| Arc::as_ptr(old)));
            }
        }
        let mut first = first.into_iter();
        jobs.1 = to_the_front(&mut jobs.0, |_| first.next().unwrap_or(false));
    }

    /// Jobs for one list.
    fn next(&self) -> Vec<Job> {
        let mut jobs = lock(&self.jobs);
        let first = std::mem::take(&mut jobs.1);
        let jobs = &mut jobs.0;
        if first > 0 {
            return jobs.drain(..first).collect();
        }
        let (mut n, mut bytes) = (0, 0);
        while n < jobs.len() && bytes < AT_ONCE {
            bytes += jobs[n].uploads.iter().map(|u| u.bytes).sum::<u64>();
            n += 1;
        }
        jobs.drain(..n).collect()
    }

    /// Sends a closed list, and says which value the fence has when it is done.
    fn execute(&self, list: &ID3D12GraphicsCommandList7) -> Result<u64, String> {
        let list: ID3D12CommandList = list.cast().map_err(err("a list"))?;
        let mut sent = lock(&self.sent);
        // SAFETY: a closed list of our own; whoever sends it keeps what it names until the fence has come so far.
        unsafe {
            self.queue.ExecuteCommandLists(&[Some(list)]);
            self.queue.Signal(&self.fence, *sent + 1).map_err(err("the files' signal"))?;
        }
        *sent += 1;
        self.counts.lists.fetch_add(1, Relaxed);
        Ok(*sent)
    }

    fn list(&self) -> Result<(ID3D12CommandAllocator, ID3D12GraphicsCommandList7), String> {
        // SAFETY: plain creations.
        unsafe {
            let a: ID3D12CommandAllocator = self.device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_COPY).map_err(err("the files' allocator"))?;
            let l: ID3D12GraphicsCommandList7 = self.device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_COPY, &a, None).map_err(err("the files' list"))?;
            Ok((a, l))
        }
    }

    /// The rows of a level (the file's) as the card has them, slice after slice without gaps. Waits for the card.
    pub(super) fn read(&self, from: &Tex, layout: &Layout, level: u32) -> Option<Vec<u8>> {
        let read = || -> Result<Vec<u8>, String> {
            let made = from.there().ok_or("no texture")?;
            let texture = &made.resource;
            let r = Rows::of(layout, level, PITCH);
            let step = r.bytes().next_multiple_of(PLACEMENT);
            let slices = tiles::slices(layout);
            let props = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_READBACK, ..Default::default() };
            let desc = buffer_desc(step * u64::from(slices), D3D12_RESOURCE_FLAG_NONE);
            let mut to: Option<ID3D12Resource> = None;
            // SAFETY: a buffer with room for every slice's rows, read when the list that fills it has run.
            unsafe {
                self.device.CreateCommittedResource(&props, D3D12_HEAP_FLAG_NONE, &desc, D3D12_RESOURCE_STATE_COPY_DEST, None, &mut to).map_err(err("a buffer to read"))?;
                let to = to.ok_or("no buffer to read")?;
                let (_allocator, list) = self.list()?;
                for slice in 0..slices {
                    let part = from.part(level, slice).ok_or("a level it does not have")?;
                    let rows = r.footprint(from.desc.Format, step * u64::from(slice));
                    list.CopyTextureRegion(&of_rows(&to, rows), 0, 0, 0, &of_part(texture, part), None);
                }
                list.Close().map_err(err("a list that reads"))?;
                let value = self.execute(&list)?;
                self.fence.SetEventOnCompletion(value, HANDLE::default()).map_err(err("the wait for a read"))?;
                let mut p = std::ptr::null_mut();
                to.Map(0, None, Some(&mut p)).map_err(err("the mapping of a read"))?;
                let mut all = Vec::with_capacity((u64::from(r.row) * u64::from(r.rows * r.depth * slices)) as usize);
                for slice in 0..slices as usize {
                    for row in 0..(r.rows * r.depth) as usize {
                        all.extend_from_slice(std::slice::from_raw_parts(p.cast::<u8>().add(slice * step as usize + row * r.pitch as usize), r.row as usize));
                    }
                }
                self.counts.read_back.fetch_add(1, Relaxed);
                Ok(all)
            }
        };
        read().map_err(|why| self.failed(&format!("read back: {why}"))).ok()
    }

    pub(super) fn line(&self) -> String {
        let c = &self.counts;
        let n = |v: &AtomicU64| v.load(Relaxed);
        let (all, free) = self.memory();
        let (heaps, small) = {
            let h = lock(&self.heaps);
            (h[1].iter().flatten().count(), h[0].iter().flatten().count())
        };
        let room = lock(&self.room).all.len();
        let (spares, spare) = {
            let s = lock(&self.spares);
            (s.came.len(), s.bytes >> 20)
        };
        format!(
            "{} textures there with {} MiB in {heaps} heaps and {small} small ones ({} MiB, {} free); {} made in {:.0} ms ({} failed), {} of them out of ones nobody had any more, \
             of which there are {spares} with {spare} MiB; {} lists copied {} MiB in {} parts and {} \
             from older textures; {room} buffers for rows, {} waits for room; {} read back; {} moved with {} MiB, {} heaps emptied so, {} not",
            n(&c.alive),
            n(&c.alive_bytes) >> 20,
            all >> 20,
            free >> 20,
            n(&c.made),
            n(&c.making) as f64 / 1000.0,
            c.failed.load(Relaxed),
            n(&c.again),
            n(&c.lists),
            n(&c.uploaded) >> 20,
            n(&c.parts),
            n(&c.parts_kept),
            n(&c.waits),
            n(&c.read_back),
            n(&c.moved),
            n(&c.moved_bytes) >> 20,
            n(&c.emptied),
            n(&c.stubborn),
        )
    }
}

/// Puts those that are `so` before all others, either in the order they were in. How many there are.
pub(super) fn to_the_front<T>(all: &mut VecDeque<T>, mut so: impl FnMut(&T) -> bool) -> usize {
    let (mut first, others): (VecDeque<T>, VecDeque<T>) = std::mem::take(all).into_iter().partition(|t| so(t));
    let n = first.len();
    first.extend(others);
    *all = first;
    n
}

fn of_part(texture: &ID3D12Resource, part: u32) -> D3D12_TEXTURE_COPY_LOCATION {
    location(texture, D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX, D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: part })
}
fn of_rows(buffer: &ID3D12Resource, rows: D3D12_PLACED_SUBRESOURCE_FOOTPRINT) -> D3D12_TEXTURE_COPY_LOCATION {
    location(buffer, D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT, D3D12_TEXTURE_COPY_LOCATION_0 { PlacedFootprint: rows })
}
fn location(resource: &ID3D12Resource, kind: D3D12_TEXTURE_COPY_TYPE, what: D3D12_TEXTURE_COPY_LOCATION_0) -> D3D12_TEXTURE_COPY_LOCATION {
    // SAFETY: the interface's own pointer, borrowed for a call during which the caller's lives.
    let borrowed = unsafe { std::mem::transmute::<usize, ManuallyDrop<Option<ID3D12Resource>>>(resource.as_raw() as usize) };
    D3D12_TEXTURE_COPY_LOCATION { pResource: borrowed, Type: kind, Anonymous: what }
}

/// What the card is through with.
pub(super) enum Done {
    Filled(Job),
    /// The texture lies elsewhere now: whoever shows it shows that.
    Moved(Arc<Tex>),
}

/// A list on its way: the fence's value when it is done, what it does, what it was recorded with, and all it names.
struct Flight {
    value: u64,
    jobs: Vec<Job>,
    moves: Vec<(Arc<Tex>, Arc<Made>)>,
    recorded: Recorded,
    _held: Vec<Arc<Made>>,
}

type Recorded = (ID3D12CommandAllocator, ID3D12GraphicsCommandList7);

/// Records the copies of some jobs; `held`: what lists that name it need to live.
fn fill(card: &Card, list: &ID3D12GraphicsCommandList7, jobs: &[Job], held: &mut Vec<Arc<Made>>) {
    let c = &card.counts;
    for job in jobs {
        // (What takes levels over from one that has nothing in it comes to nothing as well.)
        let hollow = job.kept.as_ref().is_some_and(|(old, _)| !old.is_filled());
        let Some(into) = job.into.there().filter(|_| !hollow) else { continue };
        if job.kept.is_some() || !job.uploads.is_empty() {
            job.into.filled.store(true, Relaxed);
        }
        // SAFETY: the list names textures and buffers the jobs and `held` hold, which are kept until it has run.
        unsafe {
            if let Some((old, parts)) = &job.kept
                && let Some(old) = old.there()
            {
                // (The older one may have been filled a moment ago, in this list.)
                let b = [D3D12_GLOBAL_BARRIER {
                    SyncBefore: D3D12_BARRIER_SYNC_COPY,
                    SyncAfter: D3D12_BARRIER_SYNC_COPY,
                    AccessBefore: D3D12_BARRIER_ACCESS_COPY_DEST,
                    AccessAfter: D3D12_BARRIER_ACCESS_COPY_SOURCE,
                }];
                list.Barrier(&[D3D12_BARRIER_GROUP {
                    Type: D3D12_BARRIER_TYPE_GLOBAL,
                    NumBarriers: 1,
                    Anonymous: D3D12_BARRIER_GROUP_0 { pGlobalBarriers: b.as_ptr() },
                }]);
                for &(from, to) in parts {
                    list.CopyTextureRegion(&of_part(&into.resource, to), 0, 0, 0, &of_part(&old.resource, from), None);
                }
                c.parts_kept.fetch_add(parts.len() as u64, Relaxed);
                held.push(old);
            }
            for u in &job.uploads {
                for (part, rows) in &u.parts {
                    list.CopyTextureRegion(&of_part(&into.resource, *part), 0, 0, 0, &of_rows(&u.chunk.resource, *rows), None);
                }
                c.parts.fetch_add(u.parts.len() as u64, Relaxed);
                c.uploaded.fetch_add(u.bytes, Relaxed);
            }
        }
        held.push(into);
    }
}

impl Job {
    fn bytes(&self) -> u64 {
        self.uploads.iter().map(|u| u.bytes).sum()
    }

    /// It has to come after this one: it is for the same handle, or for the same texture, or takes levels over from that.
    fn is_behind(&self, one: &Job) -> bool {
        self.handle == one.handle || Arc::ptr_eq(&self.into, &one.into) || self.kept.as_ref().is_some_and(|(old, _)| Arc::ptr_eq(old, &one.into))
    }
}

/// The thread that sends textures to the card and says when they are there.
#[derive(Default)]
pub(super) struct Worker {
    flights: VecDeque<Flight>,
    idle: Vec<Recorded>,
    tidied: Option<Instant>,
    /// Jobs whose textures the card had no room for, since when, and those behind them; and when they were tried the last time.
    waiting: VecDeque<(Instant, Job)>,
    tried: Option<Instant>,
}

impl Worker {
    /// Sends what is to be sent, and gives `done` every job the card is through with, in their order. Whether it tidied up.
    pub(super) fn turn(&mut self, card: &Card, done: &mut dyn FnMut(Done)) -> bool {
        loop {
            let jobs = self.next(card);
            if jobs.is_empty() {
                break;
            }
            // (What cannot be sent is over as well: its handle must not wait for it.)
            let mut held = Vec::new();
            match self.record(card, |list| fill(card, list, &jobs, &mut held)) {
                Ok((value, recorded)) => self.flights.push_back(Flight { value, jobs, moves: Vec::new(), recorded, _held: held }),
                Err(why) => {
                    card.failed(&why);
                    self.land(card, u64::MAX, done);
                    jobs.into_iter().for_each(|j| done(Done::Filled(j)));
                }
            }
        }
        if self.flights.len() < 2 {
            self.moves(card);
        }
        // SAFETY: a plain query. (A card that is gone says it is through with everything.)
        let reached = unsafe { card.fence.GetCompletedValue() };
        self.land(card, reached, done);
        let graves = std::mem::take(&mut *lock(&card.graves));
        for (resource, place, like) in graves {
            card.counts.alive.fetch_sub(1, Relaxed);
            card.counts.alive_bytes.fetch_sub(place.bytes, Relaxed);
            lock(&card.spares).put(like, resource, place);
        }
        loop {
            let one = lock(&card.spares).too_many();
            let Some(one) = one else { break };
            card.free(one);
        }
        // (At once if somebody got no memory.)
        let tidy = self.tidied.is_none_or(|t| t.elapsed() >= TIDY) || card.is_full();
        if tidy {
            self.tidied = Some(Instant::now());
            Self::tidy(card);
        }
        tidy
    }

    /// Jobs for one list. One whose texture the card has no memory for stays here and is tried again now and then, and those that have to come behind it
    /// stay with it. (It goes all the same when that took too long, or when too many wait: then it comes to nothing.)
    fn next(&mut self, card: &Card) -> Vec<Job> {
        loop {
            let mut jobs: Vec<(Instant, Job)> = Vec::new();
            if self.tried.is_none_or(|t| t.elapsed() >= TIDY) {
                self.tried = Some(Instant::now());
                card.full.store(false, Relaxed);
                jobs.extend(self.waiting.drain(..));
            }
            jobs.extend(card.next().into_iter().map(|j| (Instant::now(), j)));
            if jobs.is_empty() {
                return Vec::new();
            }
            let patience = *lock(&card.patience);
            let mut waiting: u64 = self.waiting.iter().map(|(_, j)| j.bytes()).sum();
            let mut ready = Vec::new();
            for (since, j) in jobs {
                let has_time = since.elapsed() < patience && waiting + j.bytes() <= WAITING;
                if self.waiting.iter().any(|(_, w)| j.is_behind(w)) || has_time && j.into.there().is_none() && !j.into.is_never() {
                    waiting += j.bytes();
                    self.waiting.push_back((since, j));
                } else {
                    ready.push(j);
                }
            }
            if !ready.is_empty() {
                return ready;
            }
        }
    }

    /// Whether the card has nothing to do for us.
    #[cfg(test)]
    pub(super) fn idle(&self, card: &Card) -> bool {
        self.waiting.is_empty() && self.flights.is_empty() && lock(&card.jobs).0.is_empty() && lock(&card.moves).is_empty()
    }

    /// Sends some textures to other places.
    fn moves(&mut self, card: &Card) {
        let some = card.next_moves();
        if some.is_empty() {
            return;
        }
        // (Copies of whole textures nobody writes. What was in their places before is of no interest.)
        let (mut moves, mut held, mut copies) = (Vec::with_capacity(some.len()), Vec::with_capacity(some.len()), Vec::with_capacity(some.len()));
        for t in some {
            let Some((old, new)) = t.there().zip(t.make().ok()) else { continue };
            if t.filled.load(Relaxed) {
                copies.push((new.clone(), old.clone()));
            } else {
                // There is nothing to copy yet. What fills it may come before the card is through with this, and behind the copy it would be lost in the
                // old place: so it goes to the new one from now on.
                *lock(&t.made) = Stand::There(new.clone());
            }
            held.push(old);
            moves.push((t, new));
        }
        // SAFETY: two textures of one description each; both are held until the list has run.
        let copied = |list: &ID3D12GraphicsCommandList7| copies.iter().for_each(|(new, old)| unsafe { list.CopyResource(&new.resource, &old.resource) });
        match self.record(card, copied) {
            Ok((value, recorded)) => self.flights.push_back(Flight { value, jobs: Vec::new(), moves, recorded, _held: held }),
            Err(why) => card.failed(&why),
        }
    }

    /// Everything until the fence's value `reached` is done.
    fn land(&mut self, card: &Card, reached: u64, done: &mut dyn FnMut(Done)) {
        while let Some(f) = self.flights.front() {
            if f.value > reached {
                break;
            }
            if reached == u64::MAX {
                // SAFETY: our fence; without an event the call returns when it has come so far.
                let _ = unsafe { card.fence.SetEventOnCompletion(f.value, HANDLE::default()) };
            }
            let f = self.flights.pop_front().expect("just seen");
            f.jobs.into_iter().for_each(|j| done(Done::Filled(j)));
            for (t, new) in f.moves {
                card.counts.moved.fetch_add(1, Relaxed);
                card.counts.moved_bytes.fetch_add(new.place.bytes, Relaxed);
                *lock(&t.made) = Stand::There(new);
                done(Done::Moved(t));
            }
            self.idle.push(f.recorded);
        }
    }

    fn record(&mut self, card: &Card, what: impl FnOnce(&ID3D12GraphicsCommandList7)) -> Result<(u64, Recorded), String> {
        // SAFETY: a list of our own whose last run is over.
        unsafe {
            let (allocator, list) = match self.idle.pop() {
                Some((a, l)) => {
                    a.Reset().map_err(err("the files' allocator again"))?;
                    l.Reset(&a, None).map_err(err("the files' list again"))?;
                    (a, l)
                }
                None => card.list()?,
            };
            what(&list);
            list.Close().map_err(err("the files' list"))?;
            Ok((card.execute(&list)?, (allocator, list)))
        }
    }

    /// Gives back what nobody has used for a while.
    fn tidy(card: &Card) {
        let mut gone = Vec::new();
        let short = card.is_short();
        for h in lock(&card.heaps).iter_mut().flatten() {
            if h.as_ref().is_some_and(|h| h.empty.is_some_and(|e| short || h.closing.is_some() || e.elapsed() >= KEPT)) {
                card.counts.emptied.fetch_add(u64::from(h.as_ref().is_some_and(|h| h.closing.is_some())), Relaxed);
                gone.extend(h.take());
            }
        }
        card.choose();
        let over = {
            let mut spares = lock(&card.spares);
            if short {
                spares.drain()
            } else {
                let heaps = lock(&card.heaps);
                let good = |p: &Place| heaps[p.kind].get(p.heap).is_some_and(|h| h.as_ref().is_some_and(|h| h.closing.is_none()));
                spares.over(SPARE_FOR, good)
            }
        };
        over.into_iter().for_each(|one| card.free(one));
        let chunks = {
            let mut room = lock(&card.room);
            if room.all.len() > CHUNKS_KEPT && (short || super::card::short() || room.used.is_some_and(|u| u.elapsed() >= KEPT)) {
                // Keep laying rows in a buffer that still has uploads in flight.
                if room.now.as_ref().is_some_and(|(c, _)| Arc::strong_count(c) == 2) {
                    room.now = None;
                }
                let (free, held): (Vec<_>, Vec<_>) = room.all.drain(..).partition(|c| Arc::strong_count(c) == 1);
                let mut free = free.into_iter();
                room.all = held;
                room.all.extend(free.by_ref().take(CHUNKS_KEPT));
                free.collect()
            } else {
                Vec::new()
            }
        };
        // (Outside the locks: it takes a while.)
        drop((gone, chunks));
    }

    /// Sleeps until there is something to do.
    pub(super) fn wait(&self, card: &Card) {
        if let Some(f) = self.flights.front() {
            // SAFETY: our fence and event.
            let _ = unsafe { card.fence.SetEventOnCompletion(f.value, card.woken[1].0) };
        }
        // SAFETY: our events.
        unsafe { WaitForMultipleObjects(&[card.woken[0].0, card.woken[1].0], false, NAP.as_millis() as u32) };
    }
}

#[cfg(test)]
mod tests {
    use super::super::files_tiles::tests::{described, painted};
    use super::super::testgpu::Gpu;
    use super::*;

    #[test]
    fn stretches_are_dealt_out_the_shortest_first_and_join_again() {
        let mut s = Stretches::of(100);
        assert_eq!((s.take(30), s.take(10), s.take(40), s.take(30)), (Some(0), Some(30), Some(40), None));
        s.give(0, 30);
        s.give(40, 40);
        // 0..30, 40..100: the shortest that is long enough.
        assert_eq!((s.longest, s.take(25), s.take(5)), (60, Some(0), Some(25)));
        s.give(30, 10);
        assert_eq!((s.longest, s.free.clone()), (70, BTreeMap::from([(30, 70)])));
        s.give(25, 5);
        s.give(0, 25);
        assert_eq!((s.longest, s.free.clone()), (100, BTreeMap::from([(0, 100)])));
        assert_eq!(s.take(100), Some(0));
        assert_eq!((s.longest, s.take(1)), (0, None));
    }

    #[test]
    fn a_short_card_gives_back_only_idle_buffers_for_rows() {
        let _card_test = crate::d3d::tests::one_at_a_time();
        let Some(gpu) = Gpu::get() else { return };
        let card = Card::new(&gpu.device).expect("a card");
        // Fill each buffer in two halves and hold the last as an upload in flight would.
        let mut uploads: Vec<_> = (0..2 * (CHUNKS_KEPT + 2)).map(|_| card.room(CHUNK / 2, false).unwrap().0).collect();
        let busy = uploads.pop().unwrap();
        drop(uploads);
        Worker::tidy(&card);
        assert_eq!(lock(&card.room).all.len(), CHUNKS_KEPT + 2);
        super::super::card::PRETEND_SHORT.set(true);
        Worker::tidy(&card);
        super::super::card::PRETEND_SHORT.set(false);
        {
            let room = lock(&card.room);
            assert_eq!(room.all.len(), CHUNKS_KEPT + 1);
            assert!(room.all.iter().any(|c| Arc::ptr_eq(c, &busy)));
        }
        drop(busy);
        card.short.store(true, Relaxed);
        Worker::tidy(&card);
        let room = lock(&card.room);
        assert!(room.now.is_none());
        assert_eq!(room.all.len(), CHUNKS_KEPT);
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    #[test]
    fn what_has_no_stretch_elsewhere_stays_where_it_is() {
        // Two heaps of 16 with 6 free each, in stretches of 3: 12 are free, and none of them takes 4.
        let torn = || {
            let mut s = Stretches::of(16);
            assert_eq!([3, 5, 3, 5].map(|n| s.take(n)), [Some(0), Some(3), Some(8), Some(11)]);
            s.give(0, 3);
            s.give(8, 3);
            Some(TrialHeap { bytes: 16, used: 10, empty: None, stretches: s })
        };
        assert!(!all_fit(&[4], vec![torn(), torn()]));
        assert!(all_fit(&[3, 3, 3, 3], vec![torn(), torn()]));
        assert!(!all_fit(&[3, 3, 3, 3, 1], vec![torn(), torn()]));
        assert!(all_fit(&[], Vec::new()) && !all_fit(&[1], Vec::new()));
    }

    fn settle(card: &Card, worker: &mut Worker) -> Vec<u64> {
        let mut done = Vec::new();
        loop {
            worker.turn(card, &mut |d| {
                if let Done::Filled(j) = d {
                    done.push(j.handle);
                }
            });
            if worker.idle(card) {
                return done;
            }
            worker.wait(card);
        }
    }

    /// Textures of the kinds there are in the files: filled by the copying queue in the layout they stay in, with levels of an older one, read back
    /// byte for byte, and their memory dealt out again; and the debug layer has nothing to say.
    #[test]
    fn textures_are_filled_and_read_back_as_they_were_painted() {
        let _card_test = crate::d3d::tests::one_at_a_time();
        let Some(gpu) = Gpu::get() else { return };
        let card = Card::new(&gpu.device).expect("a card");
        let mut worker = Worker::default();
        for (n, k) in [
            described(3, 512, 256, 1, 10, 98),
            described(3, 256, 256, 3, 9, 71),
            described(3, 60, 36, 1, 1, 28),
            described(3, 128, 128, 6, 8, 95),
            described(4, 64, 64, 32, 7, 28),
            described(3, 2048, 2048, 1, 12, 98),
        ]
        .into_iter()
        .enumerate()
        {
            let l = tiles::layout(&k).expect("a layout");
            let (tiled, painted) = painted(&l, 77 + n as u32);
            let read = Read { bytes: &tiled, offset: 0, image: &l, shift: 0 };
            // The levels from 2 on by themselves (of what has as many), then all, for which those are taken over.
            let first = if l.desc.mips > 4 && !tiles::volume(&l) { 2 } else { 0 };
            let old = Tex::new(&card, &k, &l, first);
            let (upload, done) = card.lay(&old, &read, &read.pieces((first, l.desc.mips)).0).expect("room");
            assert_eq!(done.len() as u32, (l.desc.mips - first) * tiles::slices(&l));
            let now = Instant::now();
            card.send(Job { handle: 1, into: old.clone(), uploads: vec![upload], kept: None, since: now });
            let new = Tex::new(&card, &k, &l, 0);
            let kept: Vec<(u32, u32)> = (first..l.desc.mips).flat_map(|m| (0..tiles::slices(&l)).map(move |s| (m, s))).filter_map(|(m, s)| Card::common(&old, &new, m, s)).collect();
            let uploads = if first > 0 { vec![card.lay(&new, &read, &read.pieces((0, first)).0).expect("room").0] } else { Vec::new() };
            card.send(Job { handle: 2, into: new.clone(), uploads, kept: Some((old.clone(), kept)), since: now });
            assert_eq!(settle(&card, &mut worker), [1, 2]);
            for level in 0..l.desc.mips {
                let want: Vec<u8> = (0..tiles::slices(&l)).flat_map(|s| painted[&(level, s)].clone()).collect();
                assert_eq!(card.read(&new, &l, level).expect("read"), want, "level {level} of {k:?}");
                assert_eq!(card.read(&old, &l, level), (level >= first).then_some(want), "level {level} of the older one");
            }
            // Views, with the file's levels.
            let mut view = [0u32; 10];
            (view[1], view[2], view[4], view[5]) = (if tiles::volume(&l) { 8 } else { 4 }, 0x1688, 1, l.desc.mips - 1);
            if l.desc.mips > 1 {
                let w = old.view(Some(&view)).expect("a view");
                assert_eq!((w[0], w[4], w[5]), (k[8], 1u32.max(first) - first, l.desc.mips - first.max(1)));
            }
            assert!(new.view(None).is_some());
            view[1] = if tiles::volume(&l) { 4 } else { 8 };
            assert!(new.view(Some(&view)).is_none(), "other dimensions");
            view[1] = 9;
            assert_eq!(new.view(Some(&view)).is_some(), l.slices == 6 && !tiles::volume(&l), "a cube");
        }
        println!("{}", card.line());
        let (all, _) = card.memory();
        settle(&card, &mut worker);
        assert_eq!(card.memory(), (all, all), "all of it is free again");
        // (Four of the older ones were asked for the two levels they do not have.)
        assert_eq!((gpu.complaints(), card.counts.failed.load(Relaxed)), (Vec::new(), 4 * 2), "{:?}", lock(&card.failures));
        println!("{:?}", card.budget());
    }

    /// A texture nobody has any more serves as the next one of its kind, and of no other; what it showed is gone then. It does not when its heap is to
    /// become empty, and goes when there are too many, or after a while.
    #[test]
    fn one_nobody_has_any_more_serves_as_the_next_of_its_kind() {
        let _card_test = crate::d3d::tests::one_at_a_time();
        let Some(gpu) = Gpu::get() else { return };
        let card = Card::new(&gpu.device).expect("a card");
        let mut worker = Worker::default();
        let k = described(3, 256, 128, 1, 9, 98);
        let l = tiles::layout(&k).expect("a layout");
        let mut filled = |k: &Key, seed: u32| {
            let l = tiles::layout(k).expect("a layout");
            let (tiled, pieces) = painted(&l, seed);
            let t = Tex::new(&card, k, &l, 0);
            let read = Read { bytes: &tiled, offset: 0, image: &l, shift: 0 };
            let uploads = vec![card.lay(&t, &read, &read.pieces((0, l.desc.mips)).0).expect("room").0];
            card.send(Job { handle: 1, into: t.clone(), uploads, kept: None, since: Instant::now() });
            settle(&card, &mut worker);
            (t, pieces)
        };
        let at = |t: &Tex| t.there().expect("a texture").resource.as_raw() as usize;
        let again = || card.counts.again.load(Relaxed);
        let (one, _) = filled(&k, 1);
        let (two, _) = filled(&k, 2);
        let was = [at(&one), at(&two)];
        assert!(was[0] != was[1] && again() == 0);
        drop(one);
        // (Of another kind: one level fewer, and with other blocks.)
        let _others = [filled(&described(3, 256, 128, 1, 8, 98), 3), filled(&described(3, 256, 128, 1, 9, 71), 4)];
        assert_eq!(again(), 0);
        let (three, pieces) = filled(&k, 5);
        assert_eq!((at(&three), again()), (was[0], 1));
        for level in 0..l.desc.mips {
            assert!(card.read(&three, &l, level).expect("read") == pieces[&(level, 0)], "level {level}");
        }
        // In a heap that is to become empty.
        drop(two);
        settle(&card, &mut worker);
        let closing = |yes: bool| lock(&card.heaps).iter_mut().flatten().flatten().for_each(|h| h.closing = yes.then(Instant::now));
        closing(true);
        let four = Tex::new(&card, &k, &l, 0);
        assert!(at(&four) != was[1] && again() == 1);
        closing(false);
        let five = Tex::new(&card, &k, &l, 0);
        assert_eq!((at(&five), again()), (was[1], 2));
        // Too many, and for too long.
        let there = || lock(&card.spares).came.len();
        lock(&card.spares).most = 2 * five.bytes();
        drop((three, four, five));
        let _ = worker.turn(&card, &mut |_| ());
        assert_eq!(there(), 2);
        let gone = lock(&card.spares).over(Duration::ZERO, |_| true);
        assert_eq!((gone.len(), there(), lock(&card.spares).bytes), (2, 0, 0));
        gone.into_iter().for_each(|one| card.free(one));
        assert_eq!((gpu.complaints(), card.counts.failed.load(Relaxed)), (Vec::new(), 0));
    }

    #[test]
    fn draining_spares_keeps_each_resource_with_its_place() {
        let _card_test = crate::d3d::tests::one_at_a_time();
        let Some(gpu) = Gpu::get() else { return };
        let card = Card::new(&gpu.device).expect("a card");
        let make = |width| {
            let k = described(3, width, 64, 1, 1, 28);
            let l = tiles::layout(&k).expect("a layout");
            let t = Tex::new(&card, &k, &l, 0);
            let m = t.there().expect("a texture");
            (t, (m.resource.as_raw(), m.place))
        };
        let (a, first) = make(64);
        let (b, second) = make(128);
        let (c, third) = make(64);
        let (d, fourth) = make(64);
        let like = d.like();
        drop((a, b, c, d));
        Worker::default().turn(&card, &mut |_| ());
        {
            let mut spares = lock(&card.spares);
            let bytes = spares.bytes;
            // Rejecting the newest must not take an older match or lose the rejected one.
            assert!(spares.take(&like, |p| *p != fourth.1).is_none());
            assert_eq!((spares.bytes, spares.came.len(), spares.all[&like].len()), (bytes, 4, 3));
        }
        let (live, reused) = make(64);
        assert_eq!(reused, fourth);
        let gone = lock(&card.spares).drain();
        let places: Vec<_> = gone.iter().map(|(r, p)| (r.as_raw(), *p)).collect();
        assert_eq!(places, [first, second, third]);
        gone.into_iter().for_each(|one| card.free(one));
        assert_eq!(lock(&card.spares).bytes, 0);
        let (all, free) = card.memory();
        assert_eq!(all - free, live.bytes());
        drop(live);
        card.short.store(true, Relaxed);
        Worker::default().turn(&card, &mut |_| ());
        {
            let spares = lock(&card.spares);
            assert!(spares.came.is_empty() && spares.all.is_empty());
            assert_eq!(spares.bytes, 0);
        }
        let (all, free) = card.memory();
        assert_eq!(all, free);
        assert_eq!((gpu.complaints(), card.counts.failed.load(Relaxed)), (Vec::new(), 0));
    }

    #[test]
    fn what_somebody_waits_for_goes_first() {
        let _card_test = crate::d3d::tests::one_at_a_time();
        let mut all: VecDeque<u32> = (0..8).collect();
        assert_eq!((to_the_front(&mut all, |n| n % 3 == 2), all.make_contiguous().to_vec()), (2, vec![2, 5, 0, 1, 3, 4, 6, 7]));
        assert_eq!(to_the_front(&mut all, |_| false), 0);
        let Some(gpu) = Gpu::get() else { return };
        let card = Card::new(&gpu.device).expect("a card");
        let k = described(3, 64, 64, 1, 1, 28);
        let l = tiles::layout(&k).expect("a layout");
        for handle in [1, 2, 3, 2, 4] {
            card.send(Job { handle, into: Tex::new(&card, &k, &l, 0), uploads: Vec::new(), kept: None, since: Instant::now() });
        }
        card.first(&mut |handle| handle == 2);
        let next = || card.next().iter().map(|j| j.handle).collect::<Vec<_>>();
        assert_eq!([next(), next(), next()], [vec![2, 2], vec![1, 3, 4], vec![]]);
    }

    /// What somebody waits for may be made of a texture that was sent for another handle and is not filled yet: that goes along, and all that goes before
    /// it.
    #[test]
    fn what_goes_first_takes_along_what_it_is_made_of() {
        let _card_test = crate::d3d::tests::one_at_a_time();
        let Some(gpu) = Gpu::get() else { return };
        let card = Card::new(&gpu.device).expect("a card");
        let mut worker = Worker::default();
        let k = described(3, 256, 256, 1, 9, 98);
        let l = tiles::layout(&k).expect("a layout");
        let (tiled, pieces) = painted(&l, 21);
        let read = Read { bytes: &tiled, offset: 0, image: &l, shift: 0 };
        let laid = |t: &Tex, levels: (u32, u32)| vec![card.lay(t, &read, &read.pieces(levels).0).expect("room").0];
        let send = |handle: u64, into: &Arc<Tex>, uploads: Vec<Upload>, kept: Option<(Arc<Tex>, Vec<(u32, u32)>)>| {
            card.send(Job { handle, into: into.clone(), uploads, kept, since: Instant::now() });
        };
        let of = |first: u32| Tex::new(&card, &k, &l, first);
        // Handle 1 has the coarse levels and then finer ones. Handle 2 found those on the card, and gets all; it is what somebody waits for.
        let (coarse, finer, all, other) = (of(5), of(3), of(0), of(0));
        let common = |old: &Tex, new: &Tex| (old.held..l.desc.mips).filter_map(|level| Card::common(old, new, level, 0)).collect::<Vec<_>>();
        send(3, &other, laid(&other, (0, l.desc.mips)), None);
        send(1, &coarse, laid(&coarse, (5, l.desc.mips)), None);
        send(1, &finer, laid(&finer, (3, 5)), Some((coarse.clone(), common(&coarse, &finer))));
        send(2, &finer, Vec::new(), None);
        send(2, &all, laid(&all, (0, 3)), Some((finer.clone(), common(&finer, &all))));
        send(1, &other, Vec::new(), None);
        card.first(&mut |handle| handle == 2);
        assert_eq!(settle(&card, &mut worker), [1, 1, 2, 2, 3, 1]);
        for level in 0..l.desc.mips {
            assert!(card.read(&all, &l, level).expect("read") == pieces[&(level, 0)], "level {level}");
        }
        assert_eq!((gpu.complaints(), card.counts.failed.load(Relaxed)), (Vec::new(), 0));
    }

    /// Many textures, most of which go again: those that are left move together, are the same as before, and the memory goes back.
    #[test]
    fn what_is_left_in_many_heaps_moves_into_few() {
        let _card_test = crate::d3d::tests::one_at_a_time();
        let Some(gpu) = Gpu::get() else { return };
        let card = Card::new(&gpu.device).expect("a card");
        let mut worker = Worker::default();
        lock(&card.spares).most = 0;
        let kinds = [described(3, 1024, 1024, 1, 11, 98), described(3, 128, 128, 1, 8, 28)];
        let mut all = Vec::new();
        for n in 0..960u32 {
            let k = kinds[usize::from(n >= 160)];
            let l = tiles::layout(&k).expect("a layout");
            let t = Tex::new(&card, &k, &l, 0);
            // (A few are looked into later.)
            let shown = n % 40 == 7;
            let mut painted_ = BTreeMap::new();
            let mut uploads = Vec::new();
            if shown {
                let (tiled, pieces) = painted(&l, n);
                let read = Read { bytes: &tiled, offset: 0, image: &l, shift: 0 };
                uploads.push(card.lay(&t, &read, &read.pieces((0, l.desc.mips)).0).expect("room").0);
                painted_ = pieces;
            }
            card.send(Job { handle: u64::from(n), into: t.clone(), uploads, kept: None, since: Instant::now() });
            all.push((t, l, painted_));
        }
        settle(&card, &mut worker);
        let (before, _) = card.memory();
        let was: Vec<Arc<Made>> = all.iter().filter(|(.., p)| !p.is_empty()).filter_map(|(t, ..)| t.there()).collect();
        // One of eight stays, among them those that are looked into.
        let mut n = 0;
        all.retain(|(.., p)| {
            n += 1;
            n % 8 == 0 || !p.is_empty()
        });
        let began = Instant::now();
        let mut moved = 0;
        while began.elapsed() < Duration::from_secs(8) {
            worker.turn(&card, &mut |d| moved += usize::from(matches!(d, Done::Moved(_))));
            worker.wait(&card);
            // (What was shown is held for some frames in the game.)
            let (all, free) = card.memory();
            if was.is_empty() && all < before / 3 && free < all / 2 {
                break;
            }
            if began.elapsed() > Duration::from_secs(1) && !was.is_empty() {
                break;
            }
        }
        drop(was);
        while began.elapsed() < Duration::from_secs(8) && card.memory().0 >= before / 3 {
            worker.turn(&card, &mut |d| moved += usize::from(matches!(d, Done::Moved(_))));
            worker.wait(&card);
        }
        println!("{} -> {} MiB, {moved} moved: {}", before >> 20, card.memory().0 >> 20, card.line());
        assert!(moved > 20 && card.memory().0 < before / 3, "{}", card.line());
        settle(&card, &mut worker);
        for (t, l, pieces) in all.iter().filter(|(.., p)| !p.is_empty()) {
            for level in 0..l.desc.mips {
                assert!(card.read(t, l, level).expect("read") == pieces[&(level, 0)], "level {level}");
            }
        }
        assert_eq!((gpu.complaints(), card.counts.failed.load(Relaxed)), (Vec::new(), 0));
    }

    /// Two textures of 5.4 MiB lie in each heap of 16, and a third fits nowhere: a third of the memory is free and none of it is of use. All stay where
    /// they are. (They moved into new heaps again and again.)
    #[test]
    fn what_fits_nowhere_else_does_not_move() {
        let _card_test = crate::d3d::tests::one_at_a_time();
        let Some(gpu) = Gpu::get() else { return };
        let card = Card::new(&gpu.device).expect("a card");
        let mut worker = Worker::default();
        let k = described(3, 2048, 2048, 1, 12, 98);
        let l = tiles::layout(&k).expect("a layout");
        let all: Vec<_> = (0..20).map(|_| Tex::new(&card, &k, &l, 0)).collect();
        for (n, t) in all.iter().enumerate() {
            card.send(Job { handle: n as u64, into: t.clone(), uploads: Vec::new(), kept: None, since: Instant::now() });
        }
        let (began, mut moved) = (Instant::now(), 0);
        while began.elapsed() < Duration::from_secs(3) {
            worker.turn(&card, &mut |d| moved += usize::from(matches!(d, Done::Moved(_))));
            worker.wait(&card);
        }
        println!("{moved} moved: {}", card.line());
        assert!(all.iter().all(|t| t.there().is_some()) && card.memory().1 >= 2 * HEAP[1], "{}", card.line());
        assert_eq!((moved, card.counts.emptied.load(Relaxed)), (0, 0), "{}", card.line());
        assert_eq!((gpu.complaints(), card.counts.failed.load(Relaxed)), (Vec::new(), 0));
    }

    /// A texture has its place before the card fills it, and may have to leave that in between: what it is filled with then goes to where it lies next.
    #[test]
    fn one_that_moves_before_it_is_filled_is_filled_where_it_lies_then() {
        let _card_test = crate::d3d::tests::one_at_a_time();
        let Some(gpu) = Gpu::get() else { return };
        let card = Card::new(&gpu.device).expect("a card");
        let mut worker = Worker::default();
        let k = described(3, 256, 256, 1, 9, 98);
        let l = tiles::layout(&k).expect("a layout");
        let (tiled, pieces) = painted(&l, 11);
        let read = Read { bytes: &tiled, offset: 0, image: &l, shift: 0 };
        let same = |t: &Tex| (0..l.desc.mips).all(|level| card.read(t, &l, level).expect("read") == pieces[&(level, 0)]);
        for filled_before in [false, true] {
            // (As the thread that lays its rows out leaves it.)
            let t = Tex::new(&card, &k, &l, 0);
            let upload = card.lay(&t, &read, &read.pieces((0, l.desc.mips)).0).expect("room").0;
            let was = t.there().expect("a texture").place;
            let mut job = Some(Job { handle: 1, into: t.clone(), uploads: vec![upload], kept: None, since: Instant::now() });
            if filled_before {
                card.send(job.take().expect("a job"));
                settle(&card, &mut worker);
            }
            // Its heap is to become empty, and the worker sends what lies there elsewhere; only then the rows come.
            lock(&card.heaps).iter_mut().flatten().flatten().for_each(|h| h.closing = Some(Instant::now()));
            lock(&card.moves).push_back(Arc::downgrade(&t));
            worker.moves(&card);
            job.into_iter().for_each(|j| card.send(j));
            settle(&card, &mut worker);
            assert!(t.there().expect("a texture").place != was, "it lies elsewhere");
            assert!(same(&t), "filled before it moved: {filled_before}");
        }
        assert_eq!((gpu.complaints(), card.counts.failed.load(Relaxed)), (Vec::new(), 0));
    }

    /// Of an sRGB texture and one without a kind of numbers, views of every kind its bits are read as.
    #[test]
    fn a_texture_shows_as_any_of_its_family() {
        let _card_test = crate::d3d::tests::one_at_a_time();
        let Some(gpu) = Gpu::get() else { return };
        let card = Card::new(&gpu.device).expect("a card");
        for (format, views, not) in [(99, vec![98, 99, 0], 71), (70, vec![71, 72], 0), (29, vec![28, 29, 30], 24)] {
            let k = described(3, 64, 64, 1, 7, format);
            let t = Tex::new(&card, &k, &tiles::layout(&k).expect("a layout"), 1);
            let made = t.there().expect("a texture");
            let heap: ID3D12DescriptorHeap = {
                let desc = D3D12_DESCRIPTOR_HEAP_DESC { Type: D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV, NumDescriptors: 1, ..Default::default() };
                // SAFETY: a plain creation.
                unsafe { gpu.device.CreateDescriptorHeap(&desc) }.expect("a heap")
            };
            let view = |f: u32| t.view(Some(&[f, 4, 0x1688, 0, 0, 7, 0, 0, 0, 0]));
            for f in views {
                let w = view(f).unwrap_or_else(|| panic!("{format} as {f}"));
                assert_eq!((w[4], w[5]), (0, 6));
                let desc = super::super::textures::as_desc::<D3D12_SHADER_RESOURCE_VIEW_DESC, 10>(&w);
                // SAFETY: a view of a live texture in a heap of ours.
                unsafe { gpu.device.CreateShaderResourceView(&made.resource, Some(&desc), heap.GetCPUDescriptorHandleForHeapStart()) };
            }
            assert!(view(not).is_none(), "{format} as {not}");
        }
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    #[test]
    fn take_packs_fullest_partial_heaps_before_waking_recent_empty_heaps() {
        let _card_test = crate::d3d::tests::one_at_a_time();
        let Some(gpu) = Gpu::get() else { return };
        let card = Card::new(&gpu.device).expect("a card");
        let kind = 1;
        let unit = 2 << 20;
        let weak = Weak::new();

        // Fill four 16 MiB heaps completely (8 x 2 MiB each).
        let mut slots: Vec<Vec<Place>> = (0..4).map(|_| Vec::new()).collect();
        for _ in 0..4 * (HEAP[kind] / unit) {
            let (_, p) = card.take(kind, unit, &weak).expect("initial placement");
            slots[p.heap].push(p);
        }
        assert!(slots.iter().all(|s| s.len() == 8));

        // Make heap 0 an older empty heap (0 MiB used), heap 1 sparse (2 MiB used),
        // heap 2 fuller (10 MiB used), and heap 3 a more-recently-emptied heap (0 MiB used).
        for p in slots[0].drain(..) {
            card.give(p);
        }
        // Backdate heap 0's empty timestamp so it is unambiguously older than heap 3 and ready to expire.
        let older = Instant::now() - KEPT - Duration::from_secs(1);
        lock(&card.heaps)[kind][0].as_mut().unwrap().empty = Some(older);

        for p in slots[1].drain(1..) {
            card.give(p);
        }
        for p in slots[2].drain(5..) {
            card.give(p);
        }
        for p in slots[3].drain(..) {
            card.give(p);
        }
        {
            let h = lock(&card.heaps);
            assert!(h[kind][0].as_ref().unwrap().empty < h[kind][3].as_ref().unwrap().empty);
        }

        // Next three 2 MiB allocations must pack heap 2 (10 -> 12 -> 14 -> 16 MiB) before touching heap 1 (2 MiB) or empty heaps 0 and 3.
        for expected_used in [12 << 20, 14 << 20, 16 << 20] {
            let (_, p) = card.take(kind, unit, &weak).expect("packed into fullest heap");
            assert_eq!(p.heap, 2);
            slots[2].push(p);
            assert_eq!(lock(&card.heaps)[kind][2].as_ref().unwrap().used, expected_used);
        }
        assert_eq!(lock(&card.heaps)[kind][1].as_ref().unwrap().used, 2 << 20);
        assert!(lock(&card.heaps)[kind][0].as_ref().unwrap().empty.is_some());
        assert!(lock(&card.heaps)[kind][3].as_ref().unwrap().empty.is_some());

        // Next seven 2 MiB allocations fill heap 1 (2 -> 16 MiB) while both empty heaps remain asleep.
        for _ in 0..7 {
            let (_, p) = card.take(kind, unit, &weak).expect("packed into remaining partial heap");
            assert_eq!(p.heap, 1);
            slots[1].push(p);
        }
        assert_eq!(lock(&card.heaps)[kind][1].as_ref().unwrap().used, HEAP[kind]);
        assert!(lock(&card.heaps)[kind][0].as_ref().unwrap().empty.is_some());
        assert!(lock(&card.heaps)[kind][3].as_ref().unwrap().empty.is_some());

        // Now all active partial heaps are full: waking an empty heap must pick heap 3 (most recently emptied)
        // so older heap 0 stays empty and expires on the next tidy pass.
        let (_, woken) = card.take(kind, unit, &weak).expect("woke most recently emptied heap");
        assert_eq!(woken.heap, 3);
        slots[3].push(woken);
        assert_eq!(lock(&card.heaps)[kind][0].as_ref().unwrap().empty, Some(older));

        Worker::tidy(&card);
        assert!(lock(&card.heaps)[kind][0].is_none(), "older empty heap expired undisturbed");
        assert!(lock(&card.heaps)[kind][3].is_some());

        for p in slots.into_iter().flatten() {
            card.give(p);
        }
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    #[test]
    fn choose_closes_up_to_four_sparse_heaps_per_tick_under_high_slack() {
        let _card_test = crate::d3d::tests::one_at_a_time();
        let Some(gpu) = Gpu::get() else { return };
        let card = Card::new(&gpu.device).expect("a card");
        let mut worker = Worker::default();
        lock(&card.spares).most = 0;

        // 1024x1024 BC7 with full mips occupies ~1.375 MiB -> 1.375..1.5 MiB aligned to 64 KiB, ~11 textures per 16 MiB heap.
        // Allocate 220 textures (~20 heaps = 320 MiB), then keep 1 texture per heap so ~290 MiB (> 256 MiB) of slack is stranded!
        let k = described(3, 1024, 1024, 1, 11, 98);
        let l = tiles::layout(&k).expect("a layout");
        let mut by_heap: BTreeMap<usize, Vec<Arc<Tex>>> = BTreeMap::new();
        for _ in 0..220 {
            let t = Tex::new(&card, &k, &l, 0);
            let heap_idx = t.there().expect("placed").place.heap;
            by_heap.entry(heap_idx).or_default().push(t);
        }
        assert!(by_heap.len() >= 19, "expected at least 19 heaps, got {}", by_heap.len());

        let mut survivors = Vec::new();
        for (_, mut group) in by_heap {
            survivors.push(group.pop().expect("at least one texture in heap"));
            drop(group);
        }
        worker.turn(&card, &mut |_| ());

        // Reset any initial closing state so we directly measure a single `choose()` pass under > 256 MiB stranded slack.
        {
            let mut heaps = lock(&card.heaps);
            let mut stranded = 0u64;
            for h in heaps[1].iter_mut().flatten() {
                h.closing = None;
                if h.used > 0 {
                    stranded += h.bytes - h.used;
                }
            }
            assert!(stranded > (256 << 20), "expected > 256 MiB stranded slack, got {} MiB", stranded >> 20);
        }
        lock(&card.moves).clear();

        card.choose();
        let closing_now = lock(&card.heaps)[1].iter().flatten().filter(|h| h.closing.is_some()).count();
        assert_eq!(closing_now, 4, "expected 4 sparse heaps closed in one tick under > 256 MiB slack");
        assert_eq!(lock(&card.moves).len(), 4);

        // Let the worker move those 4 textures into the fullest active heaps and tidy away the 4 emptied heaps.
        let before_heaps = lock(&card.heaps)[1].iter().flatten().count();
        settle(&card, &mut worker);
        Worker::tidy(&card);
        let after_heaps = lock(&card.heaps)[1].iter().flatten().count();
        assert!(after_heaps <= before_heaps - 4, "expected at least 4 heaps reclaimed ({before_heaps} -> {after_heaps})");
        drop(survivors);
        assert_eq!((gpu.complaints(), card.counts.failed.load(Relaxed)), (Vec::new(), 0));
    }

    fn partial(used: u64, free: u64) -> Option<TrialHeap> {
        let mut stretches = Stretches::of(used + free);
        stretches.take(used).unwrap();
        Some(TrialHeap { bytes: used + free, used, empty: None, stretches })
    }

    #[test]
    fn a_burst_cannot_use_the_same_stretch_twice() {
        // Ten free, but only one stretch can take four.
        let mut torn = Stretches::of(16);
        assert_eq!(torn.take(13), Some(0));
        torn.give(0, 3);
        torn.give(5, 4);
        let heaps = vec![partial(4, 3), partial(4, 3), Some(TrialHeap { bytes: 16, used: 6, empty: None, stretches: torn })];
        let original = |i: usize| heaps[i].clone();
        let mut open = heaps.clone();
        let mut outgoing = Vec::new();
        assert!(Card::try_close(&mut open, &mut outgoing, 0, vec![4], original));
        assert!(!Card::try_close(&mut open, &mut outgoing, 1, vec![4], original));
        assert!(open[0].is_none() && open[1].is_some());
        assert_eq!(open[2].as_ref().unwrap().stretches.longest, 3);
        assert_eq!(outgoing, [4]);
    }

    #[test]
    fn a_burst_can_use_two_separate_stretches() {
        let heaps = vec![partial(4, 4); 4];
        let original = |i: usize| heaps[i].clone();
        let mut open = heaps.clone();
        let mut outgoing = Vec::new();
        assert!(Card::try_close(&mut open, &mut outgoing, 0, vec![4], original));
        // The second source was the first destination. Both moves fit on the two heaps left open.
        assert!(Card::try_close(&mut open, &mut outgoing, 1, vec![4], original));
        assert!(open[0].is_none() && open[1].is_none());
        assert!(open.iter().flatten().all(|h| h.stretches.free.is_empty()));
        assert_eq!(outgoing, [4, 4]);
    }

    #[test]
    fn a_heap_already_closing_gets_room_before_new_moves() {
        let heaps = vec![None, partial(4, 4), partial(3, 3), partial(4, 2)];
        let original = |i: usize| heaps[i].clone();
        let mut open = heaps.clone();
        let mut outgoing = vec![4];
        assert!(Card::reserve(&mut open, &outgoing));
        assert!(!Card::try_close(&mut open, &mut outgoing, 3, vec![3, 1], original));
        assert_eq!(outgoing, [4]);
        assert!(Card::try_close(&mut open, &mut outgoing, 3, vec![3], original));
        assert_eq!(outgoing, [4, 3]);
    }

    #[test]
    fn closing_an_earlier_destination_requires_room_elsewhere() {
        let heaps = vec![partial(4, 4), partial(3, 4), partial(2, 3)];
        let original = |i: usize| heaps[i].clone();
        let mut open = heaps.clone();
        let mut outgoing = Vec::new();
        assert!(Card::try_close(&mut open, &mut outgoing, 0, vec![4], original));
        // The heap with four free is now the candidate. Its own three fit, but the earlier four no longer do.
        assert!(!Card::try_close(&mut open, &mut outgoing, 1, vec![3], original));
        assert!(open[1].as_ref().unwrap().stretches.free.is_empty());
        assert_eq!(outgoing, [4]);
    }

    #[test]
    fn each_reservation_changes_which_heap_is_fullest() {
        let mut open = [partial(9, 7), partial(11, 5)];
        // Six only fits on the first heap. Now it is the fuller one and gets the last byte too.
        assert!(Card::reserve(&mut open, &[6, 1]));
        assert_eq!(open[0].as_ref().unwrap().used, 16);
        assert_eq!(open[1].as_ref().unwrap().used, 11);

        let empty = |at| Some(TrialHeap { bytes: 16, used: 0, empty: Some(at), stretches: Stretches::of(16) });
        let now = Instant::now();
        let mut open = [empty(now - KEPT), empty(now)];
        assert!(Card::reserve(&mut open, &[6, 1]));
        let recent = open[1].as_ref().unwrap();
        assert_eq!((recent.used, recent.empty), (7, None));
    }

    #[test]
    fn the_fullest_heap_takes_the_first_move_even_when_an_earlier_stretch_fits() {
        const MIB: u64 = 1 << 20;
        // A has 4 + 3 free, B has 6. First fit puts C in A and wrongly promises B to D.
        let mut a = partial(13 * MIB, 3 * MIB).unwrap();
        a.stretches.give(0, 4 * MIB);
        a.used -= 4 * MIB;
        let heaps = vec![Some(a), partial(10 * MIB, 6 * MIB), partial(4 * MIB, 12 * MIB), partial(6 * MIB, 10 * MIB)];
        let original = |i: usize| heaps[i].clone();
        let mut open = heaps.clone();
        let mut outgoing = Vec::new();
        assert!(Card::try_close(&mut open, &mut outgoing, 2, vec![4 * MIB], original));
        assert!(!Card::try_close(&mut open, &mut outgoing, 3, vec![6 * MIB], original));
        assert!(open[2].is_none() && open[3].is_some());
        assert_eq!(outgoing, [4 * MIB]);
        assert!(!all_fit(&[4 * MIB, 6 * MIB], heaps[..2].to_vec()));
        let b = open[1].as_ref().unwrap();
        assert_eq!((b.used, b.stretches.longest), (14 * MIB, 2 * MIB));
        assert_eq!(open[0].as_ref().unwrap().stretches.free, heaps[0].as_ref().unwrap().stretches.free);
    }

    #[test]
    fn a_burst_moves_only_what_fits_in_placement_order() {
        let _card_test = crate::d3d::tests::one_at_a_time();
        let Some(gpu) = Gpu::get() else { return };
        let card = Card::new(&gpu.device).expect("a card");
        let block = |mib: u64| card.take(1, mib << 20, &Weak::new()).expect("a stretch").1;
        let texture = |height| {
            let key = described(3, 1024, height, 1, 1, 28);
            Tex::new(&card, &key, &tiles::layout(&key).expect("a layout"), 0)
        };

        // Fill A through D before opening the holes. Only C and D are up for relocation.
        let mut free = vec![block(4)];
        block(9);
        free.push(block(3));
        block(10);
        free.push(block(6));
        let c = texture(1024);
        let d = texture(1536);
        let from_c = c.there().expect("C").place;
        free.push(block(12));
        let from_d = d.there().expect("D").place;
        free.push(block(10));
        assert_eq!((from_c.heap, from_c.bytes, from_d.heap, from_d.bytes), (2, 4 << 20, 3, 6 << 20));

        // Another 240 MiB of slack puts choose in burst mode without providing any 4 MiB stretch.
        for _ in 0..20 * 4 {
            free.push(block(3));
            block(1);
        }
        for p in free {
            card.give(p);
        }
        for (i, h) in lock(&card.heaps)[1].iter_mut().enumerate() {
            if i != 2 && i != 3 {
                h.as_mut().unwrap().rests = Some(Instant::now());
            }
        }
        let (before, slack) = card.memory();
        assert!(slack > 256 << 20);
        card.choose();
        let closing: Vec<_> = lock(&card.heaps)[1].iter().enumerate().filter_map(|(i, h)| h.as_ref()?.closing.map(|_| i)).collect();
        assert_eq!(closing, [2]);
        assert_eq!(lock(&card.moves).len(), 1);

        let mut worker = Worker::default();
        worker.moves(&card);
        worker.land(&card, u64::MAX, &mut |_| ());
        assert_eq!(c.there().unwrap().place.heap, 1);
        assert_eq!(d.there().unwrap().place, from_d);
        assert_eq!(card.counts.moved.load(Relaxed), 1);
        assert_eq!(card.memory().0, before);
        assert_eq!((gpu.complaints(), card.counts.failed.load(Relaxed)), (Vec::new(), 0));
        eprintln!("Burst verified with {} MiB slack, C moved to B, D stayed, no new heap", slack >> 20);
    }
}
