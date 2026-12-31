// VODKA Continued, 2026-12-28. Windows spill estimate from Tequila v0.8.1 (GPL-3.0-or-later).
// https://github.com/recompdev/tequila/tree/v0.8.1
// https://git.gtahub.st/TrustNo1/Darner/commit/dadeba34
// https://git.gtahub.st/TrustNo1/Darner/commit/8217d0a5
//! What Windows has moved out of the card's memory.
//!
//! When programs briefly want more of the card than it has, Windows puts some of it into ordinary memory, where the card reads it over the bus,
//! and may leave it there once there is room again. Estimate that difference using the Windows GPU Process Memory counter and DXGI.
//!
//! Adapted from Darner (trustno1-coder, GPL-3.0-or-later), commits dadeba34 and 8217d0a5.
use std::sync::Once;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::Duration;

use windows::Win32::Foundation::LUID;
use windows::Win32::Graphics::Direct3D12::ID3D12Device;
use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleA, GetProcAddress};
use windows_sys::Win32::System::Performance::*;

use super::card;

/// How often the counters are read.
const EVERY: Duration = Duration::from_secs(3);

/// Ignore small differences because the two counters are sampled at different times.
const WORTH_A_WORD: u64 = 64 << 20;

static BYTES: AtomicU64 = AtomicU64::new(0);

/// The latest estimate, when large enough to report.
pub(super) fn line() -> String {
    let bytes = BYTES.load(Relaxed);
    describe(bytes)
}

fn describe(bytes: u64) -> String {
    if bytes < WORTH_A_WORD {
        String::new()
    } else {
        format!(", estimated Windows spill {} MiB", bytes >> 20)
    }
}

/// Looks at it from now on, on a thread of its own: Windows takes its time with its counters. (Wine has none of them.)
pub(super) fn begin(device: &ID3D12Device) {
    static BEGUN: Once = Once::new();
    BEGUN.call_once(|| {
        // SAFETY: query only the already loaded module and the selected device.
        let (native, card) = unsafe {
            let ntdll = GetModuleHandleA(c"ntdll.dll".as_ptr().cast());
            (
                !ntdll.is_null() && GetProcAddress(ntdll, c"wine_get_version".as_ptr().cast()).is_none(),
                device.GetAdapterLuid(),
            )
        };
        if native {
            let _ = std::thread::Builder::new().name("pc-strayed".into()).spawn(move || watch(card));
        }
    });
}

fn watch(luid: LUID) {
    let (mut counter, mut usual) = (None, None);
    loop {
        std::thread::sleep(EVERY);
        if counter.is_none() {
            counter = Counter::of(luid);
        }
        let Some((shared, [beside, _])) = counter.as_ref().and_then(Counter::read).zip(card::shared_usage()) else {
            BYTES.store(0, Relaxed);
            counter = None;
            continue;
        };
        BYTES.store(outside(shared, beside, &mut usual), Relaxed);
    }
}

/// The counter has `shared`, DXGI `beside`. A little more is always there, for what is none of ours to place: the least there ever was.
fn outside(shared: u64, beside: u64, usual: &mut Option<u64>) -> u64 {
    let more = shared.saturating_sub(beside);
    let least = usual.map_or(more, |u| u.min(more));
    *usual = Some(least);
    more - least
}

/// `\GPU Process Memory(..)\Shared Usage` of this process. Its query is closed with it.
struct Counter {
    query: PDH_HQUERY,
    counter: PDH_HCOUNTER,
}

impl Counter {
    fn of(card: LUID) -> Option<Counter> {
        let path = format!(
            "\\GPU Process Memory(pid_{}_luid_0x{:08X}_0x{:08X}_phys_0)\\Shared Usage\0",
            std::process::id(),
            card.HighPart,
            card.LowPart
        );
        let path: Vec<u16> = path.encode_utf16().collect();
        let mut it = Counter {
            query: std::ptr::null_mut(),
            counter: std::ptr::null_mut(),
        };
        // SAFETY: room for both handles, and a null-terminated UTF-16 string.
        unsafe {
            if PdhOpenQueryW(std::ptr::null(), 0, &mut it.query) != 0 {
                return None;
            }
            (PdhAddEnglishCounterW(it.query, path.as_ptr(), 0, &mut it.counter) == 0).then_some(())?;
        }
        Some(it)
    }

    fn read(&self) -> Option<u64> {
        let mut value = PDH_FMT_COUNTERVALUE::default();
        // SAFETY: the query's own counter, and room for the value, asked for as a large integer.
        unsafe {
            let good = PdhCollectQueryData(self.query) == 0
                && PdhGetFormattedCounterValue(self.counter, PDH_FMT_LARGE, std::ptr::null_mut(), &mut value) == 0
                && matches!(value.CStatus, PDH_CSTATUS_VALID_DATA | PDH_CSTATUS_NEW_DATA);
            good.then(|| value.Anonymous.largeValue.max(0) as u64)
        }
    }
}

impl Drop for Counter {
    fn drop(&mut self) {
        if !self.query.is_null() {
            // SAFETY: opened above, and nobody has it any more.
            unsafe { PdhCloseQuery(self.query) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::testgpu::Gpu;

    #[test]
    fn small_sampling_differences_stay_out_of_the_log() {
        assert!(describe(WORTH_A_WORD - 1).is_empty());
        assert_eq!(describe(WORTH_A_WORD), ", estimated Windows spill 64 MiB");
    }

    #[test]
    fn what_is_always_there_does_not_count() {
        let mut usual = None;
        let seen = [(1748, 1720), (1717, 1689), (2607, 1745), (1773, 1745)].map(|(shared, beside)| outside(shared, beside, &mut usual));
        assert_eq!(seen, [0, 0, 834, 0]);
    }

    #[test]
    fn a_smaller_gap_lowers_the_baseline_without_underflow() {
        let mut usual = None;
        let seen = [(100, 60), (90, 75), (80, 85), (130, 90)].map(|(shared, beside)| outside(shared, beside, &mut usual));
        assert_eq!(seen, [0, 0, 0, 40]);
    }

    #[test]
    #[ignore = "requires the Windows GPU Process Memory performance counter"]
    fn windows_knows_what_this_process_has() {
        let _guard = crate::d3d::tests::one_at_a_time();
        let gpu = Gpu::get().expect("a test device");
        // SAFETY: a plain question.
        let luid = unsafe { gpu.device.GetAdapterLuid() };
        let counter = Counter::of(luid).expect("the counter of this process");
        assert!(counter.read().is_some());
    }
}
