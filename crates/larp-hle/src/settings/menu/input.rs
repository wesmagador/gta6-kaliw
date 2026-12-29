//! Edges, repeat and capture for a single GameInput poll.

use super::*;
use crate::modules::gameinput::{is_alt, mnk};
use crate::settings::state;

impl Rebind {
    pub(super) fn next_key(&mut self, raw_vks: &[u8]) -> Option<u8> {
        self.ignored.retain(|key| raw_vks.contains(key));
        if raw_vks.contains(&0x0D) && raw_vks.iter().copied().any(is_alt) {
            // Ignore both halves of the fullscreen shortcut until each lifts.
            self.pending_alt = None;
            for &vk in raw_vks {
                if (vk == 0x0D || is_alt(vk)) && !self.ignored.contains(&vk) {
                    self.ignored.push(vk);
                }
            }
        }
        let mut fresh = raw_vks.iter().copied().filter(|vk| *vk != 0 && !self.ignored.contains(vk));
        let key = fresh.clone().find(|&vk| !matches!(vk, 0x10..=0x12 | 0xA0..=0xA5)).or_else(|| fresh.next());
        if key.is_some_and(is_alt) {
            self.pending_alt = key;
            return None;
        }
        key.or_else(|| self.pending_alt.take())
    }
}

/// The menu's share of a poll of the input (without raw keyboard keys).
pub fn input(held: u32, anything: bool) -> bool {
    input_with_keys(held, anything, &[])
}

/// The menu's share of a poll of the input: `held` actions, `anything` pressed,
/// and `raw_vks` (currently held keyboard virtual keys for live key rebinding).
/// Returns true if the title is to get no input from this poll.
pub fn input_with_keys(held: u32, anything: bool, raw_vks: &[u8]) -> bool {
    input_with_buttons(held, anything, raw_vks, [0; BACK_PADS], 0).0
}

/// Return full capture and the individual closing presses still hidden
/// from gameplay together, using the same poll and connection identities.
pub(crate) fn input_with_buttons(held: u32, anything: bool, raw_vks: &[u8], ids: [u64; BACK_PADS], buttons: u32) -> (bool, u32) {
    let mut guard = state();
    let Some(s) = guard.as_mut() else {
        return (false, 0);
    };
    if let Some(panel) = &mut s.menu.mods {
        panel.buttons = buttons;
    }
    let taken = poll_with_pad_ids(s, held, anything, raw_vks, ids);
    // Serialize ownership with sidebar activation. A delayed, pre-open poll
    // must never clear the capture flag after the UI thread has set it.
    mnk::set_menu_open(taken);
    (taken, s.menu.swallow.as_ref().map_or(0, |hold| hold.sources))
}

/// Another window is in front, though pads still report. F10 stays up but
/// takes no input. False if it is closed.
pub(crate) fn suspend() -> bool {
    let mut guard = state();
    let Some(s) = guard.as_mut().filter(|s| s.menu.open) else { return false };
    suspend_at(s, Instant::now());
    true
}

pub(super) fn suspend_at(s: &mut State, now: Instant) {
    // What is still down on return is not a new press.
    if let Some(panel) = &mut s.menu.mods {
        panel.listening = false;
    }
    s.menu.held = !0;
    s.menu.repeat = None;
    pointer::cancel();
    let mut dirty = mouse::poll(s, None, now) | act(s, Action::Release, now);
    dirty |= std::mem::take(&mut s.menu.armed);
    if s.menu.rebind.take().is_some() {
        mnk::set_capturing_rebind(false);
        s.menu.report(Ok(()), "Reatribuição cancelada.");
        dirty = true;
    }
    view::refresh(s, now, dirty);
}

pub(super) fn poll_with_pad_ids(
    s: &mut State, held: u32, anything: bool, raw_vks: &[u8], ids: [u64; BACK_PADS],
) -> bool {
    // Retire a replaced connection permanently, even if it returns during grace.
    // Leave the navigation mask alone so uninterrupted B is still one Back edge.
    if let Some(hold) = &mut s.menu.swallow {
        for (slot, (&old, &new)) in s.menu.back_ids.iter().zip(&ids).enumerate() {
            if old != new {
                hold.sources &= !(PAD_BACK << slot);
            }
        }
    }
    s.menu.back_ids = ids;
    poll(s, held, anything, raw_vks)
}

pub(super) fn poll(s: &mut State, held: u32, anything: bool, raw_vks: &[u8]) -> bool {
    poll_at(s, held, anything, raw_vks, Instant::now())
}

pub(super) fn poll_at(s: &mut State, held: u32, anything: bool, raw_vks: &[u8], now: Instant) -> bool {
    // Switching between Escape and B without releasing both is still one
    // Back action, but a different button must not prolong the closing press.
    let escape_pressed = held & BACK != 0 && s.menu.held & BACK == 0;
    let mut pressed = held & !s.menu.held & !BACK_SOURCES;
    if held & BACK_SOURCES != 0 && s.menu.held & BACK_SOURCES == 0 {
        pressed |= BACK;
    }
    s.menu.held = held;

    // F10 always wins, even during the release wait or a simultaneous click.
    if pressed & TOGGLE != 0 {
        if s.menu.open {
            act(s, Action::Close(TOGGLE), now);
        } else {
            s.menu.open = true;
            s.menu.swallow = None;
            pointer::set_open(true);
            view::refresh(s, now, true);
        }
        return true;
    }

    if let Some(panel) = &mut s.menu.mods && panel.listening {
        let mouse_down = pointer::take().is_some_and(|p| p.down);
        let result = panel.capture(raw_vks, pressed & BACK != 0, mouse_down);
        let dirty = result.is_some();
        if let Some(status) = result {
            s.menu.status = Some(status);
            if !panel.listening {
                s.menu.held = !0;
                s.menu.repeat = None;
            }
        }
        view::refresh(s, now, dirty);
        return true;
    }
    if s.menu.rebind.is_some() {
        let down = pointer::take().is_some_and(|p| p.down);
        let changed = capture(s, escape_pressed, held & CONFIRM != 0 || down, raw_vks);
        view::refresh(s, now, changed);
        return true;
    }

    let first_person = s.menu.side_panel().is_none() && pressed & FIRST_PERSON != 0;
    if first_person {
        change::flush(s);
        change::first_person(s);
    }
    if !s.menu.open {
        if let Some(hold) = &mut s.menu.swallow {
            hold.sources &= held;
            if anything && now < hold.deadline {
                return true;
            }
            // The grace period is bounded even if Escape, F10 or a single
            // pad's B never comes up. GameInput filters just those sources.
            if hold.sources == 0 {
                s.menu.swallow = None;
            }
        }
        return false;
    }
    let mut dirty = first_person;
    let keys = repeat(&mut s.menu, held, pressed, now);
    if let Some(action) = navigation(&s.menu, keys)
        && (s.menu.drag.is_none() || matches!(action, Action::Close(_)))
    {
        dirty |= s.menu.hover.take().is_some();
        s.menu.reveal = matches!(action, Action::Select(_) | Action::ModRow(_) | Action::Step(_) | Action::Press | Action::Reset);
        dirty |= act(s, action, now);
        if !dirty && s.menu.reveal {
            dirty = s.menu.shown.as_ref().is_some_and(|v| v.scroll != v.scroll_to(v.selected));
            s.menu.reveal = dirty;
        }
    } else {
        dirty |= mouse::poll(s, pointer::take(), now);
    }
    if s.menu.open {
        if s.menu.pending.as_ref().is_some_and(|p| now >= p.due) {
            change::flush(s);
            dirty = true;
        }
        view::refresh(s, now, dirty);
    }
    true
}

fn repeat(menu: &mut Menu, held: u32, pressed: u32, now: Instant) -> u32 {
    let mut act = pressed;
    match menu.repeat {
        _ if pressed & DIRECTIONS != 0 => {
            let d = pressed & DIRECTIONS;
            menu.repeat = Some((d & d.wrapping_neg(), now + REPEAT_AFTER));
        }
        Some((d, _)) if held & d == 0 => menu.repeat = None,
        Some((d, at)) if now >= at => {
            act |= d;
            menu.repeat = Some((d, now + REPEAT_EVERY));
        }
        _ => {}
    }
    act
}

pub(super) fn navigation(menu: &Menu, keys: u32) -> Option<Action> {
    if menu.ask_reset {
        if keys & BACK != 0 {
            return Some(if menu.exit { Action::Close(BACK_SOURCES) } else { Action::CancelResetTab });
        }
        return (keys & CONFIRM != 0).then_some(Action::ConfirmResetTab);
    }
    if keys & BACK != 0 {
        return Some(Action::Close(BACK_SOURCES));
    }
    if keys & RESET_TAB != 0 && menu.side_panel().is_none() {
        return Some(Action::AskResetTab);
    }
    if keys & (NEXT_PAGE | PREV_PAGE) != 0 {
        let count = menu.tab_count();
        let step = if keys & PREV_PAGE != 0 { count - 1 } else { 1 };
        return Some(Action::Tab((menu.tab_index() + step) % count));
    }
    if keys & (UP | DOWN) != 0 {
        if let Some((n, selected)) = menu.side_panel() {
            if n == 0 { return None }
            let step = if keys & UP != 0 { n - 1 } else { 1 };
            return Some(Action::ModRow((selected + step) % n));
        }
        let rows = &menu.items;
        let at = menu.shown.as_ref()?.selected;
        let count = rows.len();
        let step = if keys & UP != 0 { count.saturating_sub(1) } else { 1 };
        return (1..=count).find_map(|i| rows[(at + i * step) % count]).map(Action::Select);
    }
    if keys & (LEFT | RIGHT) != 0 {
        return Some(Action::Step(if keys & LEFT != 0 { -1 } else { 1 }));
    }
    if keys & RESET != 0 {
        return Some(Action::Reset);
    }
    (keys & CONFIRM != 0).then_some(Action::Press)
}

fn capture(s: &mut State, escape: bool, confirming: bool, raw_vks: &[u8]) -> bool {
    let rb = s.menu.rebind.as_mut().unwrap();
    let mouse = mnk::take_rebind_mouse_vk();
    // A fresh Escape cancels even on the poll that releases Enter/A. Never
    // let the click that started a rebind become the binding itself.
    if rb.wait_release && !escape {
        mnk::set_capturing_rebind(false);
        if !confirming {
            rb.wait_release = false;
            rb.ignored.extend_from_slice(raw_vks);
            mnk::set_capturing_rebind(true);
        }
        return false;
    }
    let key = if escape { Some(0x1b) } else { mouse.or_else(|| rb.next_key(raw_vks)) };
    let Some(vk) = key else { return false };
    mnk::set_capturing_rebind(false);
    let index = rb.control_idx;
    s.menu.rebind = None;
    s.menu.repeat = None;
    if vk == 0x1b {
        s.menu.report(Ok(()), "Reatribuição cancelada.");
    } else {
        let binding = (vk != 0x2e).then_some(vk);
        let message = if binding.is_some() { "Tecla atribuída." } else { "Atalho removido." };
        s.menu.report(controls::bind(index, binding), message);
    }
    true
}

pub(super) fn close(s: &mut State, sources: u32, now: Instant) {
    mnk::set_capturing_rebind(false);
    pointer::set_open(false);
    let menu = &mut s.menu;
    // Pause already owns the game. Return its navigation on the next
    // sample, filtering only the closing sources until they lift.
    let deadline = if menu.from_pause { now } else { now + SWALLOW_MAX };
    menu.open = false;
    menu.from_pause = false;
    menu.mods = None;
    menu.online = None;
    menu.armed = false;
    menu.ask_reset = false;
    menu.exit = false;
    menu.drag = None;
    menu.hover = None;
    menu.shown = None;
    menu.sampled = None;
    menu.rebind = None;
    menu.repeat = None;
    // Keep a failed save visible on reopening, including a flush on F10.
    menu.status = menu.status.take().filter(|s| s.problem);
    menu.swallow = Some(CloseHold {
        sources: menu.held & sources,
        deadline,
    });
    overlay::hide();
}
