// SumoNoir Achievements. Copyright (c) 2026 SumoNoir (github.com/Sumo1433). MIT License, see LICENSE.txt.
// From version 3.2.1 (4c599f6); what Kaliw changed is said in mod.rs.
//! Achievement progress: what the game reported, kept per id, and the files it lives in.
//!
//! Progress only goes up; an achievement is unlocked the first time it reaches 100 %.
use std::collections::BTreeMap;
use std::path::Path;

/// The highest id kept; a title has tens of achievements.
pub const MAX_ID: u32 = 4096;

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct Entry {
    pub pct: u8,
    /// Unix seconds of the unlock, 0 while locked.
    pub unlocked_at: u64,
}

impl Entry {
    pub fn unlocked(&self) -> bool {
        self.unlocked_at != 0
    }
}

#[derive(Clone, Default, PartialEq, Debug)]
pub struct Progress {
    pub items: BTreeMap<u32, Entry>,
}

impl Progress {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn get(&self, id: u32) -> Entry {
        self.items.get(&id).copied().unwrap_or_default()
    }

    /// Applies one report; true when it unlocks the achievement for the first time.
    pub fn apply(&mut self, id: u32, pct: u32, now: u64) -> bool {
        if id == 0 || id > MAX_ID {
            return false;
        }
        let pct = pct.min(100) as u8;
        let e = self.items.entry(id).or_default();
        if pct > e.pct {
            e.pct = pct;
        }
        if pct == 100 && e.unlocked_at == 0 {
            e.unlocked_at = now.max(1);
            return true;
        }
        false
    }

    /// Unlocked count among `ids` (or among all kept ids when `ids` is empty).
    pub fn unlocked_among(&self, ids: &[u32]) -> usize {
        if ids.is_empty() {
            self.items.values().filter(|e| e.unlocked()).count()
        } else {
            ids.iter().filter(|id| self.get(**id).unlocked()).count()
        }
    }

    /// `id percent unlocked_unix`, one line per achievement with any progress.
    pub fn to_text(&self) -> String {
        let mut s = String::from("# id percent unlocked_unix\n");
        for (id, e) in &self.items {
            if e.pct > 0 || e.unlocked() {
                s += &format!("{id} {} {}\n", e.pct, e.unlocked_at);
            }
        }
        s
    }

    /// Reads [`to_text`]'s format (v1 files too: the format did not change). Lines it does not
    /// understand are skipped.
    pub fn from_text(t: &str) -> Self {
        let mut p = Progress::new();
        for line in t.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
            let v: Vec<u64> = line.split_whitespace().filter_map(|x| x.parse().ok()).collect();
            let (id, pct, at) = match v[..] {
                [id, pct, at] => (id, pct, at),
                [id, pct] => (id, pct, 0),
                _ => continue,
            };
            if id == 0 || id > MAX_ID as u64 {
                continue;
            }
            let pct = pct.min(100) as u8;
            let at = if pct == 100 && at == 0 { 1 } else { at };
            p.items.insert(id as u32, Entry { pct, unlocked_at: at });
        }
        p
    }

}

/// Writes beside, then renames over, so a crash never leaves half a file.
pub fn save(path: &Path, p: &Progress) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, p.to_text())?;
    std::fs::rename(&tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unlocks_once_and_keeps_the_highest() {
        let mut p = Progress::new();
        assert!(!p.apply(34, 73, 5));
        assert!(!p.apply(34, 10, 6));
        assert_eq!(p.get(34).pct, 73);
        assert!(p.apply(50, 100, 7));
        assert!(!p.apply(50, 100, 8));
        assert_eq!(p.get(50).unlocked_at, 7);
        assert!(!p.apply(0, 100, 8));
        assert_eq!(p.unlocked_among(&[]), 1);
        assert_eq!(p.unlocked_among(&[34, 50, 51]), 1);
    }

    #[test]
    fn file_round_trip_and_v1_files() {
        let mut p = Progress::new();
        p.apply(3, 40, 1);
        p.apply(9, 100, 1_765_000_000);
        assert_eq!(Progress::from_text(&p.to_text()), p);
        // v1 wrote the same three columns; a hand-written line with two still reads
        let v1 = "# id percent unlocked_unix\n1 100 1765000000\n13 27 0\n\nrubbish\n7 100\n";
        let q = Progress::from_text(v1);
        assert_eq!(q.get(1), Entry { pct: 100, unlocked_at: 1_765_000_000 });
        assert_eq!(q.get(13).pct, 27);
        assert!(q.get(7).unlocked());
    }

    #[test]
    fn saves_atomically() {
        let dir = std::env::temp_dir().join(format!("ach-save-{}", std::process::id()));
        let path = dir.join("progress.txt");
        let mut p = Progress::new();
        p.apply(5, 100, 42);
        save(&path, &p).unwrap();
        assert_eq!(Progress::from_text(&std::fs::read_to_string(&path).unwrap()), p);
        assert!(!path.with_extension("tmp").exists());
        let _ = std::fs::remove_dir_all(dir);
    }
}
