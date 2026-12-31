//! The library the game's PC program begins in (`hustler_pc::system::program`, docs/PC_SYSTEM.md): Windows starts the program, whose first
//! instruction jumps to [`hustler_start`].

/// Memory for our own code: every thread takes it from a store of its own, so the threads that record, read files and make pipelines do not wait for
/// each other. (The engine has its own ways; what it asks the C library for is Windows'.)
#[global_allocator]
static MEMORY: mimalloc::MiMalloc = mimalloc::MiMalloc;

unsafe extern "C" {
    // (Of the library the crate brings along, which has no name for it. The numbers are those of its version 3: look at them with every new one.)
    fn mi_option_set_default(option: i32, value: std::ffi::c_long);
}

/// The program's beginning: ours is set up on this thread, then it goes on at the game's own beginning, with the stack as Windows gave it.
///
/// # Safety
/// Only the program's first instruction may go here.
#[unsafe(no_mangle)]
#[unsafe(naked)]
pub unsafe extern "system" fn hustler_start() {
    core::arch::naked_asm!("sub rsp, 40", "call {begin}", "add rsp, 40", "jmp rax", begin = sym begin)
}

/// How far down the figures go in the upper right corner of the picture, for the client of a server, which has its list of players there
/// (`hustler_pc::panels::figures_bottom`).
#[unsafe(no_mangle)]
pub extern "C" fn gta6_figures_bottom() -> i32 {
    hustler_pc::panels::figures_bottom()
}

/// The corner the figures are in (0 upper left, 1 upper right, 2 lower left, 3 lower right; -1: there are none), and where they end towards the
/// middle of the picture, in thousandths of its height. The client puts its own panels after them.
#[unsafe(no_mangle)]
pub extern "C" fn gta6_figures_place() -> i32 {
    hustler_pc::panels::figures_place()
}

#[unsafe(no_mangle)]
pub extern "C" fn gta6_figures_extent() -> i32 {
    hustler_pc::panels::figures_extent()
}

/// The corner the player chose for the client's list of players (0) and for its panel about the server (1).
#[unsafe(no_mangle)]
pub extern "C" fn gta6_online_hud(which: i32) -> i32 {
    hustler_pc::panels::online_corner(which)
}

/// How many milliseconds ago the player last asked the game for its hidden HUD, with any pad or key; -1: not yet.
#[unsafe(no_mangle)]
pub extern "C" fn gta6_hud_asked() -> i32 {
    hustler_pc::panels::hud_asked()
}

/// What all pads together read, for a page of a server's (`hud-kaliw/0011-controle-nas-paginas.patch` of github.com/wesmagador/gta6-mp). The answer: 0
/// none is there or it is not for the page (`to` is not written), 1 a pad, 2 a PlayStation pad.
///
/// # Safety
/// `to` is null, or has room for a pad's state in XInput's layout.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gta6_online_pad(to: *mut hustler_pc::panels::Told) -> i32 {
    let Some((pad, kind)) = hustler_pc::panels::online_pad() else {
        return 0;
    };
    if to.is_null() {
        return 0;
    }
    // SAFETY: the caller's promise.
    unsafe { to.write(pad) };
    kind
}

/// What of the pads a page keeps from the game for the next half second: 1 what moves through a menu, 2 all, 0 nothing any more.
#[unsafe(no_mangle)]
pub extern "C" fn gta6_online_keeps_pad(what: i32) {
    hustler_pc::panels::online_keeps_pad(what);
}

extern "system" fn begin() -> usize {
    /// After how many milliseconds memory given back goes back to Windows, and that a page of it only counts once it is used.
    const GOES_BACK_AFTER: i32 = 15;
    const ONLY_WHEN_USED: i32 = 40;
    // SAFETY: two options that this version has, set before anything else is asked of it.
    unsafe {
        mi_option_set_default(GOES_BACK_AFTER, 200);
        mi_option_set_default(ONLY_WHEN_USED, 1);
    }
    hustler_pc::start::begin()
}
