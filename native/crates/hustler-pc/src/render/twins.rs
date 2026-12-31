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
struct Sent {
    value: u64,
    allocator: ID3D12CommandAllocator,
    list: ID3D12GraphicsCommandList,
    _of: Vec<ID3D12Resource>,
}

pub(super) struct Twins {
    device: ID3D12Device,
    queue: ID3D12CommandQueue,
    fence: ID3D12Fence,
    /// By where the processor finds the ordinary memory.
    all: Mutex<BTreeMap<usize, Twin>>,
    /// Bytes written since the last lists: the first one's place and the one behind the last.
    fresh: Mutex<Vec<(usize, usize)>>,
    /// (One batch after the other, and the fence's values go up.)
    sent: Mutex<VecDeque<Sent>>,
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
            sent: Mutex::default(),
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
        discard(&mut lock(&self.fresh), cpu, cpu + old.len);
    }

    /// The processor wrote some bytes of a twin, all in one.
    pub(super) fn written(&self, cpu: usize, len: usize) {
        if len == 0 {
            return;
        }
        let mut fresh = lock(&self.fresh);
        match fresh.last_mut() {
            Some(last) if last.1 == cpu => last.1 += len,
            _ => fresh.push((cpu, cpu + len)),
        }
    }

    /// Sends the copies of all that was written so far.
    fn tell(&self) -> Result<(), String> {
        let mut sent = lock(&self.sent);
        if lock(&self.fresh).is_empty() {
            return Ok(());
        }
        let done = self.done();
        let old = sent.front().is_some_and(|s| s.value <= done).then(|| sent.pop_front()).flatten();
        // SAFETY: plain creations; an old list and its allocator are begun anew only when the card is through with them.
        let (allocator, list) = unsafe {
            match old {
                Some(Sent { allocator, list, .. }) => {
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
            let fresh = std::mem::take(&mut *lock(&self.fresh));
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
        // SAFETY: a closed list of ours on our queue.
        unsafe {
            list.Close().map_err(err("the copies' list"))?;
            self.queue.ExecuteCommandLists(&[Some(list.cast().map_err(err("the copies' list"))?)]);
            self.queue.Signal(&self.fence, value).map_err(err("the copies' signal"))?;
        }
        sent.push_back(Sent { value, allocator, list, _of: of });
        // (What the card is through with keeps no heap alive, but for its memory for lists.)
        sent.iter_mut().take_while(|s| s.value <= done).for_each(|s| s._of.clear());
        self.told.store(value, Release);
        self.copies.fetch_add(copies, Relaxed);
        self.bytes.fetch_add(bytes, Relaxed);
        Ok(())
    }

    fn done(&self) -> u64 {
        // SAFETY: a plain query.
        unsafe { self.fence.GetCompletedValue() }
    }

    /// Lists sent to `queue` from now on find everything that was written before.
    pub(super) fn before(&self, queue: &ID3D12CommandQueue) -> Result<(), String> {
        self.tell()?;
        let n = self.told.load(Acquire);
        if self.done() >= n {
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
        self.settle();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::testgpu::{Gpu, committed};
    use windows::Win32::Graphics::Dxgi::{
        CreateDXGIFactory2, DXGI_ADAPTER_FLAG_SOFTWARE, DXGI_CREATE_FACTORY_FLAGS, IDXGIAdapter1, IDXGIFactory4,
    };

    #[test]
    fn only_what_was_written_is_copied_and_neighbours_go_together() {
        assert_eq!(joined(vec![(40, 50), (10, 20), (20, 30), (12, 15), (31, 35), (45, 60)]), [(10, 30), (31, 35), (40, 60)]);
        assert!(joined(Vec::new()).is_empty());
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
        assert_eq!(joined(lock(&twins.fresh).clone()), [(at + 8, at + 16), (at + 32, at + 40)]);
        let card = committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, 16, D3D12_RESOURCE_FLAG_NONE);
        twins.add(at, card, own, 0, 16);
        assert_eq!(joined(lock(&twins.fresh).clone()), [(at + 32, at + 40)]);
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
        // Only another batch can reclaim the references held in the sent list.
        twins.settle();
        let sent = lock(&twins.sent);
        let held = &sent.back().unwrap()._of;
        for card in &cards {
            assert!(held.iter().any(|r| r.as_raw() == card.as_raw()), "missing copy destination");
        }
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
