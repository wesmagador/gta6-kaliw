//! What the player sees while the native renderer is prepared: a small window
//! with a bar. The preparation takes minutes, before any window of the title.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{COLOR_WINDOW, DEFAULT_GUI_FONT, GetStockObject};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Controls::{
    ICC_PROGRESS_CLASS, INITCOMMONCONTROLSEX, InitCommonControlsEx, PBM_SETPOS, PBM_SETRANGE32, PROGRESS_CLASSW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const TITLE: &str = "GTAKaliw";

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

// There is one such window in a process.
static DONE: AtomicU32 = AtomicU32::new(0);
static TOTAL: AtomicU32 = AtomicU32::new(0);
static LEAVE: AtomicBool = AtomicBool::new(false);
static CLOSED: AtomicBool = AtomicBool::new(false);

pub struct Window(Option<std::thread::JoinHandle<()>>);

impl Window {
    pub fn open() -> Window {
        LEAVE.store(false, Relaxed);
        CLOSED.store(false, Relaxed);
        Window(std::thread::Builder::new().name("native preparation".into()).spawn(show).ok())
    }

    pub fn progress(&self, done: u32, total: u32) {
        DONE.store(done, Relaxed);
        TOTAL.store(total, Relaxed);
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

fn words(done: u32, total: u32) -> String {
    let how_far = if total == 0 {
        "Lendo os arquivos do jogo...".to_owned()
    } else if done >= total {
        "Conferindo o que foi preparado...".to_owned()
    } else {
        format!("{done} de {total} shaders ({}%)", u64::from(done) * 100 / u64::from(total))
    };
    format!(
        "Preparando o renderizador nativo. Isso acontece na primeira vez e depois de atualizações, e pode levar vários minutos.\r\n\r\n{how_far}\r\n\r\nFeche esta janela para cancelar e jogar com o renderizador normal."
    )
}

const TEXT_ID: i32 = 1;
const BAR_ID: i32 = 2;

unsafe extern "system" fn procedure(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    // SAFETY: our own window and its two children, on their thread.
    unsafe {
        match message {
            WM_TIMER => {
                if LEAVE.load(Relaxed) {
                    DestroyWindow(window);
                    return 0;
                }
                let (done, total) = (DONE.load(Relaxed), TOTAL.load(Relaxed));
                let text = wide(&words(done, total));
                SetWindowTextW(GetDlgItem(window, TEXT_ID), text.as_ptr());
                let bar = GetDlgItem(window, BAR_ID);
                SendMessageW(bar, PBM_SETRANGE32, 0, total.max(1) as LPARAM);
                SendMessageW(bar, PBM_SETPOS, done as WPARAM, 0);
                0
            }
            WM_CLOSE => {
                CLOSED.store(true, Relaxed);
                DestroyWindow(window);
                0
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                0
            }
            _ => DefWindowProcW(window, message, w, l),
        }
    }
}

fn show() {
    let class = wide("KaliwNativePreparation");
    let title = wide("GTAKaliw: renderizador nativo");
    // SAFETY: a class and a window of our own with texts that outlive the
    // calls, and the message loop of this thread.
    unsafe {
        let module = GetModuleHandleW(std::ptr::null());
        InitCommonControlsEx(&INITCOMMONCONTROLSEX {
            dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32,
            dwICC: ICC_PROGRESS_CLASS,
        });
        RegisterClassExW(&WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(procedure),
            hInstance: module,
            hIcon: LoadIconW(module, 1 as _),
            hCursor: LoadCursorW(std::ptr::null_mut(), IDC_ARROW),
            hbrBackground: (COLOR_WINDOW + 1) as usize as _,
            lpszClassName: class.as_ptr(),
            ..std::mem::zeroed()
        });
        let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX;
        let mut room = RECT { left: 0, top: 0, right: 460, bottom: 170 };
        AdjustWindowRect(&mut room, style, 0);
        let (width, height) = (room.right - room.left, room.bottom - room.top);
        let x = (GetSystemMetrics(SM_CXSCREEN) - width) / 2;
        let y = (GetSystemMetrics(SM_CYSCREEN) - height) / 2;
        let none = std::ptr::null_mut();
        let window =
            CreateWindowExW(0, class.as_ptr(), title.as_ptr(), style, x, y, width, height, none, none, module, std::ptr::null());
        if window.is_null() {
            return;
        }
        let child = |class: *const u16, id: i32, y: i32, height: i32| {
            CreateWindowExW(
                0, class, std::ptr::null(), WS_CHILD | WS_VISIBLE, 16, y, 428, height, window, id as usize as _, module,
                std::ptr::null(),
            )
        };
        let text_class = wide("STATIC");
        let text = child(text_class.as_ptr(), TEXT_ID, 14, 108);
        child(PROGRESS_CLASSW, BAR_ID, 132, 20);
        SendMessageW(text, WM_SETFONT, GetStockObject(DEFAULT_GUI_FONT) as WPARAM, 1);
        SetTimer(window, 1, 200, None);
        SendMessageW(window, WM_TIMER, 1, 0);
        ShowWindow(window, SW_SHOWNORMAL);
        SetForegroundWindow(window);
        let mut message = std::mem::zeroed();
        while GetMessageW(&mut message, std::ptr::null_mut(), 0, 0) > 0 {
            TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_says_how_far_it_is_and_leaves_when_told() {
        assert!(words(0, 0).contains("Lendo"));
        assert!(words(64, 25905).contains("64 de 25905 shaders (0%)"));
        assert!(words(25905, 25905).contains("Conferindo"));
        let window = Window::open();
        window.progress(1, 2);
        std::thread::sleep(std::time::Duration::from_millis(300));
        assert!(!window.closed());
        drop(window);
    }
}
