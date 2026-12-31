//! What the processor writes for the card where it cannot write the card's memory in place: without Resizable BAR ([`super::space::in_place`]).
//!
//! Then a heap of the title's space lies on the card alone, and has a twin of the same size in ordinary memory. The processor writes there, and says
//! which bytes ([`Twins::written`]). Before the next lists go to any queue, those bytes are copied to the card by a queue that does nothing else, and
//! the lists' queue waits for it on the card ([`Twins::before`]): so every list finds what was written before it was sent, as it does in place.
//!
//! The twin is not a ring: a second write to the same bytes may overtake the copy of the first. That is right for the reason writing in place is: the
//! engine never writes what a list in flight still reads.
use std::collections::{BTreeMap, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering::Acquire, Ordering::Relaxed, Ordering::Release};
use std::sync::{Mutex, MutexGuard};

use windows::Win32::Graphics::Direct3D12::*;
use windows::core::Interface;

use crate::d3d::err;

struct Twin {
    /// The heap on the card as one buffer, and the ordinary memory.
    card: ID3D12Resource,
    own: ID3D12Resource,
    /// Where in the ordinary memory the twin begins.
    skip: usize,
    len: usize,
}

/// A list of copies on its way, with what it reads and writes.
struct Sent<C, R> {
    value: u64,
    commands: C,
    of: Vec<R>,
}

struct Batches<C, R> {
    sent: VecDeque<Sent<C, R>>,
    /// The completed prefix keeps its commands for reuse, but no longer owns any buffers.
    ready: usize,
    /// If Signal fails after execution, no fence value can retire this batch.
    unsignaled: Option<Sent<C, R>>,
}

fn completed(value: u64) -> Result<u64, String> {
    // Device removal is not evidence that any copy completed.
    if value == u64::MAX {
        return Err("device removed while copying mirrored uploads".into());
    }
    Ok(value)
}

impl<C, R> Batches<C, R> {
    fn check_signal(&self) -> Result<(), String> {
        if self.unsignaled.is_some() {
            return Err("a previous mirrored upload could not signal its fence".into());
        }
        Ok(())
    }

    fn submit(
        &mut self,
        batch: Sent<C, R>,
        execute: impl FnOnce(),
        mut signal: impl FnMut() -> Result<(), String>,
        removed: impl FnOnce() -> bool,
    ) -> Result<(), String> {
        self.check_signal()?;
        self.unsignaled = Some(batch);
        execute();
        if let Err(error) = signal() {
            if removed() {
                return Err(error);
            }
            // One more signal on the same queue still covers the copies. Never execute them twice.
            signal()?;
        }
        self.sent.push_back(self.unsignaled.take().unwrap());
        Ok(())
    }

    fn shutdown(&mut self, removed: impl FnOnce() -> bool) {
        // The device can outlive Twins. Without a signal or proof of device loss, keep this one batch for the process lifetime.
        if self.unsignaled.is_some() && !removed() {
            std::mem::forget(self.unsignaled.take());
        }
    }

    fn visit(&mut self, done: u64, fresh: bool, short: bool) -> Result<Option<C>, String> {
        self.check_signal()?;
        let done = completed(done)?;
        while let Some(batch) = self.sent.get_mut(self.ready) {
            if batch.value > done {
                break;
            }
            batch.of.clear();
            self.ready += 1;
        }
        // Keep one spare pair under pressure, plus the one this visit will use.
        let keep = 1 + usize::from(fresh);
        if short && self.ready > keep {
            self.sent.drain(..self.ready - keep);
            self.ready = keep;
        }
        if fresh && self.ready != 0 {
            self.ready -= 1;
            return Ok(self.sent.pop_front().map(|batch| batch.commands));
        }
        Ok(None)
    }
}

#[derive(Default)]
struct Writes {
    ranges: Vec<(usize, usize)>,
    stopped: bool,
}

impl Writes {
    fn record(&mut self, cpu: usize, len: usize) {
        if self.stopped {
            return;
        }
        match self.ranges.last_mut() {
            Some(last) if last.1 == cpu => last.1 += len,
            _ => self.ranges.push((cpu, cpu + len)),
        }
    }

    fn stop(&mut self) {
        // Under the writers' lock, discard even the writes that raced the failed signal.
        self.stopped = true;
        self.ranges = Vec::new();
    }
}

pub(super) struct Twins {
    device: ID3D12Device,
    queue: ID3D12CommandQueue,
    fence: ID3D12Fence,
    /// By where the processor finds the ordinary memory.
    all: Mutex<BTreeMap<usize, Twin>>,
    /// Bytes written since the last lists: the first one's place and the one behind the last.
    fresh: Mutex<Writes>,
    /// (One batch after the other, and the fence's values go up.)
    batches: Mutex<Batches<(ID3D12CommandAllocator, ID3D12GraphicsCommandList), ID3D12Resource>>,
    told: AtomicU64,
    copies: AtomicU64,
    bytes: AtomicU64,
    waits: AtomicU64,
}

// SAFETY: D3D12 queues, fences and resources are free-threaded; allocators and lists are used under a lock.
unsafe impl Send for Twins {}
// SAFETY: as above.
unsafe impl Sync for Twins {}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Stretches that touch or overlap become one. (No byte in between is copied: the card may have written it.)
fn joined(mut all: Vec<(usize, usize)>) -> Vec<(usize, usize)> {
    all.sort_unstable();
    let mut whole: Vec<(usize, usize)> = Vec::with_capacity(all.len());
    for (from, to) in all {
        match whole.last_mut() {
            Some(last) if from <= last.1 => last.1 = last.1.max(to),
            _ => whole.push((from, to)),
        }
    }
    whole
}

/// A pending write may span adjacent heaps. Keep the bytes on either side of the retired heap.
fn discard(fresh: &mut Vec<(usize, usize)>, cpu: usize, end: usize) {
    for i in (0..fresh.len()).rev() {
        let (from, to) = fresh[i];
        if to <= cpu || end <= from {
            continue;
        }
        fresh.swap_remove(i);
        if from < cpu {
            fresh.push((from, cpu));
        }
        if end < to {
            fresh.push((end, to));
        }
    }
}

impl Twins {
    pub(super) fn new(device: &ID3D12Device) -> Result<Twins, String> {
        // SAFETY: plain creations.
        let (queue, fence) = unsafe {
            let desc = D3D12_COMMAND_QUEUE_DESC { Type: D3D12_COMMAND_LIST_TYPE_COPY, ..Default::default() };
            let queue: ID3D12CommandQueue = device.CreateCommandQueue(&desc).map_err(err("the queue for what is written"))?;
            (queue, device.CreateFence(0, D3D12_FENCE_FLAG_NONE).map_err(err("its fence"))?)
        };
        let none = || AtomicU64::new(0);
        Ok(Twins {
            device: device.clone(),
            queue,
            fence,
            all: Mutex::default(),
            fresh: Mutex::default(),
            batches: Mutex::new(Batches { sent: VecDeque::new(), ready: 0, unsignaled: None }),
            told: none(),
            copies: none(),
            bytes: none(),
            waits: none(),
        })
    }

    /// `cpu` is where the processor finds the byte `skip` of `own`, for as long as the twin is known here.
    pub(super) fn add(&self, cpu: usize, card: ID3D12Resource, own: ID3D12Resource, skip: usize, len: usize) {
        self.replace(cpu, Some(Twin { card, own, skip, len }));
    }

    /// The heap goes. (What is still copied for it keeps its memory until that is done.)
    pub(super) fn gone(&self, cpu: usize) {
        self.replace(cpu, None);
    }

    fn replace(&self, cpu: usize, twin: Option<Twin>) {
        let mut all = lock(&self.all);
        let old = match twin {
            Some(twin) => all.insert(cpu, twin),
            None => all.remove(&cpu),
        };
        let Some(old) = old else { return };
        // Address reuse must not transfer the old heap's unsent writes to the new one.
        discard(&mut lock(&self.fresh).ranges, cpu, cpu + old.len);
    }

    /// The processor wrote some bytes of a twin, all in one.
    pub(super) fn written(&self, cpu: usize, len: usize) {
        if len == 0 {
            return;
        }
        lock(&self.fresh).record(cpu, len);
    }

    /// Sends the copies of all that was written so far and returns the observed fence value.
    fn tell(&self) -> Result<u64, String> {
        let mut batches = lock(&self.batches);
        let fresh = !lock(&self.fresh).ranges.is_empty();
        let done = self.done();
        let old = batches.visit(done, fresh, super::card::short())?;
        if !fresh {
            return Ok(done);
        }
        // SAFETY: plain creations; an old list and its allocator are begun anew only when the card is through with them.
        let (allocator, list) = unsafe {
            match old {
                Some((allocator, list)) => {
                    allocator.Reset().map_err(err("the copies' memory"))?;
                    list.Reset(&allocator, None).map_err(err("the copies' list"))?;
                    (allocator, list)
                }
                None => {
                    let a: ID3D12CommandAllocator =
                        self.device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_COPY).map_err(err("memory for copies"))?;
                    let l: ID3D12GraphicsCommandList =
                        self.device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_COPY, &a, None).map_err(err("a list for copies"))?;
                    (a, l)
                }
            }
        };
        let (mut of, mut bytes, mut copies) = (Vec::<ID3D12Resource>::new(), 0, 0);
        {
            // Take the writes and find their buffers under the same lock as replacement.
            let all = lock(&self.all);
            let fresh = std::mem::take(&mut lock(&self.fresh).ranges);
            for (mut from, to) in joined(fresh) {
                // (Two twins may lie side by side for the processor.)
                while from < to {
                    let Some((&base, twin)) = all.range(..=from).next_back().filter(|(base, t)| from < *base + t.len) else {
                        // (Its heap is gone, and with it whoever would read this. Another may begin behind it.)
                        let Some((&next, _)) = all.range(from..to).next() else { break };
                        from = next;
                        continue;
                    };
                    let (at, n) = (from - base, to.min(base + twin.len) - from);
                    // SAFETY: inside both buffers, which `of` keeps until the card is through.
                    unsafe { list.CopyBufferRegion(&twin.card, at as u64, &twin.own, (twin.skip + at) as u64, n as u64) };
                    // Adjacent destinations can share one upload buffer.
                    if !matches!(of.as_slice(), [.., card, own]
                        if card.as_raw() == twin.card.as_raw() && own.as_raw() == twin.own.as_raw())
                    {
                        of.extend([twin.card.clone(), twin.own.clone()]);
                    }
                    (bytes, copies, from) = (bytes + n as u64, copies + 1, from + n);
                }
            }
        }
        let value = self.told.load(Relaxed) + 1;
        // SAFETY: we have finished recording the copies.
        unsafe { list.Close() }.map_err(err("the copies' list"))?;
        let lists = [Some(list.cast().map_err(err("the copies' list"))?)];
        batches.submit(
            Sent { value, commands: (allocator, list), of },
            // SAFETY: a closed list of ours on our queue. The batch already owns everything it uses.
            || unsafe { self.queue.ExecuteCommandLists(&lists) },
            // SAFETY: the same queue, fence and value on both attempts, serialized by the batches lock.
            || unsafe { self.queue.Signal(&self.fence, value) }.map_err(err("the copies' signal")),
            || self.removed(),
        ).inspect_err(|_| lock(&self.fresh).stop())?;
        self.told.store(value, Release);
        self.copies.fetch_add(copies, Relaxed);
        self.bytes.fetch_add(bytes, Relaxed);
        drop(batches);
        completed(self.done())
    }

    fn done(&self) -> u64 {
        // SAFETY: a plain query.
        unsafe { self.fence.GetCompletedValue() }
    }

    fn removed(&self) -> bool {
        // SAFETY: querying the device that owns the copy queue.
        unsafe { self.device.GetDeviceRemovedReason() }.is_err()
    }

    /// Lists sent to `queue` from now on find everything that was written before.
    pub(super) fn before(&self, queue: &ID3D12CommandQueue) -> Result<(), String> {
        let done = self.tell()?;
        let n = self.told.load(Acquire);
        if done >= n {
            return Ok(());
        }
        self.waits.fetch_add(1, Relaxed);
        // SAFETY: a queue of the same device; the signal for the value is on ours already.
        unsafe { queue.Wait(&self.fence, n) }.map_err(err("a wait for what was written"))
    }

    /// Waits until the card is through with every copy.
    pub(super) fn settle(&self) {
        let n = self.told.load(Acquire);
        if self.done() < n {
            // SAFETY: our fence; without an event the call returns when it has come so far.
            let _ = unsafe { self.fence.SetEventOnCompletion(n, Default::default()) };
        }
    }

    pub(super) fn line(&self) -> String {
        let n = |v: &AtomicU64| v.load(Relaxed);
        format!(
            "; no Resizable BAR: {} MiB in {} copies behind {} signals, {} waits for them, {} twins",
            n(&self.bytes) >> 20,
            n(&self.copies),
            n(&self.told),
            n(&self.waits),
            lock(&self.all).len()
        )
    }
}

impl Drop for Twins {
    fn drop(&mut self) {
        // Only successfully signaled values are ever published to settle.
        lock(&self.batches).shutdown(|| self.removed());
        self.settle();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::testgpu::{Gpu, committed};
    use std::rc::Rc;
    use windows::Win32::Graphics::Dxgi::{
        CreateDXGIFactory2, DXGI_ADAPTER_FLAG_SOFTWARE, DXGI_CREATE_FACTORY_FLAGS, IDXGIAdapter1, IDXGIFactory4,
    };

    #[test]
    fn only_what_was_written_is_copied_and_neighbours_go_together() {
        assert_eq!(joined(vec![(40, 50), (10, 20), (20, 30), (12, 15), (31, 35), (45, 60)]), [(10, 30), (31, 35), (40, 60)]);
        assert!(joined(Vec::new()).is_empty());
    }

    #[test]
    fn idle_visits_keep_both_destinations_and_the_shared_upload_until_completion() {
        let (left, right, upload) = (Rc::new(()), Rc::new(()), Rc::new(()));
        let owners = [&left, &right, &upload].map(Rc::downgrade);
        let batch = Sent { value: 7, commands: 1, of: vec![left, upload.clone(), right, upload] };
        let mut batches = Batches { sent: VecDeque::from([batch]), ready: 0, unsignaled: None };
        for done in [0, 6, 6] {
            assert_eq!(batches.visit(done, false, false).unwrap(), None);
            assert_eq!(owners.each_ref().map(|owner| owner.strong_count()), [1, 1, 2]);
        }
        for done in [7, 7, 8] {
            assert_eq!(batches.visit(done, false, false).unwrap(), None);
            assert_eq!(owners.each_ref().map(|owner| owner.strong_count()), [0, 0, 0]);
        }
        assert_eq!(batches.visit(8, true, false).unwrap(), Some(1));
        assert_eq!(batches.visit(8, true, false).unwrap(), None);
    }

    #[test]
    fn intervening_batch_keeps_its_own_references_after_prefix_retirement() {
        let shared = Rc::new(());
        let first = Sent { value: 1, commands: 10, of: vec![shared.clone()] };
        let mut batches = Batches { sent: VecDeque::from([first]), ready: 0, unsignaled: None };
        assert_eq!(batches.visit(0, true, false).unwrap(), None);
        batches.sent.push_back(Sent { value: 2, commands: 20, of: vec![shared.clone()] });
        assert_eq!(batches.visit(1, false, false).unwrap(), None);
        assert_eq!(Rc::strong_count(&shared), 2);
        assert_eq!(batches.visit(1, true, false).unwrap(), Some(10));
        batches.sent.push_back(Sent { value: 3, commands: 10, of: vec![shared.clone()] });
        assert_eq!(batches.visit(1, true, false).unwrap(), None);
        assert_eq!(Rc::strong_count(&shared), 3);
        assert_eq!(batches.visit(3, false, false).unwrap(), None);
        assert_eq!(Rc::strong_count(&shared), 1);
        assert_eq!(batches.visit(3, true, false).unwrap(), Some(20));
        assert_eq!(batches.visit(3, true, false).unwrap(), Some(10));
    }

    #[test]
    fn stopping_writes_discards_racing_ranges_and_rejects_later_writes() {
        let fresh = Mutex::new(Writes::default());
        lock(&fresh).record(0, 4);
        lock(&fresh).record(4, 4);
        assert_eq!(lock(&fresh).ranges, [(0, 8)]);
        lock(&fresh).stop();
        for i in 0..4096 {
            lock(&fresh).record(i * 8, 4);
        }
        assert_eq!(lock(&fresh).ranges.capacity(), 0);
    }

    #[test]
    fn transient_signal_failure_retries_only_the_signal_then_waits_for_completion() {
        let mut batches = Batches { sent: VecDeque::new(), ready: 0, unsignaled: None };
        let batch = Sent { value: 7, commands: 10, of: vec![42] };
        let mut executions = 0;
        let mut results = [Err("signal failed".into()), Ok(())].into_iter();
        batches.submit(batch, || executions += 1, || results.next().unwrap(), || false).unwrap();
        assert_eq!(executions, 1);
        assert_eq!(results.len(), 0);
        assert_eq!(batches.visit(6, true, false).unwrap(), None);
        assert_eq!(batches.sent[0].of, [42]);
        assert_eq!(batches.visit(7, true, false).unwrap(), Some(10));
    }

    #[test]
    fn failed_signal_pins_commands_and_buffers_and_blocks_another_submission() {
        let [allocator, list, card, upload] = std::array::from_fn(|_| Rc::new(()));
        let owners = [&allocator, &list, &card, &upload].map(Rc::downgrade);
        let batch = Sent { value: 2, commands: (allocator, list), of: vec![card, upload] };
        let spare = || Sent { value: 1, commands: (Rc::new(()), Rc::new(())), of: vec![] };
        let mut batches = Batches { sent: VecDeque::from([spare()]), ready: 1, unsignaled: None };
        let mut signals = 0;
        let failed = || {
            signals += 1;
            Err("signal failed".into())
        };
        assert_eq!(batches.submit(batch, || {}, failed, || false).unwrap_err(), "signal failed");
        assert_eq!(signals, 2);
        for done in [1, 2, u64::MAX] {
            for fresh in [false, true] {
                assert!(batches.visit(done, fresh, true).is_err());
            }
        }
        assert!(batches.submit(spare(), || panic!("submitted after a failed signal"), || Ok(()), || false).is_err());
        assert_eq!(batches.sent.len(), 1);
        assert_eq!(batches.ready, 1);
        assert_eq!(owners.each_ref().map(|owner| owner.strong_count()), [1; 4]);
        batches.shutdown(|| true);
        drop(batches);
        assert_eq!(owners.each_ref().map(|owner| owner.strong_count()), [0; 4]);
    }

    #[test]
    fn dropping_an_unsignaled_batch_requires_device_loss() {
        struct Command<'a>(&'a std::cell::Cell<bool>);
        impl Drop for Command<'_> {
            fn drop(&mut self) {
                self.0.set(true);
            }
        }
        for removed in [false, true] {
            let dropped = std::cell::Cell::new(false);
            let mut batches = Batches { sent: VecDeque::new(), ready: 0, unsignaled: None };
            let batch = Sent { value: 1, commands: Command(&dropped), of: Vec::<()>::new() };
            let mut signals = 0;
            let failed = || {
                signals += 1;
                Err("signal failed".into())
            };
            assert!(batches.submit(batch, || {}, failed, || removed).is_err());
            assert_eq!(signals, if removed { 1 } else { 2 });
            batches.shutdown(|| removed);
            drop(batches);
            assert_eq!(dropped.get(), removed);
        }
    }

    #[test]
    fn pressure_trims_only_completed_spares_even_when_idle() {
        for fresh in [false, true] {
            let mut batches = Batches { sent: VecDeque::new(), ready: 0, unsignaled: None };
            for value in 1..=5 {
                batches.submit(Sent { value, commands: value, of: vec![value] }, || {}, || Ok(()), || false).unwrap();
            }
            assert_eq!(batches.visit(4, false, false).unwrap(), None);
            assert_eq!(batches.ready, 4);
            assert_eq!(batches.visit(4, fresh, true).unwrap(), fresh.then_some(3));
            assert_eq!(batches.ready, 1);
            assert_eq!(batches.sent.len(), 2);
            assert_eq!(batches.sent[1].of, [5]);
            assert_eq!(batches.visit(4, true, true).unwrap(), Some(4));
            assert_eq!(batches.visit(4, true, true).unwrap(), None);
            assert_eq!(batches.visit(5, true, true).unwrap(), Some(5));
        }
    }

    #[test]
    fn device_removal_neither_retires_buffers_nor_reuses_commands() {
        let batch = Sent { value: 1, commands: 10, of: vec![42] };
        let mut batches = Batches { sent: VecDeque::from([batch]), ready: 0, unsignaled: None };
        for fresh in [false, true] {
            assert!(batches.visit(u64::MAX, fresh, false).is_err());
            assert_eq!(batches.sent[0].of, [42]);
            assert_eq!(batches.ready, 0);
        }
    }

    #[test]
    fn pending_writes_exclude_only_the_retired_bytes() {
        for left in 0..8 {
            for right in left + 1..=8 {
                let mut pending = vec![(0, 3), (2, 5), (6, 8), (1, 2)];
                discard(&mut pending, left, right);
                let bytes: Vec<_> = joined(pending).into_iter().flat_map(|(a, b)| a..b).collect();
                let expected: Vec<_> = (0..8).filter(|&i| i != 5 && !(left..right).contains(&i)).collect();
                assert_eq!(bytes, expected, "retiring {left}..{right}");
            }
        }
    }

    fn hardware() -> Gpu {
        let gpu = Gpu::get().expect("a D3D12 device");
        // SAFETY: query the adapter that owns this device.
        unsafe {
            let factory: IDXGIFactory4 = CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0)).expect("DXGI");
            let adapter: IDXGIAdapter1 = factory.EnumAdapterByLuid(gpu.device.GetAdapterLuid()).expect("the adapter");
            let desc = adapter.GetDesc1().expect("the adapter description");
            assert_eq!(desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32, 0, "a hardware adapter is required");
        }
        gpu
    }

    #[test]
    #[ignore = "requires D3D12 hardware"]
    fn retiring_a_twin_preserves_pending_writes_on_both_sides() {
        let _card_test = crate::d3d::tests::one_at_a_time();
        let gpu = hardware();
        let twins = Twins::new(&gpu.device).unwrap();
        let own = committed(&gpu.device, D3D12_HEAP_TYPE_UPLOAD, 48, D3D12_RESOURCE_FLAG_NONE);
        let mut p = std::ptr::null_mut();
        // SAFETY: the upload buffer stays mapped for the lifetime of the twins.
        unsafe { own.Map(0, None, Some(&mut p)).unwrap() };
        let at = p as usize;
        for offset in [0, 16, 32] {
            let card = committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, 16, D3D12_RESOURCE_FLAG_NONE);
            twins.add(at + offset, card, own.clone(), offset, 16);
        }
        // One continuous pending range and several overlapping writes to the middle heap.
        for (offset, len) in [(8, 8), (16, 16), (32, 8), (12, 4), (16, 4), (24, 8), (32, 4), (20, 4)] {
            twins.written(at + offset, len);
        }
        twins.gone(at + 16);
        assert_eq!(joined(lock(&twins.fresh).ranges.clone()), [(at + 8, at + 16), (at + 32, at + 40)]);
        let card = committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, 16, D3D12_RESOURCE_FLAG_NONE);
        twins.add(at, card, own, 0, 16);
        assert_eq!(joined(lock(&twins.fresh).ranges.clone()), [(at + 32, at + 40)]);
    }

    #[test]
    #[ignore = "requires D3D12 hardware"]
    fn submitted_copies_keep_both_destinations_after_retirement() {
        let _card_test = crate::d3d::tests::one_at_a_time();
        let gpu = hardware();
        let twins = Twins::new(&gpu.device).unwrap();
        let own = committed(&gpu.device, D3D12_HEAP_TYPE_UPLOAD, 32, D3D12_RESOURCE_FLAG_NONE);
        let mut p = std::ptr::null_mut();
        // SAFETY: both halves stay mapped until the copies finish.
        unsafe {
            own.Map(0, None, Some(&mut p)).unwrap();
            p.cast::<u8>().write_bytes(0x53, 32);
        }
        let at = p as usize;
        let cards = [0, 16].map(|offset| {
            let card = committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, 16, D3D12_RESOURCE_FLAG_NONE);
            twins.add(at + offset, card.clone(), own.clone(), offset, 16);
            twins.written(at + offset, 16);
            card
        });
        twins.before(&gpu.queue).unwrap();
        twins.gone(at);
        twins.gone(at + 16);
        // Keep independent references through completion even on a failing build.
        // Completion alone does not reclaim the references until the next visit.
        twins.settle();
        {
            let batches = lock(&twins.batches);
            let held = &batches.sent.back().unwrap().of;
            for card in &cards {
                assert!(held.iter().any(|r| r.as_raw() == card.as_raw()), "missing copy destination");
            }
        }
        twins.before(&gpu.queue).unwrap();
        assert!(lock(&twins.batches).sent.back().unwrap().of.is_empty());
        assert_eq!(twins.told.load(Relaxed), 1);
    }

    #[test]
    #[ignore = "requires D3D12 hardware"]
    fn a_reused_address_does_not_upload_the_previous_twins_writes() {
        let _card_test = crate::d3d::tests::one_at_a_time();
        let gpu = hardware();
        let twins = Twins::new(&gpu.device).unwrap();
        let own = committed(&gpu.device, D3D12_HEAP_TYPE_UPLOAD, 32, D3D12_RESOURCE_FLAG_NONE);
        let mut p = std::ptr::null_mut();
        // SAFETY: all 32 bytes belong to the upload buffer and stay mapped through the copy.
        unsafe {
            own.Map(0, None, Some(&mut p)).unwrap();
            p.cast::<u8>().write_bytes(0xA5, 32);
        }
        let at = p as usize;
        let buffer = || committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, 16, D3D12_RESOURCE_FLAG_NONE);
        let (control, replacement) = (buffer(), buffer());
        gpu.write_buffer(&replacement, 0, &[0x37; 16]);
        twins.add(at, control.clone(), own.clone(), 0, 16);
        twins.add(at + 16, buffer(), own.clone(), 16, 16);
        twins.written(at, 16);
        twins.written(at + 16, 16);
        twins.gone(at + 16);
        twins.add(at + 16, replacement.clone(), own, 16, 16);
        // The new heap has its own data on the card. Only four bytes came from the processor.
        twins.written(at + 20, 4);
        twins.before(&gpu.queue).unwrap();
        assert_eq!(gpu.read_buffer(&control, 0, 16), [0xA5; 16]);
        let mut expected = [0x37; 16];
        expected[4..8].fill(0xA5);
        assert_eq!(gpu.read_buffer(&replacement, 0, 16), expected);
        assert_eq!(twins.bytes.load(Relaxed), 20);
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }
}
