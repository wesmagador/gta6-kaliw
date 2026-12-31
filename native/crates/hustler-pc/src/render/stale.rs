// VODKA Continued, 2026-12-28. Adapted from relaymlg, TrustNo1/Darner #1331 (GPL-3.0-or-later).
// https://git.gtahub.st/TrustNo1/Darner/pulls/1331 at 0eae68c02726ac6f8cb9e08b2bded7d70d6a4ce2
// Reference provided by @awwab12 in https://git.gtahub.st/ClemEsBot1/vodka-continued/issues/764
//! Cold render targets stay readable in system memory. Keep the old texture authoritative until
//! the copy has run, the engine has left it alone and no list can be using the descriptor heaps.

use std::sync::atomic::AtomicBool;
use std::sync::mpsc::{SyncSender, sync_channel};
use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};

use super::*;
use crate::render::recorder::{Recorder, Renderer};
use crate::render::views::Mapped;
use crate::render::{screen, sheet};

const OLD: u64 = 3_600;
const LOOK: u64 = 30;
const LEFT: u64 = 256 << 20;
const AT_A_TIME: u64 = 32 << 20;
const FEW: usize = 16;
const RESERVE: u64 = 1 << 30;

pub(super) struct Activity {
    last: AtomicU64,
    beside: bool,
    back: u32,
    // Every access to a host copy counts, even a second access in the same frame.
    accesses: AtomicU64,
}

impl Activity {
    pub(super) fn new(now: u64, beside: bool, back: u32) -> Self {
        Self {
            last: AtomicU64::new(now),
            beside,
            back,
            accesses: AtomicU64::new(0),
        }
    }

    fn stamp(&self) -> u64 {
        if self.beside {
            self.accesses.load(Relaxed)
        } else {
            self.last.load(Relaxed)
        }
    }
}

#[derive(Default)]
pub(super) struct Moves {
    pending: Mutex<Option<Batch>>,
    worker: OnceLock<Option<SyncSender<()>>>,
    retry: AtomicU64,
    beside: AtomicBool,
    out: AtomicU64,
    back: AtomicU64,
    skipped: AtomicU64,
}

struct Move {
    object: usize,
    old: Arc<Tex>,
    stamp: u64,
    new: Arc<Tex>,
}

struct Batch {
    moves: Vec<Move>,
    // Lists can be discarded. Seeing no outstanding lists alone does not prove the copy ran.
    marker: Mapped,
    receipt: ID3D12Resource,
}

// A busy engine can have lists in flight at every frame boundary. Wait for a gap off the
// recording thread. The renderer owns the sender, so dropping it also stops the worker.
fn worker(recorder: &Recorder) -> Option<SyncSender<()>> {
    let renderer = Arc::downgrade(&recorder.renderer());
    let (send, receive) = sync_channel(1);
    std::thread::Builder::new()
        .name("pc-idle-targets".into())
        .spawn(move || {
            while receive.recv().is_ok() {
                let Some(r) = renderer.upgrade() else { break };
                r.textures.publish_idle(&r);
            }
        })
        .ok()?;
    Some(send)
}

fn full([used, room]: [u64; 2]) -> bool {
    room != 0 && room.saturating_sub(used) < LEFT
}

fn ordinary_has(bytes: u64) -> bool {
    let mut memory = MEMORYSTATUSEX {
        dwLength: size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    // SAFETY: a Windows memory status structure with its size set.
    if unsafe { GlobalMemoryStatusEx(&mut memory) } == 0 {
        return false;
    }
    let Some([shared, budget]) = card::shared_usage() else {
        return false;
    };
    room_for(bytes, memory.ullAvailPhys, memory.ullAvailPageFile, budget.saturating_sub(shared))
}

fn room_for(bytes: u64, physical: u64, commit: u64, shared: u64) -> bool {
    bytes <= shared && bytes.saturating_add(RESERVE) <= physical.min(commit)
}

fn eligible(shape: &Shape, in_place: bool) -> bool {
    shape.drawn() && !in_place && shape.samples == 1
}

fn cold(now: u64, last: u64, back: u32) -> bool {
    now.saturating_sub(last) >= OLD << back.min(8)
}

/// Take smaller candidates that fit the remaining space. One oversized target can go alone.
fn limit<T>(items: &mut Vec<T>, size: impl Fn(&T) -> u64) -> u64 {
    items.sort_by_key(|t| std::cmp::Reverse(size(t)));
    let (mut bytes, mut count) = (0u64, 0);
    items.retain(|t| {
        let next = bytes.saturating_add(size(t));
        if count == FEW || count != 0 && next > AT_A_TIME {
            return false;
        }
        count += 1;
        bytes = next;
        true
    });
    bytes
}

impl Textures {
    /// Both ends of a copy, item readbacks and shader barriers use get. Target binds and
    /// clears use of. Mark these under the object lock so publication cannot miss a lookup.
    #[inline]
    pub(super) fn touch(&self, tex: &Arc<Tex>) -> Arc<Tex> {
        if self.idle.is_some() {
            if tex.idle.beside {
                tex.idle.accesses.fetch_add(1, Relaxed);
            } else {
                tex.idle.last.fetch_max(self.frame.load(Relaxed), Relaxed);
            }
        }
        tex.clone()
    }

    fn candidates(&self, state: &Moves, now: u64, pressure: bool, room: impl FnOnce(u64) -> bool) -> Vec<(usize, Arc<Tex>, u64)> {
        if !pressure && !state.beside.load(Relaxed) {
            return Vec::new();
        }
        let (mut out, mut back) = (Vec::new(), Vec::new());
        let mut beside = false;
        {
            let all = self.by_object.read().unwrap_or_else(|e| e.into_inner());
            for (&object, t) in all.iter() {
                let stamp = t.idle.stamp();
                if t.idle.beside {
                    beside = true;
                    if stamp != 0 {
                        back.push((object, t.clone(), stamp));
                    }
                } else if pressure && eligible(&t.title, t.in_place.is_some()) && cold(now, stamp, t.idle.back) {
                    out.push((object, t.clone(), stamp));
                }
            }
        }
        state.beside.store(beside, Relaxed);
        if !back.is_empty() {
            limit(&mut back, |(_, t, _)| t.bytes);
            return back;
        }
        if !out.is_empty() && !room(limit(&mut out, |(_, t, _)| t.bytes)) {
            out.clear();
        }
        out
    }

    /// # Safety
    /// The thread recording the engine's frame-end context, as for Recorder::aside.
    pub(in crate::render) unsafe fn move_idle(&self, recorder: &mut Recorder) {
        let Some(state) = &self.idle else { return };
        let now = self.frame.load(Relaxed);
        if now < OLD {
            return;
        }
        let Ok(pending) = state.pending.try_lock() else { return };
        let waiting = pending.is_some();
        drop(pending);
        if !waiting && now < state.retry.load(Relaxed) {
            return;
        }
        let pressure = !waiting && now.is_multiple_of(LOOK) && card::memory_used().is_some_and(full);
        if !waiting && !pressure && !state.beside.load(Relaxed) {
            return;
        }
        let Some(send) = state.worker.get_or_init(|| worker(recorder)) else {
            return;
        };
        if !waiting {
            // SAFETY: the caller owns this context.
            unsafe { self.record_moves(recorder, state, now, pressure, ordinary_has) };
        }
        if waiting || state.pending.try_lock().is_ok_and(|pending| pending.is_some()) {
            let _ = send.try_send(());
        }
    }

    unsafe fn record_moves(&self, recorder: &mut Recorder, state: &Moves, now: u64, pressure: bool, room: impl FnOnce(u64) -> bool) {
        let Ok(mut pending) = state.pending.try_lock() else { return };
        if pending.is_some() {
            return;
        }
        let these = self.candidates(state, now, pressure, room);
        if these.is_empty() {
            return;
        }
        // A failed allocation or a hot target must not trigger an unbounded retry every frame.
        state.retry.store(now + LOOK, Relaxed);
        // SAFETY: drain this context's outstanding barriers before checking the sources again.
        unsafe { recorder.barriers() };
        let device = &self.cards.device;
        let (Ok(marker), Ok(receipt)) = (Mapped::new(device, 4), sheet::buffer(device, 4, D3D12_HEAP_TYPE_READBACK)) else {
            state.skipped.fetch_add(1, Relaxed);
            return;
        };
        marker.put(0, 1);
        let mut batch = Batch {
            moves: Vec::new(),
            marker,
            receipt,
        };
        for (object, old, stamp) in these {
            if old.idle.stamp() != stamp {
                continue;
            }
            let beside = !old.idle.beside;
            let Ok(mut new) = self.make_there(old.title, beside) else {
                state.skipped.fetch_add(1, Relaxed);
                continue;
            };
            // A failed set of casts can fall back to a different format. Reusing its views would be unsafe.
            if new.format != old.format
                || new.casts != old.casts
                || new.twins.each_ref().map(Option::is_some) != old.twins.each_ref().map(Option::is_some)
            {
                self.counts.given_up.fetch_add(new.bytes, Relaxed);
                state.skipped.fetch_add(1, Relaxed);
                continue;
            }
            new.laid = old.laid;
            new.idle = Activity::new(now, beside, old.idle.back.saturating_add(u32::from(!beside)));
            batch.moves.push(Move {
                object,
                old,
                stamp,
                new: Arc::new(new),
            });
        }
        if batch.moves.is_empty() {
            return;
        }
        let sources: Vec<_> = batch.moves.iter().map(|m| m.old.clone()).collect();
        // SAFETY: aside places each source in COMMON in the engine's list order. New resources
        // start there too. Keep both sides and the four-byte completion marker until retirement.
        let recorded = unsafe {
            recorder.aside(&sources, |list| {
                for m in &batch.moves {
                    list.CopyResource(&m.new.resource, &m.old.resource);
                    for (to, from) in m.new.twins.iter().zip(&m.old.twins) {
                        if let (Some(to), Some(from)) = (to, from) {
                            list.CopyResource(to, from);
                        }
                    }
                }
                list.CopyBufferRegion(&batch.receipt, 0, &batch.marker.resource, 0, 4);
            })
        };
        if recorded {
            *pending = Some(batch);
        } else {
            for m in batch.moves {
                self.counts.given_up.fetch_add(m.new.bytes, Relaxed);
                state.skipped.fetch_add(1, Relaxed);
            }
        }
    }

    pub(in crate::render) fn publish_idle(&self, r: &Renderer) {
        let Some(state) = &self.idle else { return };
        let Ok(mut pending) = state.pending.try_lock() else { return };
        // If the engine stays busy, the next frame can ask us to try this same batch again.
        if pending.is_none() {
            return;
        }
        let _ = r.lists.still(&mut || {
            let Some(batch) = pending.take() else { return };
            let ran = screen::mapped(&batch.receipt).is_ok_and(|v| v == 1u32.to_ne_bytes());
            let holders = r.views.persistent_refs(batch.moves.iter().map(|m| m.old.id));
            let mut moved = Map::default();
            for m in batch.moves {
                let mut all = self.by_object.write().unwrap_or_else(|e| e.into_inner());
                // Only the object map, this batch and the persistent descriptors may hold it.
                // A recorder can still keep a target between lists of the same segment.
                let took = ran
                    && all
                        .get(&m.object)
                        .is_some_and(|t| Arc::ptr_eq(t, &m.old) && t.idle.stamp() == m.stamp && Arc::strong_count(t) == 2 + holders[&t.id]);
                if took {
                    all.insert(m.object, m.new.clone());
                }
                drop(all);
                if took {
                    if m.new.idle.beside {
                        state.beside.store(true, Relaxed);
                        state.out.fetch_add(1, Relaxed);
                    } else {
                        state.back.fetch_add(1, Relaxed);
                    }
                    moved.insert(m.old.id, m.new);
                    self.retire(m.old);
                } else {
                    state.skipped.fetch_add(1, Relaxed);
                    self.retire(m.new);
                }
            }
            if !moved.is_empty() {
                state.retry.store(0, Relaxed);
                r.views.took_places(&moved);
            }
        });
    }

    pub(super) fn idle_line(&self) -> String {
        let Some(state) = &self.idle else { return String::new() };
        let bytes = self
            .by_object
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .values()
            .filter(|t| t.idle.beside)
            .map(|t| t.bytes)
            .sum::<u64>();
        format!(
            ", idle targets {} MiB in system memory ({} moved out, {} returned, {} skipped)",
            bytes >> 20,
            state.out.load(Relaxed),
            state.back.load(Relaxed),
            state.skipped.load(Relaxed)
        )
    }
}

#[cfg(test)]
thread_local! {
    static ENABLE_NEXT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

pub(super) fn enabled() -> bool {
    #[cfg(test)]
    if ENABLE_NEXT.replace(false) {
        return true;
    }
    std::env::var("LARP_PC_IDLE_TARGETS").is_ok_and(|v| v == "1")
}

#[cfg(test)]
impl Textures {
    pub(in crate::render) fn enable_next_for_test() {
        ENABLE_NEXT.set(true);
    }

    /// # Safety
    /// The test owns the recorder's context.
    pub(in crate::render) unsafe fn test_idle(&self, recorder: &mut Recorder, now: u64, pressure: bool, room: bool) {
        self.frame.store(now, Relaxed);
        // SAFETY: the test owns the recorder's context.
        unsafe { self.record_moves(recorder, self.idle.as_ref().unwrap(), now, pressure, |_| room) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pressure_respects_the_effective_budget_and_host_reserves() {
        assert!(!full([1, 0]));
        assert!(!full([LEFT, 2 * LEFT]));
        assert!(full([LEFT + 1, 2 * LEFT]));
        assert!(full([u64::MAX, LEFT]));
        assert!(room_for(1, RESERVE + 1, RESERVE + 1, 1));
        assert!(!room_for(1, RESERVE, RESERVE + 1, 1));
        assert!(!room_for(1, RESERVE + 1, RESERVE, 1));
        assert!(!room_for(1, RESERVE + 1, RESERVE + 1, 0));
    }

    #[test]
    fn copy_only_multisampled_and_in_place_textures_stay_put() {
        let mut title = Shape::of(&[3, 0, 0, 0, 64, 0, 64, 1 | 1 << 16, 28, 1, 0, 0, TARGET, 0]);
        assert!(eligible(&title, false));
        assert!(!eligible(&title, true));
        title.samples = 4;
        assert!(!eligible(&title, false));
        title.samples = 1;
        title.flags = 0;
        assert!(!eligible(&title, false));
    }

    #[test]
    fn recently_returned_targets_stay_longer() {
        assert!(!cold(OLD - 1, 0, 0));
        assert!(cold(OLD, 0, 0));
        assert!(!cold(OLD, 0, 1));
        assert!(cold(2 * OLD, 0, 1));
        assert!(!cold(2 * OLD, 0, 2));
        assert!(cold(256 * OLD, 0, u32::MAX));
        assert!(!cold(0, u64::MAX, 0));
    }

    #[test]
    fn the_largest_old_ones_go_beside_the_card_a_few_at_a_time() {
        let mut sizes = vec![8, 16, 12, 1];
        assert_eq!(limit(&mut sizes, |mib| mib << 20), 29 << 20);
        assert_eq!(sizes, [16, 12, 1]);
        let mut huge = vec![1, 127];
        limit(&mut huge, |mib| mib << 20);
        assert_eq!(huge, [127]);
        let mut small = vec![1; 40];
        limit(&mut small, |mib| mib << 20);
        assert_eq!(small.len(), FEW);
    }
}
