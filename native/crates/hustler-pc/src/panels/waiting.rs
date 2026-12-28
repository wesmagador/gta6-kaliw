//! What the player sees while something takes minutes before the game's own window is there (docs/PC_RENDER.md, "Pipelines before play"): what is being
//! done, how far it is, how long that takes, and a button to go on without waiting.
//!
//! It is a window of its own over the whole screen, in the look of Kaliw's menu (`larp_overlay::loading`) and with a thread of its own, so that it
//! answers while the rest works. It stays until the game's window is in front. If it went before that, Windows would hand the foreground to another program, and the game would begin behind that one.
use std::ptr::{null, null_mut};
use std::sync::atomic::Ordering::{Acquire, Release};
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU8, AtomicU64};
use std::sync::mpsc::channel;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use larp_overlay::loading::{Loading, Spot, how_long};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, SIZE, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    AC_SRC_ALPHA, AC_SRC_OVER, BLENDFUNCTION, GetMonitorInfoW, MONITOR_DEFAULTTOPRIMARY, MONITORINFO, MonitorFromPoint,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent, VK_RETURN, VK_SPACE};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use super::paint::Canvas;

/// What the player wants.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub(crate) enum Wish {
    Wait,
    /// To play now.
    GoOn,
    /// Not to play at all: the window was closed.
    End,
}

/// What stands in the window.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Now {
    /// How far it is: all of it is one.
    part: f32,
    left: Option<Duration>,
    /// It is over, and the game is starting.
    begins: bool,
    /// Nothing is known yet: the game opens once to say what it needs.
    first: bool,
}

static WINDOW: AtomicIsize = AtomicIsize::new(0);
static WISH: AtomicU8 = AtomicU8::new(Wish::Wait as u8);
/// What stands there, and since when it says how long it takes.
static NOW: Mutex<(Now, Option<Instant>)> = Mutex::new((Now { part: 0.0, left: None, begins: false, first: false }, None));
static OVER: AtomicU8 = AtomicU8::new(Spot::None as u8);
static DOWN: AtomicU8 = AtomicU8::new(Spot::None as u8);
/// How large the screen is, in pixels: its width above its height.
static SCREEN: AtomicU64 = AtomicU64::new(0);
/// It is to be painted anew, and has been told so.
static STALE: AtomicBool = AtomicBool::new(false);

/// Messages of ours: something in it is new; it is not needed any more.
const NEW: u32 = WM_APP + 1;
const GOES: u32 = WM_APP + 2;
/// Windows': the pointer went.
const WM_MOUSELEAVE: u32 = 0x02A3;

fn now() -> MutexGuard<'static, (Now, Option<Instant>)> {
    NOW.lock().unwrap_or_else(PoisonError::into_inner)
}

// ---- What others say to it ---------------------------------------------------------------------------------------------------------------

/// Shows it. Whether it is there: without it all goes on the same, only nobody sees it.
pub(crate) fn open() -> bool {
    opens(false)
}

/// The same, to say what a first start is like. [`Wish::GoOn`]: it may begin.
pub(crate) fn open_first() -> bool {
    opens(true)
}

fn opens(first: bool) -> bool {
    *now() = (Now { first, ..Now::default() }, None);
    WISH.store(Wish::Wait as u8, Release);
    let (tell, there) = channel();
    let lives = move || {
        let window = make();
        let _ = tell.send(window.is_some());
        if window.is_some() {
            // SAFETY: messages for this thread's window, with room for one.
            unsafe {
                let mut message: MSG = std::mem::zeroed();
                while GetMessageW(&mut message, null_mut(), 0, 0) > 0 {
                    TranslateMessage(&message);
                    DispatchMessageW(&message);
                }
            }
        }
    };
    std::thread::Builder::new().name("pc-waiting".into()).spawn(lives).is_ok() && there.recv() == Ok(true)
}

/// This part of it is done (all is one), and the rest takes so long.
pub(crate) fn at(part: f32, left: Option<Duration>) {
    /// (Or it would jump to and fro between two numbers.)
    const STAYS: Duration = Duration::from_secs(3);
    let mut n = now();
    let (was, since) = *n;
    let left = if was.left.is_none() || since.is_none_or(|s| s.elapsed() >= STAYS) { left } else { was.left };
    let is = Now { part: part.clamp(0.0, 1.0), left, ..was };
    if is != was {
        *n = (is, if left == was.left { since } else { Some(Instant::now()) });
        drop(n);
        anew();
    }
}

pub(crate) fn wish() -> Wish {
    match WISH.load(Acquire) {
        1 => Wish::GoOn,
        2 => Wish::End,
        _ => Wish::Wait,
    }
}

/// There is nothing to wait for any more but the game's own window.
pub(crate) fn begins() {
    now().0.begins = true;
    anew();
}

/// The game's window is in front.
pub(crate) fn over() {
    post(GOES);
}

fn post(message: u32) {
    let window = WINDOW.load(Acquire);
    if window != 0 {
        // SAFETY: a message with nothing in it, for a window of ours. (If that has gone, Windows says no.)
        unsafe { PostMessageW(window as HWND, message, 0, 0) };
    }
}

fn anew() {
    if !STALE.swap(true, Release) {
        post(NEW);
    }
}

// ---- What stands in it -------------------------------------------------------------------------------------------------------------------

fn view(now: &Now, over: Spot) -> Loading {
    if now.begins {
        return Loading {
            heading: "ABRINDO O JOGO".into(),
            detail: "Tudo pronto. O jogo j\u{e1} vai aparecer.".into(),
            part: Some(1.0),
            ..Loading::default()
        };
    }
    let close = "Fechar o jogo".to_owned();
    if now.first {
        return Loading {
            heading: "ANTES DE JOGAR PELA PRIMEIRA VEZ".into(),
            detail: "O jogo abre uma vez para descobrir quais shaders ele usa. Passe pelo menu e comece a hist\u{f3}ria. Quando o mundo come\u{e7}ar a \
                     carregar, o jogo fecha sozinho: isso \u{e9} esperado. Depois tudo \u{e9} preparado e ele abre de novo para jogar."
                .into(),
            button: Some(("ABRIR O JOGO".into(), "O que voc\u{ea} escolher no menu fica salvo. Isso acontece s\u{f3} uma vez.".into())),
            close,
            over,
            ..Loading::default()
        };
    }
    Loading {
        heading: "PREPARANDO OS GR\u{c1}FICOS".into(),
        detail: "Isso acontece na primeira vez e depois de trocar o driver da placa. Evita travadas enquanto voc\u{ea} joga.".into(),
        part: Some(now.part),
        status: format!("{}%", (now.part * 100.0) as u32),
        right: how_long(now.left.map(|l| l.as_secs())),
        button: Some(("JOGAR AGORA".into(), "O jogo pode travar um pouco em lugares novos. O resto \u{e9} preparado na pr\u{f3}xima vez.".into())),
        close,
        over,
    }
}

// ---- The window --------------------------------------------------------------------------------------------------------------------------

fn screen() -> [u32; 2] {
    let of = SCREEN.load(Acquire);
    [(of >> 32) as u32, of as u32]
}

fn make() -> Option<HWND> {
    let wide = |text: &str| text.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let (class, name) = (wide("hustler-waiting"), wide("Grand Theft Auto VI"));
    // SAFETY: plain creations, with texts that have an end; the window belongs to this thread.
    unsafe {
        let module = GetModuleHandleW(null());
        let of = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(procedure),
            hInstance: module,
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            hIcon: crate::system::icon::own(false) as _,
            hIconSm: crate::system::icon::own(true) as _,
            lpszClassName: class.as_ptr(),
            ..std::mem::zeroed()
        };
        // (It may be there from the last time.)
        RegisterClassExW(&of);
        let monitor = MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY);
        let mut screen: MONITORINFO = std::mem::zeroed();
        screen.cbSize = size_of::<MONITORINFO>() as u32;
        GetMonitorInfoW(monitor, &mut screen);
        let r = screen.rcMonitor;
        let (more, style) = (WS_EX_LAYERED | WS_EX_APPWINDOW, WS_POPUP | WS_SYSMENU | WS_MINIMIZEBOX);
        let window = CreateWindowExW(more, class.as_ptr(), name.as_ptr(), style, r.left, r.top, r.right - r.left, r.bottom - r.top, null_mut(), null_mut(), module, null());
        if window.is_null() {
            return None;
        }
        SCREEN.store(((r.right - r.left) as u64) << 32 | (r.bottom - r.top) as u64, Release);
        WINDOW.store(window as isize, Release);
        show(window);
        ShowWindow(window, SW_SHOW);
        SetForegroundWindow(window);
        Some(window)
    }
}

/// Paints it, and makes it as large as that is.
fn show(window: HWND) {
    STALE.store(false, Release);
    let is = now().0;
    let over = [Spot::None, Spot::Button, Spot::Close][usize::from(OVER.load(Acquire).min(2))];
    let picture = view(&is, over).draw(screen());
    let size = [picture.width, picture.height];
    let Ok(mut canvas) = Canvas::new(size.map(|n| n as usize)) else { return };
    // (Nothing of it can be seen through.)
    for (texel, &[r, g, b]) in canvas.texels().iter_mut().zip(&picture.pixels) {
        *texel = u32::from_be_bytes([255, r, g, b]);
    }
    let size = SIZE { cx: size[0] as i32, cy: size[1] as i32 };
    let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: 255, AlphaFormat: AC_SRC_ALPHA as u8 };
    // SAFETY: a window of this thread and a picture as large as is said.
    unsafe { UpdateLayeredWindow(window, null_mut(), null(), &size, canvas.dc(), &POINT { x: 0, y: 0 }, 0, &blend, ULW_ALPHA) };
}

/// The pointer is over something else.
fn over_is(window: HWND, spot: Spot) {
    if OVER.swap(spot as u8, Release) != spot as u8 {
        show(window);
    }
}

fn wants(what: Wish) {
    WISH.store(what as u8, Release);
}

extern "system" fn procedure(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    const STILL_DOWN: isize = 1 << 30;
    let place = |lparam: LPARAM| POINT { x: i32::from(lparam as i16), y: i32::from((lparam >> 16) as i16) };
    let on = |at: POINT| view(&now().0, Spot::None).spot(screen(), [at.x as f32, at.y as f32]);
    match message {
        NEW => show(window),
        // SAFETY: this thread's window.
        GOES => _ = unsafe { DestroyWindow(window) },
        WM_DESTROY => {
            WINDOW.store(0, Release);
            // SAFETY: a plain call: this thread is done.
            unsafe { PostQuitMessage(0) };
        }
        WM_CLOSE => {
            wants(Wish::End);
            // (What is begun comes to its end first; nobody has to look at that.)
            // SAFETY: this thread's window.
            unsafe { ShowWindow(window, SW_HIDE) };
        }
        WM_MOUSEMOVE => {
            let mut leaves = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: window, dwHoverTime: 0 };
            // SAFETY: a plain request.
            unsafe { TrackMouseEvent(&mut leaves) };
            over_is(window, on(place(lparam)));
        }
        WM_MOUSELEAVE => over_is(window, Spot::None),
        WM_LBUTTONDOWN => DOWN.store(on(place(lparam)) as u8, Release),
        WM_LBUTTONUP => {
            let was = DOWN.swap(Spot::None as u8, Release);
            match on(place(lparam)) {
                Spot::Button if was == Spot::Button as u8 => wants(Wish::GoOn),
                // SAFETY: a message for this thread's window.
                Spot::Close if was == Spot::Close as u8 => _ = unsafe { PostMessageW(window, WM_CLOSE, 0, 0) },
                _ => {}
            }
        }
        WM_KEYDOWN if lparam & STILL_DOWN == 0 && [VK_RETURN, VK_SPACE].contains(&(wparam as u16)) && !now().0.begins => wants(Wish::GoOn),
        // SAFETY: as Windows gave them.
        _ => return unsafe { DefWindowProcW(window, message, wparam, lparam) },
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_says_how_far_it_is_and_how_long_it_takes() {
        let is = Now { part: 0.439, left: Some(Duration::from_secs(341)), begins: false, first: false };
        let says = view(&is, Spot::None);
        assert_eq!((says.status.as_str(), says.right.as_str()), ("43%", "Faltam cerca de 6 minutos"));
        assert!(says.button.is_some() && !says.close.is_empty());
        // Nothing to press when the game starts, and everything is done.
        for first in [false, true] {
            let says = view(&Now { begins: true, first, ..is }, Spot::None);
            assert!(says.button.is_none() && says.close.is_empty() && says.part == Some(1.0));
        }
        assert_eq!(view(&Now::default(), Spot::None).status, "0%");
        let says = view(&Now { first: true, ..is }, Spot::None);
        assert!(says.detail.contains("fecha sozinho") && says.button.is_some() && says.status.is_empty());
    }

    /// The window itself, as Windows has it: what is pressed on it is heard, and it goes when it is told to.
    #[test]
    fn the_window_hears_what_is_pressed_and_goes_when_it_is_told_to() {
        assert!(open());
        let window = WINDOW.load(Acquire) as HWND;
        assert!(!window.is_null() && wish() == Wish::Wait);
        at(0.43, Some(Duration::from_secs(341)));
        // Where the button is, found as a player would.
        let [w, h] = screen();
        let button = (0..h).step_by(8).flat_map(|y| (0..w).step_by(8).map(move |x| [x, y]));
        let button = button.into_iter().find(|&[x, y]| view(&now().0, Spot::None).spot([w, h], [x as f32, y as f32]) == Spot::Button).unwrap();
        let button = (button[1] as isize) << 16 | button[0] as isize;
        // SAFETY: messages for a window of this process; they are answered before this goes on.
        let send = |message, wparam, lparam| unsafe { SendMessageW(window, message, wparam, lparam) };
        // Pressed beside the button and let go on it: that is nothing.
        send(WM_LBUTTONDOWN, 0, 0);
        send(WM_LBUTTONUP, 0, button);
        assert_eq!(wish(), Wish::Wait);
        send(WM_LBUTTONDOWN, 0, button);
        send(WM_LBUTTONUP, 0, button);
        assert_eq!(wish(), Wish::GoOn);
        wants(Wish::Wait);
        // A key that was down before the window came is not for it.
        send(WM_KEYDOWN, usize::from(VK_RETURN), 1 << 30);
        assert_eq!(wish(), Wish::Wait);
        send(WM_CLOSE, 0, 0);
        assert_eq!(wish(), Wish::End);
        // SAFETY: plain questions.
        let there = || unsafe { IsWindow(window) } != 0;
        assert!(there());
        begins();
        over();
        let began = Instant::now();
        while there() && began.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(!there() && WINDOW.load(Acquire) == 0);
        // (Nobody is there to hear it.)
        at(0.5, None);
        over();
    }
}
