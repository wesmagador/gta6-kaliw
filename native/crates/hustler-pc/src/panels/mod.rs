//! Panels of ours over the picture (`docs/PC_RENDER.md`, "Panels"): how the game runs (F9) and Kaliw's menu (F10).
//!
//! A thread of its own has them. It hears the keys from the window, reads the pads while the menu is open, does what the player wants, and paints a
//! panel anew when something on it has changed. The renderer asks with every picture what lies over it: a look at one number as long as nothing does.
#[path = "../../../../../crates/larp-hle/src/settings/menu/catalog.rs"]
mod catalog;
#[path = "../../../../../crates/larp-hle/src/settings/menu/controls.rs"]
mod controls;
mod figures;
mod achievements;
mod curtain;
pub(crate) mod entering;
mod load;
mod menu;
pub(crate) mod mods;
#[path = "../../../../../crates/larp-hle/src/settings/menu/online.rs"]
mod online;
mod online_host;
mod paint;
pub(crate) mod waiting;

/// What the files of Kaliw's menu that are compiled here as well (`catalog.rs`, `controls.rs`) ask of this program.
mod host {
    pub(super) use hustler_input::{AutoCenterMode, auto_center_hook_active, mnk};

    pub(super) fn definitions() -> impl Iterator<Item = &'static larp_game::settings::Setting> {
        larp_game::settings::SETTINGS.iter()
    }
}

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU8, AtomicU64, Ordering::*};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use hustler_input::pad;
use larp_game::settings::Target;
use larp_overlay::{Point, Theme};
use windows_sys::Win32::Foundation::{HWND, RECT};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, MAPVK_VSC_TO_VK_EX, MapVirtualKeyW};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetClientRect, WM_CHAR, WM_KEYDOWN, WM_KEYUP, WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_SYSCHAR,
    WM_SYSKEYDOWN, WM_SYSKEYUP,
};

use crate::{render, settings};
use figures::Figures;
use load::Load;
use menu::{Action, Do, Menu, Mouse, Options};
use settings::Corner;
pub(crate) use settings::sidebar_visible;

/// A panel as it lies over a picture.
pub(crate) struct Pane {
    /// Its upper left corner in the picture.
    pub(crate) at: [u32; 2],
    pub(crate) size: [u32; 2],
    /// So much of the picture it covers, its last column and row again and again beyond its own size.
    pub(crate) covers: [u32; 2],
    /// Row by row: blue in the lowest byte, green, red, and how much it covers. The colours are multiplied by that.
    pub(crate) texels: Vec<u32>,
}

/// The menu is open.
static OPEN: AtomicBool = AtomicBool::new(false);
/// How much there is of the figures: none, how fast the game runs, all.
static FIGURES: AtomicU8 = AtomicU8::new(0);
/// The size of the pictures the panels lie over: width, height.
static PICTURE: AtomicU64 = AtomicU64::new(0);
/// Something lies over them.
static ANY: AtomicBool = AtomicBool::new(false);
static PANES: Mutex<Vec<Arc<Pane>>> = Mutex::new(Vec::new());
static THREAD: OnceLock<Sender<Event>> = OnceLock::new();

/// What the thread hears of.
enum Event {
    /// The menu was opened or closed, there are more or fewer figures, or the picture has another size.
    Changed,
    /// The player achieved something.
    Achieved(u32),
    /// F9: the settings keep how much there is of the figures now.
    Figures,
    /// A key went down while the menu is open; again and again as long as it is held.
    Key { vk: u8, again: bool },
    /// The mouse did something in the window while the menu is open: where, and whether its left button is down.
    Mouse { what: Mouse, at: Option<[i16; 2]>, down: bool },
}

fn lock<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(PoisonError::into_inner)
}

fn tell(event: Event) {
    if let Some(thread) = THREAD.get() {
        let _ = thread.send(event);
    }
}

/// Begins the thread that has the panels. Without it there are none, and the game runs as well.
pub fn install() {
    if kaliw().is_some() {
        mods::begin();
    }
    let (say, heard) = channel();
    match std::thread::Builder::new().name("pc-panels".into()).spawn(move || Panels::default().run(&heard)) {
        Ok(_) => _ = THREAD.set(say),
        Err(e) => tracing::warn!("panels: there are none: {e}"),
    }
    // (The settings are read by now.)
    if FIGURES.load(Relaxed) > 0 {
        tell(Event::Changed);
    }
}

/// How much there is to be of the figures, by the settings; nothing: the player did not say.
pub(crate) fn show_figures(chosen: Option<f64>) {
    let begins = || match std::env::var("LARP_PERF_OVERLAY").unwrap_or_default().trim().to_ascii_lowercase().as_str() {
        "" | "0" | "off" => 0,
        "mini" | "small" | "simple" => 1,
        _ => 2,
    };
    FIGURES.store(chosen.map_or_else(begins, |v| v.clamp(0.0, 2.0) as u8), Relaxed);
    tell(Event::Changed);
}

/// The menu is open: pads, keys and the mouse are its own.
pub fn open() -> bool {
    OPEN.load(Relaxed)
}

/// The game's own pause menu opened it, for this screen ([`Menu::open`]).
static BEGINS_AT: Mutex<Option<&str>> = Mutex::new(None);

/// The screen that asks whether to end the game.
pub(crate) const EXIT: &str = "Exit";

/// Opens one of the menu's screens, from the game's own pause menu.
pub(crate) fn open_at(page: &'static str) {
    if THREAD.get().is_some() && !OPEN.load(Relaxed) {
        *lock(&BEGINS_AT) = Some(page);
        OPEN.store(true, Relaxed);
        tell(Event::Changed);
    }
}

/// Says on the picture that the player achieved something.
pub(crate) fn achieved(id: u32) {
    tell(Event::Achieved(id));
}

/// How far down the figures go where they stand in the upper right corner, in thousandths of the picture's height; 0: there are none there. The client of
/// a server has its list of players in that corner, and asks (`hud-kaliw/0004-lista-abaixo-dos-numeros.patch` of github.com/wesmagador/gta6-mp).
pub fn figures_bottom() -> i32 {
    if figures_place() == Corner::TopRight as i32 { figures_extent() } else { 0 }
}

/// How many milliseconds ago the player asked the game for its hidden HUD; -1: not yet.
pub fn hud_asked() -> i32 {
    hustler_input::hud_asked().map_or(-1, |ago| ago.as_millis().min(i32::MAX as u128) as i32)
}

pub use hustler_input::page::Told;

/// What all pads together read, for a page of a server's, and the kind: 1 a pad, 2 a PlayStation pad. `None`: none is there, or it is not for the page.
pub fn online_pad() -> Option<(Told, i32)> {
    hustler_input::page::pads().map(|(pad, playstation)| (pad, if playstation { 2 } else { 1 }))
}

/// What of the pads a page of a server's keeps from the game: 1 what moves through a menu, 2 all, anything else nothing.
pub fn online_keeps_pad(what: i32) {
    use hustler_input::page::{Keeps, keep};
    keep(match what {
        1 => Some(Keeps::Moves),
        2 => Some(Keeps::All),
        _ => None,
    });
}

/// The corner the figures are in ([`Corner`]); -1: there are none.
pub fn figures_place() -> i32 {
    FIGURES_PLACE.load(Relaxed)
}

/// Where they end towards the middle of the picture, in thousandths of its height: their lower edge in an upper corner, their upper one in a lower.
pub fn figures_extent() -> i32 {
    FIGURES_EXTENT.load(Relaxed)
}
static FIGURES_PLACE: AtomicI32 = AtomicI32::new(-1);
static FIGURES_EXTENT: AtomicI32 = AtomicI32::new(0);

/// The corner the player chose for a panel of the server's client: 0 the list of players, 1 the panel about the server.
pub fn online_corner(which: i32) -> i32 {
    match which {
        0 => settings::corner(Target::PlayersCorner, Corner::TopRight) as i32,
        1 => settings::corner(Target::ServerCorner, Corner::TopLeft) as i32,
        _ => -1,
    }
}

/// Closes the menu, as F10 does.
pub(crate) fn shut() {
    if OPEN.swap(false, Relaxed) {
        tell(Event::Changed);
    }
}

/// What lies over a picture of this size.
pub(crate) fn over(size: [u32; 2]) -> Vec<Arc<Pane>> {
    let picture = u64::from(size[0]) << 32 | u64::from(size[1]);
    if PICTURE.load(Relaxed) != picture {
        PICTURE.store(picture, Relaxed);
        tell(Event::Changed);
    }
    let panes = if ANY.load(Acquire) { lock(&PANES).clone() } else { Vec::new() };
    let now = Instant::now();
    crate::online::close_on_disconnect();
    let curtain = curtain::over(size, crate::online::covered() || crate::pause::start_screen(), now);
    if let Some(entering) = entering::covers(size, now) {
        return vec![entering];
    }
    // (The panels stay on it.)
    curtain.into_iter().chain(panes).collect()
}

/// Whom a message for the game's window is for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum For {
    /// The game and Windows.
    Windows,
    /// It belongs to a panel, and nothing comes of it.
    Nobody,
    /// More or fewer figures.
    Figures,
    /// The menu opens or closes.
    Opening,
    /// A key that went down for the menu.
    Menu,
}

/// ... with the menu `open` or not. `keys`: F9 and F10 are the panels'. Where Kaliw started the game they are not, as in its normal renderer: what they
/// do is in the menu, and that opens from the game's pause menu. (F10 is kept from Windows, which would wait for a key for the window's own menu.)
fn meant(message: u32, wparam: usize, lparam: isize, open: bool, keys: bool) -> For {
    const ALT: isize = 1 << 29;
    const F4: usize = 0x73;
    const F9: usize = 0x78;
    const F10: usize = 0x79;
    match (wparam, message) {
        (F9, WM_KEYUP | WM_SYSKEYUP) if keys => For::Nobody,
        (F10, WM_KEYUP | WM_SYSKEYUP) => For::Nobody,
        (F9, WM_KEYDOWN | WM_SYSKEYDOWN) if keys => For::Figures,
        (F10, WM_KEYDOWN | WM_SYSKEYDOWN) => if keys || open { For::Opening } else { For::Nobody },
        // (Windows closes the window for it, and that ends the game.)
        (F4, WM_SYSKEYDOWN) if lparam & ALT != 0 => For::Windows,
        (_, WM_KEYUP | WM_SYSKEYUP | WM_CHAR | WM_SYSCHAR) if open => For::Nobody,
        (_, WM_KEYDOWN | WM_SYSKEYDOWN) if open => For::Menu,
        _ => For::Windows,
    }
}

/// A message for the game's window. True: it was for a panel, and Windows has nothing more to do with it.
pub(crate) fn message(message: u32, wparam: usize, lparam: isize) -> bool {
    const STILL_DOWN: isize = 1 << 30;
    if THREAD.get().is_none() {
        return false;
    }
    if open() && let Some(event) = mouse(message, wparam, lparam) {
        // (The game takes nothing from it meanwhile, and the next key of a control may be a button of it.)
        tell(event);
        return false;
    }
    let again = lparam & STILL_DOWN != 0;
    static KEYS: OnceLock<bool> = OnceLock::new();
    match meant(message, wparam, lparam, open(), *KEYS.get_or_init(|| kaliw().is_none())) {
        For::Windows => return false,
        For::Figures if !again => {
            FIGURES.store((FIGURES.load(Relaxed) + 1) % 3, Relaxed);
            tell(Event::Figures);
        }
        For::Opening if !again => {
            OPEN.fetch_xor(true, Relaxed);
            tell(Event::Changed);
        }
        For::Menu => tell(Event::Key { vk: which(wparam, lparam), again }),
        For::Nobody | For::Figures | For::Opening => {}
    }
    true
}

/// What the mouse did, by the window's message.
fn mouse(message: u32, wparam: usize, lparam: isize) -> Option<Event> {
    const LEFT: usize = 1;
    /// So far a notch of the wheel goes.
    const NOTCH: f32 = 120.0;
    let what = match message {
        WM_MOUSEMOVE => Mouse::Moved,
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => Mouse::Down,
        WM_LBUTTONUP => Mouse::Up,
        WM_MOUSEWHEEL => Mouse::Wheel(-f32::from((wparam >> 16) as u16 as i16) / NOTCH),
        _ => return None,
    };
    // (With the wheel it is a place on the screen, not in the window.)
    let at = (message != WM_MOUSEWHEEL).then_some([lparam as i16, (lparam >> 16) as i16]);
    Some(Event::Mouse { what, at, down: wparam & LEFT != 0 })
}

/// The key that went down: of those there are two of, which one.
fn which(wparam: usize, lparam: isize) -> u8 {
    const EXTENDED: isize = 1 << 24;
    const SHIFT: usize = 0x10;
    const CONTROL: usize = 0x11;
    const ALT: usize = 0x12;
    let right = lparam & EXTENDED != 0;
    match wparam {
        // SAFETY: a plain question.
        SHIFT => match unsafe { MapVirtualKeyW((lparam >> 16 & 0xff) as u32, MAPVK_VSC_TO_VK_EX) } {
            0xa1 => 0xa1,
            _ => 0xa0,
        },
        CONTROL => 0xa2 + u8::from(right),
        ALT => 0xa4 + u8::from(right),
        other => other as u8,
    }
}

/// What a key wants of the menu. (Held down, only the ones that go somewhere do it again.)
fn wanted(vk: u8, again: bool) -> Option<Do> {
    let what = match vk {
        0x26 => Do::Up,
        0x28 => Do::Down,
        0x25 => Do::Left,
        0x27 => Do::Right,
        0x0d => Do::Enter,
        0x1b => Do::Back,
        0x21 | b'Q' => Do::TabBefore,
        // SAFETY: a plain question.
        0x09 if unsafe { GetAsyncKeyState(0x10) } < 0 => Do::TabBefore,
        0x22 | 0x09 | b'E' => Do::TabAfter,
        0x2e => Do::Restore,
        b'F' => Do::RestoreTab,
        _ => return None,
    };
    (!again || matches!(what, Do::Up | Do::Down | Do::Left | Do::Right)).then_some(what)
}

/// The pads as the menu uses them: what goes down counts, and a direction that is held counts again and again.
#[derive(Default)]
struct Pads {
    held: Option<u32>,
    again: Option<(u32, Instant)>,
}

impl Pads {
    const DIRECTIONS: u32 = pad::UP | pad::DOWN | pad::LEFT | pad::RIGHT;
    const FIRST: Duration = Duration::from_millis(350);
    const EVERY: Duration = Duration::from_millis(90);

    /// The buttons that are pressed; the left stick is the four of the cross as well.
    fn buttons(now: &pad::PadState) -> u32 {
        let far = |v: f32, less: u32, more: u32| match v {
            ..=-0.6 => less,
            0.6.. => more,
            _ => 0,
        };
        now.buttons | far(now.left_y, pad::DOWN, pad::UP) | far(now.left_x, pad::LEFT, pad::RIGHT)
    }

    fn read(&mut self, buttons: u32, now: Instant) -> Option<Do> {
        // (What is held while the menu opens was meant for the game.)
        let before = self.held.replace(buttons).unwrap_or(buttons);
        let new = buttons & !before;
        let mut what = new;
        if new & Self::DIRECTIONS != 0 {
            self.again = Some((new & Self::DIRECTIONS, now + Self::FIRST));
        } else if let Some((which, at)) = self.again {
            if buttons & which == 0 {
                self.again = None;
            } else if now >= at {
                self.again = Some((which, now + Self::EVERY));
                what |= which;
            }
        }
        let all = [
            (pad::UP, Do::Up),
            (pad::DOWN, Do::Down),
            (pad::LEFT, Do::Left),
            (pad::RIGHT, Do::Right),
            (pad::A, Do::Enter),
            (pad::B, Do::Back),
            (pad::LEFT_SHOULDER, Do::TabBefore),
            (pad::RIGHT_SHOULDER, Do::TabAfter),
            (pad::X, Do::Restore),
            (pad::Y, Do::RestoreTab),
        ];
        all.iter().find(|(button, _)| what & button != 0).map(|&(_, what)| what)
    }
}

/// Kaliw's program, if it is what started the game.
fn kaliw() -> Option<PathBuf> {
    std::env::var_os("KALIW_EXE").filter(|exe| !exe.is_empty()).map(PathBuf::from)
}

/// Where Kaliw's menu lies in a picture, and how large it is: it is laid out for 1920x1080.
fn fits(picture: [u32; 2]) -> ([f32; 2], f32) {
    let [width, height] = picture.map(|n| n as f32);
    let scale = (width / 1920.0).min(height / 1080.0);
    ([(width - 1920.0 * scale) / 2.0, (height - 1080.0 * scale) / 2.0], scale)
}

/// A place in the game's window as one of the menu's.
fn place(at: [i16; 2], picture: [u32; 2]) -> Option<Point> {
    let window = crate::system::window::handle()? as HWND;
    let mut client = RECT { left: 0, top: 0, right: 0, bottom: 0 };
    // SAFETY: a plain question; Windows takes any number for a window.
    if unsafe { GetClientRect(window, &mut client) } == 0 || client.right <= 0 || client.bottom <= 0 || picture[0] == 0 {
        return None;
    }
    Some(placed(at, [client.right, client.bottom], picture))
}

fn placed(at: [i16; 2], client: [i32; 2], picture: [u32; 2]) -> Point {
    let (corner, scale) = fits(picture);
    let [x, y] = [0, 1].map(|i| ((f32::from(at[i]) + 0.5) * picture[i] as f32 / client[i] as f32 - corner[i]) / scale);
    Point::new(x, y)
}

/// What the thread has.
#[derive(Default)]
struct Panels {
    menu: Option<Menu>,
    pads: Pads,
    /// Where the mouse was last, and when the menu's own figures are asked for anew.
    pointer: Option<Point>,
    rate: Option<Instant>,
    /// The figures: how much of them is painted, and when they are painted anew.
    figures: u8,
    load: Option<Load>,
    next: Option<Instant>,
    /// The panels as they were painted last: the menu, the figures.
    painted: [Option<Arc<Pane>>; 2],
    /// The size of the picture they were painted for.
    picture: [u32; 2],
    /// What the player achieved and was not told yet; what is said now, and until when.
    achieved: VecDeque<u32>,
    said: Option<(Arc<Pane>, Instant)>,
}

impl Panels {
    /// How often the pads are read while the menu is open.
    const PADS: Duration = Duration::from_millis(12);
    /// How often there are new figures.
    const FIGURES: Duration = Duration::from_millis(250);
    /// ... on the menu.
    const RATE: Duration = Duration::from_millis(500);

    fn run(mut self, heard: &Receiver<Event>) {
        loop {
            let event = if self.menu.is_some() {
                heard.recv_timeout(Self::PADS)
            } else if let Some(next) = self.next.into_iter().chain(self.said.as_ref().map(|said| said.1)).min() {
                heard.recv_timeout(next.saturating_duration_since(Instant::now()))
            } else {
                heard.recv().map_err(|_| RecvTimeoutError::Disconnected)
            };
            let events: Vec<Event> = match event {
                // (All there are, before anything is painted: a mouse says more than there are pictures.)
                Ok(event) => std::iter::once(event).chain(heard.try_iter()).collect(),
                Err(RecvTimeoutError::Timeout) => Vec::new(),
                Err(RecvTimeoutError::Disconnected) => return,
            };
            self.turn(events, Instant::now());
        }
    }

    /// Says the next thing the player achieved, or ends what is said. True: the picture changes.
    fn achievements(&mut self, picture: [u32; 2], now: Instant) -> bool {
        let over = self.said.as_ref().is_some_and(|said| now >= said.1);
        if over {
            self.said = None;
        }
        if self.said.is_some() || self.achieved.is_empty() || picture[0] == 0 {
            return over;
        }
        // (A story that was played without them brings all it has at once.)
        let ids: Vec<u32> = if self.achieved.len() > 3 { self.achieved.drain(..).collect() } else { self.achieved.pop_front().into_iter().collect() };
        let Some(toast) = toast(&ids, &crate::achievements::progress()) else { return over };
        let choices = crate::achievements::choices();
        self.said = Some((Arc::new(toast_pane(&toast, picture, crate::achievements::PLACES[choices.place].2)), now + Duration::from_secs_f32(choices.seconds)));
        crate::achievements::ring(&choices);
        true
    }

    fn turn(&mut self, events: Vec<Event>, now: Instant) {
        let packed = PICTURE.load(Relaxed);
        let picture = [(packed >> 32) as u32, packed as u32];
        let another = std::mem::replace(&mut self.picture, picture) != picture;
        let figures = FIGURES.load(Relaxed);
        self.achieved.extend(events.iter().filter_map(|event| if let Event::Achieved(id) = event { Some(*id) } else { None }));
        let said_changed = self.achievements(picture, now);
        let mut menu_changed = another;
        if events.iter().any(|event| matches!(event, Event::Figures)) {
            if let Err(why) = settings::choose("perf_overlay", Some(figures.into())) {
                tracing::warn!("panels: perf_overlay: {why}");
            }
            if let Some(menu) = &mut self.menu {
                menu.refresh();
            }
        }
        if open() && self.menu.is_none() {
            let asked = lock(&BEGINS_AT).take();
            // (Where Kaliw did not start the game there are no mods, and no servers.)
            let screen = asked.filter(|&screen| screen == EXIT || kaliw().is_some()).unwrap_or_default();
            let options = Options { all: settings::shown, choose: settings::choose };
            self.menu = Some(Menu::open(screen, asked.is_some(), options));
            (self.pads, self.pointer, self.rate) = (Pads::default(), None, None);
        }
        if let Some(menu) = &mut self.menu {
            for event in events {
                match event {
                    Event::Key { vk, again } => menu.key(vk, again, now),
                    Event::Mouse { what, at, down } => {
                        self.pointer = at.and_then(|at| place(at, picture)).or(self.pointer);
                        if let Some(at) = self.pointer {
                            menu.mouse(what, at, down, now);
                        }
                        // (What the next event meets is what this one made of it.)
                        if !matches!(what, Mouse::Moved) {
                            menu_changed |= menu.anew().is_some();
                        }
                    }
                    Event::Changed | Event::Figures | Event::Achieved(_) => {}
                }
                if menu.closed() {
                    break;
                }
            }
            if !menu.closed() {
                let pad = hustler_input::pads_now();
                let what = self.pads.read(Pads::buttons(&pad), now);
                menu.pad(mods::buttons(&pad), what, now);
                menu.turn(now);
            }
            if !open() {
                // (The key that closes it ends what was begun.)
                menu.close();
            }
            if self.rate.is_none_or(|next| now >= next) {
                self.rate = Some(now + Self::RATE);
                let own = Figures::of_frames(&render::frames::last_minute()).frame;
                menu.runs_at(own.filter(|&ms| ms > 0.0).map(|ms| 1000.0 / ms), render::streamline::shown_for_one());
            }
            if menu.closed() {
                if menu.ends() {
                    crate::system::end("asked for in the pause menu");
                }
                OPEN.store(false, Relaxed);
                self.menu = None;
                menu_changed = true;
            } else {
                menu_changed |= menu.anew().is_some();
            }
        }
        let figures_due = figures > 0 && (another || figures != self.figures || self.next.is_none_or(|next| now >= next));
        if !menu_changed && !figures_due && !said_changed && figures == self.figures {
            return;
        }
        self.figures = figures;
        if picture[0] == 0 {
            return;
        }
        if menu_changed {
            self.painted[0] = self.menu.as_ref().and_then(Menu::view).map(|view| Arc::new(menu_pane(view, picture)));
        }
        if figures == 0 {
            (self.painted[1], self.next, self.load) = (None, None, None);
        } else if figures_due {
            self.next = Some(now + Self::FIGURES);
            let all = figures == 2;
            let load = self.load.get_or_insert_with(Load::default);
            let mut numbers = Figures::of_frames(&render::frames::last_minute());
            numbers.shown = render::streamline::shown_for_one();
            if all {
                load.fill(&mut numbers, now);
            }
            numbers.sizes = render::upscaled();
            self.painted[1] = figures_pane(&numbers.view(all), picture).map(Arc::new);
        }
        let corner = figures_corner();
        FIGURES_EXTENT.store(self.painted[1].as_ref().map_or(0, |pane| extent(pane.at, pane.size, picture, corner)), Relaxed);
        FIGURES_PLACE.store(self.painted[1].as_ref().map_or(-1, |_| corner as i32), Relaxed);
        let panes: Vec<_> = self.painted.iter().rev().flatten().chain(self.said.as_ref().map(|said| &said.0)).cloned().collect();
        let any = !panes.is_empty();
        *lock(&PANES) = panes;
        ANY.store(any, Release);
    }
}

fn theme() -> &'static Theme {
    static THEME: OnceLock<Theme> = OnceLock::new();
    THEME.get_or_init(|| Theme::parse(&std::env::var("LARP_OVERLAY_THEME").unwrap_or_default()))
}

fn pane(at: [u32; 2], painted: &larp_overlay::Picture) -> Pane {
    let texel = |(&[r, g, b], &a): (&[u8; 3], &u8)| u32::from_le_bytes([b, g, r, a]);
    let texels = painted.pixels.iter().zip(&painted.alpha).map(texel).collect();
    let size = [painted.width, painted.height];
    Pane { at, size, covers: size, texels }
}

/// Kaliw's menu, for a picture of this size.
fn menu_pane(view: &larp_overlay::SettingsView, picture: [u32; 2]) -> Pane {
    let (corner, scale) = fits(picture);
    pane(corner.map(|n| n.max(0.0) as u32), &view.draw(theme(), scale))
}

/// The figures in their corner, as large there as in Kaliw's normal renderer (`crates/larp-gpu/src/overlay/fit.rs`); nothing: there is no room.
fn figures_pane(view: &larp_overlay::PerfView, picture: [u32; 2]) -> Option<Pane> {
    let ([x, y], scale) = in_corner(view.size(), picture, settings::panel_scale(), figures_corner(), crate::online::server().is_some())?;
    Some(pane([x, y], &view.draw_with_opacity(theme(), scale, 80)))
}

fn figures_corner() -> Corner {
    settings::corner(Target::PanelSide, Corner::TopRight)
}

/// Where a panel ends towards the middle of the picture, in thousandths of its height.
fn extent(at: [u32; 2], size: [u32; 2], picture: [u32; 2], corner: Corner) -> i32 {
    let height = picture[1].max(1);
    (if corner.top() { ((at[1] + size[1]) * 1000).div_ceil(height) } else { at[1] * 1000 / height }) as i32
}

/// What is said of these new achievements; nothing: the game has none of these numbers.
fn toast(ids: &[u32], progress: &crate::achievements::progress::Progress) -> Option<larp_overlay::Toast> {
    let all = crate::achievements::all();
    let new: Vec<_> = all.iter().filter(|one| ids.contains(&one.id)).collect();
    let got = all.iter().filter(|one| progress.get(one.id).unlocked()).count();
    let count = format!("{got} / {}", all.len());
    let part = got as f32 / all.len() as f32;
    Some(match new[..] {
        [] => return None,
        [one] => larp_overlay::Toast { heading: "CONQUISTA DESBLOQUEADA".into(), count, name: one.name.into(), about: one.about.into(), part },
        _ => larp_overlay::Toast {
            heading: "CONQUISTAS DESBLOQUEADAS".into(),
            count,
            name: format!("{} conquistas novas", new.len()),
            about: "Veja a lista em Configurações Avançadas, na aba Conquistas.".into(),
            part,
        },
    })
}

/// ... in its place: column (left, middle, right), row (top, bottom).
fn toast_pane(toast: &larp_overlay::Toast, picture: [u32; 2], place: (u8, u8)) -> Pane {
    const MARGIN: f32 = 48.0;
    let (_, scale) = fits(picture);
    let painted = toast.draw(scale);
    let margin = (MARGIN * scale) as u32;
    let along = |full: u32, own: u32, part: u8, most: u8| {
        let free = full.saturating_sub(own);
        let margin = margin.min(free / 2);
        margin + (free - 2 * margin) * u32::from(part) / u32::from(most)
    };
    pane([along(picture[0], painted.width, place.0, 2), along(picture[1], painted.height, place.1, 1)], &painted)
}

/// A panel's place and scale in a corner, clear of what the game has there: the bars of health, stamina and focus at the upper left,
/// the map at the lower left and, on a server, the player's money at the upper right and the client's line about the voice at the lower right.
fn in_corner(size: larp_overlay::Size, picture: [u32; 2], larger: f32, corner: Corner, online: bool) -> Option<([u32; 2], f32)> {
    let [width, height] = picture;
    let unit = height as f32 / 720.0;
    let margin = (11.0 * unit).round() as u32;
    let of = |part: f32| (height as f32 * part).round() as u32;
    let edge = match corner {
        Corner::TopLeft => of(0.115),
        Corner::TopRight if online => of(0.065),
        Corner::BottomLeft => of(0.2),
        Corner::BottomRight if online => of(0.18),
        Corner::TopRight | Corner::BottomRight => margin,
    };
    let (wide, high) = (width.checked_sub(2 * margin)?, height.checked_sub(margin + edge)?);
    let scale = (0.64 * unit * larger).max(11.0 / 13.5).min(wide as f32 / size.width).min(high as f32 / size.height);
    let own = |n: f32, most: u32| ((n * scale).round() as u32).min(most);
    let x = if corner.left() { margin } else { width - margin - own(size.width, wide) };
    let y = if corner.top() { edge } else { height - edge - own(size.height, high) };
    (scale >= 0.5).then_some(([x, y], scale))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_go_to_the_menu_only_while_it_is_open() {
        assert_eq!((wanted(0x26, true), wanted(0x0d, false), wanted(0x0d, true), wanted(b'W', false)), (Some(Do::Up), Some(Do::Enter), None, None));
        const RIGHT: isize = 1 << 24;
        assert_eq!([which(0x11, 0), which(0x11, RIGHT), which(0x12, RIGHT), which(b'Q'.into(), RIGHT)], [0xa2, 0xa3, 0xa5, b'Q']);
        // (The left and the right one have places of their own on every keyboard.)
        assert_eq!([which(0x10, 0x2a << 16), which(0x10, 0x36 << 16)], [0xa0, 0xa1]);
        // Alt+F4 ends the game with the menu open too; F4 alone, and Alt with another key, are the menu's.
        const ALT: isize = 1 << 29;
        let to = |message, wparam, lparam| meant(message, wparam, lparam, true, true);
        assert_eq!(to(WM_SYSKEYDOWN, 0x73, ALT), For::Windows);
        assert_eq!(to(WM_SYSKEYDOWN, 0x73, ALT | 1 << 30), For::Windows);
        assert_eq!(to(WM_KEYDOWN, 0x73, 0), For::Menu);
        assert_eq!(to(WM_SYSKEYDOWN, b'Q'.into(), ALT), For::Menu);
        assert_eq!((to(WM_SYSCHAR, b'q'.into(), ALT), to(WM_KEYUP, b'Q'.into(), 0)), (For::Nobody, For::Nobody));
        assert_eq!((to(WM_SYSKEYDOWN, 0x79, 0), to(WM_KEYDOWN, 0x78, 0), to(WM_KEYUP, 0x78, 0)), (For::Opening, For::Figures, For::Nobody));
        assert_eq!([(WM_KEYDOWN, 0x57), (WM_KEYUP, 0x57), (WM_SYSKEYDOWN, 0x73)].map(|(m, vk)| meant(m, vk, 0, false, true)), [For::Windows; 3]);
        // Kaliw leaves F9 to the game, and F10 only closes.
        assert_eq!([0x78, 0x79].map(|vk| meant(WM_KEYDOWN, vk, 0, false, false)), [For::Windows, For::Nobody]);
        assert_eq!(meant(WM_SYSKEYDOWN, 0x79, 0, true, false), For::Opening);
        // Without the thread nobody would close it again.
        assert!(!message(WM_KEYDOWN, 0x79, 0) && !open());
    }

    #[test]
    fn a_place_in_the_window_is_one_in_the_menu() {
        let near = |at: Point, x: f32, y: f32| (at.x - x).abs() < 1.0 && (at.y - y).abs() < 1.0;
        assert!(near(placed([960, 540], [1920, 1080], [1920, 1080]), 960.0, 540.0));
        assert!(near(placed([1280, 720], [2560, 1440], [1920, 1080]), 960.0, 540.0), "the window shows it larger");
        assert!(near(placed([440, 0], [3440, 1440], [3440, 1440]), 0.0, 0.0), "in the middle of a wide picture");
        assert_eq!(fits([1280, 960]).0, [0.0, 120.0]);
        let wheel = mouse(WM_MOUSEWHEEL, (-120i16 as u16 as usize) << 16, 0);
        assert!(matches!(wheel, Some(Event::Mouse { what: Mouse::Wheel(1.0), at: None, down: false })));
        let moved = mouse(WM_MOUSEMOVE, 1, (7 << 16) | 0xfffe);
        assert!(matches!(moved, Some(Event::Mouse { what: Mouse::Moved, at: Some([-2, 7]), down: true })));
        assert!(mouse(WM_KEYDOWN, 0, 0).is_none());
    }

    #[test]
    fn the_figures_lie_in_their_corner() {
        let size = larp_overlay::Size::new(300.0, 200.0);
        let at = |corner, online| in_corner(size, [1920, 1080], 1.0, corner, online).unwrap();
        assert_eq!(at(Corner::TopRight, false), ([1920 - 17 - 288, 17], 0.96));
        assert_eq!(at(Corner::TopLeft, false).0, [17, 124], "below the player's bars");
        assert_eq!(at(Corner::TopRight, true).0[1], 70, "below the money");
        assert_eq!(at(Corner::BottomLeft, true).0, [17, 1080 - 216 - 192], "over the map");
        assert_eq!([false, true].map(|online| at(Corner::BottomRight, online).0[1]), [1080 - 17 - 192, 1080 - 194 - 192]);
        assert!(in_corner(size, [160, 90], 1.0, Corner::TopRight, false).is_none());
    }

    #[test]
    fn a_new_achievement_is_said_in_its_place_and_many_at_once() {
        let mut progress = crate::achievements::progress::Progress::new();
        (1..=5).for_each(|id| _ = progress.apply(id, 100, 9));
        let one = toast(&[4], &progress).unwrap();
        assert_eq!((one.name.as_str(), one.count.as_str()), ("Vice City, Baby!", "5 / 54"));
        assert_eq!(toast(&[1, 2, 3, 4, 5], &progress).unwrap().name, "5 conquistas novas");
        assert!(toast(&[1000], &progress).is_none(), "the mod kept numbers the game does not have");
        let at = |place| toast_pane(&one, [1920, 1080], place);
        let (bottom, corner) = (at((1, 1)), at((2, 0)));
        assert_eq!((bottom.at[0], bottom.at[1]), ((1920 - bottom.size[0]) / 2, 1080 - 48 - bottom.size[1]));
        assert_eq!((corner.at[0], corner.at[1]), (1920 - 48 - corner.size[0], 48));
    }

    #[test]
    fn the_client_of_a_server_hears_where_the_figures_end() {
        assert_eq!(extent([1640, 17], [263, 253], [1920, 1080], Corner::TopRight), 250);
        assert_eq!(extent([17, 540], [263, 253], [1920, 1080], Corner::BottomLeft), 500);
        assert_eq!([0, 1, 2].map(online_corner), [1, 0, -1]);
    }

    #[test]
    fn a_pad_goes_through_the_menu() {
        let (mut pads, t) = (Pads::default(), Instant::now());
        let at = |ms| t + Duration::from_millis(ms);
        assert_eq!(pads.read(pad::A | pad::DOWN, at(0)), None, "held since before the menu");
        assert_eq!(pads.read(pad::A, at(10)), None);
        assert_eq!(pads.read(pad::DOWN, at(20)), Some(Do::Down));
        assert_eq!(pads.read(pad::DOWN, at(300)), None);
        assert_eq!(pads.read(pad::DOWN, at(371)), Some(Do::Down));
        assert_eq!(pads.read(pad::DOWN, at(400)), None);
        assert_eq!(pads.read(pad::DOWN, at(465)), Some(Do::Down));
        assert_eq!(pads.read(pad::DOWN | pad::B, at(470)), Some(Do::Back));
        assert_eq!(pads.read(0, at(480)), None);
        assert_eq!(pads.read(0, at(900)), None);
        let stick = |left_x, left_y| Pads::buttons(&pad::PadState { left_x, left_y, buttons: pad::X, ..Default::default() });
        assert_eq!([stick(0.0, 0.9), stick(-0.7, 0.3), stick(0.5, -0.5)], [pad::X | pad::UP, pad::X | pad::LEFT, pad::X]);
    }
}
