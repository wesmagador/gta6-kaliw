//! The graphics card's work for the game goes before that of programs behind it.
//!
//! Windows shares the card out between the programs that want it, and one in the background gets as much as the game: 2026-12-31, on a server, an animated
//! wallpaper had 37 % of the card and the game 43 %, at 12 frames a second, while in the story the wallpaper had 11 %. Windows has a class for that, the one
//! above the usual, which a program may give itself. It takes nothing from the game's picture, and it ends with the game.
//! `LARP_PC_CARD_FIRST=0` leaves it as it is.

use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows_sys::Win32::System::Threading::GetCurrentProcess;

/// D3DKMT_SCHEDULINGPRIORITYCLASS_ABOVE_NORMAL. (The next one is for what must not be late at all, and would hold up the desktop itself.)
const ABOVE_NORMAL: i32 = 3;

pub(crate) fn card_first() {
    if std::env::var("LARP_PC_CARD_FIRST").is_ok_and(|v| v.trim() == "0") {
        return;
    }
    match ask() {
        Ok(is) => tracing::info!("the card: the game goes before programs behind it (class {is})"),
        Err(why) => tracing::warn!("the card: the game shares it with others as usual: {why}"),
    }
}

fn ask() -> Result<i32, String> {
    type Set = unsafe extern "system" fn(HANDLE, i32) -> i32;
    type Get = unsafe extern "system" fn(HANDLE, *mut i32) -> i32;
    let name: Vec<u16> = "gdi32.dll\0".encode_utf16().collect();
    // SAFETY: a library of Windows' that stays, and its two functions with what they are declared with (d3dkmthk.h).
    unsafe {
        let library = LoadLibraryW(name.as_ptr());
        let find = |name: &std::ffi::CStr| if library.is_null() { None } else { GetProcAddress(library, name.as_ptr().cast()) };
        let set: Set = std::mem::transmute(find(c"D3DKMTSetProcessSchedulingPriorityClass").ok_or("Windows has no such function")?);
        let get: Get = std::mem::transmute(find(c"D3DKMTGetProcessSchedulingPriorityClass").ok_or("Windows has no such function")?);
        let said = set(GetCurrentProcess(), ABOVE_NORMAL);
        if said < 0 {
            return Err(format!("{said:#010x}"));
        }
        let mut is = -1;
        get(GetCurrentProcess(), &mut is);
        if is == ABOVE_NORMAL { Ok(is) } else { Err(format!("it stays in class {is}")) }
    }
}

#[cfg(test)]
mod tests {
    /// (A PC without a card may say no; the call itself has to be right.)
    #[test]
    fn it_can_be_asked_for() {
        println!("{:?}", super::ask());
    }
}
