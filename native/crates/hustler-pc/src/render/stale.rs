// VODKA Continued, 2026-12-28. Adapted from relaymlg, TrustNo1/Darner #1331 (GPL-3.0-or-later).
// https://git.gtahub.st/TrustNo1/Darner/pulls/1331 at 0eae68c02726ac6f8cb9e08b2bded7d70d6a4ce2
// Reference provided by @awwab12 in https://git.gtahub.st/ClemEsBot1/vodka-continued/issues/764
//! Cold render targets stay readable in system memory. Keep the old texture authoritative until
//! the copy has run, the engine has left it alone and no list can be using the descriptor heaps.

use std::sync::atomic::{AtomicBool, Ordering::Release};
use std::sync::mpsc::{SyncSender, sync_channel};
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};
use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};

use super::*;
use crate::render::recorder::{Recorder, Renderer};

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
    // Promotion failures belong to this allocation. A replacement starts fresh.
    retry_at: AtomicU64,
    failures: AtomicU8,
    // A frame number cannot distinguish two accesses in the same frame.
    accesses: AtomicU64,
}

impl Activity {
    pub(super) fn new(now: u64, beside: bool, back: u32) -> Self {
        Self {
            last: AtomicU64::new(now),
            beside,
            back,
            retry_at: AtomicU64::new(0),
            failures: AtomicU8::new(0),
            accesses: AtomicU64::new(0),
        }
    }

    fn stamp(&self) -> u64 {
        self.accesses.load(Relaxed)
    }
}

#[derive(Default)]
pub(super) struct Moves {
    schedule: Mutex<Schedule>,
    worker: OnceLock<Option<SyncSender<()>>>,
    promote: AtomicBool,
    queue: OnceLock<ID3D12CommandQueue>,
    out: AtomicU64,
    back: AtomicU64,
    skipped: AtomicU64,
}

// Planning and publication hold the same lock. Touches only need the atomic hint.
#[derive(Default)]
struct Schedule {
    pending: Option<Batch>,
    // Earliest deferred scan. This never gates a pressure poll or a fresh touch.
    wake: Option<u64>,
    prefer_out: bool,
}

impl Schedule {
    fn begin(&mut self, now: u64, pressure: bool, promote: &AtomicBool) -> bool {
        if self.pending.is_some() {
            return false;
        }
        if !pressure && self.wake.is_none_or(|at| now < at) && !promote.load(Acquire) {
            return false;
        }
        // Consume the hint before scanning so a concurrent touch schedules another pass.
        promote.swap(false, AcqRel);
        self.wake = None;
        true
    }

    fn wake_at(&mut self, at: u64) {
        self.wake = Some(self.wake.map_or(at, |earlier| earlier.min(at)));
    }

    fn failed(&mut self, idle: &Activity, now: u64) {
        if idle.beside {
            let failures = idle.failures.load(Relaxed);
            let at = now.saturating_add(LOOK << failures);
            idle.failures.store((failures + 1).min(3), Relaxed);
            idle.retry_at.store(at, Relaxed);
            self.wake_at(at);
            self.prefer_out = true;
        }
    }

    fn ready(&mut self, idle: &Activity, now: u64) -> bool {
        let at = idle.retry_at.load(Relaxed);
        if now < at {
            self.wake_at(at);
            return false;
        }
        true
    }

    fn select<T>(
        &mut self,
        now: u64,
        mut out: Vec<T>,
        mut back: Vec<T>,
        size: impl Fn(&T) -> u64,
        room: impl Fn() -> u64,
    ) -> Vec<T> {
        // Only pressure scans collect cold targets. Give them one batch after a failed
        // promotion, falling through to ready promotions if the host budget shrinks.
        if !out.is_empty() && (back.is_empty() || self.prefer_out) {
            self.prefer_out = false;
            limit_out(&mut out, &size, room);
            if !out.is_empty() {
                if !back.is_empty() {
                    self.wake_at(now + 1);
                }
                return out;
            }
        }
        let found = back.len();
        limit(&mut back, size, u64::MAX);
        if back.len() < found {
            self.wake_at(now + 1);
        }
        back
    }
}

struct Move {
    object: usize,
    old: Arc<Tex>,
    stamp: u64,
    new: Arc<Tex>,
}

struct Batch {
    moves: Vec<Move>,
}

impl Batch {
    // Called only inside Lists::still. Opening a recorder list here would re-enter the
    // submission lock. Use a private direct queue with no waits on the engine instead.
    fn copy(&self, device: &ID3D12Device10, state: &Moves) -> windows::core::Result<bool> {
        // SAFETY: textures are in COMMON between lists. No engine list can begin until
        // the fence completes, and the batch holds every source, destination and twin.
        unsafe {
            let kind = D3D12_COMMAND_LIST_TYPE_DIRECT;
            if state.queue.get().is_none() {
                let desc = D3D12_COMMAND_QUEUE_DESC { Type: kind, ..Default::default() };
                let _ = state.queue.set(device.CreateCommandQueue(&desc)?);
            }
            let queue = state.queue.get().unwrap();
            let allocator: ID3D12CommandAllocator = device.CreateCommandAllocator(kind)?;
            let list: ID3D12GraphicsCommandList = device.CreateCommandList(0, kind, &allocator, None)?;
            let fence: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE)?;
            let mut recorded = false;
            for m in &self.moves {
                if m.old.idle.stamp() != m.stamp {
                    continue;
                }
                recorded = true;
                list.CopyResource(&m.new.resource, &m.old.resource);
                for (to, from) in m.new.twins.iter().zip(&m.old.twins) {
                    if let (Some(to), Some(from)) = (to, from) {
                        list.CopyResource(to, from);
                    }
                }
            }
            list.Close()?;
            if !recorded {
                return Ok(false);
            }
            let commands = [Some(list.cast()?)];
            let event = CreateEventW(None, false, false, None)?;
            queue.ExecuteCommandLists(&commands);
            // Fence errors after submission cannot release the sources back to the engine.
            // A real event keeps the wait bounded even when the queue never signals.
            let start = Instant::now();
            let mut signalled = false;
            while fence.GetCompletedValue() == 0 && device.GetDeviceRemovedReason().is_ok() {
                if start.elapsed() >= std::time::Duration::from_secs(5) {
                    if fence.GetCompletedValue() == 0 {
                        // Without completion or device loss, dropping this batch would let
                        // the engine overwrite a source still in use by the private queue.
                        tracing::error!("idle target copy did not settle, marking the device lost");
                        device.RemoveDevice();
                    }
                    break;
                }
                if !signalled && queue.Signal(&fence, 1).is_ok() {
                    signalled = true;
                    if fence.SetEventOnCompletion(1, event).is_ok() {
                        let _ = WaitForSingleObject(event, 5000);
                        continue;
                    }
                }
                // Retry a failed signal, or poll if the event could not be registered.
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
            let _ = CloseHandle(event);
            Ok(fence.GetCompletedValue() == 1 && device.GetDeviceRemovedReason().is_ok())
        }
    }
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

fn pressure_at(now: u64, usage: impl FnOnce() -> Option<[u64; 2]>) -> bool {
    now.is_multiple_of(LOOK) && usage().is_some_and(full)
}

fn full([used, room]: [u64; 2]) -> bool {
    room != 0 && room.saturating_sub(used) < LEFT
}

fn ordinary_has() -> u64 {
    let mut memory = MEMORYSTATUSEX {
        dwLength: size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    // SAFETY: a Windows memory status structure with its size set.
    if unsafe { GlobalMemoryStatusEx(&mut memory) } == 0 {
        return 0;
    }
    let Some([shared, budget]) = card::shared_usage() else {
        return 0;
    };
    available(memory.ullAvailPhys, memory.ullAvailPageFile, budget.saturating_sub(shared))
}

fn available(physical: u64, commit: u64, shared: u64) -> u64 {
    physical.min(commit).saturating_sub(RESERVE).min(shared)
}

fn eligible(shape: &Shape, in_place: bool) -> bool {
    shape.drawn() && !in_place && shape.samples == 1
}

fn cold(now: u64, last: u64, back: u32) -> bool {
    now.saturating_sub(last) >= OLD << back.min(8)
}

/// One target may exceed the per-batch cap, but never the available memory.
fn limit<T>(items: &mut Vec<T>, size: impl Fn(&T) -> u64, free: u64) -> u64 {
    items.sort_by_key(|t| std::cmp::Reverse(size(t)));
    let (mut bytes, mut count) = (0u64, 0);
    items.retain(|t| {
        let Some(next) = bytes.checked_add(size(t)) else { return false };
        if count == FEW || next > free || count != 0 && next > AT_A_TIME {
            return false;
        }
        count += 1;
        bytes = next;
        true
    });
    bytes
}

fn limit_out<T>(items: &mut Vec<T>, size: impl Fn(&T) -> u64, room: impl Fn() -> u64) {
    if items.is_empty() {
        return;
    }
    // Pack against one snapshot, then recheck the total in case host memory got tighter.
    let bytes = limit(items, size, room());
    if !items.is_empty() && bytes > room() {
        items.clear();
    }
}

impl Textures {
    /// Both ends of a copy, item readbacks and shader barriers use get. Target binds and
    /// clears use of. Mark these under the object lock so publication cannot miss a lookup.
    #[inline]
    pub(super) fn touch(&self, tex: &Arc<Tex>) -> Arc<Tex> {
        if let Some(state) = &self.idle {
            tex.idle.accesses.fetch_add(1, Relaxed);
            if tex.idle.beside {
                if self.frame.load(Relaxed) >= tex.idle.retry_at.load(Relaxed) {
                    state.promote.store(true, Release);
                }
            } else {
                tex.idle.last.fetch_max(self.frame.load(Relaxed), Relaxed);
            }
        }
        tex.clone()
    }

    fn candidates(
        &self,
        schedule: &mut Schedule,
        now: u64,
        pressure: bool,
        room: impl Fn() -> u64,
    ) -> Vec<(usize, Arc<Tex>, u64)> {
        let (mut out, mut back) = (Vec::new(), Vec::new());
        {
            let all = self.by_object.read().unwrap_or_else(|e| e.into_inner());
            for (&object, t) in all.iter() {
                let stamp = t.idle.stamp();
                if t.idle.beside {
                    if stamp != 0 && schedule.ready(&t.idle, now) {
                        back.push((object, t.clone(), stamp));
                    }
                } else if pressure && eligible(&t.title, t.in_place.is_some()) && cold(now, t.idle.last.load(Relaxed), t.idle.back) {
                    out.push((object, t.clone(), stamp));
                }
            }
        }
        schedule.select(now, out, back, |(_, t, _)| t.bytes, room)
    }

    /// # Safety
    /// The thread recording the engine's frame-end context, as for Recorder::barriers.
    pub(in crate::render) unsafe fn move_idle(&self, recorder: &mut Recorder) {
        let Some(state) = &self.idle else { return };
        let now = self.frame.load(Relaxed);
        if now < OLD {
            return;
        }
        let pressure = pressure_at(now, card::memory_used);
        let Ok(mut schedule) = state.schedule.try_lock() else { return };
        let plan = schedule.begin(now, pressure, &state.promote);
        if !plan && schedule.pending.is_none() {
            return;
        }
        let Some(send) = state.worker.get_or_init(|| worker(recorder)) else {
            return;
        };
        if plan {
            // SAFETY: the caller owns this context.
            unsafe { self.plan_moves(recorder, state, &mut schedule, now, pressure, ordinary_has) };
        }
        if schedule.pending.is_some() {
            drop(schedule);
            let _ = send.try_send(());
        }
    }

    unsafe fn plan_moves(
        &self,
        recorder: &mut Recorder,
        state: &Moves,
        schedule: &mut Schedule,
        now: u64,
        pressure: bool,
        room: impl Fn() -> u64,
    ) {
        let these = self.candidates(schedule, now, pressure, room);
        if these.is_empty() {
            return;
        }
        // SAFETY: drain this context's outstanding barriers before checking the sources again.
        unsafe { recorder.barriers() };
        let mut batch = Batch { moves: Vec::new() };
        for (object, old, stamp) in these {
            if old.idle.stamp() != stamp {
                schedule.failed(&old.idle, now);
                continue;
            }
            let beside = !old.idle.beside;
            let Ok(mut new) = self.make_there(old.title, beside) else {
                schedule.failed(&old.idle, now);
                state.skipped.fetch_add(1, Relaxed);
                continue;
            };
            // A failed set of casts can fall back to a different format. Reusing its views would be unsafe.
            if new.format != old.format
                || new.casts != old.casts
                || new.twins.each_ref().map(Option::is_some) != old.twins.each_ref().map(Option::is_some)
            {
                schedule.failed(&old.idle, now);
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
        if !batch.moves.is_empty() {
            schedule.pending = Some(batch);
        }
    }

    pub(in crate::render) fn publish_idle(&self, r: &Renderer) {
        self.publish_with(r, || {});
    }

    fn publish_with(&self, r: &Renderer, mut after_copy: impl FnMut()) {
        let Some(state) = &self.idle else { return };
        let Ok(mut schedule) = state.schedule.try_lock() else { return };
        // If the engine stays busy, the next frame can ask us to try this same batch again.
        if schedule.pending.is_none() {
            return;
        }
        let _ = r.lists.still(&mut || {
            let Some(batch) = schedule.pending.take() else { return };
            let ran = batch.copy(&self.cards.device, state).unwrap_or(false);
            if ran {
                after_copy();
            }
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
                        state.out.fetch_add(1, Relaxed);
                    } else {
                        state.back.fetch_add(1, Relaxed);
                    }
                    moved.insert(m.old.id, m.new);
                    self.retire(m.old);
                } else {
                    state.skipped.fetch_add(1, Relaxed);
                    schedule.failed(&m.old.idle, self.frame.load(Relaxed));
                    // Never published, and the private list has finished with it.
                    self.counts.given_up.fetch_add(m.new.bytes, Relaxed);
                    drop(m.new);
                }
            }
            if !moved.is_empty() {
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

    pub(in crate::render) fn test_after_copy(&self, r: &Renderer, after_copy: impl FnMut()) {
        self.publish_with(r, after_copy);
    }

    /// # Safety
    /// The test owns the recorder's context.
    pub(in crate::render) unsafe fn test_idle(&self, recorder: &mut Recorder, now: u64, pressure: bool, room: bool) {
        self.frame.store(now, Relaxed);
        let state = self.idle.as_ref().unwrap();
        let mut schedule = state.schedule.lock().unwrap();
        if schedule.begin(now, pressure, &state.promote) {
            // SAFETY: the test owns the recorder's context.
            unsafe { self.plan_moves(recorder, state, &mut schedule, now, pressure, || if room { u64::MAX } else { 0 }) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failed_large_promotion_does_not_starve_pressure_polls_or_smaller_transfers() {
        for (start, shrink) in [(3600, false), (3601, false), (3600, true), (3601, true)] {
            let mut schedule = Schedule::default();
            let hint = AtomicBool::new(true);
            let large = Activity::new(0, true, 0);
            let small = Activity::new(0, true, 0);
            let (mut polls, mut attempts) = (Vec::new(), Vec::new());
            let (mut returned, mut evicted) = (None, None);
            for now in start..start + 300 {
                let pressure = pressure_at(now, || {
                    polls.push(now);
                    Some([LEFT, LEFT])
                });
                if !schedule.begin(now, pressure, &hint) {
                    continue;
                }
                let mut back = Vec::new();
                if schedule.ready(&large, now) {
                    back.push(64);
                }
                if returned.is_none() && schedule.ready(&small, now) {
                    back.push(8);
                }
                let out = if pressure && evicted.is_none() { vec![16, 16] } else { vec![] };
                let room = std::cell::Cell::new(48u64);
                let batch = schedule.select(now, out, back, |mib| mib << 20, || {
                    if shrink && now == 3630 {
                        room.replace(31) << 20
                    } else {
                        48 << 20
                    }
                });
                match batch.as_slice() {
                    [64] => {
                        attempts.push(now);
                        schedule.failed(&large, now);
                    }
                    [8] => returned = Some(now),
                    [16, 16] => evicted = Some(now),
                    [] => {}
                    _ => panic!("unexpected batch at {now}: {batch:?}"),
                }
            }
            assert_eq!(polls, (start..start + 300).filter(|n| n % 30 == 0).collect::<Vec<_>>());
            assert_eq!(returned, Some(start + 1));
            assert_eq!(evicted, Some(if shrink { 3660 } else { 3630 }));
            // A successful eviction on the first retry frame delays it by one frame.
            let retry = if shrink && start == 3600 { 3630 } else { 3631 };
            assert_eq!(attempts, [start, retry, retry + 60, retry + 180]);
            assert_eq!(schedule.wake, Some(retry + 420));
        }
    }

    #[test]
    fn a_deferred_promotion_wakes_without_pressure_or_another_touch() {
        let mut schedule = Schedule::default();
        let hint = AtomicBool::new(false);
        let idle = Activity::new(0, true, 0);
        let mut now = OLD;
        for delay in [30, 60, 120, 240, 240] {
            schedule.failed(&idle, now);
            if delay == 60 {
                // An unrelated scan must preserve this target's wake-up.
                hint.store(true, Release);
                assert!(schedule.begin(now + 1, false, &hint));
                assert!(!schedule.ready(&idle, now + 1));
                assert!(schedule.ready(&Activity::new(now + 1, true, 0), now + 1));
            }
            now += delay;
            assert!(!schedule.begin(now - 1, false, &hint));
            assert!(schedule.begin(now, false, &hint));
            assert!(schedule.ready(&idle, now));
            let batch = schedule.select(now, vec![], vec![64u64], |mib| mib << 20, || 0);
            assert_eq!(batch, [64]);
        }
        // Successful publication installs a fresh allocation and leaves no scheduled work.
        assert!(!schedule.begin(now + 1, false, &hint));
        let replacement = Activity::new(now, true, 0);
        schedule.failed(&replacement, now);
        assert_eq!(schedule.wake, Some(now + 30));
    }

    #[test]
    fn one_failed_promotion_yields_at_most_one_batch_and_rechecks_host_room() {
        let mut schedule = Schedule::default();
        let large = Activity::new(0, true, 0);
        schedule.failed(&large, OLD);
        let size = |mib: &u64| mib << 20;
        let room = || 48 << 20;
        let batch = schedule.select(3630, vec![16, 16], vec![8], size, room);
        assert_eq!(batch, [16, 16]);
        assert_eq!(schedule.select(3660, vec![16, 16], vec![8], size, room), [8]);

        schedule.failed(&large, 3660);
        let free = std::cell::Cell::new(48u64);
        let batch = schedule.select(3690, vec![16, 16], vec![8], size, || free.replace(31) << 20);
        assert_eq!(batch, [8]);
        assert_eq!(free.get(), 31);
    }

    #[test]
    fn pressure_respects_the_effective_budget_and_host_reserves() {
        assert!(!full([1, 0]));
        assert!(!full([LEFT, 2 * LEFT]));
        assert!(full([LEFT + 1, 2 * LEFT]));
        assert!(full([u64::MAX, LEFT]));
        assert_eq!(available(RESERVE + 1, RESERVE + 1, 1), 1);
        assert_eq!(available(RESERVE, RESERVE + 1, 1), 0);
        assert_eq!(available(RESERVE + 1, RESERVE, 1), 0);
        assert_eq!(available(RESERVE + 1, RESERVE + 1, 0), 0);
    }

    #[test]
    fn oversized_cold_targets_do_not_block_smaller_moves() {
        let mut sizes = vec![127, 16, 8];
        limit_out(&mut sizes, |mib| mib << 20, || 23 << 20);
        assert_eq!(sizes, [16]);
        let mut sizes = vec![8, 127, 16, 25, 7];
        limit_out(&mut sizes, |mib| mib << 20, || 23 << 20);
        assert_eq!(sizes, [16, 7]);
        let mut sizes = vec![127, 8];
        limit_out(&mut sizes, |mib| mib << 20, || 127 << 20);
        assert_eq!(sizes, [127]);
    }

    #[test]
    fn the_whole_batch_must_still_fit_before_allocation() {
        let mut sizes = vec![16, 8];
        let free = std::cell::Cell::new(24u64);
        limit_out(&mut sizes, |mib| mib << 20, || free.replace(23) << 20);
        assert!(sizes.is_empty());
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
        assert_eq!(limit(&mut sizes, |mib| mib << 20, u64::MAX), 29 << 20);
        assert_eq!(sizes, [16, 12, 1]);
        let mut huge = vec![1, 127];
        limit(&mut huge, |mib| mib << 20, u64::MAX);
        assert_eq!(huge, [127]);
        let mut small = vec![1; 40];
        limit(&mut small, |mib| mib << 20, u64::MAX);
        assert_eq!(small.len(), FEW);
    }
}
