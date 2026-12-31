// Kaliw, 2026-12-30: GPL-3.0-or-later.
//! The game goes from its start screen to the last save with nothing pressed (`LARP_SKIP_PLAYER_INPUTS=0`: it waits for a key, as the console's).
//! It is Geofferey's Skip Player Inputs 1.0.2 (github.com/Geofferey/larp-skip-player-inputs, `b701de9`, GPL-3.0-or-later) as a part of the
//! program: the same steps at the same places, without its DLL, its watch for the title and its log.
//!
//! The main loop's call of the game's update, once a frame, passes through us. While the screen with "ACCOUNT PICKER" and "PLAYER" is up, we ask
//! its layer whether it takes a transition ([`transition::accepting`]) and start the one into the game, as the layer does after a press. From
//! then on the first pad that waits for a player goes to player 1 ([`assign`]), or the game says that no controller is connected.
//! No input is made. All code these steps rely on is compared before anything is written.
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, AtomicUsize, Ordering::*};
use std::sync::OnceLock;
use std::time::Instant;

use windows_sys::Win32::System::Diagnostics::Debug::FlushInstructionCache;
use windows_sys::Win32::System::Memory::{
    MEM_COMMIT, MEM_RESERVE, PAGE_EXECUTE_READ, PAGE_READWRITE, VirtualAlloc, VirtualProtect,
};
use windows_sys::Win32::System::Threading::GetCurrentProcess;

mod assign;
mod boot_flow;
mod transition;
mod ui;

/// BLAKE3 of build 1.0.2.1's image, the only build the places are of.
const RETAIL_BUILD: &str = "b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93";

/// `call` the game's update, in the main loop.
const CALL: usize = 0x0011_f744;
const CALL_CODE: [u8; 5] = [0xE8, 0xB7, 0x7F, 0x13, 0x02];
const UPDATE: usize = 0x0225_7700;
const UPDATE_CODE: [u8; 16] = [0x56, 0x48, 0x83, 0xEC, 0x30, 0xC5, 0xF8, 0x29, 0x74, 0x24, 0x20, 0x80, 0x3D, 0xC3, 0xC7, 0x1F];

/// Only for the log: a screen still up this long after its transition began.
const LATE_MS: u64 = 5000;
/// A screen that takes no transition for so long is shown: somebody may have to press a key.
const HIDDEN_MS: u64 = 10_000;
/// How long after the transition a pad is waited for.
const PAD_WITHIN_MS: u64 = 30_000;

static BASE: AtomicUsize = AtomicUsize::new(0);
static SIZE: AtomicUsize = AtomicUsize::new(0);
/// The screen: waited for, on its way out, done with.
const WAITING: u8 = 0;
const LEAVING: u8 = 1;
const DONE: u8 = 2;
static SCREEN: AtomicU8 = AtomicU8::new(WAITING);
static UP_AT: AtomicU64 = AtomicU64::new(0);
static LEFT_AT: AtomicU64 = AtomicU64::new(0);
static BOOT_SEEN: AtomicBool = AtomicBool::new(false);
/// The screen is up, and nobody has to see it.
static HIDDEN: AtomicBool = AtomicBool::new(false);
/// A pad is waited for.
static PAD: AtomicBool = AtomicBool::new(false);

fn now() -> u64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_millis() as u64
}

/// Runs `hook`, with the registers of a call's arguments kept, then goes on to `target` as if called itself.
///
/// ```text
/// push rcx, rdx, r8, r9 ; sub rsp, 0x68      ; aligned, 0x20 for the callee, then xmm0-3
/// movups [rsp+0x20..0x50], xmm0-3 ; mov rax, hook ; call rax ; movups xmm0-3, [rsp+0x20..0x50]
/// add rsp, 0x68 ; pop r9, r8, rdx, rcx ; jmp [rip+0] ; target
/// ```
fn trampoline(hook: usize, target: usize) -> Vec<u8> {
    const VECTORS: [(u8, u8); 4] = [(0x44, 0x20), (0x4C, 0x30), (0x54, 0x40), (0x5C, 0x50)];
    let mut c = vec![0x51, 0x52, 0x41, 0x50, 0x41, 0x51, 0x48, 0x83, 0xEC, 0x68];
    c.extend(VECTORS.iter().flat_map(|&(register, at)| [0x0F, 0x11, register, 0x24, at]));
    c.extend([0x48, 0xB8]);
    c.extend((hook as u64).to_le_bytes());
    c.extend([0xFF, 0xD0]);
    c.extend(VECTORS.iter().flat_map(|&(register, at)| [0x0F, 0x10, register, 0x24, at]));
    c.extend([0x48, 0x83, 0xC4, 0x68, 0x41, 0x59, 0x41, 0x58, 0x5A, 0x59]);
    c.extend([0xFF, 0x25, 0, 0, 0, 0]);
    c.extend((target as u64).to_le_bytes());
    c
}

/// `code` in a page of its own that can run. Never freed.
fn runnable(code: &[u8]) -> Option<usize> {
    let mut old = 0;
    // SAFETY: a fresh page, larger than the code.
    unsafe {
        let page = VirtualAlloc(std::ptr::null(), 0x1000, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE);
        if page.is_null() || code.len() > 0x1000 {
            return None;
        }
        std::ptr::copy_nonoverlapping(code.as_ptr(), page.cast(), code.len());
        if VirtualProtect(page, 0x1000, PAGE_EXECUTE_READ, &mut old) == 0 {
            return None;
        }
        FlushInstructionCache(GetCurrentProcess(), page, code.len());
        Some(page as usize)
    }
}

/// `SizeOfImage` of the program at `base`.
fn image_size(base: usize) -> Option<usize> {
    let header = base + boot_flow::read::<u32>(base + 0x3c)? as usize;
    (boot_flow::read::<[u8; 4]>(header)? == *b"PE\0\0").then(|| boot_flow::read::<u32>(header + 0x50))?.map(|size| size as usize)
}

/// # Safety
/// The title is mapped at `base` and nothing of it runs yet.
unsafe fn put(base: usize) -> Result<(), String> {
    let size = image_size(base).ok_or("no program there")?;
    for (what, right) in [
        ("the game's update", boot_flow::code_is(base + UPDATE, &UPDATE_CODE)),
        ("the start screen's transition", transition::matches(base)),
        ("the choice of player 1's controller", assign::matches(base)),
        ("the main loop's call", boot_flow::code_is(base + CALL, &CALL_CODE)),
    ] {
        if !right {
            return Err(format!("{what} is not as in this build"));
        }
    }
    BASE.store(base, Release);
    SIZE.store(size, Release);
    let through = runnable(&trampoline(frame as *const () as usize, base + UPDATE)).ok_or("no memory for the way through")?;
    // SAFETY: by contract; the way through keeps the arguments and ends in the function that was called.
    unsafe { larp_loader::call_site(base + CALL, &CALL_CODE, through) }.map_err(|e| format!("the main loop's call: {e}"))
}

fn wanted(value: Option<&str>) -> bool {
    value.is_none_or(|v| v.trim() != "0")
}

/// Without it the start screen waits for a key.
///
/// # Safety
/// The title whose original file has this hash is mapped at `base` and nothing of it runs yet.
pub unsafe fn install(blake3_hex: &str, base: usize) {
    if !wanted(std::env::var("LARP_SKIP_PLAYER_INPUTS").ok().as_deref()) {
        return tracing::info!("start screen: waits for a key (LARP_SKIP_PLAYER_INPUTS=0)");
    }
    if !blake3_hex.eq_ignore_ascii_case(RETAIL_BUILD) {
        return tracing::info!("start screen: waits for a key: not for this build of the title");
    }
    // SAFETY: by contract.
    match unsafe { put(base) } {
        Ok(()) => tracing::info!("start screen: goes on to the game by itself (LARP_SKIP_PLAYER_INPUTS=0: waits for a key)"),
        Err(why) => tracing::warn!("start screen: waits for a key: {why}"),
    }
}

/// Whether the picture is that screen, which goes by itself: whoever shows the picture leaves it black. (It takes no transition before its own opening
/// one is over, so it was there to be read for a moment.)
pub fn hides() -> bool {
    HIDDEN.load(Relaxed)
}

/// Once a frame on the title's main thread, before its update.
unsafe extern "system" fn frame() {
    let (screen, pad) = (SCREEN.load(Acquire), PAD.load(Acquire));
    if screen == DONE && !pad {
        return;
    }
    let (base, now) = (BASE.load(Acquire), now());
    if screen != DONE {
        // SAFETY: the title, on its main thread.
        let current = unsafe { boot_flow::current(base, SIZE.load(Acquire)) };
        if current.is_some() {
            BOOT_SEEN.store(true, Release);
        }
        let up = current == Some(Some(boot_flow::INITIAL_INTERACTION));
        if up && UP_AT.load(Relaxed) == 0 {
            UP_AT.store(now.max(1), Relaxed);
            tracing::info!("start screen: up, and not shown");
        }
        if screen == LEAVING { leaving(up, now) } else { waiting(base, up, current.is_none(), now) }
        HIDDEN.store(hidden(up, SCREEN.load(Acquire), now.saturating_sub(UP_AT.load(Relaxed))), Relaxed);
    }
    if PAD.load(Acquire) {
        first_pad(base, now);
    }
}

fn hidden(up: bool, screen: u8, since: u64) -> bool {
    up && (screen == LEAVING || screen == WAITING && since < HIDDEN_MS)
}

fn leaving(up: bool, now: u64) {
    let since = now.saturating_sub(LEFT_AT.load(Acquire));
    if !up {
        tracing::info!(ms = since, "start screen: gone");
        SCREEN.store(DONE, Release);
    } else if since > LATE_MS {
        tracing::warn!("start screen: still there; a key goes on as usual");
        SCREEN.store(DONE, Release);
    }
}

fn waiting(base: usize, up: bool, no_boot: bool, now: u64) {
    if !up {
        if no_boot && BOOT_SEEN.load(Acquire) {
            tracing::info!("start screen: the game went on without it");
            SCREEN.store(DONE, Release);
        }
        return;
    }
    let Some(screen) = ui::screen_with(base, base + transition::HANDLER) else { return };
    if screen.state != ui::RUNNING || !transition::accepting(screen.layer) {
        return;
    }
    // SAFETY: compared in `put`; the start screen's layer and app, which take it, on the main thread before the update.
    if !unsafe { transition::start(base, screen.layer, screen.app) } {
        tracing::warn!("start screen: it has no way into the game; a key goes on as usual");
        return SCREEN.store(DONE, Release);
    }
    tracing::info!(ms = now.saturating_sub(UP_AT.load(Relaxed)), "start screen: on to the game");
    LEFT_AT.store(now, Release);
    SCREEN.store(LEAVING, Release);
    PAD.store(true, Release);
}

fn first_pad(base: usize, now: u64) {
    if assign::pending(base).unwrap_or(0) == 0 {
        if now.saturating_sub(LEFT_AT.load(Acquire)) > PAD_WITHIN_MS {
            tracing::info!("start screen: no controller waits for a player");
            PAD.store(false, Release);
        }
        return;
    }
    // SAFETY: compared in `put`; the main thread.
    let outcome = unsafe { assign::run(base) };
    tracing::info!(?outcome, "start screen: player 1's controller");
    PAD.store(false, Release);
}

#[cfg(test)]
mod tests {
    use super::*;

    static RAN: AtomicUsize = AtomicUsize::new(0);

    extern "system" fn hook() {
        RAN.fetch_add(1, SeqCst);
    }

    extern "system" fn target(a: u64, b: u64, c: u64, d: f64) -> u64 {
        a * 1000 + b * 100 + c * 10 + d as u64
    }

    #[test]
    fn the_way_through_runs_ours_and_keeps_the_arguments() {
        let at = runnable(&trampoline(hook as *const () as usize, target as *const () as usize)).unwrap();
        // SAFETY: it goes on to `target`, with what it was called with.
        let through: extern "system" fn(u64, u64, u64, f64) -> u64 = unsafe { std::mem::transmute(at) };
        assert_eq!((through(1, 2, 3, 4.0), through(5, 6, 7, 8.0)), (1234, 5678));
        assert_eq!(RAN.load(SeqCst), 2);
    }

    #[test]
    fn the_call_is_the_updates_and_zero_turns_it_off() {
        let far = i32::from_le_bytes(CALL_CODE[1..].try_into().unwrap());
        assert_eq!((CALL + 5).wrapping_add_signed(far as isize), UPDATE);
        assert!(wanted(None) && wanted(Some("1")) && !wanted(Some(" 0 ")));
    }

    #[test]
    fn it_is_hidden_unless_a_key_is_wanted() {
        assert!(hidden(true, WAITING, 0) && hidden(true, LEAVING, 12_000));
        assert!(!hidden(false, WAITING, 0) && !hidden(false, LEAVING, 0) && !hidden(true, WAITING, HIDDEN_MS) && !hidden(true, DONE, 100));
    }

    #[test]
    fn another_program_stays_as_it_is() {
        let program = vec![0u8; 0x1000];
        // SAFETY: refused at its header, which is read only where it can be.
        assert!(unsafe { put(program.as_ptr() as usize) }.is_err());
    }
}
