//! Names what holds a list translation up (`LARP_BLOCKED=0`: off).
//!
//! Driving fast through Vice City, translations of about 90 calls took 20 to
//! 68 ms while their thread ran for 0.6 ms: it stood at something, and the title
//! at it. A thread of ours looks every few milliseconds whether a translation
//! has gone on for [`LONG_MS`] without running. Then it takes the stack of every
//! thread of the process once, the held one first, and logs them by function,
//! so the log shows both who waits and who works or holds meanwhile. At most
//! [`MOST`] times a run and [`APART_MS`] apart, so that they cover a drive and
//! not only its first minute, and only with the world drawn.
//!
//! A thread is stopped only while its registers and the top of its stack are
//! copied. Unwinding, which can take locks the thread may hold, is done on the
//! copy once it runs again.

use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::Relaxed};

const SLOTS: usize = 32;
const LONG_MS: u64 = 12;
const APART_MS: u64 = 45_000;
const MOST: u32 = 16;

/// Per translating thread, when its chunk began (ms, 0: none) and its id.
static SINCE: [AtomicU64; SLOTS] = [const { AtomicU64::new(0) }; SLOTS];
static THREAD: [AtomicU32; SLOTS] = [const { AtomicU32::new(0) }; SLOTS];

/// Translating thread `slot` begins a chunk.
#[inline]
pub(crate) fn begins(slot: usize) {
    if let (Some(since), Some(thread)) = (SINCE.get(slot), THREAD.get(slot)) {
        if thread.load(Relaxed) == 0 {
            thread.store(crate::host::thread_id(), Relaxed);
        }
        since.store(crate::host::now_ms().max(1), Relaxed);
    }
}

#[inline]
pub(crate) fn ends(slot: usize) {
    if let Some(since) = SINCE.get(slot) {
        since.store(0, Relaxed);
    }
}

pub(crate) fn start() {
    #[cfg(all(windows, target_arch = "x86_64", not(test)))]
    {
        if !crate::enabled_by_default("LARP_BLOCKED") {
            return;
        }
        if let Err(error) = std::thread::Builder::new().name("larp-blocked".into()).spawn(watch::run) {
            tracing::warn!(%error, "held translations: no thread to look for them");
        }
    }
}

#[cfg(all(windows, target_arch = "x86_64"))]
#[cfg_attr(test, allow(dead_code))]
mod watch {
    use super::*;
    use std::collections::BTreeMap;
    use std::time::Duration;
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE, LocalFree};
    use windows_sys::Win32::System::Diagnostics::Debug::*;
    use windows_sys::Win32::System::Diagnostics::ToolHelp::*;
    use windows_sys::Win32::System::Threading::*;

    /// Draws in a second that only the world makes.
    const WORLD_DRAWS: u64 = 40_000;
    /// The stack copied of a thread, and zeros behind it for an unwind step that
    /// reaches past the copy.
    const COPIED: usize = 48 << 10;
    const PAST: usize = 1 << 20;
    const FRAMES: usize = 28;
    const SHOWN: usize = 20;
    /// Cycles in 2 ms under which a thread is not running.
    const STANDS: u64 = 1_000_000;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn QueryThreadCycleTime(thread: HANDLE, cycles: *mut u64) -> i32;
    }

    #[repr(C, align(16))]
    struct Aligned(CONTEXT);

    struct Thread(HANDLE);

    impl Thread {
        fn open(id: u32) -> Option<Thread> {
            // SAFETY: opens a thread by id. Closed on drop.
            let thread = unsafe { OpenThread(THREAD_SUSPEND_RESUME | THREAD_GET_CONTEXT | THREAD_QUERY_INFORMATION, 0, id) };
            (!thread.is_null()).then_some(Thread(thread))
        }

        fn cycles(&self) -> Option<u64> {
            let mut cycles = 0;
            // SAFETY: an open thread and a writable output.
            (unsafe { QueryThreadCycleTime(self.0, &mut cycles) } != 0).then_some(cycles)
        }

        fn name(&self) -> String {
            let mut name = std::ptr::null_mut();
            // SAFETY: the system allocates the string, freed here.
            unsafe {
                if GetThreadDescription(self.0, &mut name) < 0 || name.is_null() {
                    return String::new();
                }
                let text = wide(name);
                LocalFree(name.cast());
                text
            }
        }
    }

    impl Drop for Thread {
        fn drop(&mut self) {
            // SAFETY: opened in `open`.
            unsafe { CloseHandle(self.0) };
        }
    }

    /// # Safety
    /// `text` is null or a terminated UTF-16 string.
    unsafe fn wide(text: *const u16) -> String {
        if text.is_null() {
            return String::new();
        }
        // SAFETY: the caller's.
        unsafe {
            let len = (0..).take_while(|&i| *text.add(i) != 0).count();
            String::from_utf16_lossy(std::slice::from_raw_parts(text, len))
        }
    }

    fn threads() -> Vec<u32> {
        let mut ids = Vec::new();
        // SAFETY: a snapshot of the system's threads, closed below.
        unsafe {
            let (me, process) = (GetCurrentThreadId(), GetCurrentProcessId());
            let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0);
            if snapshot == INVALID_HANDLE_VALUE {
                return ids;
            }
            let mut entry: THREADENTRY32 = std::mem::zeroed();
            entry.dwSize = size_of::<THREADENTRY32>() as u32;
            let mut more = Thread32First(snapshot, &mut entry) != 0;
            while more {
                if entry.th32OwnerProcessID == process && entry.th32ThreadID != me {
                    ids.push(entry.th32ThreadID);
                }
                more = Thread32Next(snapshot, &mut entry) != 0;
            }
            CloseHandle(snapshot);
        }
        ids
    }

    /// The thread's return addresses. `stack` is `COPIED + PAST` bytes, zero but
    /// for the copy, which is zeroed again.
    fn frames(thread: &Thread, stack: &mut [u64]) -> Vec<u64> {
        // SAFETY: zeroed is a valid CONTEXT.
        let mut context: Box<Aligned> = Box::new(Aligned(unsafe { std::mem::zeroed() }));
        context.0.ContextFlags = CONTEXT_FULL_AMD64;
        let mut got = 0usize;
        // SAFETY: another thread of ours, stopped only for these calls, which
        // allocate nothing here. The read stops at the stack's end by itself.
        let known = unsafe {
            if SuspendThread(thread.0) == u32::MAX {
                return Vec::new();
            }
            let known = GetThreadContext(thread.0, &mut context.0) != 0;
            if known {
                let at = context.0.Rsp as usize;
                // Page by page: the last ones may lie past the stack.
                while got < COPIED {
                    let part = (4096 - (at + got) % 4096).min(COPIED - got);
                    let to = stack.as_mut_ptr().cast::<u8>().add(got).cast();
                    if ReadProcessMemory(GetCurrentProcess(), (at + got) as *const _, to, part, std::ptr::null_mut()) == 0 {
                        break;
                    }
                    got += part;
                }
            }
            ResumeThread(thread.0);
            known
        };
        let mut found = Vec::new();
        if known && got >= 8 && context.0.Rsp.is_multiple_of(8) {
            let old = context.0.Rsp;
            let new = stack.as_ptr() as u64;
            let moved = |v: u64| if v >= old && v - old < (COPIED + PAST / 2) as u64 { v - old + new } else { v };
            // What points into the stack points into the copy from here on.
            for word in &mut stack[..got / 8] {
                *word = moved(*word);
            }
            let c = &mut context.0;
            for r in [
                &mut c.Rsp, &mut c.Rbp, &mut c.Rbx, &mut c.Rsi, &mut c.Rdi, &mut c.R12, &mut c.R13, &mut c.R14, &mut c.R15,
            ] {
                *r = moved(*r);
            }
            walk(&mut context, new, got as u64, &mut found);
        }
        stack[..COPIED / 8].fill(0);
        found
    }

    fn walk(context: &mut Aligned, stack: u64, len: u64, found: &mut Vec<u64>) {
        let context = &mut context.0;
        for _ in 0..FRAMES {
            if context.Rip == 0 {
                return;
            }
            found.push(context.Rip);
            let at = context.Rsp.wrapping_sub(stack);
            if at.saturating_add(8) > len || !at.is_multiple_of(8) {
                return;
            }
            let mut image = 0;
            // SAFETY: a lookup by address.
            let entry = unsafe { RtlLookupFunctionEntry(context.Rip, &mut image, std::ptr::null_mut()) };
            if entry.is_null() {
                // A leaf: its return address is on top.
                // SAFETY: inside the copy, checked above.
                context.Rip = unsafe { *(context.Rsp as *const u64) };
                context.Rsp += 8;
            } else {
                let (mut data, mut frame) = (std::ptr::null_mut(), 0);
                // SAFETY: `entry` belongs to `image`. The context is ours and its
                // stack is the copy with zeros behind it.
                unsafe {
                    RtlVirtualUnwind(
                        UNW_FLAG_NHANDLER, image, context.Rip, entry, context, &mut data, &mut frame, std::ptr::null_mut(),
                    )
                };
            }
        }
    }

    /// The functions of `pc`s, from the program's own symbol file where there is
    /// one, else by module.
    struct Symbols(HANDLE);

    impl Symbols {
        fn open() -> Symbols {
            // SAFETY: the symbol calls are made by this thread only.
            unsafe {
                let process = GetCurrentProcess();
                // Undecorated names, loaded when first asked for, with lines, no dialogs.
                SymSetOptions(0x2 | 0x4 | 0x10 | 0x200 | 0x8_0000);
                let folder = std::env::current_exe().ok().and_then(|p| p.parent().map(|p| p.to_path_buf())).unwrap_or_default();
                let folder: Vec<u16> = folder.to_string_lossy().encode_utf16().chain([0]).collect();
                SymInitializeW(process, folder.as_ptr(), 1);
                Symbols(process)
            }
        }

        fn name(&self, pc: u64, top: bool) -> String {
            const NAME: usize = 400;
            #[repr(C)]
            struct Symbol {
                info: SYMBOL_INFOW,
                name: [u16; NAME],
            }
            // A return address is past its call.
            let pc = if top { pc } else { pc - 1 };
            // SAFETY: sized structures with room for the name behind the first.
            unsafe {
                let mut symbol: Symbol = std::mem::zeroed();
                symbol.info.SizeOfStruct = size_of::<SYMBOL_INFOW>() as u32;
                symbol.info.MaxNameLen = NAME as u32 - 1;
                let mut past = 0;
                if SymFromAddrW(self.0, pc, &mut past, &mut symbol.info) == 0 {
                    return format!("{pc:#x}");
                }
                let mut name = wide((&raw const symbol.info.Name).cast());
                // Rust's hash and paths say nothing here.
                if let Some(at) = name.rfind("::h").filter(|&at| name.len() - at == 19) {
                    name.truncate(at);
                }
                let mut line: IMAGEHLP_LINEW64 = std::mem::zeroed();
                line.SizeOfStruct = size_of::<IMAGEHLP_LINEW64>() as u32;
                let mut column = 0;
                if SymGetLineFromAddrW64(self.0, pc, &mut column, &mut line) != 0 {
                    let file = wide(line.FileName);
                    let file = file.rsplit(['\\', '/']).next().unwrap_or_default();
                    format!("{name} ({file}:{})", line.LineNumber)
                } else {
                    format!("{name}+{past:#x}")
                }
            }
        }
    }

    impl Drop for Symbols {
        fn drop(&mut self) {
            // SAFETY: opened by this thread.
            unsafe { SymCleanup(self.0) };
        }
    }

    /// A translating thread that stands in a chunk begun over [`LONG_MS`] ago.
    fn held(seen: &mut [u64; SLOTS]) -> Option<(usize, u32, u64)> {
        let now = crate::host::now_ms();
        for slot in 0..SLOTS {
            let since = SINCE[slot].load(Relaxed);
            if since == 0 || since == seen[slot] || now.saturating_sub(since) < LONG_MS {
                continue;
            }
            seen[slot] = since;
            let id = THREAD[slot].load(Relaxed);
            let Some(thread) = Thread::open(id) else { continue };
            let Some(before) = thread.cycles() else { continue };
            std::thread::sleep(Duration::from_millis(2));
            let Some(after) = thread.cycles() else { continue };
            if SINCE[slot].load(Relaxed) == since && after.saturating_sub(before) < STANDS {
                return Some((slot, id, now - since));
            }
        }
        None
    }

    pub(super) fn run() {
        let priority = |level| {
            // SAFETY: this thread's own pseudo-handle.
            unsafe { SetThreadPriority(GetCurrentThread(), level) };
        };
        // It has to run when nothing else gets to.
        priority(THREAD_PRIORITY_HIGHEST);
        let mut stack = vec![0u64; (COPIED + PAST) / 8];
        let mut seen = [0u64; SLOTS];
        let mut ids = Vec::new();
        let (mut looked, mut drawn, mut world, mut next, mut times) = (0u64, 0u64, 0u64, 0u64, 0u32);
        while times < MOST {
            std::thread::sleep(Duration::from_millis(4));
            let now = crate::host::now_ms();
            if now.saturating_sub(looked) >= 1000 {
                let draws = crate::draw::drawn();
                world = if draws.saturating_sub(drawn) >= WORLD_DRAWS { world + 1 } else { 0 };
                (drawn, looked) = (draws, now);
                if world != 0 && (ids.is_empty() || world.is_multiple_of(10)) {
                    ids = threads();
                }
            }
            // The first seconds of the world load everything at once.
            if world < 8 || now < next {
                continue;
            }
            let Some((slot, id, ms)) = held(&mut seen) else { continue };
            let mut order = vec![id];
            order.extend(THREAD.iter().map(|t| t.load(Relaxed)).filter(|&t| t != 0 && t != id));
            let rest: Vec<u32> = ids.iter().copied().filter(|t| !order.contains(t)).collect();
            order.extend(rest);
            let mut taken = Vec::with_capacity(order.len());
            for id in order {
                if let Some(thread) = Thread::open(id) {
                    let found = frames(&thread, &mut stack);
                    taken.push((id, thread.name(), found));
                }
            }
            let took = crate::host::now_ms() - now;
            let since = SINCE[slot].load(Relaxed);
            times += 1;
            next = now + APART_MS;
            // Naming them is no hurry and must not cost the title a frame.
            priority(THREAD_PRIORITY_LOWEST);
            report(times, ms, took, since != 0 && since == seen[slot], taken);
            priority(THREAD_PRIORITY_HIGHEST);
        }
    }

    fn report(number: u32, ms: u64, took: u64, still: bool, taken: Vec<(u32, String, Vec<u64>)>) {
        let symbols = Symbols::open();
        let mut names = BTreeMap::<(u64, bool), String>::new();
        let mut groups: Vec<(Vec<String>, Vec<String>)> = Vec::new();
        for (id, name, pcs) in taken {
            let stack: Vec<String> = pcs
                .iter()
                .enumerate()
                .take(SHOWN)
                .map(|(i, &pc)| names.entry((pc, i == 0)).or_insert_with(|| symbols.name(pc, i == 0)).clone())
                .collect();
            let who = if name.is_empty() { id.to_string() } else { format!("{name} {id}") };
            match groups.iter_mut().find(|(s, _)| *s == stack) {
                Some((_, threads)) => threads.push(who),
                None => groups.push((stack, vec![who])),
            }
        }
        tracing::info!(
            number,
            held_ms = ms,
            taken_in_ms = took,
            still_held_after = still,
            stacks = groups.len(),
            "held translation (LARP_BLOCKED): the first thread stands in a translation; what every thread does meanwhile"
        );
        for (stack, threads) in groups {
            let more = threads.len().saturating_sub(4);
            let more = if more > 0 { format!(" and {more} more") } else { String::new() };
            tracing::info!("held translation {number}: [{}{more}] {}", threads[..threads.len().min(4)].join(", "), stack.join(" < "));
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[inline(never)]
        fn a_thread_that_stands(told: &std::sync::mpsc::Sender<u32>, go: &std::sync::mpsc::Receiver<()>) {
            told.send(crate::host::thread_id()).unwrap();
            let _ = go.recv();
            std::hint::black_box(told);
        }

        #[test]
        fn a_standing_thread_is_unwound_from_a_copy_of_its_stack() {
            let (told, id) = std::sync::mpsc::channel();
            let (go, wait) = std::sync::mpsc::channel();
            let worker = std::thread::Builder::new()
                .name("stands".into())
                .spawn(move || a_thread_that_stands(&told, &wait))
                .unwrap();
            let id = id.recv().unwrap();
            std::thread::sleep(Duration::from_millis(50));
            assert!(threads().contains(&id));
            let thread = Thread::open(id).unwrap();
            assert_eq!(thread.name(), "stands");
            let before = thread.cycles().unwrap();
            let mut stack = vec![0u64; (COPIED + PAST) / 8];
            let found = frames(&thread, &mut stack);
            assert!(found.len() >= 4, "{found:x?}");
            assert!(stack.iter().all(|&w| w == 0));
            assert_eq!(found, frames(&thread, &mut stack), "the same place twice");
            assert!(thread.cycles().unwrap() - before < STANDS * 100);
            let symbols = Symbols::open();
            let names: Vec<String> = found.iter().enumerate().map(|(i, &pc)| symbols.name(pc, i == 0)).collect();
            assert!(names.iter().all(|n| !n.is_empty()));
            go.send(()).unwrap();
            worker.join().unwrap();
        }
    }
}
