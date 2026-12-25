//! Coherent title heaps committed on demand in 64 KiB chunks (`LARP_LAZY_COMMIT`, default ON),
//! plus, once startup ends, RAM held for the process (`LARP_HOLD_RAM`, default ON) or the older
//! one-shot working-set trim (`LARP_STARTUP_WS_TRIM=1`, opt-in).
//!
//! Adapted from Sixmoon (`ea56a126` + `e7cc7e6a`). The title commits its general coherent heaps
//! whole at start (`memtypes 0, 4, 5`: `XMemVirtualAlloc(0, size, MEM_COMMIT | MEM_RESERVE | 2 MiB,
//! 0x183, 0x22004)`), hundreds of MiB each. Reserving them and committing 64 KiB chunks only when
//! touched cuts dead Windows commit charge and keeps untouched pages out of physical RAM while
//! leaving GPU write-watch guards intact.
//!
//! Kernel writes fault into no VEH handler, so `watch::kernel_write_begins` and `host::write_mapped`
//! call [`commit`] first. Concurrent faults on a chunk committed by another thread retry safely
//! when the committed page's protection permits the access.

use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::sync::{Once, OnceLock, RwLock};

use windows_sys::Win32::System::Memory::{
    MEM_COMMIT, MEM_RESERVE, MEMORY_BASIC_INFORMATION, VirtualAlloc, VirtualQuery,
};

/// Granularity committed per fault or kernel write.
const CHUNK: usize = 64 << 10;
/// General coherent heap arguments and minimum size to reserve lazily.
const FLAGS: u64 = 0x183;
const GPU_COHERENT: u32 = 0x2_0000;
const LEAST: usize = 64 << 20;

/// One lazily reserved coherent heap and a bitmap of 64 KiB chunks known committed.
struct Heap {
    base: usize,
    end: usize,
    protect: u32,
    known: Box<[AtomicU64]>,
}

impl Heap {
    fn bit(&self, chunk: usize) -> (&AtomicU64, u64) {
        let i = (chunk - self.base) / CHUNK;
        (&self.known[i / 64], 1 << (i % 64))
    }
}

static HEAPS: RwLock<Vec<Heap>> = RwLock::new(Vec::new());
/// `[0]` chunks committed, `[1]` commits refused by Windows, `[2]` heaps registered.
static COUNTS: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];
/// Total bytes reserved lazily without upfront commit.
static SPARED: AtomicUsize = AtomicUsize::new(0);

/// Whether coherent heaps are committed on demand in this run (`LARP_LAZY_COMMIT`, default ON).
pub fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = crate::enabled_by_default("LARP_LAZY_COMMIT");
        tracing::info!(
            on,
            "title memory: coherent heaps committed on demand (LARP_LAZY_COMMIT)"
        );
        on
    })
}

/// Whether an `XMemVirtualAlloc` reservation is a large coherent heap to reserve lazily.
pub fn wants(kind: u32, flags: u64, protect: u32, size: usize) -> bool {
    kind & MEM_COMMIT != 0
        && flags == FLAGS
        && protect & GPU_COHERENT != 0
        && protect & 0xff == 4
        && size >= LEAST
        && on()
}

/// Registers a lazily reserved coherent heap `[base, base + len)` with host `protect`.
pub fn reserved(base: usize, len: usize, protect: u32) {
    if base == 0 || len == 0 {
        return;
    }
    let chunks = len.div_ceil(CHUNK);
    let known = (0..chunks.div_ceil(64)).map(|_| AtomicU64::new(0)).collect();
    HEAPS.write().unwrap_or_else(|e| e.into_inner()).push(Heap {
        base,
        end: base + len,
        protect,
        known,
    });
    SPARED.fetch_add(len, Relaxed);
    if COUNTS[2].fetch_add(1, Relaxed) == 0 {
        install();
    }
    tracing::info!(
        base = format_args!("{base:#x}"),
        size_mb = len >> 20,
        spared_mb = SPARED.load(Relaxed) >> 20,
        "title memory: coherent heap reserved for on-demand commit"
    );
}

/// Pre-commits any still-reserved 64 KiB chunks overlapping `[at, at + len)` before a kernel write.
pub fn commit(at: usize, len: usize) -> bool {
    if len == 0 || COUNTS[2].load(Relaxed) == 0 {
        return true;
    }
    let Some(req_end) = at.checked_add(len) else {
        return false;
    };
    let heaps = HEAPS.read().unwrap_or_else(|e| e.into_inner());
    let mut ok = true;
    for h in heaps.iter().filter(|h| h.base < req_end && at < h.end) {
        let mut chunk = (at.max(h.base) - h.base) / CHUNK * CHUNK + h.base;
        let end = req_end.min(h.end);
        while chunk < end {
            ok &= commit_chunk(h, chunk);
            chunk += CHUNK;
        }
    }
    ok
}

fn commit_chunk(h: &Heap, chunk: usize) -> bool {
    let (word, bit) = h.bit(chunk);
    if word.load(Relaxed) & bit != 0 {
        return true;
    }
    let end = (chunk + CHUNK).min(h.end);
    let mut at = chunk;
    while at < end {
        // SAFETY: plain output struct filled by VirtualQuery.
        let mut info: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
        // SAFETY: queries our own address space into `info`.
        if unsafe { VirtualQuery(at as *const _, &mut info, size_of::<MEMORY_BASIC_INFORMATION>()) }
            == 0
        {
            return false;
        }
        let next = (info.BaseAddress as usize + info.RegionSize)
            .min(end)
            .max(at + 4096);
        if info.State == MEM_RESERVE {
            // SAFETY: reserved pages inside our heap reservation.
            if unsafe { VirtualAlloc(at as *const _, next - at, MEM_COMMIT, h.protect) }.is_null() {
                if COUNTS[1].fetch_add(1, Relaxed) < 4 {
                    tracing::warn!(
                        at = format_args!("{at:#x}"),
                        len = next - at,
                        error = %std::io::Error::last_os_error(),
                        "title memory: Windows refused to commit a coherent heap page (RAM and page file full)"
                    );
                }
                return false;
            }
        }
        at = next;
    }
    word.fetch_or(bit, Relaxed);
    COUNTS[0].fetch_add(1, Relaxed);
    true
}

/// Returns `(committed_mb, spared_mb)` when at least one coherent heap was reserved lazily.
pub fn figures() -> Option<(u64, u64)> {
    (COUNTS[2].load(Relaxed) > 0).then(|| {
        (
            (COUNTS[0].load(Relaxed) * CHUNK as u64) >> 20,
            (SPARED.load(Relaxed) >> 20) as u64,
        )
    })
}

/// What the VEH handler does for a fault inside a lazily reserved coherent heap.
#[derive(Debug, PartialEq, Eq)]
enum Touched {
    /// Still `MEM_RESERVE`: commit its 64 KiB chunk and retry the instruction.
    Commit,
    /// Committed concurrently by another thread with compatible protection: retry.
    Again,
    /// Committed with protection refusing this access (e.g., GPU write-watch guard): pass on.
    Others,
}

fn touched_page(state: u32, protect: u32, write: bool) -> Touched {
    use windows_sys::Win32::System::Memory::{
        PAGE_EXECUTE_READ, PAGE_EXECUTE_READWRITE, PAGE_EXECUTE_WRITECOPY, PAGE_GUARD,
        PAGE_NOACCESS, PAGE_READONLY, PAGE_READWRITE, PAGE_WRITECOPY,
    };
    if state == MEM_RESERVE {
        return Touched::Commit;
    }
    if state != MEM_COMMIT || protect & (PAGE_GUARD | PAGE_NOACCESS) != 0 {
        return Touched::Others;
    }
    let base = protect & 0xff;
    let writable = [
        PAGE_READWRITE,
        PAGE_WRITECOPY,
        PAGE_EXECUTE_READWRITE,
        PAGE_EXECUTE_WRITECOPY,
    ]
    .contains(&base);
    let readable = writable || [PAGE_READONLY, PAGE_EXECUTE_READ].contains(&base);
    if if write { writable } else { readable } {
        Touched::Again
    } else {
        Touched::Others
    }
}

fn install() {
    use windows_sys::Win32::Foundation::{EXCEPTION_ACCESS_VIOLATION, NTSTATUS};
    use windows_sys::Win32::System::Diagnostics::Debug::{
        AddVectoredExceptionHandler, EXCEPTION_CONTINUE_EXECUTION, EXCEPTION_CONTINUE_SEARCH,
        EXCEPTION_POINTERS,
    };
    unsafe extern "system" fn touched(info: *mut EXCEPTION_POINTERS) -> i32 {
        // SAFETY: Windows passes the exception record being dispatched.
        let r = unsafe { &*(*info).ExceptionRecord };
        if r.ExceptionCode != EXCEPTION_ACCESS_VIOLATION as NTSTATUS
            || r.NumberParameters < 2
            || r.ExceptionInformation[0] > 1
        {
            return EXCEPTION_CONTINUE_SEARCH;
        }
        let at = r.ExceptionInformation[1];
        let heaps = HEAPS.read().unwrap_or_else(|e| e.into_inner());
        let Some(h) = heaps.iter().find(|h| h.base <= at && at < h.end) else {
            return EXCEPTION_CONTINUE_SEARCH;
        };
        // SAFETY: plain output struct filled by VirtualQuery.
        let mut mbi: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
        // SAFETY: queries our own address space into `mbi`.
        if unsafe { VirtualQuery(at as *const _, &mut mbi, size_of::<MEMORY_BASIC_INFORMATION>()) }
            == 0
        {
            return EXCEPTION_CONTINUE_SEARCH;
        }
        match touched_page(mbi.State, mbi.Protect, r.ExceptionInformation[0] == 1) {
            Touched::Commit => {
                let chunk = (at - h.base) / CHUNK * CHUNK + h.base;
                if commit_chunk(h, chunk) {
                    EXCEPTION_CONTINUE_EXECUTION
                } else {
                    EXCEPTION_CONTINUE_SEARCH
                }
            }
            Touched::Again => EXCEPTION_CONTINUE_EXECUTION,
            Touched::Others => EXCEPTION_CONTINUE_SEARCH,
        }
    }
    static ONCE: Once = Once::new();
    // SAFETY: installs a VEH handler covering only our lazily reserved heaps.
    ONCE.call_once(|| unsafe {
        AddVectoredExceptionHandler(1, Some(touched));
    });
}

/// Releases cold startup-only pages from the working set exactly once after startup
/// render-phase warmup completes (opt-in `LARP_STARTUP_WS_TRIM=1`, native Windows only).
/// It empties the whole working set, 6.8 GB to 30 MB on a 32 GB PC with 10 GB free:
/// Windows writes changed pages to the page file and the title faults them back in.
/// Never runs during gameplay and is skipped under Wine.
pub(crate) fn trim_startup_working_set() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let asked = std::env::var("LARP_STARTUP_WS_TRIM").is_ok_and(|v| v.trim() == "1");
        if crate::host::on_wine() || !asked {
            return;
        }
        #[cfg(windows)]
        {
            use windows_sys::Win32::System::Threading::GetCurrentProcess;
            #[link(name = "kernel32")]
            unsafe extern "system" {
                fn K32EmptyWorkingSet(process: *mut core::ffi::c_void) -> i32;
            }
            let ram_before_mb = crate::cardmem::host_memory_mb()[0];
            // SAFETY: operates on the current process pseudo-handle.
            let ok = unsafe { K32EmptyWorkingSet(GetCurrentProcess()) != 0 };
            let ram_after_mb = crate::cardmem::host_memory_mb()[0];
            tracing::info!(
                ok,
                ram_before_mb,
                ram_after_mb,
                lazy = ?figures(),
                "title memory: post-startup working-set trim finished (LARP_STARTUP_WS_TRIM)"
            );
        }
    });
}

const GIB: u64 = 1 << 30;

/// RAM to hold for the process, given the installed RAM, what it has resident and what is free.
/// Card memory kept in RAM and the driver are outside the working set and grow by about 6 GB
/// after startup, so that much stays free for them and for Windows. `None`: not worth holding.
fn ram_to_hold(total: u64, resident: u64, free: u64) -> Option<u64> {
    if total < 23 * GIB {
        return None;
    }
    let hold = (resident + 2 * GIB).min((resident + free).saturating_sub(6 * GIB)).min(total / 3);
    (hold >= 4 * GIB).then_some(hold)
}

/// Asks Windows to keep the title's pages in RAM instead of the page file (`LARP_HOLD_RAM=0`
/// leaves it to Windows). A minimum working set takes no commit and has no maximum.
pub(crate) fn hold_ram() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        if !crate::enabled_by_default("LARP_HOLD_RAM") {
            return;
        }
        #[cfg(windows)]
        {
            use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
            use windows_sys::Win32::System::Threading::GetCurrentProcess;
            #[link(name = "kernel32")]
            unsafe extern "system" {
                fn SetProcessWorkingSetSizeEx(process: *mut core::ffi::c_void, least: usize, most: usize, flags: u32) -> i32;
            }
            // QUOTA_LIMITS_HARDWS_MIN_ENABLE | QUOTA_LIMITS_HARDWS_MAX_DISABLE.
            const FLAGS: u32 = 0x1 | 0x8;
            // SAFETY: plain data the call fills in, with its size set.
            let mut m: MEMORYSTATUSEX = unsafe { std::mem::zeroed() };
            m.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
            // SAFETY: a sized structure.
            if unsafe { GlobalMemoryStatusEx(&mut m) } == 0 {
                return;
            }
            let Some(resident_mb) = crate::cardmem::host_memory_mb()[0] else { return };
            let Some(mut hold) = ram_to_hold(m.ullTotalPhys, resident_mb << 20, m.ullAvailPhys) else {
                tracing::info!(resident_mb, free_mb = m.ullAvailPhys >> 20, "title memory: too little RAM to hold any for the title (LARP_HOLD_RAM)");
                return;
            };
            let privilege = allow_larger_working_set();
            // Windows refuses more than it can promise: ask for less, a GiB at a time.
            let mut ok = false;
            let mut error = 0;
            while !ok && hold >= 3 * GIB {
                // SAFETY: the current process pseudo-handle and plain sizes.
                ok = unsafe { SetProcessWorkingSetSizeEx(GetCurrentProcess(), hold as usize, (hold + 4 * GIB) as usize, FLAGS) } != 0;
                if !ok {
                    error = std::io::Error::last_os_error().raw_os_error().unwrap_or(0);
                    hold -= GIB;
                }
            }
            tracing::info!(ok, hold_mb = hold >> 20, resident_mb, free_mb = m.ullAvailPhys >> 20, privilege, error, "title memory: RAM held for the title, away from the page file (LARP_HOLD_RAM)");
        }
    });
}

/// Turns on the "increase a process working set" privilege, which Windows gives every user
/// switched off.
#[cfg(windows)]
fn allow_larger_working_set() -> bool {
    use windows_sys::Win32::Foundation::{CloseHandle, GetLastError};
    use windows_sys::Win32::Security::{
        AdjustTokenPrivileges, LookupPrivilegeValueW, SE_PRIVILEGE_ENABLED, TOKEN_ADJUST_PRIVILEGES,
        TOKEN_PRIVILEGES, TOKEN_QUERY,
    };
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
    let name: Vec<u16> = "SeIncreaseWorkingSetPrivilege\0".encode_utf16().collect();
    // SAFETY: plain output structures, a terminated name, and a token closed below.
    unsafe {
        let mut token = std::mem::zeroed();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY, &mut token) == 0 {
            return false;
        }
        let mut asked: TOKEN_PRIVILEGES = std::mem::zeroed();
        asked.PrivilegeCount = 1;
        asked.Privileges[0].Attributes = SE_PRIVILEGE_ENABLED;
        // The call can succeed without granting it: the last error then says so.
        let ok = LookupPrivilegeValueW(std::ptr::null(), name.as_ptr(), &mut asked.Privileges[0].Luid) != 0
            && AdjustTokenPrivileges(token, 0, &asked, 0, std::ptr::null_mut(), std::ptr::null_mut()) != 0
            && GetLastError() == 0;
        CloseHandle(token);
        ok
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::System::Memory::{MEM_RELEASE, PAGE_READWRITE, VirtualFree};

    #[test]
    fn a_reserved_heap_is_committed_where_it_is_touched() {
        const LEN: usize = 4 << 20;
        // SAFETY: test reservation released before returning.
        let base =
            unsafe { VirtualAlloc(std::ptr::null(), LEN, MEM_RESERVE, PAGE_READWRITE) } as usize;
        assert_ne!(base, 0);
        reserved(base, LEN, PAGE_READWRITE);
        let p = (base + 3 * CHUNK + 100) as *mut u8;
        // SAFETY: inside our lazy reservation; VEH commits its chunk.
        unsafe {
            assert_eq!(p.read_volatile(), 0);
            p.write_volatile(7);
            assert_eq!(p.read_volatile(), 7);
        }
        let far = base + LEN - CHUNK;
        assert!(commit(far, 10));
        // SAFETY: plain output struct.
        let mut info: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
        // SAFETY: queries our reservation.
        unsafe { VirtualQuery(far as *const _, &mut info, size_of::<MEMORY_BASIC_INFORMATION>()) };
        assert_eq!(info.State, MEM_COMMIT);
        assert!(commit(base + 9 * CHUNK, 0), "empty range is a no-op");
        assert!(COUNTS[0].load(Relaxed) >= 2 && figures().is_some_and(|(_, spared)| spared >= 4));
        HEAPS.write().unwrap().retain(|h| h.base != base);
        // SAFETY: test reservation.
        unsafe { VirtualFree(base as *mut _, 0, MEM_RELEASE) };
    }

    #[test]
    fn ram_held_leaves_room_for_the_card_and_windows() {
        let gib = |g: u64| g * GIB;
        assert_eq!(ram_to_hold(gib(16), gib(7), gib(8)), None);
        assert_eq!(ram_to_hold(gib(32), gib(7), gib(12)), Some(gib(9)));
        assert_eq!(ram_to_hold(gib(32), gib(7), gib(6)), Some(gib(7)));
        assert_eq!(ram_to_hold(gib(32), gib(7), gib(2)), None);
        assert_eq!(ram_to_hold(gib(24), gib(9), gib(12)), Some(gib(8)));
    }

    #[test]
    fn wants_filters_flags_protection_and_size() {
        assert!(!wants(0x2000_3000, 0x283, 0x22004, LEAST), "write-combined heap is wcdemand's");
        assert!(!wants(0x2000_3000, FLAGS, 0x22004, LEAST - 1), "small heaps keep upfront commit");
        assert!(!wants(0x2000_2000, FLAGS, 0x22004, LEAST), "reserve-only needs no laziness");
        assert!(!wants(0x2000_3000, FLAGS, 0x02004, LEAST), "non-coherent heaps excluded");
        assert!(!wants(0x2000_3000, FLAGS, 0x22002, LEAST), "read-only excluded");
        if on() {
            assert!(wants(0x2000_3000, FLAGS, 0x22004, LEAST));
        }
    }

    #[test]
    fn a_page_committed_meanwhile_is_tried_again() {
        use windows_sys::Win32::System::Memory::{PAGE_GUARD, PAGE_NOACCESS, PAGE_READONLY};
        assert_eq!(touched_page(MEM_RESERVE, 0, true), Touched::Commit);
        assert_eq!(touched_page(MEM_COMMIT, PAGE_READWRITE, true), Touched::Again);
        assert_eq!(touched_page(MEM_COMMIT, PAGE_READWRITE, false), Touched::Again);
        assert_eq!(touched_page(MEM_COMMIT, PAGE_READONLY, false), Touched::Again);
        assert_eq!(
            touched_page(MEM_COMMIT, PAGE_READONLY, true),
            Touched::Others,
            "write-watch guard stays with watch handler"
        );
        assert_eq!(touched_page(MEM_COMMIT, PAGE_NOACCESS, false), Touched::Others);
        assert_eq!(
            touched_page(MEM_COMMIT, PAGE_READWRITE | PAGE_GUARD, true),
            Touched::Others
        );
    }

    #[test]
    fn threads_touching_one_chunk_at_once_all_go_on() {
        const CHUNKS: usize = 48;
        const THREADS: usize = 16;
        const LEN: usize = CHUNKS * CHUNK;
        // SAFETY: test reservation released before returning.
        let base =
            unsafe { VirtualAlloc(std::ptr::null(), LEN, MEM_RESERVE, PAGE_READWRITE) } as usize;
        assert_ne!(base, 0);
        reserved(base, LEN, PAGE_READWRITE);
        let start = std::sync::Barrier::new(THREADS);
        std::thread::scope(|s| {
            for t in 0..THREADS {
                let start = &start;
                s.spawn(move || {
                    start.wait();
                    for c in 0..CHUNKS {
                        // SAFETY: inside our lazy reservation; VEH commits concurrently.
                        unsafe {
                            ((base + c * CHUNK + 64) as *mut u32)
                                .add(t)
                                .write_volatile(t as u32 + 1)
                        };
                    }
                });
            }
        });
        for c in 0..CHUNKS {
            for t in 0..THREADS {
                // SAFETY: committed above.
                assert_eq!(
                    unsafe {
                        ((base + c * CHUNK + 64) as *const u32)
                            .add(t)
                            .read_volatile()
                    },
                    t as u32 + 1
                );
            }
        }
        HEAPS.write().unwrap().retain(|h| h.base != base);
        // SAFETY: test reservation.
        unsafe { VirtualFree(base as *mut _, 0, MEM_RELEASE) };
    }
}
