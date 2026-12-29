//! F10 owns input until the closing press has been handed back to GameInput.
//! Keyboard, pad and pointer all operate on the same selected catalog item.

mod catalog;
mod change;
mod controls;
mod framegen;
mod input;
mod mouse;
pub(crate) mod mods;
mod online;
mod online_host;
pub(crate) mod pointer;
mod view;

/// What the files that the native renderer's menu compiles as well (`catalog.rs`, `controls.rs`) ask of this program.
mod host {
    pub(super) use crate::modules::gameinput::mnk;
    pub(super) use crate::settings::definitions;
    pub(super) use crate::vehicle::{AutoCenterMode, auto_center_hook_active};
}

#[cfg(test)]
mod catalog_tests;
#[cfg(test)]
mod controls_tests;
#[cfg(test)]
mod tests;

use std::time::{Duration, Instant};

use larp_gpu::overlay;
use larp_overlay::{SettingsView, Vram, settings::{Status, Target}};

use super::{Opt, State};
use catalog::{Item, Tab};
use controls::Id;
pub use input::{input, input_with_keys};
pub(crate) use input::{input_with_buttons, suspend};

/// The menu's actions, as bits of what is held.
pub const UP: u32 = 1;
pub const DOWN: u32 = 2;
pub const LEFT: u32 = 4;
pub const RIGHT: u32 = 8;
pub const CONFIRM: u32 = 0x10;
pub const BACK: u32 = 0x20;
pub const PREV_PAGE: u32 = 0x40;
pub const NEXT_PAGE: u32 = 0x80;
pub const TOGGLE: u32 = 0x100;
/// F7 switches the `first_person` option even when the menu is closed.
pub const FIRST_PERSON: u32 = 0x200;
/// Keep each host slot and the selected HID input distinct from Escape
/// until we compute navigation edges. Only the closing sources get a hold.
pub(crate) const PAD_BACK: u32 = 0x400;
pub(crate) const BACK_PADS: usize = 5;
pub(crate) const SCRIPT_BACK: u32 = PAD_BACK << BACK_PADS;
pub(crate) const RESET: u32 = SCRIPT_BACK << 1;
pub const RESET_TAB: u32 = RESET << 1;
pub(crate) const MENU_BACK: u32 = RESET_TAB << 1;
const BACK_SOURCES: u32 = BACK | MENU_BACK | SCRIPT_BACK | (((1 << BACK_PADS) - 1) * PAD_BACK);

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct BackPads {
    pub held: u32,
    pub ids: [u64; BACK_PADS],
}

const DIRECTIONS: u32 = UP | DOWN | LEFT | RIGHT;
/// A direction held repeats after this, then this often.
const REPEAT_AFTER: Duration = Duration::from_millis(350);
const REPEAT_EVERY: Duration = Duration::from_millis(90);
/// Bound the wait for neutral input after closing (#1078, @oVolkra's #1118).
const SWALLOW_MAX: Duration = Duration::from_secs(2);

#[derive(Debug, Default)]
struct Rebind {
    control_idx: usize,
    /// Wait for the Enter/A press that started rebinding to be released first.
    wait_release: bool,
    /// A key already down when capture starts is not the player's next press.
    ignored: Vec<u8>,
    /// Bind a standalone Alt on release, once we know it wasn't Alt+Enter.
    pending_alt: Option<u8>,
}

struct CloseHold {
    /// Only closing buttons held continuously since close can outlast the deadline.
    sources: u32,
    deadline: Instant,
}

#[derive(Clone, Copy, Default)]
struct Position {
    // Row indices change when a dependent setting appears or disappears.
    item: Option<Item>,
    scroll: f32,
}

struct Pending {
    item: Item,
    // Always the underlying choice, even if its place in the list changes.
    index: usize,
    due: Instant,
}

#[derive(Default)]
pub(super) struct Menu {
    open: bool,
    from_pause: bool,
    pub(super) mods: Option<mods::Panel>,
    pub(super) online: Option<online::Panel>,
    pub(super) page: usize,
    positions: [Position; Tab::ALL.len()],
    pending: Option<Pending>,
    rebind: Option<Rebind>,
    armed: bool,
    ask_reset: bool,
    /// What is asked is whether to end the game, and nothing else is shown.
    exit: bool,
    held: u32,
    back_ids: [u64; BACK_PADS],
    repeat: Option<(u32, Instant)>,
    swallow: Option<CloseHold>,
    status: Option<Status>,
    hover: Option<Target>,
    drag: Option<mouse::Drag>,
    // The same rows as the picture under the pointer. Headings have no item.
    items: Vec<Option<Item>>,
    shown: Option<SettingsView>,
    reveal: bool,
    limiter_seen: u64,
    sampled: Option<Instant>,
    stats: (Option<f32>, Option<Vram>),
    /// How each frame generator stands, sampled with `stats`.
    frame_gen: larp_gpu::dlssfg::Live,
}

impl Menu {
    fn tab_index(&self) -> usize {
        match (&self.online, &self.mods) {
            (Some(panel), _) => panel.page,
            (_, Some(panel)) => panel.page,
            _ => self.page,
        }
    }

    fn tab_count(&self) -> usize {
        match (&self.online, &self.mods) {
            (Some(_), _) => online::TABS.len(),
            (_, Some(_)) => mods::TABS.len(),
            _ => Tab::ALL.len(),
        }
    }

    /// Mods or Online is shown in place of the settings: how many rows it
    /// has, and the selected one.
    fn side_panel(&self) -> Option<(usize, usize)> {
        match (&self.online, &self.mods) {
            (Some(panel), _) => Some((panel.count(), panel.selected())),
            (_, Some(panel)) => Some((panel.count(), panel.selected)),
            _ => None,
        }
    }

    fn selected(&self) -> Option<Item> {
        self.positions[self.page].item
    }

    fn shown_index(&self, item: Item) -> Option<usize> {
        self.pending.as_ref().filter(|p| p.item == item).map(|p| p.index)
    }

    fn report(&mut self, result: Result<(), String>, success: &str) {
        self.status = Some(match result {
            Ok(()) => Status { text: success.into(), problem: false },
            Err(text) => Status { text, problem: true },
        });
    }

    fn leave(&mut self) {
        self.status = None;
        self.armed = false;
        self.drag = None;
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Action {
    /// A row of the Mods or Online screen.
    ModRow(usize),
    Select(Item),
    Tab(usize),
    Step(i32),
    PickChoice(usize),
    Press,
    Fraction(f32),
    Reset,
    AskResetTab,
    ConfirmResetTab,
    CancelResetTab,
    Scroll(f32),
    Release,
    Close(u32),
}

pub(super) fn open_mods(s: &mut State) {
    s.menu.online = None;
    s.menu.mods = Some(mods::Panel::open());
    open_from_pause(s);
}

pub(super) fn open_online(s: &mut State) {
    s.menu.mods = None;
    s.menu.online = Some(online::Panel::open());
    open_from_pause(s);
}

pub(super) fn open_exit(s: &mut State) {
    s.menu.mods = None;
    s.menu.online = None;
    open_from_pause(s);
    s.menu.exit = true;
    s.menu.ask_reset = true;
    view::refresh(s, Instant::now(), true);
}

pub(super) fn open_from_pause(s: &mut State) {
    s.menu.leave();
    s.menu.hover = None;
    s.menu.reveal = true;
    s.menu.open = true;
    s.menu.from_pause = true;
    s.menu.swallow = None;
    s.menu.ask_reset = false;
    s.menu.exit = false;
    // Prevent the activating Enter/A press from editing the first row.
    s.menu.held = !0;
    s.menu.repeat = None;
    pointer::set_open(true);
    crate::modules::gameinput::notify_menu_open();
    view::refresh(s, Instant::now(), true);
}

fn act(s: &mut State, action: Action, now: Instant) -> bool {
    if s.menu.side_panel().is_some() && !matches!(action, Action::Close(_) | Action::Release) {
        if matches!(action, Action::Tab(_)) {
            s.menu.hover = None;
            s.menu.reveal = true;
        }
        let result = match (&mut s.menu.online, &mut s.menu.mods) {
            (Some(panel), _) => panel.action(action, now),
            (_, Some(panel)) => panel.action(action),
            _ => return false,
        };
        s.menu.status = match result {
            Ok(Some(msg)) => Some(Status { text: msg.into(), problem: false }),
            Ok(None) => None,
            Err(text) => Some(Status { text, problem: true }),
        };
        return true;
    }
    match action {
        Action::ModRow(_) => return false,
        Action::Close(sources) => {
            change::flush(s);
            input::close(s, sources, now);
        }
        Action::AskResetTab => {
            if !change::flush(s) {
                return true;
            }
            s.menu.ask_reset = true;
            s.menu.hover = None;
        }
        // The question was all there was: back to the game's pause menu.
        Action::CancelResetTab if s.menu.exit => input::close(s, 0, now),
        Action::ConfirmResetTab if s.menu.exit => {
            input::close(s, 0, now);
            crate::modules::lifecycle::end_title("asked for in the pause menu", Box::new(|| {}));
        }
        Action::CancelResetTab => {
            if !s.menu.ask_reset {
                return false;
            }
            s.menu.ask_reset = false;
            s.menu.hover = None;
        }
        Action::ConfirmResetTab => {
            s.menu.ask_reset = false;
            s.menu.hover = None;
            change::reset_tab(s);
        }
        Action::Tab(page) => {
            if s.menu.page == page {
                return false;
            }
            s.menu.leave();
            if !change::flush(s) {
                return true;
            }
            s.menu.page = page;
            s.menu.hover = None;
        }
        Action::Select(item) => {
            if s.menu.selected() == Some(item) {
                return false;
            }
            s.menu.leave();
            // A setting that only shows with the new choice must not be
            // edited when that choice was not saved.
            if !change::flush(s) {
                return true;
            }
            s.menu.positions[s.menu.page].item = Some(item);
        }
        Action::Scroll(to) => {
            let Some(view) = &s.menu.shown else { return false };
            let scroll = to.clamp(0.0, view.scroll_most());
            if scroll == view.scroll {
                return false;
            }
            s.menu.positions[s.menu.page].scroll = scroll;
            s.menu.hover = None;
        }
        Action::Release => {
            s.menu.drag = None;
            let waiting = s.menu.pending.is_some();
            change::flush(s);
            return waiting;
        }
        _ => {
            let Some(item) = s.menu.selected() else { return false };
            return change::edit(s, item, action, now);
        }
    }
    true
}

fn option<'a>(s: &'a State, key: &str) -> Option<&'a Opt> {
    s.opts.iter().find(|o| o.def.key == key)
}

#[cfg(test)]
pub(crate) fn first_binding_row() -> usize {
    catalog::groups(Tab::KeyBindings).iter().flat_map(|g| g.items)
        .position(|&item| item == Item::Control(Id::Bind(0))).unwrap()
}

#[cfg(test)]
mod pause_tests {
    use super::*;
    use super::super::file;
    use larp_overlay::settings::Screen;

    #[test]
    fn closing_pause_panels_returns_navigation_even_with_back_or_stick_held() {
        for mods in [false, true] {
            for source in [PAD_BACK, PAD_BACK << 4, MENU_BACK, BACK] {
                let mut s = State {
                    path: Default::default(), file: file::File::parse(""), opts: vec![],
                    menu: Menu {
                        open: true, from_pause: true, mods: mods.then(mods::Panel::sample),
                        ..Default::default()
                    },
                    manager: None, live: false, applied: false,
                };
                let now = Instant::now();
                assert!(input::poll_at(&mut s, source, true, &[], now));
                assert!(!s.menu.open);
                assert!(!input::poll_at(&mut s, source | DOWN, true, &[], now));
                assert_eq!(s.menu.swallow.as_ref().unwrap().sources, source);
                assert!(!input::poll_at(&mut s, DOWN, true, &[], now));
                assert!(s.menu.swallow.is_none());
                assert!(!input::poll_at(&mut s, source, true, &[], now));
            }
        }
    }

    #[test]
    fn mods_eat_the_opener_and_navigate_without_touching_settings_tabs() {
        let mut s = State {
            path: Default::default(), file: file::File::parse(""), opts: vec![],
            menu: Menu { open: true, from_pause: true, mods: Some(mods::Panel::sample()), held: !0, ..Default::default() },
            manager: None, live: false, applied: false,
        };
        let now = Instant::now();
        let first = view::build(&mut s);
        assert!(first.screen == Screen::Mods && first.from_pause);
        assert_eq!(first.tabs, ["INSTALADOS", "TECLADO", "CONTROLE"]);
        s.menu.shown = Some(first);
        assert!(input::poll_at(&mut s, CONFIRM, true, &[13], now));
        assert!(s.menu.status.is_none());
        assert!(input::poll_at(&mut s, 0, false, &[], now));
        assert_eq!(input::navigation(&s.menu, DOWN), Some(Action::ModRow(1)));
        assert_eq!(input::navigation(&s.menu, UP), Some(Action::ModRow(2)));
        assert!(act(&mut s, Action::ModRow(1), now));
        assert!(act(&mut s, Action::Tab(2), now));
        let view = view::build(&mut s);
        assert_eq!((view.tab, view.selected), (2, 1));
        assert_eq!(input::navigation(&s.menu, NEXT_PAGE), Some(Action::Tab(0)));
        assert_eq!(s.menu.page, 0);
        assert!(input::navigation(&s.menu, RESET_TAB).is_none());
        assert!(input::poll_at(&mut s, BACK, true, &[27], now));
        assert!(s.menu.mods.is_none() && !s.menu.open);
        assert!(!input::poll_at(&mut s, BACK, true, &[27], now));
        assert_eq!(s.menu.swallow.as_ref().unwrap().sources, BACK);
        assert!(!input::poll_at(&mut s, 0, false, &[], now));
    }

    #[test]
    fn online_screen_moves_between_its_own_tabs_and_closes_like_the_others() {
        let mut s = State {
            path: Default::default(), file: file::File::parse(""), opts: vec![],
            menu: Menu { open: true, from_pause: true, online: Some(online::Panel::sample()), ..Default::default() },
            manager: None, live: false, applied: false,
        };
        let now = Instant::now();
        let first = view::build(&mut s);
        assert!(first.screen == Screen::Online && first.from_pause);
        assert_eq!(first.tabs, online::TABS);
        assert_eq!(first.rows.len(), 5);
        assert_eq!(input::navigation(&s.menu, DOWN), Some(Action::ModRow(1)));
        assert_eq!(input::navigation(&s.menu, PREV_PAGE), Some(Action::Tab(2)));
        assert!(input::navigation(&s.menu, RESET_TAB).is_none());
        assert!(act(&mut s, Action::ModRow(3), now));
        assert!(act(&mut s, Action::Tab(1), now));
        assert_eq!(view::build(&mut s).selected, 0);
        assert!(act(&mut s, Action::Tab(0), now));
        assert_eq!(view::build(&mut s).selected, 3);
        assert_eq!(s.menu.page, 0);
        assert!(input::poll_at(&mut s, BACK, true, &[27], now));
        assert!(s.menu.online.is_none() && !s.menu.open);
    }
}
