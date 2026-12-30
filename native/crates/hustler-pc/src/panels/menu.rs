// Kaliw, 2026-12-29: GPL-3.0-or-later.
//! Kaliw's menu over the game: the advanced settings (F10, or the entry of the game's pause menu), "Mods" and "Online".
//!
//! It is the menu of Kaliw's normal renderer, in the look of the game's own settings: the same picture (`larp_overlay::settings`), the same pages and
//! words (`crates/larp-hle/src/settings/menu`: `catalog.rs`, `controls.rs`, `mods`, `online.rs`), and the same keys. What is here is what the player
//! does on it, and what comes of that for the options this renderer has ([`crate::settings::shown`]).
use std::collections::HashMap;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use hustler_input::{Device, mnk};
use larp_game::settings::{Setting as Def, When};
use larp_overlay::settings::{Control, Info, InputPrompt, ResetPrompt, Row, Screen, Setting, SettingsView, Status, Tag, Target};
use larp_overlay::{KeyHint, Point};

use super::catalog::{self, Item, Kind, Tab};
use super::controls::{self, Id};
use super::{achievements, mods, online};
use crate::settings::Shown;

/// A value stands for so long before it counts: whoever goes through many of them means the last one.
const RESTS: Duration = Duration::from_millis(400);
const ESCAPE: u8 = 0x1b;
const DELETE: u8 = 0x2e;

/// What the player wants of the menu, by key or pad.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Do {
    Up,
    Down,
    Left,
    Right,
    Enter,
    Back,
    TabBefore,
    TabAfter,
    /// The value it has if the player says nothing.
    Restore,
    /// ... for the whole page.
    RestoreTab,
}

/// ... with the mouse.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Mouse {
    Moved,
    Down,
    Up,
    /// Notches towards the player.
    Wheel(f32),
}

/// What is done on one of the three screens (`mods/panel.rs` and `online.rs` take it as well).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Action {
    /// A row of "Mods" or "Online".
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
    Close,
}

#[derive(Clone, Copy)]
enum Drag {
    Slider(Item),
    Scrollbar,
}

#[derive(Clone, Copy, Default)]
struct Position {
    /// (Its row changes when a setting above it comes or goes.)
    item: Option<Item>,
    scroll: f32,
}

/// The pages of the settings, and "Conquistas".
const PAGES: usize = Tab::ALL.len() + 1;

struct Pending {
    item: Item,
    /// The choice itself, not its place in the order it is shown in.
    index: usize,
    due: Instant,
}

/// The options, and who changes them.
pub(super) struct Options {
    pub(super) all: fn() -> Vec<Shown>,
    pub(super) choose: fn(&str, Option<usize>) -> Result<(), String>,
}

pub(super) struct Menu {
    options: Options,
    opts: Vec<Shown>,
    from_pause: bool,
    mods: Option<mods::Panel>,
    online: Option<online::Panel>,
    /// The page after those of the settings, once it was shown.
    achievements: Option<achievements::Panel>,
    page: usize,
    positions: [Position; PAGES],
    pending: Option<Pending>,
    /// The next key is for this control; and whether what asked for that has been let go.
    rebind: Option<(usize, bool)>,
    armed: bool,
    ask_reset: bool,
    /// What is asked is whether to end the game, and nothing else is shown.
    exit: bool,
    ends: bool,
    status: Option<Status>,
    hover: Option<Target>,
    drag: Option<Drag>,
    /// The left button of the mouse is down.
    down: bool,
    device: Device,
    /// The rows as they were shown last; a heading is none.
    items: Vec<Option<Item>>,
    reveal: bool,
    fps: Option<f32>,
    /// Generated and own pictures for each of the game's.
    each: Option<f32>,
    view: Option<SettingsView>,
    closed: bool,
}

// ---- The options ------------------------------------------------------------------------------------------------------------------------------

/// A text for a value: one of the choices, or a number.
fn number(def: &Def, text: &str) -> Option<f64> {
    // ("DLSS where the card has it, else FSR": not off, that is all there is to know.)
    let text = if text.starts_with("DLSS") { "dlss" } else { text };
    let by_name = def.choices.iter().find(|c| c.text.eq_ignore_ascii_case(text)).map(|c| c.value);
    by_name.or_else(|| text.parse().ok()).or_else(|| Some(text.strip_suffix('%')?.parse::<f64>().ok()? / 100.0))
}

/// A value nobody chose, in words.
fn usual(opt: &Shown) -> String {
    match (opt.def.key, opt.usual.as_str()) {
        ("skip_intro", _) => "do launcher".into(),
        (_, "" | "game") => "Jogo".into(),
        (_, text) if text.starts_with("DLSS") => "Automático".into(),
        (_, text) => match number(opt.def, text) {
            Some(v) if opt.def.choices.iter().any(|c| (c.value - v).abs() < 1e-4) => value(opt.def, Some(v)),
            _ => text.to_owned(),
        },
    }
}

fn value(def: &Def, number: Option<f64>) -> String {
    let Some(v) = number else { return "Jogo".into() };
    match def.choices.iter().find(|c| (c.value - v).abs() < 1e-4) {
        Some(c) => catalog::choice(def.key, c.text).into_owned(),
        None => format!("{}", (v * 1000.0).round() / 1000.0),
    }
}

/// It counts from the next start on, and the game began with another choice.
fn waits_for_start(opt: &Shown, pick: Option<usize>) -> bool {
    static BEGAN: OnceLock<HashMap<&'static str, Option<usize>>> = OnceLock::new();
    let began = BEGAN.get_or_init(|| crate::settings::shown().into_iter().map(|o| (o.def.key, o.pick)).collect());
    matches!(opt.def.when, When::Start(_)) && began.get(opt.def.key).is_some_and(|&began| began != pick)
}

/// The choices of something in the order they are shown, and which it is.
struct Steps {
    order: Vec<usize>,
    at: Option<usize>,
}

impl Steps {
    fn next(&self, action: Action, switch: bool) -> Option<usize> {
        let last = self.order.len().checked_sub(1)?;
        let index = match action {
            Action::Fraction(f) => (f.clamp(0.0, 1.0) * last as f32).round() as usize,
            Action::PickChoice(at) if at <= last => at,
            Action::Press if switch => usize::from(self.at.unwrap_or(0) == 0),
            Action::Step(by) => self.at.map_or(0, |at| at.saturating_add_signed(by as isize).min(last)),
            _ => return None,
        };
        (self.at != Some(index)).then(|| self.order[index])
    }
}

impl Menu {
    /// `screen`: "Mods", "Online", [`super::EXIT`], or empty for the settings.
    pub(super) fn open(screen: &str, from_pause: bool, options: Options) -> Menu {
        let opts = (options.all)();
        Menu {
            options,
            opts,
            from_pause,
            mods: (screen == "Mods").then(mods::Panel::open),
            online: (screen == "Online").then(online::Panel::open),
            achievements: None,
            page: 0,
            positions: Default::default(),
            pending: None,
            rebind: None,
            armed: false,
            ask_reset: screen == super::EXIT,
            exit: screen == super::EXIT,
            ends: false,
            status: None,
            hover: None,
            drag: None,
            down: false,
            device: hustler_input::device(),
            items: Vec::new(),
            reveal: true,
            fps: None,
            each: None,
            view: None,
            closed: false,
        }
    }

    /// An option was changed elsewhere, by a key of its own.
    pub(super) fn refresh(&mut self) {
        self.opts = (self.options.all)();
    }

    pub(super) fn closed(&self) -> bool {
        self.closed
    }

    /// It was closed with a yes to "Sair do jogo".
    pub(super) fn ends(&self) -> bool {
        self.ends
    }

    fn option(&self, key: &str) -> Option<&Shown> {
        self.opts.iter().find(|o| o.def.key == key)
    }

    fn pending(&self, item: Item) -> Option<usize> {
        self.pending.as_ref().filter(|p| p.item == item).map(|p| p.index)
    }

    /// What is chosen for it, also if that does not count yet.
    fn pick(&self, opt: &Shown) -> Option<usize> {
        self.pending(Item::Option(opt.def.key)).or(opt.pick)
    }

    fn now(&self, opt: &Shown) -> Option<f64> {
        match (&opt.fixed, self.pick(opt)) {
            (Some((text, _)), _) => number(opt.def, text),
            (None, Some(i)) => Some(opt.def.choices[i].value),
            (None, None) => number(opt.def, &opt.usual),
        }
    }

    fn steps(&self, opt: &Shown) -> Steps {
        let order = catalog::order(opt.def);
        let far = |i: usize, v: f64| (opt.def.choices[i].value - v).abs();
        let at = self.now(opt).and_then(|v| (0..order.len()).min_by(|&a, &b| far(order[a], v).total_cmp(&far(order[b], v))));
        Steps { order, at }
    }

    /// The value as it is shown: one that nobody chose has its own words.
    fn shown(&self, opt: &Shown) -> String {
        if opt.fixed.is_none() && self.pick(opt).is_none() { usual(opt) } else { value(opt.def, self.now(opt)) }
    }

    fn visible(&self, item: Item) -> bool {
        let Item::Option(key) = item else { return true };
        self.option(key).is_some() && catalog::relevant(key, &|key| self.option(key).and_then(|opt| self.now(opt)).unwrap_or_default())
    }

    // ---- What is done ---------------------------------------------------------------------------------------------------------------------

    fn report(&mut self, went: Result<(), String>, success: &str) {
        self.status = Some(match went {
            Ok(()) => Status { text: success.into(), problem: false },
            Err(text) => Status { text, problem: true },
        });
    }

    fn selected(&self) -> Option<Item> {
        self.positions[self.page].item
    }

    /// The settings are at their last page.
    fn at_achievements(&self) -> bool {
        self.page + 1 == PAGES
    }

    /// Of "Mods", "Online" or "Conquistas", if it is one of them: how many rows, and which the player is at.
    fn side(&self) -> Option<(usize, usize)> {
        match (&self.online, &self.mods) {
            (Some(panel), _) => Some((panel.count(), panel.selected())),
            (_, Some(panel)) => Some((panel.count(), panel.selected)),
            _ => self.achievements.as_ref().filter(|_| self.at_achievements()).map(|panel| (panel.count(), panel.selected)),
        }
    }

    /// The page, and how many there are.
    fn tabs(&self) -> (usize, usize) {
        match (&self.online, &self.mods) {
            (Some(panel), _) => (panel.page, online::TABS.len()),
            (_, Some(panel)) => (panel.page, mods::TABS.len()),
            _ => (self.page, PAGES),
        }
    }

    fn leave(&mut self) {
        (self.status, self.armed, self.drag) = (None, false, None);
    }

    fn act(&mut self, action: Action, now: Instant) {
        if self.at_achievements() && !matches!(action, Action::Close | Action::Release | Action::Tab(_) | Action::Scroll(_)) {
            let went = self.achievements.as_mut().map_or(Ok(None), |panel| panel.action(action));
            self.status = match went {
                Ok(said) => said.map(|text| Status { text: text.into(), problem: false }),
                Err(text) => Some(Status { text, problem: true }),
            };
            return;
        }
        if self.side().is_some() && !self.at_achievements() && !matches!(action, Action::Close | Action::Release) {
            if matches!(action, Action::Tab(_)) {
                (self.hover, self.reveal) = (None, true);
            }
            let went = match (&mut self.online, &mut self.mods) {
                (Some(panel), _) => panel.action(action, now),
                (_, Some(panel)) => panel.action(action),
                _ => return,
            };
            self.status = match went {
                Ok(said) => said.map(|text| Status { text: text.into(), problem: false }),
                Err(text) => Some(Status { text, problem: true }),
            };
            return;
        }
        match action {
            Action::ModRow(_) => {}
            Action::Close => {
                self.flush();
                mnk::set_capturing_rebind(false);
                self.closed = true;
            }
            Action::AskResetTab => {
                if self.flush() {
                    (self.ask_reset, self.hover) = (true, None);
                }
            }
            // (The question was all there was: back to the game's pause menu.)
            Action::CancelResetTab | Action::ConfirmResetTab if self.exit => {
                self.ends = action == Action::ConfirmResetTab;
                self.closed = true;
            }
            Action::CancelResetTab => (self.ask_reset, self.hover) = (false, None),
            Action::ConfirmResetTab => {
                (self.ask_reset, self.hover) = (false, None);
                self.reset_tab();
            }
            Action::Tab(page) if page != self.page => {
                self.leave();
                if self.flush() {
                    (self.page, self.hover) = (page, None);
                    if self.at_achievements() && self.achievements.is_none() {
                        self.achievements = Some(achievements::Panel::open());
                    }
                }
            }
            Action::Select(item) if self.selected() != Some(item) => {
                self.leave();
                // (One that is only there with the new choice is not changed when that is not kept.)
                if self.flush() {
                    self.positions[self.page].item = Some(item);
                }
            }
            Action::Tab(_) | Action::Select(_) => {}
            Action::Scroll(to) => {
                if let Some(view) = &self.view {
                    self.positions[self.page].scroll = to.clamp(0.0, view.scroll_most());
                    self.hover = None;
                }
            }
            Action::Release => {
                self.drag = None;
                self.flush();
            }
            _ => {
                if let Some(item) = self.selected() {
                    self.edit(item, action, now);
                }
            }
        }
    }

    fn edit(&mut self, item: Item, action: Action, now: Instant) {
        if let Item::Control(id) = item {
            if controls::fixed(id).is_some() {
                return;
            }
            if let Err(why) = controls::active() {
                return self.report(Err(why.into()), "");
            }
        }
        let (steps, switch) = match item {
            Item::Option(key) => {
                let Some(opt) = self.option(key) else { return };
                let kind = catalog::kind(opt.def);
                if opt.fixed.is_some() || kind == Kind::Fixed {
                    return;
                }
                (self.steps(opt), kind == Kind::Switch)
            }
            Item::Control(Id::ResetDefaults) => {
                if action == Action::Press {
                    if self.armed {
                        self.report(controls::reset(Id::ResetDefaults), "Mouse e teclado restaurados.");
                    }
                    self.armed = !self.armed;
                }
                return;
            }
            Item::Control(Id::Bind(i)) if action == Action::Press => {
                (self.rebind, self.status) = (Some((i, false)), None);
                return;
            }
            Item::Control(id) => {
                let at = self.pending(item).unwrap_or_else(|| controls::index(id));
                let switch = matches!(controls::control(id, Some(at), false), Control::Switch(_));
                (Steps { order: (0..controls::count(id)).collect(), at: Some(at) }, switch)
            }
        };
        if action == Action::Reset {
            self.pending = None;
            self.commit(item, None);
        } else if let Some(index) = steps.next(action, switch) {
            self.pending = Some(Pending { item, index, due: now + RESTS });
            self.status = None;
        }
    }

    /// What waits counts now. False: that went wrong.
    fn flush(&mut self) -> bool {
        let Some(p) = self.pending.take() else { return true };
        self.commit(p.item, Some(p.index));
        self.status.as_ref().is_none_or(|said| !said.problem)
    }

    fn commit(&mut self, item: Item, index: Option<usize>) {
        match item {
            Item::Control(id) => {
                let went = index.map_or_else(|| controls::reset(id), |i| controls::apply(id, i));
                self.report(went, &format!("{} salvo.", controls::words(id).0));
            }
            Item::Option(key) => self.change(key, index),
        }
    }

    fn change(&mut self, key: &'static str, to: Option<usize>) {
        self.status = None;
        if self.option(key).is_none_or(|opt| opt.pick == to || opt.fixed.is_some()) {
            return;
        }
        let went = (self.options.choose)(key, to).map_err(|why| {
            tracing::warn!("panels: {key}: {why}");
            "Não foi possível salvar settings.ini. Verifique as permissões do arquivo.".to_owned()
        });
        self.opts = (self.options.all)();
        let Some(opt) = self.option(key) else { return };
        let later = if waits_for_start(opt, to) { ", ao reiniciar" } else { "" };
        let said = format!("{}: {}{later}", catalog::words(key).label, self.shown(opt));
        self.report(went, &said);
    }

    fn reset_tab(&mut self) {
        self.pending = None;
        let mut count = 0usize;
        for item in self.items.clone().into_iter().flatten() {
            match item {
                Item::Option(key) => {
                    if self.option(key).is_none_or(|opt| opt.pick.is_none() || opt.fixed.is_some()) {
                        continue;
                    }
                    self.change(key, None);
                    if self.status.as_ref().is_some_and(|said| said.problem) {
                        return;
                    }
                }
                Item::Control(id) => {
                    if id == Id::ResetDefaults || controls::fixed(id).is_some() || controls::is_default(id) {
                        continue;
                    }
                    if let Err(why) = controls::reset(id) {
                        return self.report(Err(why), "");
                    }
                }
            }
            count += 1;
        }
        let said = if count == 0 { "Esta aba já está no padrão.".into() } else { format!("Aba redefinida ({count} ajustes restaurados).") };
        self.report(Ok(()), &said);
    }

    // ---- What it hears --------------------------------------------------------------------------------------------------------------------

    /// The next key is for something, whatever it is.
    fn listens(&self) -> bool {
        self.rebind.is_some() || self.mods.as_ref().is_some_and(|panel| panel.listening)
    }

    /// A key went down. `again`: it is held.
    pub(super) fn key(&mut self, vk: u8, again: bool, now: Instant) {
        self.device = Device::Keys;
        if self.listens() {
            if !again {
                self.heard(Some(vk));
            }
        } else if let Some(what) = super::wanted(vk, again) {
            self.does(what, now);
        }
    }

    /// The buttons of the pads as they are, and what they want.
    pub(super) fn pad(&mut self, buttons: u32, what: Option<Do>, now: Instant) {
        if let Some(panel) = &mut self.mods {
            panel.buttons = buttons;
        }
        if buttons != 0 {
            self.device = hustler_input::pad_device();
        }
        if self.mods.as_ref().is_some_and(|panel| panel.listening) {
            let said = self.mods.as_mut().and_then(|panel| panel.capture(&[], what == Some(Do::Back), self.down));
            self.status = said.or(self.status.take());
        } else if self.rebind.is_some() {
            // (No button of a pad can be a key.)
            if what.is_some() {
                self.heard(Some(ESCAPE));
            }
        } else if let Some(what) = what {
            self.does(what, now);
        }
    }

    /// The key for what listens; none: there was none, but a button of the mouse may have been pressed.
    fn heard(&mut self, vk: Option<u8>) {
        if let Some(panel) = self.mods.as_mut().filter(|panel| panel.listening) {
            if let Some(vk) = vk {
                self.status = panel.capture(&[vk], vk == ESCAPE, self.down).or(self.status.take());
            }
            return;
        }
        let Some((index, began)) = self.rebind else { return };
        if !began {
            // (The click that asked for it is none that counts.)
            if !self.down {
                mnk::set_capturing_rebind(true);
                self.rebind = Some((index, true));
            }
            if vk.is_none() {
                return;
            }
        }
        let Some(vk) = vk.or_else(mnk::take_rebind_mouse_vk) else { return };
        mnk::set_capturing_rebind(false);
        self.rebind = None;
        if vk == ESCAPE {
            self.report(Ok(()), "Reatribuição cancelada.");
        } else {
            let to = (vk != DELETE).then_some(vk);
            let went = controls::bind(index, to);
            self.report(went, if to.is_some() { "Tecla atribuída." } else { "Atalho removido." });
        }
    }

    fn does(&mut self, what: Do, now: Instant) {
        // (A slider that is pulled is not left meanwhile.)
        let Some(action) = self.navigation(what).filter(|&action| self.drag.is_none() || action == Action::Close) else { return };
        self.hover = None;
        self.reveal = matches!(action, Action::Select(_) | Action::ModRow(_) | Action::Step(_) | Action::Press | Action::Reset);
        self.act(action, now);
    }

    fn navigation(&self, what: Do) -> Option<Action> {
        if self.ask_reset {
            return match what {
                Do::Back => Some(Action::CancelResetTab),
                Do::Enter => Some(Action::ConfirmResetTab),
                _ => None,
            };
        }
        let (tab, tabs) = self.tabs();
        Some(match what {
            Do::Back => Action::Close,
            Do::RestoreTab => return self.side().is_none().then_some(Action::AskResetTab),
            Do::TabBefore => Action::Tab((tab + tabs - 1) % tabs),
            Do::TabAfter => Action::Tab((tab + 1) % tabs),
            Do::Up | Do::Down => {
                let count = self.side().map_or(self.items.len(), |side| side.0);
                let step = if what == Do::Up { count.checked_sub(1)? } else { 1 };
                if let Some((_, at)) = self.side() {
                    return (count > 0).then(|| Action::ModRow((at + step) % count));
                }
                let at = self.view.as_ref()?.selected;
                return (1..=count).find_map(|i| self.items[(at + i * step) % count]).map(Action::Select);
            }
            Do::Left => Action::Step(-1),
            Do::Right => Action::Step(1),
            Do::Restore => Action::Reset,
            Do::Enter => Action::Press,
        })
    }

    /// The mouse did something at a place of the menu, in the units it is laid out in. `down`: its left button is.
    pub(super) fn mouse(&mut self, what: Mouse, at: Point, down: bool, now: Instant) {
        self.down = down;
        if self.listens() {
            return;
        }
        let Some(view) = &self.view else { return };
        if let Some(drag) = self.drag {
            let action = match drag {
                Drag::Slider(item) if self.selected() == Some(item) => Action::Fraction(view.slider_fraction(view.selected, at)),
                Drag::Slider(_) => Action::Release,
                Drag::Scrollbar => Action::Scroll(view.scroll_at(at)),
            };
            self.act(action, now);
            if !down {
                self.act(Action::Release, now);
            }
            return;
        }
        if let Mouse::Wheel(notches) = what {
            let to = (view.scroll + notches * 100.0).clamp(0.0, view.scroll_most());
            return self.act(Action::Scroll(to), now);
        }
        let pressed = what == Mouse::Down;
        if !pressed && (what != Mouse::Moved || down) {
            return;
        }
        self.device = Device::Keys;
        let target = view.target(at);
        // (A whole slider is lit, wherever on it the pointer is.)
        self.hover = match target {
            Some(Target::Slider(i, _)) => Some(Target::Slider(i, 0.0)),
            Some(Target::Scrollbar(_)) => Some(Target::Scrollbar(0.0)),
            other => other,
        };
        let Some(target) = target else { return };
        if let Target::Row(i) | Target::Previous(i) | Target::Next(i) | Target::Switch(i) | Target::Press(i) | Target::Slider(i, _) = target {
            if let Some((_, selected)) = self.side() {
                if selected != i {
                    self.act(Action::ModRow(i), now);
                }
            } else if let Some(item) = self.items.get(i).copied().flatten() {
                self.act(Action::Select(item), now);
                if self.selected() != Some(item) {
                    // (The change before was not kept. What is said of that stays.)
                    return;
                }
            }
        }
        if !pressed {
            return;
        }
        let (tab, tabs) = self.tabs();
        let action = match target {
            Target::Row(_) => return,
            Target::Tab(page) => Action::Tab(page),
            Target::PrevTab => Action::Tab((tab + tabs - 1) % tabs),
            Target::NextTab => Action::Tab((tab + 1) % tabs),
            Target::Close => Action::Close,
            Target::Previous(_) => Action::Step(-1),
            Target::Next(_) => Action::Step(1),
            Target::ConfirmSelection if self.ask_reset => Action::ConfirmResetTab,
            Target::Press(_) | Target::Switch(_) | Target::ConfirmSelection => Action::Press,
            Target::OptionChoice(i) => Action::PickChoice(i),
            Target::Reset => Action::Reset,
            Target::ResetTab => Action::AskResetTab,
            Target::CancelReset => Action::CancelResetTab,
            Target::Slider(_, fraction) => {
                self.drag = self.selected().map(Drag::Slider);
                Action::Fraction(fraction)
            }
            Target::Scrollbar(scroll) => {
                self.drag = Some(Drag::Scrollbar);
                Action::Scroll(scroll)
            }
        };
        self.act(action, now);
    }

    /// What comes with time alone.
    pub(super) fn turn(&mut self, now: Instant) {
        if self.rebind.is_some() {
            self.heard(None);
        }
        if self.pending.as_ref().is_some_and(|p| now >= p.due) {
            self.flush();
        }
        if let Some(panel) = &mut self.online {
            panel.poll(now);
        }
        if self.at_achievements() && let Some(panel) = &mut self.achievements {
            panel.poll(now);
        }
    }

    /// F10, or somebody else, closes it: what was begun is ended.
    pub(super) fn close(&mut self) {
        self.act(Action::Close, Instant::now());
    }

    pub(super) fn runs_at(&mut self, fps: Option<f32>, each: Option<f32>) {
        (self.fps, self.each) = (fps, each);
    }

    // ---- How it looks ---------------------------------------------------------------------------------------------------------------------

    /// The menu as it is now, if it is not as it was.
    pub(super) fn anew(&mut self) -> Option<&SettingsView> {
        let view = self.look();
        if self.view.as_ref() == Some(&view) {
            return None;
        }
        self.view = Some(view);
        self.view.as_ref()
    }

    pub(super) fn view(&self) -> Option<&SettingsView> {
        self.view.as_ref()
    }

    fn look(&mut self) -> SettingsView {
        let prompt = match self.device {
            Device::Keys => InputPrompt::KeyboardMouse,
            Device::Pad => InputPrompt::Xbox,
            Device::PlayStation => InputPrompt::PlayStation,
        };
        let mut view = SettingsView {
            from_pause: self.from_pause,
            screen: Screen::Settings,
            version: String::new(),
            tabs: Vec::new(),
            tab: self.tabs().0,
            limiter: None,
            fps: self.fps,
            vram: None,
            rows: Vec::new(),
            selected: 0,
            scroll: 0.0,
            info: Info::default(),
            status: self.status.clone(),
            hints: hints(self.listens()),
            hover: self.hover,
            prompt,
            ask_reset: None,
        };
        let reveal = std::mem::take(&mut self.reveal);
        let settle = |view: &mut SettingsView, any: bool| {
            view.scroll = view.scroll.min(view.scroll_most());
            if reveal && any {
                view.scroll = view.scroll_to(view.selected);
            }
        };
        if let Some(panel) = &mut self.online {
            view.screen = Screen::Online;
            view.tabs = online::TABS.map(String::from).into();
            (view.rows, view.info) = panel.content();
            (view.selected, view.scroll) = (panel.selected(), panel.scroll());
            view.status = view.status.or_else(|| panel.status());
            settle(&mut view, panel.count() != 0);
            panel.set_scroll(view.scroll);
            return view;
        }
        if let Some(panel) = &mut self.mods {
            view.screen = Screen::Mods;
            view.tabs = mods::TABS.map(String::from).into();
            (view.rows, view.info) = panel.content(prompt == InputPrompt::PlayStation);
            (view.selected, view.scroll) = (panel.selected, panel.scroll);
            settle(&mut view, panel.count() != 0);
            panel.scroll = view.scroll;
            return view;
        }
        view.tabs = Tab::ALL.iter().map(|tab| tab.name()).chain([achievements::TAB]).map(String::from).collect();
        if self.at_achievements() {
            if let Some(panel) = &self.achievements {
                (view.rows, view.info) = panel.content();
                (view.selected, view.scroll) = (panel.selected, self.positions[self.page].scroll);
            }
            let any = !view.rows.is_empty();
            settle(&mut view, any);
            self.positions[self.page].scroll = view.scroll;
            return view;
        }
        let mut items = Vec::new();
        for group in catalog::groups(Tab::ALL[self.page]) {
            let entries: Vec<Item> = group.items.iter().copied().filter(|&item| self.visible(item)).collect();
            if entries.is_empty() {
                continue;
            }
            if !group.title.is_empty() {
                view.rows.push(Row::Heading { title: group.title.into(), note: group.note.map(str::to_owned), major: group.major });
                items.push(None);
            }
            for item in entries {
                view.rows.push(Row::Setting(self.setting(item)));
                items.push(Some(item));
            }
        }
        let at = |wanted: Item| items.iter().position(|&item| item == Some(wanted));
        view.selected = self.selected().and_then(at).or_else(|| items.iter().position(Option::is_some)).unwrap_or_default();
        let item = items.get(view.selected).copied().flatten();
        self.items = items;
        self.positions[self.page].item = item;
        view.scroll = self.positions[self.page].scroll;
        view.info = item.map(|item| self.info(item)).unwrap_or_default();
        view.status = view.status.or_else(|| self.stands(item?));
        view.ask_reset = self.ask_reset.then(|| if self.exit { catalog::exit_prompt() } else { ResetPrompt {
            title: format!("REDEFINIR {}?", Tab::ALL[self.page].name()),
            body: "Todos os ajustes alterados nesta aba voltarão para os valores padrão. Suas escolhas em outras abas permanecem intactas.".into(),
            yes: "SIM".into(),
            no: "NÃO".into(),
        } });
        settle(&mut view, item.is_some());
        self.positions[self.page].scroll = view.scroll;
        view
    }

    fn setting(&self, item: Item) -> Setting {
        match item {
            Item::Option(key) => {
                let Some(opt) = self.option(key) else { return empty() };
                let (steps, pick) = (self.steps(opt), self.pick(opt));
                let (index, count) = (steps.at.unwrap_or_default(), steps.order.len());
                let text = self.shown(opt);
                let control = match catalog::kind(opt.def) {
                    _ if opt.fixed.is_some() => Control::Fixed(text),
                    Kind::Fixed => Control::Fixed(text),
                    Kind::Switch => Control::Switch(self.now(opt).is_some_and(|v| v != 0.0)),
                    Kind::Slider => Control::Slider { value: text, fraction: index as f32 / count.saturating_sub(1).max(1) as f32 },
                    Kind::Stepper => Control::Stepper { value: text, index, count },
                };
                let tag = if opt.fixed.is_some() {
                    Some("Ambiente".into())
                } else {
                    waits_for_start(opt, pick).then(|| "Reiniciar".into())
                };
                let as_usual = |i: usize| number(opt.def, &opt.usual).is_some_and(|v| (opt.def.choices[i].value - v).abs() < 1e-4);
                let changed = opt.fixed.is_none() && pick.is_some_and(|i| !as_usual(i));
                Setting { label: catalog::words(key).label.into(), control, tag, changed }
            }
            Item::Control(id) => {
                let label = controls::words(id).0.into();
                if let Some((_, value)) = controls::fixed(id) {
                    return Setting { label, control: Control::Fixed(value.into()), tag: Some("Ambiente".into()), changed: false };
                }
                let pending = self.pending(item);
                let listening = self.rebind.is_some_and(|(i, _)| id == Id::Bind(i));
                let control = if id == Id::ResetDefaults && self.armed {
                    Control::Button("Pressione novamente".into())
                } else {
                    controls::control(id, pending, listening)
                };
                let tag: Option<Tag> = controls::waits_for_start(id, pending).then(|| "Reiniciar".into());
                Setting { label, control, tag, changed: !controls::is_default(id) }
            }
        }
    }

    fn info(&self, item: Item) -> Info {
        const NOW: &str = "Passa a valer imediatamente.";
        const START: &str = "Passa a valer ao reiniciar o jogo.";
        match item {
            Item::Option(key) => {
                let Some(opt) = self.option(key) else { return Info::default() };
                let words = catalog::words(key);
                if let Some((_, by)) = &opt.fixed {
                    return fixed(words.label, words.about, by);
                }
                let applies = match opt.def.when {
                    When::Now => NOW,
                    When::Reset => "Passa a valer imediatamente (reinicia o quadro uma vez).",
                    When::Start(_) => START,
                };
                let default = usual(opt);
                let mut facts = vec![("Aplica".into(), applies.into())];
                if key == "frame_generation" {
                    let running = self.each.map_or_else(|| "desativado".into(), |n| format!("{n:.0}×"));
                    facts.push(("Gerando agora".into(), running));
                }
                facts.push(("Padrão".into(), default.clone()));
                let steps = self.steps(opt);
                let options = match catalog::kind(opt.def) {
                    Kind::Stepper => {
                        let one = |(at, &i): (usize, &usize)| (catalog::choice(key, opt.def.choices[i].text).into_owned(), steps.at == Some(at));
                        steps.order.iter().enumerate().map(one).collect()
                    }
                    Kind::Switch => {
                        let on = self.now(opt).is_some_and(|v| v != 0.0);
                        vec![("desativado".into(), !on), ("ativado".into(), on)]
                    }
                    _ => Vec::new(),
                };
                Info {
                    title: words.label.into(),
                    notice: None,
                    about: words.about.into(),
                    facts,
                    default_label: Some(format!("Padrão (Camada): {default}")),
                    options,
                    apply_note: Some(applies.into()),
                    footnote: Some("Padrão: o valor que a camada escolhe (entre parênteses).".into()),
                    reset: self.pick(opt).is_some(),
                }
            }
            Item::Control(id) => {
                let (label, about) = controls::words(id);
                if let Some((by, _)) = controls::fixed(id) {
                    return fixed(label, about, by);
                }
                if id == Id::ResetDefaults {
                    return Info { title: label.into(), about: about.into(), apply_note: Some(NOW.into()), ..Info::default() };
                }
                let applies = if controls::next_start(id) { START } else { NOW };
                let default = controls::default_text(id);
                let options = controls::option_names(id).map(|(names, now)| {
                    let at = self.pending(item).unwrap_or(now);
                    names.iter().enumerate().map(|(i, &name)| (name.to_owned(), i == at)).collect()
                });
                Info {
                    title: label.into(),
                    about: about.into(),
                    facts: vec![("Aplica".into(), applies.into()), ("Padrão".into(), default.clone())],
                    default_label: (!default.is_empty()).then(|| format!("Padrão: {default}")),
                    options: options.unwrap_or_default(),
                    apply_note: Some(applies.into()),
                    reset: self.pending(item).is_some() || !controls::is_default(id),
                    ..Info::default()
                }
            }
        }
    }

    /// What there is to say of the row the player is at.
    fn stands(&self, item: Item) -> Option<Status> {
        let (text, problem) = match item {
            Item::Control(_) if self.rebind.is_some() => ("Pressione uma tecla ou Mouse1 a Mouse5.".to_owned(), false),
            Item::Control(_) => match controls::active() {
                Err(why) => (why.to_owned(), false),
                Ok(()) => {
                    mnk::trouble().first()?;
                    ("Há linhas no bindings.ini que não foram entendidas e ficaram de fora.".into(), true)
                }
            },
            Item::Option(_) => {
                crate::settings::trouble()?;
                ("Não foi possível ler o settings.ini. As opções dele não valem até reiniciar.".into(), true)
            }
        };
        Some(Status { text, problem })
    }
}

fn empty() -> Setting {
    Setting { label: String::new(), control: Control::Fixed(String::new()), tag: None, changed: false }
}

fn fixed(title: &str, about: &str, by: &str) -> Info {
    Info {
        title: title.into(),
        about: format!("{about} A variável de ambiente {by} fixa este valor."),
        apply_note: Some("Definido pelo ambiente.".into()),
        ..Info::default()
    }
}

fn hints(listening: bool) -> Vec<KeyHint> {
    let hint = |keys: &[&str], action: &str| KeyHint { keys: keys.iter().map(|&key| key.into()).collect(), action: action.into() };
    if listening {
        return vec![hint(&["Esc"], "Cancelar"), hint(&["Delete"], "Limpar"), hint(&["F10"], "Fechar")];
    }
    vec![hint(&["↑", "↓"], "Mover"), hint(&["←", "→"], "Alterar"), hint(&["Q/E"], "Aba"), hint(&["Esc"], "Voltar")]
}

#[cfg(test)]
mod tests {
    use std::sync::{Mutex, MutexGuard, PoisonError};

    use larp_game::settings::SETTINGS;

    use super::*;

    /// What is chosen in these tests; one test at a time.
    static CHOSEN: Mutex<Vec<(&'static str, usize)>> = Mutex::new(Vec::new());
    static ONE: Mutex<()> = Mutex::new(());

    fn chosen() -> MutexGuard<'static, Vec<(&'static str, usize)>> {
        CHOSEN.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn all() -> Vec<Shown> {
        let of = |def: &'static Def| Shown {
            def,
            usual: def.target.layer_default().map_or_else(|| def.choices[0].text.to_owned(), str::to_owned),
            pick: chosen().iter().find(|c| c.0 == def.key).map(|c| c.1),
            fixed: (def.key == "taa").then(|| (def.choices[0].text.to_owned(), "LARP_TAA")),
        };
        SETTINGS.iter().filter(|def| !def.at_launch() && !def.ini_only()).map(of).collect()
    }

    fn choose(key: &str, to: Option<usize>) -> Result<(), String> {
        let key = SETTINGS.iter().find(|def| def.key == key).ok_or("none")?.key;
        let mut all = chosen();
        all.retain(|c| c.0 != key);
        all.extend(to.map(|to| (key, to)));
        Ok(())
    }

    fn menu() -> (MutexGuard<'static, ()>, Menu) {
        let one = ONE.lock().unwrap_or_else(PoisonError::into_inner);
        chosen().clear();
        let mut menu = Menu::open("", true, Options { all, choose });
        menu.anew();
        (one, menu)
    }

    fn go(menu: &mut Menu, key: &'static str) {
        let page = Tab::ALL.iter().position(|&tab| catalog::groups(tab).iter().any(|g| g.items.contains(&Item::Option(key)))).unwrap();
        let now = Instant::now();
        menu.act(Action::Tab(page), now);
        menu.act(Action::Select(Item::Option(key)), now);
        menu.anew();
    }

    #[test]
    fn every_option_of_this_renderer_has_a_row_and_words_of_its_own() {
        let (_one, _) = menu();
        for opt in all() {
            let item = Item::Option(opt.def.key);
            let pages = Tab::ALL.iter().filter(|&&tab| catalog::groups(tab).iter().any(|g| g.items.contains(&item))).count();
            assert_eq!(pages, 1, "{}", opt.def.key);
            assert_ne!(catalog::words(opt.def.key).about, opt.def.about, "{} is not in the menu's language", opt.def.key);
        }
    }

    #[test]
    fn it_is_the_menu_of_the_normal_renderer() {
        let (_one, mut menu) = menu();
        let view = menu.view().unwrap();
        assert!(view.screen == Screen::Settings && view.from_pause);
        assert_eq!((view.tabs.len(), view.tabs[0].as_str(), view.tabs[9].as_str(), view.tab), (10, "TELA", "CONQUISTAS", 0));
        assert!(matches!(&view.rows[..2], [Row::Heading { title, .. }, Row::Setting(first)] if title == "SAÍDA DE VÍDEO" && first.label == "Painel de FPS"));
        for _ in 0..10 {
            let view = menu.view().unwrap();
            assert!(!view.rows.is_empty(), "{}", view.tabs[view.tab]);
            menu.does(Do::TabAfter, Instant::now());
            menu.anew();
        }
        assert_eq!(menu.view().unwrap().tab, 0);
    }

    #[test]
    fn a_value_counts_after_a_rest_or_when_the_player_goes_on() {
        let (_one, mut menu) = menu();
        go(&mut menu, "vignette");
        let now = Instant::now();
        menu.does(Do::Enter, now);
        assert!(chosen().is_empty() && menu.anew().is_some());
        menu.turn(now + RESTS / 2);
        assert!(chosen().is_empty());
        menu.turn(now + RESTS);
        assert_eq!(chosen().len(), 1);
        assert!(menu.status.as_ref().is_some_and(|said| !said.problem && said.text.starts_with("Vinheta: ")));
        menu.does(Do::Restore, now);
        assert!(chosen().is_empty());
        menu.does(Do::Enter, now);
        menu.does(Do::Down, now);
        assert_eq!(chosen().len(), 1);
        menu.does(Do::Back, now);
        assert!(menu.closed());
    }

    #[test]
    fn what_depends_on_another_option_comes_and_goes_with_it() {
        let (_one, mut menu) = menu();
        go(&mut menu, "upscaler");
        let there = |menu: &Menu| menu.items.contains(&Some(Item::Option("upscaler_mode")));
        assert!(there(&menu), "an upscaler is there unless the player says otherwise");
        let off = menu.option("upscaler").unwrap().def.choices.iter().position(|c| c.value == 0.0).unwrap();
        menu.change("upscaler", Some(off));
        menu.anew();
        assert!(!there(&menu));
    }

    #[test]
    fn what_the_environment_says_is_not_changed_here() {
        let (_one, mut menu) = menu();
        go(&mut menu, "taa");
        let now = Instant::now();
        [Do::Enter, Do::Right, Do::Restore].into_iter().for_each(|what| menu.does(what, now));
        menu.turn(now + RESTS * 2);
        assert!(chosen().is_empty());
        let view = menu.view().unwrap();
        assert!(matches!(&view.rows[view.selected], Row::Setting(s) if matches!(s.control, Control::Fixed(_)) && s.tag.is_some()));
        assert!(view.info.about.contains("LARP_TAA"));
    }

    #[test]
    fn a_page_is_put_back_after_a_yes_only() {
        let (_one, mut menu) = menu();
        go(&mut menu, "vignette");
        let now = Instant::now();
        menu.change("vignette", Some(0));
        menu.does(Do::RestoreTab, now);
        assert!(menu.look().ask_reset.is_some());
        menu.does(Do::Back, now);
        assert!(!menu.closed() && chosen().len() == 1);
        menu.does(Do::RestoreTab, now);
        menu.does(Do::Enter, now);
        assert!(chosen().is_empty() && menu.look().ask_reset.is_none());
    }

    #[test]
    fn the_game_ends_after_a_yes_only() {
        let (_one, _) = menu();
        for (what, ends) in [(Do::Back, false), (Do::Enter, true)] {
            let mut menu = Menu::open(super::super::EXIT, true, Options { all, choose });
            assert!(menu.anew().is_some_and(|view| view.ask_reset.as_ref().is_some_and(|asked| asked.title == "SAIR DO JOGO?")));
            menu.does(Do::Down, Instant::now());
            assert!(!menu.closed());
            menu.does(what, Instant::now());
            assert_eq!((menu.closed(), menu.ends()), (true, ends));
        }
    }

    #[test]
    fn the_mouse_goes_to_what_it_is_at() {
        let (_one, mut menu) = menu();
        let now = Instant::now();
        let find = |menu: &Menu, wanted: &dyn Fn(Target) -> bool| {
            let view = menu.view().unwrap();
            let points = (0..1080).step_by(15).flat_map(|y| (0..1920).step_by(20).map(move |x| Point::new(x as f32, y as f32)));
            points.into_iter().find(|&at| view.target(at).is_some_and(wanted)).unwrap()
        };
        let quality = find(&menu, &|t| t == Target::Tab(1));
        menu.mouse(Mouse::Moved, quality, false, now);
        assert_eq!((menu.hover, menu.page), (Some(Target::Tab(1)), 0));
        menu.mouse(Mouse::Down, quality, true, now);
        menu.mouse(Mouse::Up, quality, false, now);
        assert_eq!(menu.page, 1);
        go(&mut menu, "draw_scale");
        let slider = find(&menu, &|t| matches!(t, Target::Slider(_, f) if f < 0.05));
        menu.mouse(Mouse::Down, slider, true, now);
        assert!(menu.drag.is_some() && chosen().is_empty());
        menu.anew();
        menu.mouse(Mouse::Moved, Point::new(1900.0, slider.y), true, now);
        menu.anew();
        menu.mouse(Mouse::Up, Point::new(1900.0, slider.y), false, now);
        assert!(menu.drag.is_none());
        assert_eq!(chosen().len(), 1);
        menu.anew();
        menu.mouse(Mouse::Wheel(1.0), slider, false, now);
        assert!(menu.look().scroll > 0.0);
        let close = find(&menu, &|t| t == Target::Close);
        menu.mouse(Mouse::Down, close, true, now);
        assert!(menu.closed());
    }
}
