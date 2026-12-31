//! With real libraries in this process: a copy of one of Windows' stands for the mod, and another, which nothing here uses, for the game.
use std::os::windows::ffi::OsStrExt;

use windows_sys::Win32::System::LibraryLoader::LoadLibraryW;
use windows_sys::Win32::System::Threading::CreateThread;

use super::*;

/// (Both have it. It asks a table that is empty here, and answers 0.)
const FUNCTION: &str = "mciGetCreatorTask";

fn load(path: &std::path::Path) -> usize {
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    // SAFETY: a path that ends in a zero.
    let base = unsafe { LoadLibraryW(wide.as_ptr()) } as usize;
    assert_ne!(base, 0, "{}: {}", path.display(), std::io::Error::last_os_error());
    base
}

fn function(base: usize) -> usize {
    let name = std::ffi::CString::new(FUNCTION).unwrap();
    // SAFETY: a library that is there.
    unsafe { GetProcAddress(base as _, name.as_ptr().cast()) }.unwrap() as usize
}

fn bytes(at: usize) -> [u8; 5] {
    // SAFETY: the beginning of a function.
    unsafe { (at as *const [u8; 5]).read_volatile() }
}

/// Code at `page` + `at`.
fn put(page: usize, at: usize, parts: &[&[u8]]) -> usize {
    let code = parts.concat();
    // SAFETY: a page of the test's own, with room for it.
    unsafe { std::ptr::copy_nonoverlapping(code.as_ptr(), (page + at) as *mut u8, code.len()) };
    page + at
}

#[test]
fn a_mod_sleeps_and_wakes() {
    static TURNS: AtomicU64 = AtomicU64::new(0);
    let folder = std::env::temp_dir().join(format!("kaliw-aside-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let windows = std::path::PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("System32").join("winmm.dll");
    std::fs::copy(&windows, folder.join("Some Mod.dll")).unwrap();
    // SAFETY: only this test uses it, and nobody else in these reads it while it may be wrong for them.
    unsafe { std::env::set_var("LARP_MODS_DIR", &folder) };
    let (game, a_mod) = (function(load(&windows)), function(load(&folder.join("Some Mod.dll"))));
    assert_ne!(game, a_mod);

    let page = larp_loader::near_data(game, 4096).unwrap();
    let mut before = 0;
    // SAFETY: a page of the test's own.
    assert_ne!(unsafe { VirtualProtect(page as _, 4096, PAGE_EXECUTE_READWRITE, &mut before) }, 0);
    // The game's function goes to the mod's by a relay.
    let relay = put(page, 0, &[&reach::FAR, &a_mod.to_le_bytes()]);
    let own = bytes(game);
    let by = ((relay as i64 - game as i64 - 5) as i32).to_le_bytes();
    let hooked = [0xE9, by[0], by[1], by[2], by[3]];
    let edit = Edit { at: game, now: own.to_vec(), then: hooked.to_vec(), code: true };
    assert_eq!(write(std::slice::from_ref(&edit)), Ok(0));
    // And a thread of the mod's: it counts and sleeps, and never ends.
    let sleep = finds("kernel32.dll", &ImportSymbol::Name { hint: 0, name: "Sleep".into() }).unwrap();
    let turns = (&raw const TURNS) as usize;
    let thread = put(page, 0x100, &[
        &[0x48, 0x83, 0xEC, 0x28, 0x48, 0xB8], &a_mod.to_le_bytes(), // sub rsp, 28h; mov rax, the mod
        &[0x48, 0xB8], &turns.to_le_bytes(), &[0xF0, 0x48, 0xFF, 0x00], // mov rax, turns; lock inc [rax]
        &[0xB9, 40, 0, 0, 0, 0x48, 0xB8], &sleep.to_le_bytes(), &[0xFF, 0xD0], // mov ecx, 40; mov rax, Sleep; call rax
        &[0xEB, 0xDF], // back to the second `mov rax`
    ]);
    // SAFETY: the code above.
    let handle = unsafe { CreateThread(std::ptr::null(), 0, Some(std::mem::transmute::<usize, unsafe extern "system" fn(*mut c_void) -> u32>(thread)), std::ptr::null(), 0, std::ptr::null_mut()) };
    assert!(!handle.is_null());
    let turn = || {
        let from = TURNS.load(SeqCst);
        std::thread::sleep(Duration::from_millis(400));
        TURNS.load(SeqCst) - from
    };
    assert!(turn() > 0);

    let mut asleep = all().map_err(|names| format!("{names:?} do not sleep")).unwrap();
    assert_eq!((bytes(game), turn()), (own, 0));
    assert!(asleep.stirs().is_empty());
    // Whoever still goes into the mod is seen.
    // SAFETY: the function takes a number, and answers with one.
    let run = || unsafe { std::mem::transmute::<usize, unsafe extern "system" fn(u32) -> usize>(a_mod)(0) };
    run();
    assert_eq!(asleep.stirs(), ["Some Mod"]);
    // Windows tells it of an exception of somebody else's, as it asked before it slept: that is not the mod at work.
    // SAFETY: a handler that is there until it is taken off; the function answers 0 whatever it is given: it goes on to the next.
    unsafe {
        let told = AddVectoredExceptionHandler(0, Some(std::mem::transmute::<usize, unsafe extern "system" fn(*mut EXCEPTION_POINTERS) -> i32>(a_mod)));
        assert!(!told.is_null());
        windows_sys::Win32::System::Diagnostics::Debug::OutputDebugStringA(c"kaliw".as_ptr().cast());
        let hits = watch::hits();
        assert!(hits.is_empty(), "{hits:x?}, the mod at {a_mod:x}");
        assert!(asleep.stirs().is_empty());
        windows_sys::Win32::System::Diagnostics::Debug::RemoveVectoredExceptionHandler(told);
    }
    // Nothing goes into it any more: nothing is to be put back.
    assert_eq!(asleep.again(), 0);
    // It is hooked in anew while it sleeps: that is put back too, and comes back once.
    assert_eq!(write(std::slice::from_ref(&edit)), Ok(0));
    assert!(asleep.again() > 0);
    assert_eq!((bytes(game), turn()), (own, 0));

    asleep.wake();
    assert_eq!(bytes(game), hooked);
    assert!(turn() > 0);
    run();

    // One that something keeps running does not sleep, is named, and is left as it was.
    static STOP: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    let runs = std::thread::spawn(move || while !STOP.load(SeqCst) {
        // SAFETY: as above.
        unsafe { std::mem::transmute::<usize, unsafe extern "system" fn(u32) -> usize>(a_mod)(0) };
        std::thread::sleep(Duration::from_millis(20));
    });
    assert_eq!(all().map(|_| ()), Err(vec!["Some Mod".to_owned()]));
    STOP.store(true, SeqCst);
    runs.join().unwrap();
    assert_eq!(bytes(game), hooked);
    assert!(turn() > 0);
    let _ = write(&[Edit { now: edit.then, then: edit.now, ..edit }]);
    // (The thread goes on until the tests end.)
}
