//! `LARP_PC_BUSY=1`: where in the program the processors' time goes, for the log.
//!
//! Some fifty times in a second a thread of ours looks where each of the threads that have something to do just is, and every half minute the log says in
//! which functions they were found the most. To be looked at, a thread is held for some microseconds. While it is, nothing here may ask for memory or
//! for a lock, for the one held may have it: what was seen is put into a place that was made before, and worked out after.
//!
//! The functions are named by where they begin in their module, which is what a disassembly shows. A thread found in a system call counts apart: it
//! sleeps there or the system works for it, which cannot be told from here (how much the system worked is in the head line).
use std::collections::HashMap;
use std::ffi::c_void;
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{CloseHandle, FILETIME, HANDLE, LocalFree};
use windows_sys::Win32::System::Diagnostics::Debug::{CONTEXT, GetThreadContext, ReadProcessMemory, RtlLookupFunctionEntry};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next};
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, GetCurrentProcessId, GetCurrentThreadId, GetThreadDescription, GetThreadTimes, OpenThread, ResumeThread, SuspendThread, THREAD_GET_CONTEXT,
    THREAD_QUERY_INFORMATION, THREAD_SUSPEND_RESUME,
};

/// Between two looks, between two choices of who has something to do, and between two reports.
const LOOK: Duration = Duration::from_millis(20);
const CHOOSE: Duration = Duration::from_secs(2);
const SAY: Duration = Duration::from_secs(30);
/// Of the start, which is short, it says more: so often in the first minute.
const SAY_FIRST: Duration = Duration::from_secs(5);
const FIRST: Duration = Duration::from_secs(60);
/// Threads that ran less than so many thousandths of the time are left alone, and no more than so many are looked at.
const LITTLE: u64 = 10;
const MOST: usize = 64;
/// So many functions are named, and so many groups of threads.
const NAMED: usize = 40;
const GROUPS: usize = 12;
/// So much of a thread's stack is looked through for who called.
const STACK: usize = 64;
/// CONTEXT_CONTROL of x86-64: where it is, and where its stack is.
const CONTROL: u32 = 0x0010_0001;

struct Thread {
    id: u32,
    handle: HANDLE,
    name: String,
    /// What it had run at the last choice, in microseconds: its own code, and the system's for it.
    ran: [u64; 2],
    /// Whether it ran enough since the one before to be looked at.
    busy: bool,
}

impl Drop for Thread {
    fn drop(&mut self) {
        // SAFETY: opened by us, closed once.
        unsafe { CloseHandle(self.handle) };
    }
}

/// CONTEXT has to lie on sixteen bytes.
#[repr(align(16))]
struct Room(CONTEXT);

/// What was seen of a thread while it was held.
struct Seen {
    at: usize,
    stack: [usize; STACK],
    read: usize,
}

/// Holds a thread, sees where it is, and lets it go. (No memory, no lock and no log in here.)
fn look(thread: HANDLE, room: &mut Room, seen: &mut Seen) -> bool {
    // SAFETY: a thread of ours that is not this one; the places are our own and live through the calls.
    unsafe {
        if SuspendThread(thread) == u32::MAX {
            return false;
        }
        room.0.ContextFlags = CONTROL;
        let known = GetThreadContext(thread, &mut room.0) != 0;
        let mut read = 0;
        if known {
            // (Near its end there is less of a stack than that: then nothing is read, and nobody is known to have called.)
            ReadProcessMemory(GetCurrentProcess(), room.0.Rsp as *const c_void, seen.stack.as_mut_ptr().cast(), size_of_val(&seen.stack), &mut read);
        }
        ResumeThread(thread);
        seen.at = room.0.Rip as usize;
        seen.read = read / size_of::<usize>();
        known
    }
}

/// The function that has the code at `at`, by where it begins. (One without an entry calls nobody; it goes by its place, to sixteen bytes.)
fn function(at: usize) -> usize {
    let mut base = 0;
    // SAFETY: only looks up what the loader knows of the address.
    let entry = unsafe { RtlLookupFunctionEntry(at as u64, &mut base, std::ptr::null_mut()) };
    if entry.is_null() {
        return at & !0xf;
    }
    // SAFETY: an entry of a module that is loaded.
    base as usize + unsafe { (*entry).BeginAddress } as usize
}

/// Is the thread in a system call? (Its next instruction is the one behind `syscall`.)
fn in_system(at: usize) -> bool {
    let (mut before, mut read) = ([0u8; 2], 0);
    // SAFETY: asks for two bytes, which need not be there.
    unsafe { ReadProcessMemory(GetCurrentProcess(), (at.wrapping_sub(2)) as *const c_void, before.as_mut_ptr().cast(), 2, &mut read) };
    read == 2 && before == [0x0F, 0x05]
}

fn times(thread: HANDLE) -> [u64; 2] {
    let mut all = [FILETIME::default(); 4];
    let [born, gone, kernel, user] = &mut all;
    // SAFETY: four places of our own.
    if unsafe { GetThreadTimes(thread, born, gone, kernel, user) } == 0 {
        return [0; 2];
    }
    [all[3], all[2]].map(|t| (u64::from(t.dwHighDateTime) << 32 | u64::from(t.dwLowDateTime)) / 10)
}

fn name(thread: HANDLE) -> String {
    let mut text = std::ptr::null_mut();
    // SAFETY: the system gives a text that ends with a nought, which is given back once.
    let said = unsafe {
        if GetThreadDescription(thread, &mut text) < 0 || text.is_null() {
            return began(thread);
        }
        let len = (0..).take_while(|&i| *text.add(i) != 0).count();
        let said = String::from_utf16_lossy(std::slice::from_raw_parts(text, len));
        LocalFree(text.cast());
        said
    };
    // (Those that differ by their number only are one group.)
    let said = said.trim_end_matches(|c: char| c.is_ascii_digit() || " _-#:.[]()".contains(c));
    if said.is_empty() { began(thread) } else { said.into() }
}

/// A thread without a name is told from others by where it began.
fn began(thread: HANDLE) -> String {
    use windows_sys::Wdk::System::Threading::{NtQueryInformationThread, ThreadQuerySetWin32StartAddress};
    let mut at = 0usize;
    // SAFETY: writes one address.
    unsafe { NtQueryInformationThread(thread, ThreadQuerySetWin32StartAddress, (&raw mut at).cast(), 8, std::ptr::null_mut()) };
    format!("from {}", larp_loader::locate(at))
}

/// The threads of the program that are there, but this one.
fn there() -> Vec<u32> {
    let (mut all, mut entry) = (Vec::new(), THREADENTRY32 { dwSize: size_of::<THREADENTRY32>() as u32, ..Default::default() });
    // SAFETY: a list of the system's, walked as it wants it and closed once.
    unsafe {
        let (own, this) = (GetCurrentProcessId(), GetCurrentThreadId());
        let list = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0);
        let mut more = Thread32First(list, &mut entry) != 0;
        while more {
            if entry.th32OwnerProcessID == own && entry.th32ThreadID != this {
                all.push(entry.th32ThreadID);
            }
            entry.dwSize = size_of::<THREADENTRY32>() as u32;
            more = Thread32Next(list, &mut entry) != 0;
        }
        CloseHandle(list);
    }
    all
}

#[derive(Default)]
struct Tally {
    /// Found in a function, called from somewhere of the game's or ours (nought: the function is there itself, or nobody was found).
    at: HashMap<(usize, usize), u32>,
    /// By a group's name: found at work, found in the system, and what it ran (its own code, the system's) in microseconds.
    groups: HashMap<String, ([u32; 2], [u64; 2])>,
    looks: u32,
}

struct Sampler {
    threads: Vec<Thread>,
    /// The game's image and this program's: who called is looked for there.
    ours: Vec<std::ops::Range<usize>>,
    tally: Tally,
    chosen: Instant,
    room: Box<Room>,
    seen: Box<Seen>,
}

impl Sampler {
    fn new(ours: Vec<std::ops::Range<usize>>) -> Sampler {
        // SAFETY: plain numbers.
        let room = Box::new(Room(unsafe { std::mem::zeroed() }));
        Sampler { threads: Vec::new(), ours, tally: Tally::default(), chosen: Instant::now(), room, seen: Box::new(Seen { at: 0, stack: [0; STACK], read: 0 }) }
    }

    /// Who has something to do.
    fn choose(&mut self) {
        let took = std::mem::replace(&mut self.chosen, Instant::now()).elapsed().as_micros() as u64;
        let there = there();
        self.threads.retain(|t| there.contains(&t.id));
        for t in &mut self.threads {
            let now = times(t.handle);
            let ran = [0, 1].map(|i| now[i].saturating_sub(t.ran[i]));
            t.ran = now;
            t.busy = (ran[0] + ran[1]) * 1000 > took * LITTLE;
            let group = &mut self.tally.groups.entry(t.name.clone()).or_default().1;
            (0..2).for_each(|i| group[i] += ran[i]);
        }
        for id in there {
            if self.threads.iter().all(|t| t.id != id) {
                // SAFETY: a thread of this program, or nothing when it is gone.
                let handle = unsafe { OpenThread(THREAD_GET_CONTEXT | THREAD_SUSPEND_RESUME | THREAD_QUERY_INFORMATION, 0, id) };
                if !handle.is_null() {
                    self.threads.push(Thread { id, handle, name: name(handle), ran: times(handle), busy: false });
                }
            }
        }
    }

    fn look(&mut self) {
        self.tally.looks += 1;
        for t in self.threads.iter().filter(|t| t.busy).take(MOST) {
            if !look(t.handle, &mut self.room, &mut self.seen) {
                continue;
            }
            let at = self.seen.at;
            let system = in_system(at);
            if let Some(group) = self.tally.groups.get_mut(&t.name) {
                group.0[usize::from(system)] += 1;
            }
            if !system {
                let ours = |at: usize| self.ours.iter().any(|r| r.contains(&at));
                // (What looks like a way back there may be left from an earlier call: it is a hint.)
                let by = if ours(at) { 0 } else { self.seen.stack[..self.seen.read].iter().copied().find(|&at| ours(at)).map_or(0, function) };
                *self.tally.at.entry((function(at), by)).or_default() += 1;
            }
        }
    }

    /// What was found since the last time.
    fn report(&mut self, over: Duration) -> Vec<String> {
        let tally = std::mem::take(&mut self.tally);
        let (all, micros) = (tally.at.values().sum::<u32>().max(1), over.as_micros().max(1) as f64);
        let share = |n: u32| 100.0 * f64::from(n) / f64::from(all);
        let mut groups: Vec<_> = tally.groups.into_iter().collect();
        groups.sort_by_key(|(_, (_, ran))| std::cmp::Reverse(ran[0] + ran[1]));
        let ran = [0, 1].map(|i| groups.iter().map(|(_, (_, ran))| ran[i]).sum::<u64>() as f64 / micros);
        let mut lines = vec![format!("busy: {:.2} processors in the program's code and {:.2} in the system's; {} looks found a thread at work {all} times", ran[0], ran[1], tally.looks)];
        for (name, (found, ran)) in groups.iter().take(GROUPS).filter(|(_, (_, ran))| ran[0] + ran[1] > 0) {
            lines.push(format!("busy: threads \"{name}\": {:.2} + {:.2} processors; found at work {} times, in the system {}", ran[0] as f64 / micros, ran[1] as f64 / micros, found[0], found[1]));
        }
        let mut modules: HashMap<String, u32> = HashMap::new();
        for ((at, _), n) in &tally.at {
            *modules.entry(larp_loader::locate(*at).split('+').next().unwrap_or_default().to_owned()).or_default() += n;
        }
        let mut modules: Vec<_> = modules.into_iter().collect();
        modules.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
        lines.push(format!("busy: by module: {}", modules.iter().take(GROUPS).map(|(name, n)| format!("{name} {:.1} %", share(*n))).collect::<Vec<_>>().join(", ")));
        let mut at: Vec<_> = tally.at.into_iter().collect();
        at.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
        for ((at, by), n) in at.into_iter().take(NAMED) {
            let by = if by == 0 { String::new() } else { format!(" for {}", larp_loader::locate(by)) };
            lines.push(format!("busy: {:.1} % {}{by}", share(n), larp_loader::locate(at)));
        }
        lines
    }
}

/// Where a module lies whose code or handle this is.
fn module(at: usize) -> Option<std::ops::Range<usize>> {
    let mut base = 0;
    // SAFETY: as in `function`.
    if unsafe { RtlLookupFunctionEntry(at as u64, &mut base, std::ptr::null_mut()) }.is_null() {
        return None;
    }
    Some(image(base as usize))
}

fn image(base: usize) -> std::ops::Range<usize> {
    // SAFETY: a module that is loaded begins with its headers: the size of the whole stands in the optional one.
    let size = unsafe {
        let headers = base + (base as *const u8).add(0x3C).cast::<u32>().read_unaligned() as usize;
        ((headers + 0x18 + 0x38) as *const u32).read_unaligned()
    };
    base..base + size as usize
}

/// Begins to look, if it was asked for. `base`: the game's image.
pub(crate) fn begin(base: usize) {
    if !std::env::var("LARP_PC_BUSY").is_ok_and(|v| v.trim() == "1") {
        return;
    }
    let ours = [Some(image(base)), module(begin as *const () as usize)].into_iter().flatten().collect();
    let begun = std::thread::Builder::new().name("pc-busy".into()).spawn(move || {
        let mut sampler = Sampler::new(ours);
        sampler.choose();
        let (mut said, mut chosen) = (Instant::now(), Instant::now());
        let begun = said;
        loop {
            std::thread::sleep(LOOK);
            sampler.look();
            if chosen.elapsed() >= CHOOSE {
                sampler.choose();
                chosen = Instant::now();
            }
            if said.elapsed() >= if begun.elapsed() < FIRST { SAY_FIRST } else { SAY } {
                let over = std::mem::replace(&mut said, Instant::now()).elapsed();
                sampler.report(over).iter().for_each(|line| tracing::info!("{line}"));
            }
        }
    });
    match begun {
        Ok(_) => tracing::info!("busy: looks where the processors' time goes, which costs a little of it"),
        Err(e) => tracing::warn!("busy: {e}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

    #[inline(never)]
    fn spins(until: &AtomicBool) -> u64 {
        let mut n = 0u64;
        while !until.load(Relaxed) {
            n = std::hint::black_box(n.wrapping_mul(31).wrapping_add(7));
        }
        n
    }

    #[test]
    fn a_thread_at_work_is_found_where_it_works() {
        let over = Arc::new(AtomicBool::new(false));
        let theirs = over.clone();
        let works = std::thread::Builder::new().name("a worker 12".into()).spawn(move || spins(&theirs)).unwrap();
        let mut sampler = Sampler::new(module(spins as *const () as usize).into_iter().collect());
        let begun = Instant::now();
        sampler.choose();
        std::thread::sleep(Duration::from_millis(300));
        sampler.choose();
        for _ in 0..50 {
            sampler.look();
            std::thread::sleep(Duration::from_millis(1));
        }
        let found: u32 = sampler.tally.at.iter().filter(|((at, _), _)| *at == function(spins as *const () as usize)).map(|(_, n)| n).sum();
        let group = sampler.tally.groups["a worker"];
        let lines = sampler.report(begun.elapsed());
        over.store(true, Relaxed);
        works.join().unwrap();
        assert!(found >= 40 && group.0[0] >= 40 && group.1[0] > 0, "{found} {group:?} {lines:#?}");
        assert!(lines.iter().any(|line| line.contains("threads \"a worker\"")), "{lines:#?}");
    }
}
