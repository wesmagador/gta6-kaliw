//! What the player sees until the native renderer's own window is there: the
//! whole screen in the look of the menu (`larp_overlay::loading`), with how far
//! the preparation is. That takes minutes the first time.

use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU8, Ordering::Relaxed};
use std::sync::{Mutex, MutexGuard};
use std::time::Instant;

use larp_overlay::loading::{Loading, Spot, how_long};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BeginPaint, DIB_RGB_COLORS, EndPaint, GetMonitorInfoW, InvalidateRect,
    MONITOR_DEFAULTTOPRIMARY, MONITORINFO, MonitorFromPoint, PAINTSTRUCT, SetDIBitsToDevice,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetThreadDpiAwarenessContext};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const TITLE: &str = "Grand Theft Auto VI";

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

fn message(text: &str, style: u32) -> i32 {
    let (text, title) = (wide(text), wide(TITLE));
    // SAFETY: both texts end with NUL and outlive the call.
    unsafe { MessageBoxW(std::ptr::null_mut(), text.as_ptr(), title.as_ptr(), style | MB_SETFOREGROUND | MB_TOPMOST) }
}

pub fn tell(text: &str) {
    message(text, MB_OK | MB_ICONINFORMATION);
}

/// Yes or no.
pub fn ask(text: &str) -> bool {
    message(text, MB_YESNO | MB_ICONQUESTION) == IDYES
}

/// What it is doing.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Phase {
    /// Looking whether everything is there from the last time.
    #[default]
    Looks,
    Prepares { done: u32, total: u32 },
    /// The game's window is all that is missing.
    Begins,
}

#[derive(Clone, Copy, Default)]
struct Now {
    phase: Phase,
    /// The first progress it was told, for how long the rest takes.
    first: Option<(Instant, u32)>,
}

// There is one such window in a process.
static NOW: Mutex<Now> = Mutex::new(Now { phase: Phase::Looks, first: None });
static LEAVE: AtomicBool = AtomicBool::new(false);
static CLOSED: AtomicBool = AtomicBool::new(false);
static OVER: AtomicU8 = AtomicU8::new(0);
static WINDOW: AtomicIsize = AtomicIsize::new(0);

fn now() -> MutexGuard<'static, Now> {
    NOW.lock().unwrap_or_else(|e| e.into_inner())
}

pub struct Window(Option<std::thread::JoinHandle<()>>);

impl Window {
    pub fn open() -> Window {
        *now() = Now::default();
        LEAVE.store(false, Relaxed);
        CLOSED.store(false, Relaxed);
        OVER.store(0, Relaxed);
        Window(std::thread::Builder::new().name("native preparation".into()).spawn(show).ok())
    }

    /// Something is missing and is made now.
    pub fn prepares(&self) {
        now().phase = Phase::Prepares { done: 0, total: 0 };
    }

    pub fn progress(&self, done: u32, total: u32) {
        let mut now = now();
        now.phase = Phase::Prepares { done, total };
        now.first.get_or_insert((Instant::now(), done));
    }

    /// The game starts, and its window may come to the front over this one.
    pub fn begins(&self) {
        now().phase = Phase::Begins;
        // SAFETY: a plain call. Windows says no where this process is not in front.
        unsafe { AllowSetForegroundWindow(ASFW_ANY) };
    }

    /// The player closed it.
    pub fn closed(&self) -> bool {
        CLOSED.load(Relaxed)
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        LEAVE.store(true, Relaxed);
        if let Some(thread) = self.0.take() {
            let _ = thread.join();
        }
    }
}

/// `25905` as `25.905`.
fn number(n: u32) -> String {
    larp_overlay::count(n.into()).replace(',', ".")
}

fn left(first: Option<(Instant, u32)>, done: u32, total: u32) -> Option<u64> {
    let (since, from) = first?;
    let made = done.checked_sub(from).filter(|&n| n >= 128)?;
    Some((since.elapsed().as_secs_f64() / f64::from(made) * f64::from(total.saturating_sub(done))) as u64)
}

fn view(now: &Now, over: Spot) -> Loading {
    let close = "Cancelar e jogar com o renderizador normal".to_owned();
    match now.phase {
        Phase::Looks => Loading {
            heading: "ABRINDO O JOGO".into(),
            detail: "Conferindo os arquivos do renderizador nativo.".into(),
            close,
            over,
            ..Loading::default()
        },
        Phase::Begins => Loading {
            heading: "ABRINDO O JOGO".into(),
            detail: "Tudo pronto. O jogo já vai aparecer.".into(),
            part: Some(1.0),
            ..Loading::default()
        },
        Phase::Prepares { done, total } => {
            let (part, status, right) = if total == 0 {
                (None, "Lendo os arquivos do jogo".into(), String::new())
            } else if done >= total {
                (Some(1.0), "Conferindo o que foi preparado".into(), String::new())
            } else {
                let percent = u64::from(done) * 100 / u64::from(total);
                let status = format!("{} de {} shaders ({percent}%)", number(done), number(total));
                (Some(done as f32 / total as f32), status, how_long(left(now.first, done, total)))
            };
            Loading {
                heading: "PREPARANDO O JOGO".into(),
                detail: "Isso acontece na primeira vez e depois de atualizações, e pode levar vários minutos. O jogo abre sozinho quando terminar.".into(),
                part,
                status,
                right,
                close,
                over,
                ..Loading::default()
            }
        }
    }
}

struct Drawn {
    view: Loading,
    size: [u32; 2],
    texels: Vec<u32>,
}

thread_local! {
    static DRAWN: std::cell::RefCell<Option<Drawn>> = const { std::cell::RefCell::new(None) };
}

fn client(window: HWND) -> [u32; 2] {
    // SAFETY: a plain question about our own window.
    unsafe {
        let mut r = std::mem::zeroed();
        GetClientRect(window, &mut r);
        [r.right.max(1) as u32, r.bottom.max(1) as u32]
    }
}

/// Draws it anew where something is new.
fn refresh(window: HWND) {
    let is = view(&now(), if OVER.load(Relaxed) == Spot::Close as u8 { Spot::Close } else { Spot::None });
    let size = client(window);
    DRAWN.with_borrow_mut(|drawn| {
        if drawn.as_ref().is_some_and(|d| d.view == is && d.size == size) {
            return;
        }
        let picture = is.draw(size);
        let texels = picture.pixels.iter().map(|&[r, g, b]| u32::from_be_bytes([0, r, g, b])).collect();
        *drawn = Some(Drawn { view: is, size: [picture.width, picture.height], texels });
        // SAFETY: our own window; WM_PAINT follows.
        unsafe { InvalidateRect(window, std::ptr::null(), 0) };
    });
}

fn paint(window: HWND) {
    // SAFETY: a picture as large as is said, between the two calls Windows asks for.
    unsafe {
        let mut at: PAINTSTRUCT = std::mem::zeroed();
        let dc = BeginPaint(window, &mut at);
        DRAWN.with_borrow(|drawn| {
            let Some(Drawn { size: [w, h], texels, .. }) = drawn else { return };
            let mut info: BITMAPINFO = std::mem::zeroed();
            info.bmiHeader = BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: *w as i32,
                // From the top down.
                biHeight: -(*h as i32),
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                ..std::mem::zeroed()
            };
            SetDIBitsToDevice(dc, 0, 0, *w, *h, 0, 0, 0, *h, texels.as_ptr().cast(), &info, DIB_RGB_COLORS);
        });
        EndPaint(window, &at);
    }
}

unsafe extern "system" fn procedure(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let pointed = || {
        let at = [f32::from(l as i16), f32::from((l >> 16) as i16)];
        view(&now(), Spot::None).spot(client(window), at)
    };
    // SAFETY: our own window, on its thread.
    unsafe {
        match message {
            WM_TIMER if LEAVE.load(Relaxed) => {
                DestroyWindow(window);
            }
            WM_TIMER => refresh(window),
            WM_PAINT => paint(window),
            WM_ERASEBKGND => return 1,
            WM_MOUSEMOVE => {
                let spot = pointed() as u8;
                if OVER.swap(spot, Relaxed) != spot {
                    refresh(window);
                }
            }
            WM_LBUTTONUP if pointed() == Spot::Close => {
                PostMessageW(window, WM_CLOSE, 0, 0);
            }
            // Once the game starts there is nothing to cancel here.
            WM_CLOSE if now().phase == Phase::Begins => {}
            WM_CLOSE => {
                CLOSED.store(true, Relaxed);
                DestroyWindow(window);
            }
            WM_DESTROY => {
                WINDOW.store(0, Relaxed);
                PostQuitMessage(0);
            }
            _ => return DefWindowProcW(window, message, w, l),
        }
    }
    0
}

fn show() {
    let class = wide("KaliwNativePreparation");
    let title = wide(TITLE);
    // SAFETY: a class and a window of our own with texts that outlive the
    // calls, and the message loop of this thread.
    unsafe {
        // Every pixel of the screen, however large Windows shows things on it.
        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let module = GetModuleHandleW(std::ptr::null());
        RegisterClassExW(&WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(procedure),
            hInstance: module,
            hIcon: LoadIconW(module, 1 as _),
            hCursor: LoadCursorW(std::ptr::null_mut(), IDC_ARROW),
            lpszClassName: class.as_ptr(),
            ..std::mem::zeroed()
        });
        let mut screen: MONITORINFO = std::mem::zeroed();
        screen.cbSize = size_of::<MONITORINFO>() as u32;
        GetMonitorInfoW(MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY), &mut screen);
        let r = screen.rcMonitor;
        let none = std::ptr::null_mut();
        let window = CreateWindowExW(
            WS_EX_APPWINDOW, class.as_ptr(), title.as_ptr(), WS_POPUP | WS_SYSMENU | WS_MINIMIZEBOX, r.left, r.top,
            r.right - r.left, r.bottom - r.top, none, none, module, std::ptr::null(),
        );
        if window.is_null() {
            return;
        }
        WINDOW.store(window as isize, Relaxed);
        refresh(window);
        SetTimer(window, 1, 200, None);
        ShowWindow(window, SW_SHOWNORMAL);
        SetForegroundWindow(window);
        let mut message = std::mem::zeroed();
        while GetMessageW(&mut message, std::ptr::null_mut(), 0, 0) > 0 {
            TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
    DRAWN.take();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_says_how_far_it_is() {
        let at = |phase| view(&Now { phase, first: None }, Spot::None);
        assert!(at(Phase::Prepares { done: 0, total: 0 }).status.contains("Lendo"));
        assert_eq!(at(Phase::Prepares { done: 1295, total: 25905 }).status, "1.295 de 25.905 shaders (4%)");
        assert!(at(Phase::Prepares { done: 25905, total: 25905 }).status.contains("Conferindo"));
        assert!(!at(Phase::Looks).close.is_empty() && at(Phase::Begins).close.is_empty());
        let first = Instant::now().checked_sub(std::time::Duration::from_secs(10)).map(|t| (t, 1000));
        assert_eq!(left(first, 1100, 9000), None);
        assert!((38..=41).contains(&left(first, 2000, 6000).unwrap()));
    }

    /// The one test that opens it: there is one in a process.
    #[test]
    fn it_leaves_when_told_and_hears_that_it_is_closed() {
        let there = || {
            let until = Instant::now() + std::time::Duration::from_secs(5);
            while WINDOW.load(Relaxed) == 0 && Instant::now() < until {
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            WINDOW.load(Relaxed) as HWND
        };
        let window = Window::open();
        assert!(!there().is_null());
        window.prepares();
        window.progress(1, 2);
        std::thread::sleep(std::time::Duration::from_millis(500));
        assert!(!window.closed());
        // SAFETY: messages for a window of this process.
        unsafe { SendMessageW(there(), WM_CLOSE, 0, 0) };
        assert!(window.closed());
        drop(window);
        let window = Window::open();
        assert!(!there().is_null());
        window.begins();
        // SAFETY: as above.
        unsafe { SendMessageW(there(), WM_CLOSE, 0, 0) };
        assert!(!window.closed());
        drop(window);
        assert_eq!(WINDOW.load(Relaxed), 0);
    }
}
