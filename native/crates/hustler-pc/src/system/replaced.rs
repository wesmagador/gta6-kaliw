// Kaliw, 2026-12-28. What the `vicerpf_mods` mod does on the console's side, done here for the PC program: GPL-3.0-or-later.
//! Files of the game's that a mod has others for: what lies in the mod's `rpf` folder is opened in the place of the game's file of the same path.
//!
//! `vicerpf_mods.dll` does that by standing between a program and Windows, and knows the programs of others by name. Here the engine's files are
//! opened by us, so the mod's library has nothing to hook: its folder is read instead ([`super::files`]).
use std::collections::{BTreeSet, HashMap};
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::sync::Mutex;

use super::tasks::lock;

/// By the path behind the drive, in small letters: the file in its place.
pub(super) type Files = HashMap<String, Vec<u16>>;

/// How deep folders may lie in each other. (A link may lead back to where it is.)
const DEEP: usize = 16;

/// How a path behind the drive is looked up. (The engine asks for some of its files as `G:\\.\\data\\...`: the dot is the folder it stands in.)
pub(super) fn key(rest: &str) -> String {
    rest.split(['\\', '/']).filter(|part| !part.is_empty() && *part != ".").collect::<Vec<_>>().join("\\").to_lowercase()
}

/// Says once of each file that the game has asked for it and got the mod's.
pub(super) fn used(rest: &str) {
    static SAID: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());
    let key = key(rest);
    if !lock(&SAID).contains(&key) {
        tracing::info!("files: the game has the mod's {key}");
        lock(&SAID).insert(key);
    }
}

/// All files in `folder`. What has a path that the engine has no room for (`room` words with the end) is left out and said.
pub(super) fn find(folder: &Path, room: usize) -> Files {
    let mut found = Files::new();
    collect(folder, "", room, DEEP, &mut found);
    found
}

fn collect(folder: &Path, before: &str, room: usize, deep: usize, found: &mut Files) {
    let entries = match std::fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(why) => return tracing::warn!(%why, "files: {} cannot be read", folder.display()),
    };
    for entry in entries.flatten() {
        let path = entry.path();
        // (A name that is no text is none the engine could ask for.)
        let Ok(name) = entry.file_name().into_string() else { continue };
        let name = format!("{before}{name}");
        if path.is_dir() {
            if deep > 0 {
                collect(&path, &format!("{name}\\"), room, deep - 1, found);
            }
            continue;
        }
        let there: Vec<u16> = path.as_os_str().encode_wide().collect();
        if there.len() >= room {
            tracing::warn!("files: {} is not used: its path is too long for the game", path.display());
            continue;
        }
        found.insert(key(&name), there);
    }
}

/// Where the engine looks whether an archive carries the signature it should: `mov al, [rdx+8]; test al, 1; sete dl; jmp`. A changed archive has
/// none that fits, so with files of a mod's the answer is always that nothing is wrong, as the mod itself has it.
const SIGNED: usize = 0x8E_C200;
const ASKS: [u8; 9] = [0x8A, 0x42, 0x08, 0xA8, 0x01, 0x0F, 0x94, 0xC2, 0xE9];
/// `xor dl, dl; nop` in the place of `sete dl`.
const NEVER: [u8; 3] = [0x30, 0xD2, 0x90];
const ANSWER: usize = 5;

/// # Safety
/// `base` is where the game's program is mapped, of the build this is for, and nothing of it runs yet.
pub(super) unsafe fn unsigned(base: usize) -> Result<(), String> {
    let (at, end) = (base + SIGNED, ANSWER + NEVER.len());
    let mut done = ASKS;
    done[ANSWER..end].copy_from_slice(&NEVER);
    // SAFETY: code of the build's, for as many bytes as are read here.
    if unsafe { std::slice::from_raw_parts(at as *const u8, done.len()) } == done {
        return Ok(());
    }
    // SAFETY: whole instructions, compared before, by others that change the same register.
    unsafe { larp_loader::patch(at, &ASKS[..end], &done[..end]) }.map_err(|why| format!("the archives' signatures at +{SIGNED:x}: {why}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_is_read_with_the_folders_in_it() {
        let folder = super::super::files::tests::Folder::new("replaced");
        std::fs::create_dir_all(folder.0.join(r"Data\ttdb\ui")).unwrap();
        std::fs::write(folder.0.join("common.rpf"), "one").unwrap();
        std::fs::write(folder.0.join(r"Data\ttdb\ui\Platform.ttpf"), "two").unwrap();
        let found = find(&folder.0, 256);
        assert_eq!(found.len(), 2);
        assert_eq!(String::from_utf16_lossy(&found["common.rpf"]), folder.0.join("common.rpf").display().to_string());
        assert!(found.contains_key(&key("//data/TTDB\\ui/platform.ttpf")));
        assert!(found.contains_key(&key(r".\data\ttdb\ui\platform.ttpf")), "as the engine asks for it");
        assert!(!found.contains_key(&key("data/ttdb/ui")), "a folder is none");
        assert!(find(&folder.0, 8).is_empty());
        assert!(find(&folder.0.join("no such"), 256).is_empty());
    }

    #[test]
    fn the_signature_is_asked_for_only_once() {
        // (So much memory is asked for, and a page of it used.)
        let room = vec![0u8; SIGNED + 64];
        let base = room.as_ptr() as usize;
        // SAFETY: room of this test's own.
        unsafe {
            assert!(unsigned(base).is_err(), "another program's code stays");
            std::ptr::copy_nonoverlapping(ASKS.as_ptr(), (base + SIGNED) as *mut u8, ASKS.len());
            for _ in 0..2 {
                unsigned(base).unwrap();
                let now = std::slice::from_raw_parts((base + SIGNED) as *const u8, ASKS.len());
                assert_eq!(now, [0x8A, 0x42, 0x08, 0xA8, 0x01, 0x30, 0xD2, 0x90, 0xE9]);
            }
        }
    }
}
