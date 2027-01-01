//! Native Pause Menu lateral sidebar entry ("Configurações Avançadas")
//! for GTA VI retail build `1.0.2.1` (`b99f876b`).
//!
//! Coexists cleanly with `VISE 1.1.0`, `gta6-custom-radio.asi`, `larp_exit_game.dll`
//! and `vimp.asi`:
//! - Never touches `ReadDocument` (`0x009D_F920`) or `UiEvent` (`0x01B9_6760`).
//! - Never patches `GetText` (`0x0375_D280`) or `DictLookup` (`0x004F_FE10`) prologues;
//!   instead redirects only the single `call DictLookup` site at `0x0375_8453`,
//!   answering solely for our private hash `HASH_ADV_SETTINGS`.
//! - Leaves `SLOT_PAGE_HOST_ENTER` (`0x062F_6DA8`), `SLOT_SELECTABLE` (`0x061B_EE38`),
//!   and `SLOT_LAUNCH_NODE_EXEC` (`0x0658_E8B0`) untouched at startup so
//!   `gta6-custom-radio.asi`'s first-tick stock-slot checks pass, then lazily chains
//!   the first two slots after boot (never touching `SLOT_LAUNCH_NODE_EXEC`).
//! - Inserts the cloned button after `Settings` and after any VISE / Custom Radio rows
//!   so ordinal focus rebinding is never shifted.
//! - Clears `+0xA0` and sets bit `0x02` at `+0xAC` on the clone's own
//!   `VT_BUTTON_ACTION_BEH` so native hover/focus/press feedback runs without
//!   launching GTA VI's stock Settings screen (`Launch.Run` or `UiEvent 0x1E01`),
//!   and opens Kaliw's settings overlay on `Accept`.

use std::ffi::c_void;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use windows_sys::Win32::System::Memory::{PAGE_READWRITE, VirtualProtect};

// What it needs of the program around it: the native renderer compiles this file too
// (`native/crates/hustler-pc/src/pause.rs`).
use super::pause_host as host;

/// Retail build `1.0.2.1` (`game_scarlett_master.exe`).
pub const BUILD_HASH: &str = "b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93";

// Single `call 0x004F_FE10` inside `0x0375_8400` (verified in retail PE).
const CALL_DICT_LOOKUP_RVA: usize = 0x0375_8453;
const CALL_DICT_LOOKUP_BYTES: [u8; 5] = [0xE8, 0xB8, 0x79, 0xDA, 0xFC];
const RVA_DICT_LOOKUP: usize = 0x004F_FE10;
const VT_TEXT_OBJ: usize = 0x0650_1A20;

// Vtable pointer slots & stock targets verified on 1.0.2.1.
const SLOT_PAGE_HOST_ENTER: usize = 0x062F_6DA8;
const EXP_PAGE_HOST_ENTER: usize = 0x057E_5680;
const SLOT_SELECTABLE: usize = 0x061B_EE38;
const EXP_SELECTABLE: usize = 0x0232_C680;

// Native UI helpers (called, not hooked).
const RVA_GET_INPUT_PHASE: usize = 0x0225_3530;
const RVA_FOCUSABLE_SET_FOCUSED: usize = 0x0230_B020;
const RVA_RESOLVE_HASH: usize = 0x0001_9DA0;
const RVA_LOOKUP_UIVIEW: usize = 0x0169_DA90;
const RVA_AS_CONTAINER: usize = 0x0059_3240;
const RVA_CLONE_REGISTRY: usize = 0x0697_35F0;
const RVA_DEEP_CLONE: usize = 0x019D_49E0;
const RVA_INIT_WIDGET: usize = 0x0195_C2C0;
const RVA_ASSIGN_UNIQUE_ID: usize = 0x0066_BD60;
const RVA_INSERT_CHILD: usize = 0x0199_8580;
const RVA_DESTROY_WIDGET: usize = 0x006B_9A90;
const RVA_UITEXT_REFRESH: usize = 0x00B8_51E0;
const RVA_REKEY: usize = 0x0066_A840;

const KEY_OFFSET: usize = 0x80;
const NAME_OFFSET: usize = 0x134;

// Vtables & hashes.
const VT_LIST_PANEL: usize = 0x0631_AD00;
const VT_SIDEBAR_BUTTON: usize = 0x0631_0470;
const VT_TEXT: usize = 0x061A_2C90;
const VT_FOCUSABLE_BEH: usize = 0x061B_9AE0;
const VT_BUTTON_ACTION_BEH: usize = 0x061B_ED90;

const PAUSE_LANDING_PAGE_KEY: u32 = 0xEC21_20BE;
const SIDEBAR_STACK_PANEL_ID: u32 = 0x2482_E34C;
const HASH_SETTINGS_LABEL: u32 = 0x2226_FB22;
const HASH_RADIO: u32 = 0xC6AD_0007;

const SETTINGS_WIDGET: u32 = 0xFAD7_56AB;
/// Private label hash and widget ID for "Configurações Avançadas".
const HASH_ADV_SETTINGS: u32 = 0x4B41_4C57;
const ADV_SETTINGS_WIDGET: u32 = 0x4B41_4C58;

const HASH_MODS: u32 = 0x4B41_4C59;
const MODS_WIDGET: u32 = 0x4B41_4C5A;
const HASH_ONLINE: u32 = 0x4B41_4C5B;
const ONLINE_WIDGET: u32 = 0x4B41_4C5C;
const HASH_EXIT: u32 = 0x4B41_4C5D;
const EXIT_WIDGET: u32 = 0x4B41_4C5E;
const LABEL_UTF8: &std::ffi::CStr = c"Configurações Avançadas";

/// Owned pointer fields freed by widget/container/text destructors on 1.0.2.1.
const OWNED_WIDGET_FIELDS: [usize; 8] = [0x78, 0x90, 0xB8, 0xE8, 0xF0, 0xF8, 0x100, 0x140];
const OWNED_CONTAINER_FIELDS: [usize; 3] = [0x160, 0x170, 0x1B0];
const OWNED_TEXT_FIELDS: [usize; 2] = [0x168, 0x1B8];

#[derive(Clone, Copy)]
enum Owned {
    Clear,
    Reject,
}

const OWNED_BEHAVIOUR_FIELDS: &[(usize, &[(usize, Owned)])] = &[
    (
        0x061B_ED90,
        &[
            (0x80, Owned::Clear),
            (0x60, Owned::Reject),
            (0x68, Owned::Reject),
            (0x70, Owned::Reject),
        ],
    ),
    (
        0x061B_D1E0,
        &[
            (0x80, Owned::Clear),
            (0x1C0, Owned::Clear),
            (0xB8, Owned::Reject),
        ],
    ),
    (0x061B_0380, &[(0x50, Owned::Clear)]),
    (0x061A_9EF0, &[(0x70, Owned::Reject)]),
    (0x061B_3B00, &[(0x150, Owned::Clear)]),
];

const OWNED_WIDGET_CLASS_FIELDS: &[(usize, &[(usize, usize)])] = &[
    (0x0631_00A0, &[(0x1C8, 0x1C0), (0x1D8, 0x1D0)]),
    (0x061A_0F90, &[(0x178, 0), (0x170, 0), (0x168, 0)]),
    (0x061A_7660, &[(0x170, 0), (0x168, 0)]),
];

/// Binary-compatible `{ vtable, text_ptr }` object read by `VT_TEXT_OBJ[1]` (`0x0375_6770`).
#[repr(C)]
struct TextObject {
    vtable: AtomicUsize,
    text: AtomicUsize,
}

static ADV_TEXT_OBJ: TextObject = TextObject {
    vtable: AtomicUsize::new(0),
    text: AtomicUsize::new(0),
};
static MODS_TEXT_OBJ: TextObject = TextObject {
    vtable: AtomicUsize::new(0),
    text: AtomicUsize::new(0),
};
static ONLINE_TEXT_OBJ: TextObject = TextObject {
    vtable: AtomicUsize::new(0),
    text: AtomicUsize::new(0),
};
static EXIT_TEXT_OBJ: TextObject = TextObject {
    vtable: AtomicUsize::new(0),
    text: AtomicUsize::new(0),
};

static IMAGE_BASE: AtomicUsize = AtomicUsize::new(0);
static ARMED: AtomicBool = AtomicBool::new(false);
static CHAIN_STATE: AtomicUsize = AtomicUsize::new(0); // 0 = pending, 1 = chaining, 2 = done
static INJECT_DISABLED: AtomicBool = AtomicBool::new(false);
static FIRST_APPLIED: OnceLock<Instant> = OnceLock::new();

static ORIG_PAGE_HOST_ENTER: AtomicUsize = AtomicUsize::new(0);
static ORIG_SELECTABLE: AtomicUsize = AtomicUsize::new(0);
static MODS_ACCEPT: AtomicUsize = AtomicUsize::new(0);
static ONLINE_ACCEPT: AtomicUsize = AtomicUsize::new(0);
static EXIT_ACCEPT: AtomicUsize = AtomicUsize::new(0);
static KALIW_ACCEPT: AtomicUsize = AtomicUsize::new(0);

const CHAIN_DELAY: Duration = Duration::from_secs(6);

fn enabled_by_env() -> bool {
    match std::env::var("LARP_PAUSE_SETTINGS").ok().as_deref().map(str::trim) {
        Some("0" | "off" | "false" | "no" | "OFF" | "FALSE" | "NO") => false,
        _ => true,
    }
}

/// Arms the private label call-site before title threads start.
/// Does **not** modify `SLOT_PAGE_HOST_ENTER` or `SLOT_SELECTABLE` yet so
/// startup mod checks (such as `gta6-custom-radio.asi`) observe stock slots.
pub fn install_for(hash: &str, base: usize) {
    if !enabled_by_env() {
        tracing::info!("pause sidebar: disabled by LARP_PAUSE_SETTINGS");
        return;
    }
    if !BUILD_HASH.eq_ignore_ascii_case(hash) {
        tracing::debug!("pause sidebar: unavailable for this build");
        return;
    }
    // SAFETY: mapped retail image `1.0.2.1` before title threads run.
    let (enter_slot, sel_slot, call_bytes) = unsafe {
        (
            *((base + SLOT_PAGE_HOST_ENTER) as *const usize),
            *((base + SLOT_SELECTABLE) as *const usize),
            std::slice::from_raw_parts((base + CALL_DICT_LOOKUP_RVA) as *const u8, 5),
        )
    };
    // In the native renderer mods run before this, so one may have its own there already.
    // It is chained like one that comes later.
    if !host::MODS_RUN_BEFORE && enter_slot != base + EXP_PAGE_HOST_ENTER {
        tracing::warn!(
            slot = format_args!("{enter_slot:#x}"),
            "pause sidebar: unexpected page-host-enter slot, skipping"
        );
        return;
    }
    if !host::MODS_RUN_BEFORE && sel_slot != base + EXP_SELECTABLE {
        tracing::warn!(
            slot = format_args!("{sel_slot:#x}"),
            "pause sidebar: unexpected selectable slot, skipping"
        );
        return;
    }
    if call_bytes != CALL_DICT_LOOKUP_BYTES {
        tracing::warn!("pause sidebar: unexpected DictLookup call site bytes, skipping");
        return;
    }

    ADV_TEXT_OBJ.vtable.store(base + VT_TEXT_OBJ, Ordering::Release);
    ADV_TEXT_OBJ.text.store(LABEL_UTF8.as_ptr() as usize, Ordering::Release);
    MODS_TEXT_OBJ.vtable.store(base + VT_TEXT_OBJ, Ordering::Release);
    MODS_TEXT_OBJ.text.store(c"Mods".as_ptr() as usize, Ordering::Release);
    ONLINE_TEXT_OBJ.vtable.store(base + VT_TEXT_OBJ, Ordering::Release);
    ONLINE_TEXT_OBJ.text.store(c"Online".as_ptr() as usize, Ordering::Release);
    EXIT_TEXT_OBJ.vtable.store(base + VT_TEXT_OBJ, Ordering::Release);
    EXIT_TEXT_OBJ.text.store(c"Sair do jogo".as_ptr() as usize, Ordering::Release);
    IMAGE_BASE.store(base, Ordering::Release);

    // SAFETY: verified 5-byte direct `call 0x004F_FE10` inside `0x0375_8400`,
    // before any title thread executes it.
    match unsafe {
        larp_loader::call_site(
            base + CALL_DICT_LOOKUP_RVA,
            &CALL_DICT_LOOKUP_BYTES,
            dict_lookup_call as *const () as usize,
        )
    } {
        Ok(()) => {
            ARMED.store(true, Ordering::Release);
            tracing::info!(
                "pause sidebar: armed \"Configurações Avançadas\" (lazy vtable chain for mod coexistence)"
            );
        }
        Err(error) => {
            tracing::warn!(%error, "pause sidebar: failed to redirect DictLookup call site");
        }
    }
}

/// Lazily chains `SLOT_PAGE_HOST_ENTER` and `SLOT_SELECTABLE` after startup
/// mods have completed their first-tick checks (either 6 s after the title's
/// first settings apply, or immediately when the player presses Pause/Esc/P).
pub(crate) fn maybe_chain(pause_trigger: bool) {
    if !ARMED.load(Ordering::Relaxed) || CHAIN_STATE.load(Ordering::Acquire) == 2 {
        return;
    }
    if !host::ready() {
        return;
    }
    let since = *FIRST_APPLIED.get_or_init(Instant::now);
    if !pause_trigger && since.elapsed() < CHAIN_DELAY {
        return;
    }
    if CHAIN_STATE
        .compare_exchange(0, 1, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        return;
    }
    let base = IMAGE_BASE.load(Ordering::Acquire);
    if base != 0 {
        // SAFETY: `base` is the live mapped 1.0.2.1 image; both slots are aligned qwords.
        unsafe { chain_vtable_slots(base) };
    }
    CHAIN_STATE.store(2, Ordering::Release);
}

unsafe fn swap_slot(addr: usize, replacement: usize) -> Option<usize> {
    let mut old_prot = 0u32;
    // SAFETY: `addr` is a mapped vtable pointer slot inside the title image.
    if unsafe { VirtualProtect(addr as *const c_void, size_of::<usize>(), PAGE_READWRITE, &mut old_prot) } == 0 {
        return None;
    }
    let slot = addr as *const AtomicUsize;
    // SAFETY: `addr` is now writable and naturally aligned for a pointer.
    let prev = unsafe { (*slot).swap(replacement, Ordering::AcqRel) };
    let mut restore = 0u32;
    // SAFETY: restore original page protection immediately.
    unsafe { VirtualProtect(addr as *const c_void, size_of::<usize>(), old_prot, &mut restore) };
    Some(prev)
}

unsafe fn chain_vtable_slots(base: usize) {
    // SAFETY: reading live vtable slots to preserve any mod that hooked earlier.
    let cur_enter = unsafe { *((base + SLOT_PAGE_HOST_ENTER) as *const usize) };
    let cur_sel = unsafe { *((base + SLOT_SELECTABLE) as *const usize) };
    if cur_enter == 0 || cur_sel == 0 {
        tracing::warn!("pause sidebar: null vtable slot while chaining, skipped");
        return;
    }
    // Publish originals before swapping so a concurrent call always sees a valid target.
    ORIG_PAGE_HOST_ENTER.store(cur_enter, Ordering::Release);
    ORIG_SELECTABLE.store(cur_sel, Ordering::Release);

    let hooked_enter = hook_page_enter as *const () as usize;
    let hooked_sel = hook_selectable as *const () as usize;
    // SAFETY: both slots are valid mapped vtable entries in the 1.0.2.1 image.
    let Some(prev_enter) = (unsafe { swap_slot(base + SLOT_PAGE_HOST_ENTER, hooked_enter) }) else {
        tracing::warn!("pause sidebar: VirtualProtect failed for page-host-enter slot");
        return;
    };
    ORIG_PAGE_HOST_ENTER.store(prev_enter, Ordering::Release);

    let Some(prev_sel) = (unsafe { swap_slot(base + SLOT_SELECTABLE, hooked_sel) }) else {
        // Roll back page-host-enter if selectable failed to swap.
        let _ = unsafe { swap_slot(base + SLOT_PAGE_HOST_ENTER, prev_enter) };
        tracing::warn!("pause sidebar: VirtualProtect failed for selectable slot, rolled back");
        return;
    };
    ORIG_SELECTABLE.store(prev_sel, Ordering::Release);

    let enter_chained = prev_enter != base + EXP_PAGE_HOST_ENTER;
    let sel_chained = prev_sel != base + EXP_SELECTABLE;
    tracing::info!(
        enter_chained,
        sel_chained,
        "pause sidebar: vtable hooks installed for \"Configurações Avançadas\""
    );
}

unsafe extern "system" fn dict_lookup_call(dict: u32, hash: u32) -> *mut c_void {
    if hash == HASH_MODS && MODS_TEXT_OBJ.vtable.load(Ordering::Acquire) != 0 {
        return (&raw const MODS_TEXT_OBJ).cast_mut().cast();
    }
    if hash == HASH_ONLINE && ONLINE_TEXT_OBJ.vtable.load(Ordering::Acquire) != 0 {
        return (&raw const ONLINE_TEXT_OBJ).cast_mut().cast();
    }
    if hash == HASH_EXIT && EXIT_TEXT_OBJ.vtable.load(Ordering::Acquire) != 0 {
        return (&raw const EXIT_TEXT_OBJ).cast_mut().cast();
    }
    if hash == HASH_ADV_SETTINGS && ADV_TEXT_OBJ.vtable.load(Ordering::Acquire) != 0 {
        return (&raw const ADV_TEXT_OBJ).cast_mut().cast();
    }
    let base = IMAGE_BASE.load(Ordering::Acquire);
    if base == 0 {
        return std::ptr::null_mut();
    }
    type DictLookup = unsafe extern "system" fn(u32, u32) -> *mut c_void;
    // SAFETY: forwards to `0x004F_FE10` so `gta6-custom-radio.asi`'s MinHook (if active) runs unchanged.
    let orig: DictLookup = unsafe { std::mem::transmute(base + RVA_DICT_LOOKUP) };
    unsafe { orig(dict, hash) }
}

unsafe extern "system" fn hook_page_enter(
    host: *mut c_void,
    a1: usize,
    a2: usize,
    a3: usize,
) -> usize {
    type Orig = unsafe extern "system" fn(*mut c_void, usize, usize, usize) -> usize;
    let orig_addr = ORIG_PAGE_HOST_ENTER.load(Ordering::Acquire);
    if orig_addr == 0 {
        return 0;
    }
    // SAFETY: chains to the previous occupant of `SLOT_PAGE_HOST_ENTER` (stock or earlier mod).
    let orig: Orig = unsafe { std::mem::transmute(orig_addr) };
    let ret = unsafe { orig(host, a1, a2, a3) };
    let base = IMAGE_BASE.load(Ordering::Acquire);
    if base == 0 || host.is_null() {
        return ret;
    }
    // SAFETY: `host` is a live page-host object whose page key is at +0x188 and ready byte at +0x181.
    let page = unsafe { *((host as usize + 0x188) as *const u32) };
    if page != PAUSE_LANDING_PAGE_KEY {
        return ret;
    }
    MODS_ACCEPT.store(0, Ordering::Release);
    ONLINE_ACCEPT.store(0, Ordering::Release);
    EXIT_ACCEPT.store(0, Ordering::Release);
    KALIW_ACCEPT.store(0, Ordering::Release);
    if unsafe { *((host as usize + 0x181) as *const u8) } != 0 {
        unsafe { bind_sidebar(base) };
    }
    ret
}

// The native selectable also runs on focus changes and messages without
// an input phase. Pair it with one confirmation actually sent to the game.
#[derive(Default)]
struct SidebarConfirm {
    down: bool,
    press: Option<Instant>,
}

impl SidebarConfirm {
    fn sample(&mut self, down: bool, blocked: bool, now: Instant) {
        if blocked {
            self.press = None;
        } else if down && !self.down {
            self.press = Some(now);
        }
        // After capture the first forwarded sample must be neutral before
        // a held button can start a second activation.
        self.down = down || blocked;
    }

    fn take(&mut self, now: Instant) -> bool {
        self.press.take().is_some_and(|at| now.saturating_duration_since(at) <= Duration::from_millis(300))
    }
}

static CONFIRM: std::sync::Mutex<SidebarConfirm> =
    std::sync::Mutex::new(SidebarConfirm { down: false, press: None });

pub(crate) fn sample_confirmation(down: bool, blocked: bool) {
    CONFIRM.lock().unwrap_or_else(|e| e.into_inner()).sample(down, blocked, Instant::now());
}

#[test]
fn sidebar_requires_a_fresh_press_after_hover_close_or_timeout() {
    let mut gate = SidebarConfirm::default();
    let now = Instant::now();
    gate.sample(false, false, now);
    assert!(!gate.take(now));
    gate.sample(true, false, now);
    gate.sample(false, false, now);
    assert!(gate.take(now));
    assert!(!gate.take(now));
    gate.sample(true, false, now);
    gate.sample(false, true, now);
    gate.sample(true, false, now);
    assert!(!gate.take(now));
    gate.sample(false, false, now);
    gate.sample(true, false, now);
    assert!(!gate.take(now + Duration::from_secs(1)));
    gate.sample(false, false, now);
    gate.sample(true, false, now);
    assert!(gate.take(now));
}

unsafe extern "system" fn hook_selectable(action: *mut c_void, message: *mut c_void) -> u32 {
    type Orig = unsafe extern "system" fn(*mut c_void, *mut c_void) -> u32;
    let orig_addr = ORIG_SELECTABLE.load(Ordering::Acquire);
    if orig_addr == 0 {
        return 0;
    }
    // Consume the confirmation before any stock/provider handler can launch
    // Settings. The overlay owns subsequent sidebar selections until release.
    let base = IMAGE_BASE.load(Ordering::Acquire);
    let id = action as usize;
    let mods = id != 0 && id == MODS_ACCEPT.load(Ordering::Acquire);
    let online = id != 0 && id == ONLINE_ACCEPT.load(Ordering::Acquire);
    let exit = id != 0 && id == EXIT_ACCEPT.load(Ordering::Acquire);
    let advanced = id != 0 && id == KALIW_ACCEPT.load(Ordering::Acquire);
    let captured = host::f10_open();
    if base != 0 && (mods || online || exit || advanced || captured)
        && unsafe { is_accept_message(base, message) }
    {
        if captured {
            return 1;
        }
        // Focus and release can also satisfy is_accept_message. Let the
        // native sidebar finish navigation when no fresh press was consumed.
        if CONFIRM.lock().unwrap_or_else(|e| e.into_inner()).take(Instant::now()) {
            if mods {
                host::open_mods();
            } else if online {
                host::open_online();
            } else if exit {
                host::open_exit();
            } else {
                host::open_settings();
            }
            return 1;
        }
    }
    // SAFETY: preserve normal focus, release and unrelated native events.
    let orig: Orig = unsafe { std::mem::transmute(orig_addr) };
    unsafe { orig(action, message) }
}

/// Exact three branches inside `0x0232_C680` that reach `+0x072` (Accept).
unsafe fn is_accept_message(base: usize, message: *mut c_void) -> bool {
    if message.is_null() {
        return false;
    }
    type GetInputPhase = unsafe extern "system" fn(*mut c_void) -> *const u8;
    // SAFETY: verified helper called by `EXP_SELECTABLE` at `+0x3c` (`0x0225_3530`).
    let get_phase: GetInputPhase = unsafe { std::mem::transmute(base + RVA_GET_INPUT_PHASE) };
    let phase = unsafe { get_phase(message) };
    if phase.is_null() {
        return true;
    }
    unsafe {
        let kind = *phase.add(0x0C);
        let state = phase.add(0x08).cast::<u32>().read_unaligned();
        kind != 1 || state == 2
    }
}

fn vise_pause_label(label: u32) -> bool {
    // TextHook::add in VISE 0.4.0+ allocates 256 consecutive label IDs.
    (0x4C41_5251..=0x4C41_5350).contains(&label)
}

fn after_providers(settings_idx: u32, last_provider_idx: Option<u32>) -> u32 {
    settings_idx.max(last_provider_idx.unwrap_or(0)) + 1
}

unsafe fn lookup_live_pause_view(base: usize) -> *mut c_void {
    type ResolveHash = unsafe extern "system" fn(u32, *mut u32);
    type LookupView = unsafe extern "system" fn(u32) -> *mut c_void;
    let resolve: ResolveHash = unsafe { std::mem::transmute(base + RVA_RESOLVE_HASH) };
    let lookup: LookupView = unsafe { std::mem::transmute(base + RVA_LOOKUP_UIVIEW) };
    let mut resolved = 0u32;
    unsafe { resolve(PAUSE_LANDING_PAGE_KEY, &mut resolved) };
    if resolved == 0 {
        return std::ptr::null_mut();
    }
    unsafe { lookup(resolved) }
}

unsafe fn as_container(base: usize, widget: *mut c_void) -> *mut c_void {
    if widget.is_null() {
        return std::ptr::null_mut();
    }
    type AsContainer = unsafe extern "system" fn(*mut c_void) -> *mut c_void;
    let f: AsContainer = unsafe { std::mem::transmute(base + RVA_AS_CONTAINER) };
    unsafe { f(widget) }
}

unsafe fn container_children(base: usize, widget: *mut c_void) -> Option<(u32, *mut *mut c_void)> {
    let container = unsafe { as_container(base, widget) };
    if container.is_null() {
        return None;
    }
    let count = unsafe { *((container as usize + 0x16C) as *const u32) };
    let ptr = unsafe { *((container as usize + 0x170) as *const *mut *mut c_void) };
    if count == 0 || count > 256 || ptr.is_null() {
        return None;
    }
    Some((count, ptr))
}

unsafe fn find_sidebar_stack_panel(base: usize, node: *mut c_void, depth: u32) -> *mut c_void {
    if node.is_null() || depth > 16 {
        return std::ptr::null_mut();
    }
    let vt = unsafe { *(node as *const usize) };
    if vt == base + VT_LIST_PANEL {
        let id = unsafe { *((node as usize + NAME_OFFSET) as *const u32) };
        if id == SIDEBAR_STACK_PANEL_ID {
            return node;
        }
    }
    let Some((count, children)) = (unsafe { container_children(base, node) }) else {
        return std::ptr::null_mut();
    };
    for i in 0..count as usize {
        let found = unsafe { find_sidebar_stack_panel(base, *children.add(i), depth + 1) };
        if !found.is_null() {
            return found;
        }
    }
    std::ptr::null_mut()
}

unsafe fn find_button_uitext(base: usize, node: *mut c_void, depth: u32) -> *mut c_void {
    if node.is_null() || depth > 8 {
        return std::ptr::null_mut();
    }
    if unsafe { *(node as *const usize) } == base + VT_TEXT {
        return node;
    }
    let Some((count, children)) = (unsafe { container_children(base, node) }) else {
        return std::ptr::null_mut();
    };
    for i in 0..count as usize {
        let found = unsafe { find_button_uitext(base, *children.add(i), depth + 1) };
        if !found.is_null() {
            return found;
        }
    }
    std::ptr::null_mut()
}

unsafe fn collect_own_behaviours(node: *mut c_void, out: &mut Vec<usize>) {
    let bset = unsafe { *((node as usize + 0x78) as *const usize) };
    if bset == 0 {
        return;
    }
    let arr = unsafe { *(bset as *const usize) };
    let count = usize::from(unsafe { *((bset + 8) as *const u16) }).min(16);
    if arr == 0 {
        return;
    }
    for i in 0..count {
        let b = unsafe { *((arr + i * 8) as *const usize) };
        if b != 0 {
            out.push(b);
        }
    }
}

unsafe fn button_behaviours(base: usize, button: *mut c_void) -> (usize, usize) {
    let mut all = Vec::new();
    unsafe { collect_own_behaviours(button, &mut all) };
    let (mut action, mut focus) = (0usize, 0usize);
    for b in all {
        let vt = unsafe { *(b as *const usize) };
        if vt == base + VT_BUTTON_ACTION_BEH && action == 0 {
            action = b;
        } else if vt == base + VT_FOCUSABLE_BEH && focus == 0 {
            focus = b;
        }
    }
    (action, focus)
}

fn widget_class_fields(base: usize, vt: usize) -> &'static [(usize, usize)] {
    OWNED_WIDGET_CLASS_FIELDS
        .iter()
        .find(|(v, _)| base + v == vt)
        .map_or(&[], |(_, f)| *f)
}

fn owned_fields(base: usize, vt: usize) -> &'static [(usize, Owned)] {
    OWNED_BEHAVIOUR_FIELDS
        .iter()
        .find(|(v, _)| base + v == vt)
        .map_or(&[], |(_, f)| *f)
}

unsafe fn empty_field(node: *mut c_void, off: usize, count_at: usize) {
    unsafe { *((node as usize + off) as *mut usize) = 0 };
    if count_at != 0 {
        unsafe { *((node as usize + count_at) as *mut u64) = 0 };
    }
}

unsafe fn behaviour_alias_check(
    base: usize,
    src: *mut c_void,
    clone: *mut c_void,
    depth: u32,
) -> Option<(u32, usize)> {
    let mut sb = Vec::new();
    let mut cb = Vec::new();
    unsafe { collect_own_behaviours(src, &mut sb) };
    unsafe { collect_own_behaviours(clone, &mut cb) };
    if sb.len() != cb.len() {
        return Some((depth, 0x78));
    }
    for (&s, &c) in sb.iter().zip(&cb) {
        if s == c {
            return Some((depth, 0x78));
        }
        let svt = unsafe { *(s as *const usize) };
        let cvt = unsafe { *(c as *const usize) };
        if svt != cvt {
            return Some((depth, 0x78));
        }
        let read = |p: usize, off: usize| unsafe { *((p + off) as *const usize) };
        for &(off, policy) in owned_fields(base, svt) {
            let v = read(c, off);
            if v == 0 || v != read(s, off) {
                continue;
            }
            match policy {
                Owned::Clear => unsafe { *((c + off) as *mut usize) = 0 },
                Owned::Reject => return Some((depth, off)),
            }
        }
    }
    None
}

unsafe fn clone_alias_check(
    base: usize,
    src: *mut c_void,
    clone: *mut c_void,
    depth: u32,
) -> Option<(u32, usize)> {
    if src.is_null() || clone.is_null() || depth > 8 {
        return None;
    }
    let read = |p: *mut c_void, off: usize| unsafe { *((p as usize + off) as *const usize) };
    for off in OWNED_WIDGET_FIELDS {
        let v = read(clone, off);
        if v != 0 && v == read(src, off) {
            return Some((depth, off));
        }
    }
    let key = read(clone, KEY_OFFSET);
    if key != 0 && key == read(src, KEY_OFFSET) {
        unsafe { *((clone as usize + KEY_OFFSET) as *mut usize) = 0 };
    }
    if let Some(hit) = unsafe { behaviour_alias_check(base, src, clone, depth) } {
        return Some(hit);
    }
    let src_vt = unsafe { *(src as *const usize) };
    let clone_vt = unsafe { *(clone as *const usize) };
    if src_vt != clone_vt {
        return Some((depth, 0));
    }
    for &(off, count_at) in widget_class_fields(base, src_vt) {
        let v = read(clone, off);
        if v != 0 && v == read(src, off) {
            unsafe { empty_field(clone, off, count_at) };
        }
    }
    if src_vt == base + VT_TEXT {
        for off in OWNED_TEXT_FIELDS {
            let v = read(clone, off);
            if v != 0 && v == read(src, off) {
                return Some((depth, off));
            }
        }
        return None;
    }
    let sc = unsafe { as_container(base, src) };
    let cc = unsafe { as_container(base, clone) };
    if sc.is_null() || cc.is_null() {
        return None;
    }
    for off in OWNED_CONTAINER_FIELDS {
        let v = read(cc, off);
        if v != 0 && v == read(sc, off) {
            return Some((depth, off));
        }
    }
    let (Some((sn, sp)), Some((cn, cp))) = (
        unsafe { container_children(base, src) },
        unsafe { container_children(base, clone) },
    ) else {
        return None;
    };
    for i in 0..sn.min(cn) as usize {
        if let Some(hit) = unsafe { clone_alias_check(base, *sp.add(i), *cp.add(i), depth + 1) } {
            return Some(hit);
        }
    }
    None
}

unsafe fn destroy_after_unshare(base: usize, src: *mut c_void, clone: *mut c_void) {
    unsafe fn unshare(base: usize, src: *mut c_void, clone: *mut c_void, depth: u32) {
        if src.is_null() || clone.is_null() || depth > 8 {
            return;
        }
        let zero_if_shared = |s: *mut c_void, c: *mut c_void, off: usize| unsafe {
            let cp = (c as usize + off) as *mut usize;
            if cp.read() != 0 && cp.read() == *((s as usize + off) as *const usize) {
                cp.write(0);
            }
        };
        for off in OWNED_WIDGET_FIELDS {
            zero_if_shared(src, clone, off);
        }
        let node_vt = unsafe { *(clone as *const usize) };
        if node_vt == unsafe { *(src as *const usize) } {
            for &(off, count_at) in widget_class_fields(base, node_vt) {
                let (c, sv) = unsafe {
                    (
                        *((clone as usize + off) as *const usize),
                        *((src as usize + off) as *const usize),
                    )
                };
                if c != 0 && c == sv {
                    unsafe { empty_field(clone, off, count_at) };
                }
            }
        }
        let (cset, sset) = unsafe {
            (
                *((clone as usize + 0x78) as *const usize),
                *((src as usize + 0x78) as *const usize),
            )
        };
        if cset != 0 && sset != 0 && cset != sset {
            let (carr, sarr) = unsafe { (*(cset as *const usize), *(sset as *const usize)) };
            let n = usize::from(unsafe { *((cset + 8) as *const u16) })
                .min(usize::from(unsafe { *((sset + 8) as *const u16) }))
                .min(16);
            if carr != 0 && sarr != 0 && carr != sarr {
                for i in 0..n {
                    let (c, sb) = unsafe {
                        (
                            *((carr + i * 8) as *const usize),
                            *((sarr + i * 8) as *const usize),
                        )
                    };
                    if c == 0 {
                        continue;
                    }
                    if c == sb {
                        unsafe { *((carr + i * 8) as *mut usize) = 0 };
                        continue;
                    }
                    let cvt = unsafe { *(c as *const usize) };
                    if sb != 0 && unsafe { *(sb as *const usize) } == cvt {
                        for &(off, _) in owned_fields(base, cvt) {
                            let cp = (c + off) as *mut usize;
                            if unsafe { cp.read() } != 0
                                && unsafe { cp.read() } == unsafe { *((sb + off) as *const usize) }
                            {
                                unsafe { cp.write(0) };
                            }
                        }
                    }
                }
            }
        }
        let src_vt = unsafe { *(src as *const usize) };
        if src_vt == base + VT_TEXT {
            for off in OWNED_TEXT_FIELDS {
                zero_if_shared(src, clone, off);
            }
            return;
        }
        let sc = unsafe { as_container(base, src) };
        let cc = unsafe { as_container(base, clone) };
        if sc.is_null() || cc.is_null() {
            return;
        }
        let kids = (
            unsafe { container_children(base, src) },
            unsafe { container_children(base, clone) },
        );
        if let (Some((sn, sp)), Some((cn, cp))) = kids {
            for i in 0..sn.min(cn) as usize {
                unsafe { unshare(base, *sp.add(i), *cp.add(i), depth + 1) };
            }
        }
        for off in OWNED_CONTAINER_FIELDS {
            zero_if_shared(sc, cc, off);
        }
    }
    unsafe { unshare(base, src, clone, 0) };
    type DestroyWidget = unsafe extern "system" fn(*mut c_void);
    let destroy_widget: DestroyWidget = unsafe { std::mem::transmute(base + RVA_DESTROY_WIDGET) };
    unsafe { destroy_widget(clone) };
}

unsafe fn navigation_supported(base: usize) -> bool {
    const UI: [(usize, usize, u32); 5] = [
        (RVA_REKEY, 39, 0x0f5e_b6ba),
        (0x0066_A870, 30, 0xa8eb_6458),
        (0x0066_A890, 183, 0xf763_97f3),
        (0x0230_B8C0, 79, 0x59b0_7dfe),
        (0x0050_C330, 134, 0x3ebd_0113),
    ];
    UI.iter().all(|&(offset, len, expected)| {
        let code = unsafe { std::slice::from_raw_parts((base + offset) as *const u8, len) };
        code.iter().fold(0x811c_9dc5u32, |h, &b| {
            (h ^ u32::from(b)).wrapping_mul(0x0100_0193)
        }) == expected
    })
}

fn distinct_key(stock: u64, custom: u64) -> bool {
    custom != 0 && stock != custom && custom as u32 == stock as u32
}

unsafe fn assign_distinct_identity(base: usize, stock: *mut c_void, custom: *mut c_void, widget: u32) {
    if !unsafe { navigation_supported(base) } {
        return;
    }
    let name = |p: *mut c_void| (p as usize + NAME_OFFSET) as *mut u32;
    let key = |p: *mut c_void| unsafe { *((p as usize + KEY_OFFSET) as *const u64) };
    let old_name = unsafe { *name(custom) };
    let stock_key = key(stock);
    let old_key = key(custom);
    if old_name != SETTINGS_WIDGET {
        return;
    }
    type Rekey = unsafe extern "system" fn(*mut c_void);
    let refresh: Rekey = unsafe { std::mem::transmute(base + RVA_REKEY) };
    unsafe {
        *name(custom) = widget;
        refresh(custom);
    }
    if !distinct_key(stock_key, key(custom)) {
        unsafe {
            *name(custom) = old_name;
            *((custom as usize + KEY_OFFSET) as *mut u64) = old_key;
        }
    }
}

unsafe fn clone_settings_button(
    base: usize,
    stack_panel: *mut c_void,
    settings_btn: *mut c_void,
    settings_text: *mut c_void,
    dst_idx: u32,
    label: u32,
    widget: u32,
) -> *mut c_void {
    type GetCloneDesc = unsafe extern "system" fn(*mut c_void) -> *mut c_void;
    type DeepCloneFn =
        unsafe extern "system" fn(*mut c_void, *mut c_void, *mut *mut c_void, *mut c_void) -> u8;
    type InitWidgetFn = unsafe extern "system" fn(*mut c_void);
    type AssignIdFn = unsafe extern "system" fn(*mut c_void, *mut c_void, u32);
    type InsertChildFn = unsafe extern "system" fn(*mut c_void, *mut c_void, i32) -> u8;
    type DestroyWidget = unsafe extern "system" fn(*mut c_void);
    type RefreshText = unsafe extern "system" fn(*mut c_void) -> u8;
    type SetFocused = unsafe extern "system" fn(*mut c_void, u8) -> u8;

    let btn_vt = unsafe { *(settings_btn as *const *const usize) };
    if btn_vt.is_null() {
        return std::ptr::null_mut();
    }
    let get_clone_desc: GetCloneDesc = unsafe { std::mem::transmute(*btn_vt.add(2)) };
    let clone_desc = unsafe { get_clone_desc(settings_btn) };
    let clone_registry = unsafe { *((base + RVA_CLONE_REGISTRY) as *const *mut c_void) };
    if clone_desc.is_null() || clone_registry.is_null() {
        return std::ptr::null_mut();
    }
    let deep_clone: DeepCloneFn = unsafe { std::mem::transmute(base + RVA_DEEP_CLONE) };
    let init_widget: InitWidgetFn = unsafe { std::mem::transmute(base + RVA_INIT_WIDGET) };
    let assign_unique_id: AssignIdFn = unsafe { std::mem::transmute(base + RVA_ASSIGN_UNIQUE_ID) };
    let insert_child: InsertChildFn = unsafe { std::mem::transmute(base + RVA_INSERT_CHILD) };
    let destroy_widget: DestroyWidget = unsafe { std::mem::transmute(base + RVA_DESTROY_WIDGET) };
    let refresh_text: RefreshText = unsafe { std::mem::transmute(base + RVA_UITEXT_REFRESH) };

    let mut cloned: *mut c_void = std::ptr::null_mut();
    let ok = unsafe { deep_clone(settings_btn, clone_desc, &mut cloned, clone_registry) };
    if ok == 0 || cloned.is_null() {
        tracing::warn!("pause sidebar: deep clone of Settings button failed");
        return std::ptr::null_mut();
    }
    unsafe { init_widget(cloned) };

    let cloned_text = unsafe { find_button_uitext(base, cloned, 0) };
    if cloned_text.is_null() {
        tracing::warn!("pause sidebar: cloned button has no text widget");
        unsafe { destroy_widget(cloned) };
        return std::ptr::null_mut();
    }

    // Never share UIText's string pointers; zero +0x190 so GXT hash +0x198 is queried.
    unsafe {
        let orig_190 = *((settings_text as usize + 0x190) as *const usize);
        let orig_1b0 = *((settings_text as usize + 0x1B0) as *const usize);
        let c190 = (cloned_text as usize + 0x190) as *mut usize;
        let c1b0 = (cloned_text as usize + 0x1B0) as *mut usize;
        if c190.read() != 0 && (c190.read() == orig_190 || orig_190 == 0) {
            c190.write(0);
        }
        if c1b0.read() != 0 && c1b0.read() == orig_1b0 {
            c1b0.write(0);
        }
    }

    if let Some((depth, off)) = unsafe { clone_alias_check(base, settings_btn, cloned, 0) } {
        tracing::warn!(
            depth,
            offset = format_args!("{off:#x}"),
            "pause sidebar: clone shares an owned pointer with Settings; disabled for this run"
        );
        unsafe { destroy_after_unshare(base, settings_btn, cloned) };
        INJECT_DISABLED.store(true, Ordering::Release);
        return std::ptr::null_mut();
    }

    unsafe {
        *((cloned_text as usize + 0x198) as *mut u32) = label;
    }
    let Some((count_now, _)) = (unsafe { container_children(base, stack_panel) }) else {
        unsafe { destroy_widget(cloned) };
        return std::ptr::null_mut();
    };
    unsafe { assign_unique_id(stack_panel, cloned, count_now) };
    let inserted = unsafe { insert_child(stack_panel, cloned, dst_idx as i32) };
    if inserted == 0 {
        tracing::warn!("pause sidebar: insert_child failed");
        unsafe { destroy_widget(cloned) };
        return std::ptr::null_mut();
    }
    let _ = unsafe { refresh_text(cloned_text) };

    let (_, focus) = unsafe { button_behaviours(base, cloned) };
    if focus != 0 && unsafe { *((focus + 0x40) as *const u8) } != 0 {
        let set_focused: SetFocused =
            unsafe { std::mem::transmute(base + RVA_FOCUSABLE_SET_FOCUSED) };
        let _ = unsafe { set_focused(focus as *mut c_void, 0) };
    }
    unsafe { assign_distinct_identity(base, settings_btn, cloned, widget) };
    cloned
}

fn sidebar_rows((mods, online): (bool, bool)) -> [bool; 4] {
    [true, mods, online, true]
}

#[test]
fn sidebar_switches_only_affect_the_requested_shortcuts() {
    assert_eq!(sidebar_rows((false, false)), [true, false, false, true]);
    assert_eq!(sidebar_rows((true, false)), [true, true, false, true]);
    assert_eq!(sidebar_rows((false, true)), [true, false, true, true]);
    assert_eq!(sidebar_rows((true, true)), [true; 4]);
}

unsafe fn bind_sidebar(base: usize) -> bool {
    let view = unsafe { lookup_live_pause_view(base) };
    if view.is_null() {
        return false;
    }
    let stack_panel = unsafe { find_sidebar_stack_panel(base, view, 0) };
    if stack_panel.is_null() {
        return false;
    }
    let Some((count, children)) = (unsafe { container_children(base, stack_panel) }) else {
        return false;
    };
    let mut settings: Option<(u32, *mut c_void, *mut c_void)> = None;
    let mut buttons = [std::ptr::null_mut(); 4];
    let mut last_provider: Option<u32> = None;
    for i in 0..count as usize {
        let child = unsafe { *children.add(i) };
        if child.is_null() || unsafe { *(child as *const usize) } != base + VT_SIDEBAR_BUTTON {
            continue;
        }
        let text = unsafe { find_button_uitext(base, child, 0) };
        if text.is_null() {
            continue;
        }
        let label = unsafe { *((text as usize + 0x198) as *const u32) };
        if label == HASH_SETTINGS_LABEL && settings.is_none() {
            settings = Some((i as u32, child, text));
            continue;
        }
        if label == HASH_RADIO || vise_pause_label(label) {
            last_provider = Some(i as u32);
            continue;
        }
        match label {
            HASH_ADV_SETTINGS => buttons[0] = child,
            HASH_MODS => buttons[1] = child,
            HASH_ONLINE => buttons[2] = child,
            HASH_EXIT => buttons[3] = child,
            _ => {}
        }
    }
    let Some((settings_idx, settings_btn, settings_text)) = settings else {
        return false;
    };
    let (stock, _) = unsafe { button_behaviours(base, settings_btn) };
    if stock == 0 {
        return false;
    }
    let visible = sidebar_rows(host::sidebar_visible());
    let mut bound = Vec::with_capacity(buttons.len());
    let first = after_providers(settings_idx, last_provider);
    let entries = [
        (HASH_ADV_SETTINGS, ADV_SETTINGS_WIDGET, &KALIW_ACCEPT),
        (HASH_MODS, MODS_WIDGET, &MODS_ACCEPT),
        (HASH_ONLINE, ONLINE_WIDGET, &ONLINE_ACCEPT),
        (HASH_EXIT, EXIT_WIDGET, &EXIT_ACCEPT),
    ];
    for (idx, (label, widget, accept)) in entries.into_iter().enumerate() {
        let mut button = buttons[idx];
        // Never create disabled rows. The game can reuse a landing page:
        // update only our own previously cloned widgets on its UI thread.
        if !button.is_null() && matches!(label, HASH_MODS | HASH_ONLINE) {
            // SAFETY: the vtable and private label were checked above. The
            // visibility bit is the one read by mouselook::widget_visible.
            let flags = unsafe { &mut *((button as usize + 0x148) as *mut u32) };
            if visible[idx] {
                *flags &= !0x400;
            } else {
                *flags |= 0x400;
            }
        }
        if !visible[idx] {
            continue;
        }
        if button.is_null() && !INJECT_DISABLED.load(Ordering::Acquire) {
            button = unsafe {
                clone_settings_button(base, stack_panel, settings_btn, settings_text, first + bound.len() as u32, label, widget)
            };
        }
        if button.is_null() {
            continue;
        }
        let (action, _) = unsafe { button_behaviours(base, button) };
        if action == 0 || action == stock || bound.contains(&action) {
            tracing::warn!("pause sidebar: shared action, skipping custom row");
            continue;
        }
        // Keep both stock launch paths disabled even when another provider
        // handles a message outside our Accept path.
        unsafe {
            *((action + 0xA0) as *mut u32) = 0;
            *((action + 0xAC) as *mut u8) |= 0x02;
        }
        accept.store(action, Ordering::Release);
        bound.push(action);
    }
    !bound.is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dict_lookup_call_site_matches_target_rva() {
        assert_eq!(CALL_DICT_LOOKUP_BYTES[0], 0xE8);
        let rel = i32::from_le_bytes(CALL_DICT_LOOKUP_BYTES[1..].try_into().unwrap());
        let target = (CALL_DICT_LOOKUP_RVA + 5).wrapping_add_signed(rel as isize);
        assert_eq!(target, RVA_DICT_LOOKUP);
    }

    #[test]
    fn inserts_after_settings_and_all_existing_provider_rows() {
        assert_eq!(after_providers(4, None), 5);
        assert_eq!(after_providers(4, Some(2)), 5);
        assert_eq!(after_providers(4, Some(5)), 6);
        assert_eq!(after_providers(4, Some(7)), 8);
    }

    #[test]
    fn dict_lookup_returns_private_text_object_for_our_hash_only() {
        let fake_vtable = 0x1122_3344_5566_7788usize;
        ADV_TEXT_OBJ.vtable.store(fake_vtable, Ordering::Release);
        ADV_TEXT_OBJ.text.store(LABEL_UTF8.as_ptr() as usize, Ordering::Release);
        // SAFETY: queries our private hash, which never touches `IMAGE_BASE`.
        let obj = unsafe { dict_lookup_call(0, HASH_ADV_SETTINGS) } as *const TextObject;
        assert!(!obj.is_null());
        unsafe {
            assert_eq!((*obj).vtable.load(Ordering::Acquire), fake_vtable);
            let s = std::ffi::CStr::from_ptr((*obj).text.load(Ordering::Acquire) as *const i8);
            assert_eq!(s, LABEL_UTF8);
        }
        ADV_TEXT_OBJ.vtable.store(0, Ordering::Release);
        IMAGE_BASE.store(0, Ordering::Release);
        // SAFETY: with IMAGE_BASE == 0, non-matching hashes return null safely.
        assert!(unsafe { dict_lookup_call(0, HASH_SETTINGS_LABEL) }.is_null());
    }

    #[test]
    fn vise_label_range_matches_observed_allocations() {
        assert!(vise_pause_label(0x4C41_5251));
        assert!(vise_pause_label(0x4C41_5350));
        assert!(!vise_pause_label(HASH_ADV_SETTINGS));
        assert!(!vise_pause_label(HASH_SETTINGS_LABEL));
    }
}


#[cfg(test)]
#[test]
fn custom_widgets_keep_separate_label_and_action_ids() {
    let ids = [HASH_ADV_SETTINGS, HASH_MODS, HASH_ONLINE, HASH_EXIT, ADV_SETTINGS_WIDGET, MODS_WIDGET, ONLINE_WIDGET, EXIT_WIDGET];
    for (i, id) in ids.iter().enumerate() {
        assert!(!ids[..i].contains(id));
        assert!(!vise_pause_label(*id));
        assert!(![SETTINGS_WIDGET, HASH_SETTINGS_LABEL, HASH_RADIO].contains(id));
    }
}
