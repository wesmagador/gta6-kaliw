//! What the player achieved, told to a mod that listens for it ("Achievements" in docs/PC_SYSTEM.md).
//!
//! Kaliw, 2026-12-29. On the console the game hands each achievement to the online service's library, which sends it as a request. SumoNoir's
//! Achievements (github.com/Sumo1433) reads those requests: it puts its own function where the program's calls for the request's body go. Here that
//! library is never begun, so nothing was ever sent. So we take what the game has waiting, and make the call the library would have made.
use std::ffi::{CStr, c_char};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering::Relaxed};

use larp_pe::ImageInfo;

use super::imports;
use super::tasks::lock;

const LIBRARY: &str = "libHttpClient.GDK.dll";
/// The two ways to give a request its body. The mod takes them only where they are functions some library names so: `apps/game` does.
const BYTES: &CStr = c"HCHttpCallRequestSetRequestBodyBytes";
const STRING: &CStr = c"HCHttpCallRequestSetRequestBodyString";

/// How many achievements the game knows, and what it keeps of each: here only its number at the service.
const MOST: usize = 0x37;
const KNOWN: usize = 0x713_4028;
const KNOWN_SIZE: usize = 0x28;
const KNOWN_NUMBER: usize = 0x10;
/// What waits to be sent: how many, and where they are.
const WAITING: usize = 0x7EF_FF24;
const WAITING_AT: usize = 0x7EF_FF28;
/// Whether so many milliseconds have gone by since a time of the engine's.
const GONE_BY: usize = 0x512_A7D0;

/// One that waits.
#[repr(C)]
#[derive(Clone, Copy)]
struct Waiting {
    which: i32,
    percent: u32,
    _count: [u32; 2],
    since: u32,
    delay: u16,
    _saved: u8,
}
const _: () = assert!(size_of::<Waiting>() == 0x18);

type SetBody = extern "system" fn(usize, *const c_char) -> i32;

/// The slot of the second way, and what we put there.
static SLOT: AtomicU32 = AtomicU32::new(0);
static OURS: AtomicUsize = AtomicUsize::new(0);

/// A function that the library this code is in has under this name.
fn exported(name: &CStr) -> Option<usize> {
    use windows_sys::Win32::System::LibraryLoader::{GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT, GetModuleHandleExW, GetProcAddress};
    let mut module = std::ptr::null_mut();
    // SAFETY: an address in this library, which stays; the name has its end.
    unsafe {
        let inside = exported as *const () as *const u16;
        if GetModuleHandleExW(GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT, inside, &mut module) == 0 {
            return None;
        }
        GetProcAddress(module, name.as_ptr().cast()).map(|at| at as usize)
    }
}

/// The slots of both, if this library has functions of their names.
pub(super) fn places(info: &ImageInfo) -> Vec<(u32, usize)> {
    let place = |name: &CStr| Some((imports::slot(info, LIBRARY, name.to_str().ok()?)?, exported(name)?));
    let (Some(bytes), Some(string)) = (place(BYTES), place(STRING)) else { return Vec::new() };
    SLOT.store(string.0, Relaxed);
    OURS.store(string.1, Relaxed);
    vec![bytes, string]
}

/// Who listens: whatever stands in the slot in the place of ours.
fn listener() -> Option<SetBody> {
    let (slot, ours) = (SLOT.load(Relaxed) as usize, OURS.load(Relaxed));
    if slot == 0 || super::base() == 0 {
        return None;
    }
    // SAFETY: a slot of the program's, filled before any of its code ran; a mod may write a new address there at any time, whole.
    let there = unsafe { (*((super::base() + slot) as *const AtomicUsize)).load(Relaxed) };
    // SAFETY: whoever writes there puts a function with this signature, for the game calls it.
    (there != ours && there != 0).then(|| unsafe { std::mem::transmute::<usize, SetBody>(there) })
}

/// The request as the service's library words it.
fn request(title: u32, player: u64, number: i32, percent: u32) -> String {
    format!(
        r#"{{"action":"progressUpdate","serviceConfigId":"00000000-0000-0000-0000-0000{title:08x}","titleId":{title},"userId":"{player}","achievements":[{{"id":"{number}","percentComplete":{percent}}}]}}"#
    )
}

/// Of those waiting, the ones to tell now, each with its percent; `list` keeps the others, in their order. `told` is what was said of each last.
fn take(list: &mut Vec<Waiting>, told: &mut [u32; MOST], due: impl Fn(&Waiting) -> bool) -> Vec<(usize, u32)> {
    let mut now = Vec::new();
    list.retain(|one| {
        if !due(one) {
            return true;
        }
        let which = usize::try_from(one.which).ok().filter(|&which| which < MOST);
        if let Some(which) = which.filter(|&which| (1..=100).contains(&one.percent) && told[which] != one.percent) {
            told[which] = one.percent;
            now.push((which, one.percent));
        }
        false
    });
    now
}

/// In place of what begins a request for all that wait. The game calls it once a frame and holds the list's lock. While nobody listens they wait on,
/// as they did.
pub(super) extern "system" fn send() {
    static TOLD: Mutex<[u32; MOST]> = Mutex::new([0; MOST]);
    let Some(tell) = listener() else { return };
    let base = super::base();
    // SAFETY: the build's own count and list, which only change under the lock the caller holds; its function reads a clock.
    let now = unsafe {
        let count = (base + WAITING) as *mut u32;
        let list = ((base + WAITING_AT) as *const *mut Waiting).read();
        let waiting = count.read() as usize;
        if waiting == 0 || waiting > MOST || list.is_null() {
            return;
        }
        let gone_by = std::mem::transmute::<usize, extern "system" fn(u32, u32) -> bool>(base + GONE_BY);
        let mut left = std::slice::from_raw_parts(list, waiting).to_vec();
        let now = take(&mut left, &mut lock(&TOLD), |one| one.delay == 0 || gone_by(one.since, one.delay.into()));
        list.copy_from_nonoverlapping(left.as_ptr(), left.len());
        count.write(left.len() as u32);
        now
    };
    for (which, percent) in now {
        // SAFETY: inside the build's own table.
        let number = unsafe { ((base + KNOWN + which * KNOWN_SIZE + KNOWN_NUMBER) as *const i32).read() };
        if number < 0 {
            continue;
        }
        tracing::info!("achievement {number}: {percent} %, told to the mod that listens");
        let mut body = request(super::game().id, super::user::ID, number, percent);
        body.push('\0');
        tell(0, body.as_ptr().cast());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn waiting(which: i32, percent: u32, delay: u16) -> Waiting {
        Waiting { which, percent, _count: [0; 2], since: 0, delay, _saved: 0 }
    }

    #[test]
    fn each_is_told_once_and_when_it_is_due() {
        let mut told = [0; MOST];
        let mut list = vec![waiting(3, 100, 0), waiting(5, 100, 9), waiting(7, 40, 0), waiting(-1, 100, 0), waiting(MOST as i32, 100, 0)];
        assert_eq!(take(&mut list, &mut told, |one| one.delay == 0), [(3, 100), (7, 40)]);
        assert_eq!(list.iter().map(|one| one.which).collect::<Vec<_>>(), [5]);
        list.extend([waiting(3, 100, 0), waiting(7, 41, 0), waiting(8, 0, 0), waiting(9, 101, 0)]);
        assert_eq!(take(&mut list, &mut told, |_| true), [(5, 100), (7, 41)]);
        assert!(list.is_empty());
    }

    #[test]
    fn a_request_says_what_the_services_library_would() {
        assert_eq!(
            request(0x1234_ABCD, 0x0009_0000_0000_0001, 12, 100),
            r#"{"action":"progressUpdate","serviceConfigId":"00000000-0000-0000-0000-00001234abcd","titleId":305441741,"userId":"2533274790395905","achievements":[{"id":"12","percentComplete":100}]}"#
        );
    }

    #[test]
    fn nobody_listens_where_nothing_is_exported() {
        // (The test's program has no such names, so the game's calls keep the stand-ins that fail.)
        assert!(exported(BYTES).is_none() && exported(STRING).is_none() && listener().is_none());
        send();
    }
}
