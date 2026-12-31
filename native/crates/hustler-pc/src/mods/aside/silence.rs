// Kaliw, 2026-12-31: GPL-3.0-or-later.
//! Any mod is put to sleep in the running game, and woken again. Its library stays where it is, as others may still know of it, but nothing goes
//! into it any more: the game, Windows' libraries and their tables get back what their files have ([`super::reach`]), windows their own procedures,
//! and the mod's own threads stand still.
//!
//! Then its code is watched: each page says once when it is run ([`watch`]). A mod that something still reaches is not asleep, and is named.
use std::ffi::c_void;
use std::ops::Range;
use std::sync::{Mutex, PoisonError};
use std::sync::atomic::{AtomicU32, AtomicU64, AtomicUsize, Ordering::*};
use std::time::{Duration, Instant};

use larp_pe::ImportSymbol;
use windows_sys::Wdk::System::Threading::{NtQueryInformationThread, ThreadQuerySetWin32StartAddress};
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, HWND, INVALID_HANDLE_VALUE, LPARAM};
use windows_sys::Win32::System::Diagnostics::Debug::{
    AddVectoredExceptionHandler, CONTEXT, CONTEXT_CONTROL_AMD64, EXCEPTION_CONTINUE_EXECUTION, EXCEPTION_CONTINUE_SEARCH, EXCEPTION_POINTERS,
    FlushInstructionCache, GetThreadContext, ReadProcessMemory, RtlCaptureStackBackTrace, RtlLookupFunctionEntry,
};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next};
use windows_sys::Win32::System::LibraryLoader::{DisableThreadLibraryCalls, GetModuleHandleW, GetProcAddress};
use windows_sys::Win32::System::Memory::{
    MEM_COMMIT, MEM_PRIVATE, MEMORY_BASIC_INFORMATION, PAGE_EXECUTE_READWRITE, PAGE_GUARD, PAGE_NOACCESS, PAGE_READWRITE, VirtualProtect, VirtualQuery,
};
use windows_sys::Win32::System::ProcessStatus::{GetModuleInformation, MODULEINFO};
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, GetCurrentProcessId, GetCurrentThreadId, OpenThread, ResumeThread, SuspendThread, THREAD_GET_CONTEXT, THREAD_QUERY_INFORMATION,
    THREAD_SUSPEND_RESUME,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EnumChildWindows, EnumThreadWindows, EnumWindows, GCLP_WNDPROC, GWLP_WNDPROC, GetClassLongPtrW, GetWindowLongPtrW, GetWindowThreadProcessId, IsWindowVisible,
    SW_HIDE, SW_SHOWNA, SetWindowLongPtrW, ShowWindowAsync,
};

use super::reach::{self, Edit, Image, Memory, Place};
use super::system::{self, Library};

/// A mod that still runs after so long will go on.
const QUIET_WITHIN: Duration = Duration::from_secs(8);
/// So long nothing of any mod ran: what was in one when it was cut off has left it.
const QUIET_FOR: Duration = Duration::from_millis(1500);
/// How long the pages wait before they say it again.
const LOOKS_EVERY: Duration = Duration::from_millis(250);

/// The process with its libraries, as they are at one time.
struct Process {
    mods: Vec<Range<usize>>,
    stays: Vec<Range<usize>>,
    libraries: Vec<Range<usize>>,
    /// Private memory that can be run.
    loose: Vec<Range<usize>>,
}

fn holds(all: &[Range<usize>], at: usize) -> Option<usize> {
    all.iter().position(|range| range.contains(&at))
}

impl Memory for Process {
    fn read(&self, at: usize, into: &mut [u8]) -> usize {
        let mut read = 0;
        // SAFETY: Windows copies what there is, and says how much; a part of it may be missing.
        unsafe { ReadProcessMemory(GetCurrentProcess(), at as *const c_void, into.as_mut_ptr().cast(), into.len(), &mut read) };
        read
    }

    fn place(&self, at: usize) -> Place {
        if at < 0x1_0000 || at >> 47 != 0 {
            return Place::Nothing;
        }
        if let Some(which) = holds(&self.mods, at) {
            Place::Mod(which)
        } else if holds(&self.stays, at).is_some() {
            Place::Stays
        } else if holds(&self.libraries, at).is_some() {
            Place::Library
        } else if self.loose[..self.loose.partition_point(|r| r.start <= at)].last().is_some_and(|r| r.contains(&at)) {
            Place::Loose
        } else {
            Place::Nothing
        }
    }
}

fn runs(protection: u32) -> bool {
    protection & 0xF0 != 0 && protection & (PAGE_GUARD | PAGE_NOACCESS) == 0
}

fn regions(from: usize, to: usize) -> impl Iterator<Item = MEMORY_BASIC_INFORMATION> {
    let mut at = from;
    std::iter::from_fn(move || {
        // SAFETY: zeroed is a valid one, and Windows fills it in for any address.
        let mut info: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
        // SAFETY: as above.
        if at >= to || unsafe { VirtualQuery(at as *const c_void, &mut info, size_of_val(&info)) } == 0 {
            return None;
        }
        at = info.BaseAddress as usize + info.RegionSize;
        Some(info)
    })
}

pub(super) fn extent(base: usize) -> Range<usize> {
    // SAFETY: plain numbers, filled in for a library that is there.
    unsafe {
        let mut info: MODULEINFO = std::mem::zeroed();
        GetModuleInformation(GetCurrentProcess(), base as _, &mut info, size_of::<MODULEINFO>() as u32);
        base..base + info.SizeOfImage as usize
    }
}

/// The address of what an import names, in the library Windows has for that name.
fn finds(library: &str, what: &ImportSymbol) -> Option<usize> {
    let wide: Vec<u16> = library.encode_utf16().chain(Some(0)).collect();
    // SAFETY: names that end in a zero, or a number in the place of one, as `GetProcAddress` has it.
    unsafe {
        let base = GetModuleHandleW(wide.as_ptr());
        if base.is_null() {
            return None;
        }
        let found = match what {
            ImportSymbol::Name { name, .. } => GetProcAddress(base, std::ffi::CString::new(name.as_str()).ok()?.as_ptr().cast()),
            ImportSymbol::Ordinal(n) => GetProcAddress(base, usize::from(*n) as *const u8),
        };
        found.map(|f| f as usize)
    }
}

/// A page near `site` with what `make` has for it. It is never let go of: a thread may be in it.
fn puts(site: usize, make: &dyn Fn(usize) -> Option<Vec<u8>>) -> Option<usize> {
    let page = larp_loader::near_data(site, 4096).ok()?;
    let code = make(page)?;
    let mut before = 0;
    // SAFETY: a fresh page of ours, which has room for a few instructions.
    unsafe {
        std::ptr::copy_nonoverlapping(code.as_ptr(), page as *mut u8, code.len());
        (VirtualProtect(page as _, 4096, windows_sys::Win32::System::Memory::PAGE_EXECUTE_READ, &mut before) != 0).then_some(page)
    }
}

/// `GetThreadContext` wants it at a multiple of 16.
#[repr(C, align(16))]
struct Aligned(CONTEXT);

struct Thread {
    id: u32,
    handle: HANDLE,
}

// SAFETY: a handle may be used by any thread.
unsafe impl Send for Thread {}

impl Thread {
    fn others() -> Vec<Thread> {
        let mut all = Vec::new();
        // SAFETY: a list of the system's threads, each opened if it is one of ours.
        unsafe {
            let list = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0);
            if list == INVALID_HANDLE_VALUE {
                return all;
            }
            let (process, me) = (GetCurrentProcessId(), GetCurrentThreadId());
            let mut entry: THREADENTRY32 = std::mem::zeroed();
            entry.dwSize = size_of::<THREADENTRY32>() as u32;
            let mut more = Thread32First(list, &mut entry) != 0;
            while more {
                if entry.th32OwnerProcessID == process && entry.th32ThreadID != me {
                    let handle = OpenThread(THREAD_SUSPEND_RESUME | THREAD_GET_CONTEXT | THREAD_QUERY_INFORMATION, 0, entry.th32ThreadID);
                    if !handle.is_null() {
                        all.push(Thread { id: entry.th32ThreadID, handle });
                    }
                }
                more = Thread32Next(list, &mut entry) != 0;
            }
            CloseHandle(list);
        }
        all
    }

    /// Where it began.
    fn began(&self) -> usize {
        let mut at = 0usize;
        // SAFETY: writes one address.
        unsafe { NtQueryInformationThread(self.handle, ThreadQuerySetWin32StartAddress, (&raw mut at).cast(), 8, std::ptr::null_mut()) };
        at
    }

    /// Where it stands, and its stack. Only for one that stands still.
    fn stands(&self) -> Option<(usize, usize)> {
        // SAFETY: zeroed is a valid one; Windows fills it in.
        unsafe {
            let mut context: Aligned = std::mem::zeroed();
            context.0.ContextFlags = CONTEXT_CONTROL_AMD64;
            (GetThreadContext(self.handle, &mut context.0) != 0).then_some((context.0.Rip as usize, context.0.Rsp as usize))
        }
    }

    /// Stops it where it holds nothing the others may need: in its mod, or twice in the same wait of Windows'.
    fn stop(&self, process: &Process) -> bool {
        const TRIES: usize = 200;
        let mut waited = None;
        for _ in 0..TRIES {
            // SAFETY: a thread that is not this one. Nothing is allocated until it goes on, or stands for good.
            unsafe {
                if SuspendThread(self.handle) == u32::MAX {
                    // (It has ended.)
                    return true;
                }
                if let Some((rip, rsp)) = self.stands() {
                    let mut before = [0; 2];
                    let waits = process.read(rip.wrapping_sub(2), &mut before) == 2 && before == [0x0F, 0x05];
                    if holds(&process.mods, rip).is_some() || waits && waited == Some((rip, rsp)) {
                        return true;
                    }
                    waited = waits.then_some((rip, rsp));
                }
                ResumeThread(self.handle);
            }
            std::thread::sleep(Duration::from_millis(15));
        }
        false
    }
}

impl Drop for Thread {
    fn drop(&mut self) {
        // SAFETY: we opened it. (A thread that stands still stays so.)
        unsafe { CloseHandle(self.handle) };
    }
}

/// Writes them all while every other thread stands still and none is inside what changes. One whose bytes are no longer `now` is left out: how many.
fn write(edits: &[Edit]) -> Result<usize, String> {
    for _ in 0..100 {
        let threads = Thread::others();
        let mut standing = Vec::with_capacity(threads.len());
        let (mut inside, mut left) = (false, 0);
        // SAFETY: from the first that is stopped until the last goes on nothing allocates or takes a lock: a stopped thread may have it.
        // What is written is mapped, as its bytes were read a moment ago, and made writable for it.
        unsafe {
            for thread in &threads {
                if SuspendThread(thread.handle) != u32::MAX {
                    standing.push(thread);
                }
            }
            for thread in &standing {
                inside |= thread.stands().is_some_and(|(rip, _)| edits.iter().any(|e| e.code && rip > e.at && rip < e.at + e.now.len()));
            }
            if !inside {
                for edit in edits {
                    let (at, len) = (edit.at as *mut u8, edit.now.len());
                    let mut before = 0;
                    let open = if edit.code { PAGE_EXECUTE_READWRITE } else { PAGE_READWRITE };
                    if std::slice::from_raw_parts(at, len) != &*edit.now || VirtualProtect(at.cast(), len, open, &mut before) == 0 {
                        left += 1;
                        continue;
                    }
                    if !edit.code && len == 8 {
                        // (Another may read it at once.)
                        (*at.cast::<AtomicUsize>()).store(usize::from_le_bytes([edit.then[0], edit.then[1], edit.then[2], edit.then[3], edit.then[4], edit.then[5], edit.then[6], edit.then[7]]), Release);
                    } else {
                        std::ptr::copy_nonoverlapping(edit.then.as_ptr(), at, len);
                    }
                    VirtualProtect(at.cast(), len, before, &mut before);
                    FlushInstructionCache(GetCurrentProcess(), at.cast(), len);
                }
            }
            for thread in &standing {
                ResumeThread(thread.handle);
            }
        }
        if !inside {
            return Ok(left);
        }
        std::thread::sleep(Duration::from_millis(7));
    }
    Err("the game is always inside what a mod changed".into())
}

/// The windows of this process.
fn windows() -> Vec<usize> {
    unsafe extern "system" fn one(window: HWND, into: LPARAM) -> i32 {
        // SAFETY: the list below, for as long as Windows goes through its windows.
        unsafe {
            let (all, process) = &mut *(into as *mut (Vec<usize>, u32));
            let mut of = 0;
            GetWindowThreadProcessId(window, &mut of);
            if of == *process {
                all.push(window as usize);
                if all.len() < 4096 {
                    EnumChildWindows(window, Some(child), into);
                }
            }
        }
        1
    }
    unsafe extern "system" fn child(window: HWND, into: LPARAM) -> i32 {
        // SAFETY: as above.
        unsafe { (*(into as *mut (Vec<usize>, u32))).0.push(window as usize) };
        1
    }
    // SAFETY: the list outlives the call.
    unsafe {
        let mut found = (Vec::new(), GetCurrentProcessId());
        EnumWindows(Some(one), (&raw mut found) as LPARAM);
        found.0
    }
}

/// A window whose messages a mod gets first, and what its class has for them.
struct Procedure {
    window: usize,
    mods: isize,
    own: isize,
}

fn procedures(process: &Process) -> (Vec<Procedure>, Vec<usize>) {
    let (mut found, mut stuck) = (Vec::new(), Vec::new());
    for window in windows() {
        // SAFETY: plain questions about a window; one that has gone answers with nothing.
        let (now, class) = unsafe { (GetWindowLongPtrW(window as HWND, GWLP_WNDPROC), GetClassLongPtrW(window as HWND, GCLP_WNDPROC) as isize) };
        if let Some(which) = reach::leads(process, now as usize) {
            // (A window of the mod's own has the mod's in its class too, and its thread stands still.)
            if reach::leads(process, class as usize).is_none() {
                if class == 0 { stuck.push(which) } else { found.push(Procedure { window, mods: now, own: class }) }
            }
        }
    }
    (found, stuck)
}

/// The watch over the mods' code. The handler takes no lock and allocates nothing: it may run anywhere.
pub(super) mod watch {
    use super::*;

    const MOST: usize = 256;
    static LOW: [AtomicUsize; MOST] = [const { AtomicUsize::new(0) }; MOST];
    static HIGH: [AtomicUsize; MOST] = [const { AtomicUsize::new(0) }; MOST];
    static SYSTEM: [(AtomicUsize, AtomicUsize); 8] = [const { (AtomicUsize::new(0), AtomicUsize::new(0)) }; 8];
    /// Where Windows begins and ends a thread, for which it calls every library.
    static LOADER: [AtomicUsize; 2] = [const { AtomicUsize::new(0) }; 2];
    static HITS: [AtomicU64; 64] = [const { AtomicU64::new(0) }; 64];
    /// Who called what ran, at the same place as in `HITS`.
    static FROM: [AtomicUsize; 64] = [const { AtomicUsize::new(0) }; 64];
    static NEXT: AtomicU32 = AtomicU32::new(0);

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(super) struct Hit {
        pub thread: u32,
        pub which: usize,
        /// The thread belongs to the mod itself.
        pub own: bool,
        /// Where the call came from.
        pub from: usize,
    }

    const GUARD: u32 = 0x8000_0001;
    const EXECUTES: usize = 8;

    unsafe extern "system" fn handler(what: *mut EXCEPTION_POINTERS) -> i32 {
        // SAFETY: Windows' own record of what happened, for the time of the call.
        unsafe {
            let record = &*(*what).ExceptionRecord;
            if record.ExceptionCode as u32 != GUARD {
                return EXCEPTION_CONTINUE_SEARCH;
            }
            let at = record.ExceptionInformation[1];
            let Some(which) = (0..MOST).find(|&i| at.wrapping_sub(LOW[i].load(Relaxed)) < HIGH[i].load(Relaxed).wrapping_sub(LOW[i].load(Relaxed))) else {
                return EXCEPTION_CONTINUE_SEARCH;
            };
            // (Windows has taken the guard off the page already.)
            if record.ExceptionInformation[0] == EXECUTES
                && let Some((own, from)) = whose(which)
            {
                let next = NEXT.fetch_add(1, Relaxed) as usize % HITS.len();
                FROM[next].store(from, Relaxed);
                let hit = 1 << 63 | u64::from(own) << 62 | (which as u64) << 32 | u64::from(GetCurrentThreadId());
                HITS[next].store(hit, Release);
            }
        }
        EXCEPTION_CONTINUE_EXECUTION
    }

    /// Whether this thread is the mod's, and who called; nothing: Windows only tells the library that a thread begins or ends, or of an exception that
    /// something else had.
    unsafe fn whose(which: usize) -> Option<(bool, usize)> {
        let mut callers = [std::ptr::null_mut::<c_void>(); 62];
        // SAFETY: room for so many. The function table's entries stay with their libraries.
        unsafe {
            let n = RtlCaptureStackBackTrace(0, callers.len() as u32, callers.as_mut_ptr(), std::ptr::null_mut()) as usize;
            // Windows goes round all who asked to be told of exceptions, this one among them, and calls each from the same place: where it called this one
            // from. That place once more, further out: it was telling the mod of another exception, and the mod only looks at it.
            let (mut ours, mut tells) = (0, std::ptr::null_mut());
            for &caller in &callers[..n] {
                let mut image = 0;
                let entry = RtlLookupFunctionEntry(caller as u64, &mut image, std::ptr::null_mut());
                if caller == tells {
                    return None;
                }
                if entry.is_null() {
                    continue;
                }
                if ours == 0 {
                    ours = image;
                } else if tells.is_null() && image != ours {
                    tells = caller;
                }
                let begins = (image + u64::from((*entry).BeginAddress)) as usize;
                if LOADER.iter().any(|f| f.load(Relaxed) == begins) {
                    return None;
                }
            }
            let systems = |at: usize| SYSTEM.iter().any(|(low, high)| at.wrapping_sub(low.load(Relaxed)) < high.load(Relaxed).wrapping_sub(low.load(Relaxed)));
            let outermost = callers[..n].iter().rev().map(|&at| at as usize).find(|&at| !systems(at));
            let theirs = |at: usize| (LOW[which].load(Relaxed)..HIGH[which].load(Relaxed)).contains(&at);
            // (The first in the mod is what ran, and behind the last of those that follow it is who called.)
            let from = callers[..n].iter().map(|&at| at as usize).skip_while(|&at| !theirs(at)).find(|&at| !theirs(at)).unwrap_or(0);
            Some((outermost.is_some_and(theirs), from))
        }
    }

    pub(super) fn begin(mods: &[Range<usize>]) -> bool {
        static HANDLER: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
        for (slot, name) in SYSTEM.iter().zip(["ntdll.dll", "kernel32.dll", "kernelbase.dll", "ucrtbase.dll", "msvcp140.dll", "msvcrt.dll", "vcruntime140.dll"]) {
            let wide: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
            // SAFETY: a name that ends in a zero.
            let base = unsafe { GetModuleHandleW(wide.as_ptr()) } as usize;
            if base != 0 {
                let of = extent(base);
                slot.0.store(of.start, Relaxed);
                slot.1.store(of.end, Relaxed);
            }
        }
        for (slot, name) in LOADER.iter().zip(["LdrInitializeThunk", "LdrShutdownThread"]) {
            slot.store(finds("ntdll.dll", &ImportSymbol::Name { hint: 0, name: name.into() }).unwrap_or(0), Relaxed);
        }
        for i in 0..MOST {
            let of = mods.get(i).cloned().unwrap_or(0..0);
            HIGH[i].store(0, Relaxed);
            LOW[i].store(of.start, Relaxed);
            HIGH[i].store(of.end, Release);
        }
        HITS.iter().for_each(|hit| hit.store(0, Relaxed));
        // SAFETY: a handler that is there as long as the process.
        mods.len() <= MOST && *HANDLER.get_or_init(|| unsafe { AddVectoredExceptionHandler(1, Some(handler)) } as usize) != 0
    }

    /// The pages of `mods` that can be run say so once more, or (`on` is false) never again.
    pub(super) fn look(mods: &[Range<usize>], on: bool) {
        for of in mods {
            for region in regions(of.start, of.end).filter(|r| r.State == MEM_COMMIT && r.Protect & 0xF0 != 0 && r.Protect & PAGE_NOACCESS == 0) {
                let to = if on { region.Protect | PAGE_GUARD } else { region.Protect & !PAGE_GUARD };
                let mut before = 0;
                if to != region.Protect {
                    // SAFETY: the same protection but for the guard, whose exception is taken by `handler`.
                    unsafe { VirtualProtect(region.BaseAddress, region.RegionSize, to, &mut before) };
                }
            }
        }
    }

    pub(super) fn hits() -> Vec<Hit> {
        let of = |(hit, from): (u64, usize)| Hit { thread: hit as u32, which: (hit >> 32 & 0xFFFF) as usize, own: hit >> 62 & 1 != 0, from };
        HITS.iter().zip(&FROM).map(|(hit, from)| (hit.swap(0, AcqRel), from.load(Relaxed))).filter(|&(hit, _)| hit != 0).map(of).collect()
    }
}

/// Mods that sleep, and all that wakes them.
pub(super) struct Asleep {
    process: Process,
    /// The mods', in the order of the process'.
    names: Vec<String>,
    edits: Vec<Edit>,
    procedures: Vec<Procedure>,
    threads: Vec<Thread>,
    /// Windows of theirs that showed.
    hidden: Vec<usize>,
}

fn known() -> (Process, Vec<Library>) {
    let all = system::libraries();
    let of = |kind: fn(&Library) -> bool| all.iter().filter(|l| kind(l)).map(|l| extent(l.base)).collect::<Vec<_>>();
    let mut process = Process { mods: of(|l| l.is_mod), stays: of(|l| l.stays), libraries: of(|l| !l.is_mod && !l.stays), loose: Vec::new() };
    process.loose = regions(0x1_0000, 1 << 47).filter(|r| r.State == MEM_COMMIT && r.Type == MEM_PRIVATE && runs(r.Protect))
        .map(|r| r.BaseAddress as usize..r.BaseAddress as usize + r.RegionSize).collect();
    (process, all)
}

fn names_of(libraries: &[Library]) -> Vec<String> {
    libraries.iter().filter(|l| l.is_mod).map(Library::name).collect()
}

fn named(names: &[String], mut which: Vec<usize>) -> Vec<String> {
    which.sort_unstable();
    which.dedup();
    which.into_iter().filter_map(|i| names.get(i).cloned()).collect()
}

/// What goes into the mods, and those that something goes into which cannot be put back. `first`: not only looked through again.
fn look_through(process: &Process, libraries: &[Library], first: bool) -> (Vec<Edit>, Vec<usize>) {
    /// The player waits for the first time (a library after the other took four seconds); after that he plays, and it is to be out of the game's way.
    const AT_ONCE: usize = 8;
    let began = Instant::now();
    let kept = reach::kept(process, &process.loose);
    // (The largest first, or one of them would be begun when the others are done.)
    let mut order: Vec<_> = libraries.iter().enumerate().filter(|(_, l)| !l.is_mod).map(|(i, l)| (extent(l.base).len(), i)).collect();
    order.sort_unstable_by(|a, b| b.cmp(a));
    let (next, placing) = (AtomicUsize::new(0), Mutex::new(()));
    let one = |i: usize| -> Option<reach::Plan> {
        let library = &libraries[i];
        let Some(image) = std::fs::read(&library.path).ok().and_then(|file| Image::laid_out(&file, library.base)) else {
            tracing::debug!(path = %library.path.display(), "mods: this library's file cannot be read, so it is not looked through");
            return None;
        };
        let mut puts = |site: usize, make: &dyn Fn(usize) -> Option<Vec<u8>>| {
            let _one = placing.lock().unwrap_or_else(PoisonError::into_inner);
            puts(site, make)
        };
        Some(reach::plan(process, &image, &kept, &finds, &mut puts))
    };
    let works = || {
        let mut plans = Vec::new();
        while let Some(&(_, i)) = order.get(next.fetch_add(1, Relaxed)) {
            plans.extend(one(i).map(|plan| (i, plan)));
        }
        plans
    };
    let mut plans = std::thread::scope(|s| {
        let others: Vec<_> = (1..if first { AT_ONCE } else { 1 }).filter_map(|_| std::thread::Builder::new().name("pc-mods-look".into()).spawn_scoped(s, works).ok()).collect();
        let mut plans = works();
        for other in others {
            plans.extend(other.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic)));
        }
        plans
    });
    plans.sort_unstable_by_key(|(i, _)| *i);
    let (mut edits, mut stuck, mut other, mut noted) = (Vec::new(), Vec::new(), 0, 0);
    for (i, plan) in plans {
        let library = &libraries[i];
        if !plan.edits.is_empty() || !plan.stuck.is_empty() {
            tracing::info!(library = library.name(), places = plan.edits.len(), stuck = plan.stuck.len(), noted = plan.noted, "mods: they are in here");
        }
        // (What else is changed is Kaliw's own, or a mod's that changes the game without going into itself. Said, to tell them apart.)
        if library.is_game && first {
            let at: Vec<_> = plan.other.iter().take(400).map(|r| format!("{:x}+{}", r.start - library.base, r.len())).collect();
            tracing::info!("mods: other changes in the game's code ({}): {}", plan.other.len(), at.join(" "));
        }
        edits.extend(plan.edits);
        stuck.extend(plan.stuck);
        other += plan.other.len();
        noted += plan.noted;
    }
    tracing::info!(places = edits.len(), kept = kept.len(), other, noted, ms = began.elapsed().as_millis() as u64, "mods: what goes into them is found");
    (edits, stuck)
}

/// All mods sleep, or none and the names of those that cannot.
pub(super) fn all() -> Result<Asleep, Vec<String>> {
    let (process, libraries) = known();
    let names = names_of(&libraries);
    let (edits, mut stuck) = look_through(&process, &libraries, true);
    let (procedures, more) = procedures(&process);
    stuck.extend(more);
    if !stuck.is_empty() {
        return Err(named(&names, stuck));
    }
    tracing::info!(mods = names.len(), windows = procedures.len(), "mods: they are put to sleep");
    let mut asleep = Asleep { process, names, edits, procedures, threads: Vec::new(), hidden: Vec::new() };
    match asleep.fall() {
        Ok(()) => Ok(asleep),
        Err(which) => {
            let names = asleep.names.clone();
            asleep.wake();
            Err(if which.is_empty() { names } else { named(&names, which) })
        }
    }
}

impl Asleep {
    fn fall(&mut self) -> Result<(), Vec<usize>> {
        for thread in Thread::others() {
            if let Some(which) = reach::leads(&self.process, thread.began()) {
                self.stop(thread).map_err(|()| vec![which])?;
            }
        }
        match write(&self.edits) {
            Ok(0) => {}
            Ok(left) => {
                tracing::warn!(left, "mods: something changed meanwhile");
                return Err(Vec::new());
            }
            Err(why) => {
                tracing::warn!(why, "mods: they stay awake");
                // (Nothing was written, so nothing is to be written back.)
                self.edits.clear();
                return Err(Vec::new());
            }
        }
        for p in &self.procedures {
            // SAFETY: the procedure of the window's own class.
            unsafe { SetWindowLongPtrW(p.window as HWND, GWLP_WNDPROC, p.own) };
        }
        for of in &self.process.mods {
            // SAFETY: a library that is there. (One with thread-local data of its own goes on being told; that is let pass.)
            unsafe { DisableThreadLibraryCalls(of.start as _) };
        }
        if !watch::begin(&self.process.mods) {
            return Err(Vec::new());
        }
        let from = Instant::now();
        let mut last = from;
        let mut runs = Vec::new();
        while last.elapsed() < QUIET_FOR {
            if from.elapsed() > QUIET_WITHIN {
                tracing::warn!(?runs, "mods: these are still run by the game");
                return Err(runs);
            }
            watch::look(&self.process.mods, true);
            std::thread::sleep(LOOKS_EVERY);
            for hit in watch::hits() {
                last = Instant::now();
                self.take(hit, &mut runs);
            }
        }
        Ok(())
    }

    /// A thread of a mod's that began elsewhere stops too; anything else that runs a mod's code is written down.
    fn take(&mut self, hit: watch::Hit, runs: &mut Vec<usize>) {
        let own = hit.own.then(|| Thread::others().into_iter().find(|t| t.id == hit.thread)).flatten();
        // (One that Windows lends to whoever has something to do begins in Windows' own library, and is not to stop.)
        let lent = finds("ntdll.dll", &ImportSymbol::Name { hint: 0, name: "RtlUserThreadStart".into() }).map(|at| self.process.libraries.iter().find(|l| l.contains(&at)).cloned());
        match own {
            Some(thread) if !lent.flatten().is_some_and(|ntdll| ntdll.contains(&thread.began())) => {
                if self.stop(thread).is_err() {
                    runs.push(hit.which);
                }
            }
            _ => runs.push(hit.which),
        }
    }

    fn stop(&mut self, thread: Thread) -> Result<(), ()> {
        unsafe extern "system" fn one(window: HWND, into: LPARAM) -> i32 {
            // SAFETY: the list below, for the time of the call; a window that has gone is not visible.
            unsafe {
                if IsWindowVisible(window) != 0 {
                    ShowWindowAsync(window, SW_HIDE);
                    (*(into as *mut Vec<usize>)).push(window as usize);
                }
            }
            1
        }
        let before = self.hidden.len();
        // SAFETY: as above.
        unsafe { EnumThreadWindows(thread.id, Some(one), (&raw mut self.hidden) as LPARAM) };
        if self.hidden.len() > before {
            // (It hides them itself, before it stops.)
            std::thread::sleep(Duration::from_millis(100));
        }
        if thread.stop(&self.process) {
            self.threads.push(thread);
            Ok(())
        } else {
            tracing::warn!(thread = thread.id, "mods: a thread of theirs cannot be stopped safely");
            Err(())
        }
    }

    /// The mods that ran since the last time, though they sleep.
    pub(super) fn stirs(&mut self) -> Vec<String> {
        let mut runs = Vec::new();
        let mut from = Vec::new();
        for hit in watch::hits() {
            from.push(hit.from);
            self.take(hit, &mut runs);
        }
        watch::look(&self.process.mods, true);
        if !runs.is_empty() {
            from.sort_unstable();
            from.dedup();
            let all = system::libraries();
            let said: Vec<_> = from.into_iter().map(|at| match all.iter().find(|l| extent(l.base).contains(&at)) {
                Some(l) => format!("{}+{:x}", l.name(), at - l.base),
                None => format!("{at:x}"),
            }).collect();
            tracing::info!(from = said.join(" "), "mods: what called into one that is to sleep");
        }
        named(&self.names, runs)
    }

    /// Something goes into a mod again: what has come since is put back too, and new threads of theirs stop. How many places that were; one that
    /// cannot be put back is left, for the player stays where they are.
    pub(super) fn again(&mut self) -> usize {
        let (process, libraries) = known();
        let (edits, stuck) = look_through(&process, &libraries, false);
        let (windows, more) = procedures(&process);
        self.names = names_of(&libraries);
        if process.mods != self.process.mods && !watch::begin(&process.mods) {
            tracing::warn!("mods: they are not watched any more");
        }
        self.process = process;
        if !(stuck.is_empty() && more.is_empty()) {
            tracing::warn!(mods = named(&self.names, stuck.into_iter().chain(more).collect()).join(", "), "mods: something goes into these that cannot be put back");
        }
        for thread in Thread::others() {
            // (Those that stand still already began in one too.)
            if reach::leads(&self.process, thread.began()).is_some() && !self.threads.iter().any(|t| t.id == thread.id) {
                let _ = self.stop(thread);
            }
        }
        let mut put_back = 0;
        for edit in edits {
            // (One by one: another may change meanwhile, and only what was written comes back later.)
            if write(std::slice::from_ref(&edit)) == Ok(0) {
                // (The mod's last change of a place is the one that comes back.)
                self.edits.retain(|e| e.at != edit.at);
                self.edits.push(edit);
                put_back += 1;
            }
        }
        for p in windows {
            // SAFETY: the procedure of the window's own class.
            unsafe { SetWindowLongPtrW(p.window as HWND, GWLP_WNDPROC, p.own) };
            self.procedures.retain(|q| q.window != p.window);
            self.procedures.push(p);
            put_back += 1;
        }
        put_back
    }

    pub(super) fn wake(self) {
        watch::look(&self.process.mods, false);
        let back: Vec<Edit> = self.edits.into_iter().map(|e| Edit { now: e.then, then: e.now, ..e }).collect();
        match write(&back) {
            Ok(0) => {}
            // (The online client may have changed the same place after us.)
            Ok(left) => tracing::warn!(left, "mods: some of what they had in the game does not come back before its next start"),
            Err(why) => tracing::warn!(why, "mods: they stay asleep until the game's next start"),
        }
        // SAFETY: windows and threads as they were found; one that has gone is passed over.
        unsafe {
            for p in self.procedures {
                if GetWindowLongPtrW(p.window as HWND, GWLP_WNDPROC) == p.own {
                    SetWindowLongPtrW(p.window as HWND, GWLP_WNDPROC, p.mods);
                }
            }
            for thread in &self.threads {
                ResumeThread(thread.handle);
            }
            for window in self.hidden {
                ShowWindowAsync(window as HWND, SW_SHOWNA);
            }
        }
    }
}

impl Library {
    pub(super) fn name(&self) -> String {
        self.path.file_stem().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default()
    }
}


#[cfg(test)]
#[path = "silence_tests.rs"]
mod tests;
