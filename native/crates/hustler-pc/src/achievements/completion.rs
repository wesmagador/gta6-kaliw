// SumoNoir Achievements. Copyright (c) 2026 SumoNoir (github.com/Sumo1433). MIT License, see LICENSE.txt.
// From version 3.2.1 (4c599f6); what Kaliw changed is said in mod.rs.
//! How much of the game is done: its own list for the 100 %, and how far the achievements that count something are.
//!
//! The list comes from the game's figures in memory (`stats`), else from what the achievements say. The whole comes from there as well, else from the
//! open beginning of the newest save. Layout and checksum of that as found by GTA VI Save Tools (Twiggy4K, MIT).
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use super::progress::Progress;

const HEADER: usize = 0x170;
const CHECKSUM: usize = 0x160;

fn checksum(h: &[u8]) -> u32 {
    let mut x: u32 = 0x4bf6_72ed;
    for (i, b) in h[..HEADER].iter().enumerate() {
        let b = if (CHECKSUM..CHECKSUM + 4).contains(&i) { 0 } else { *b as i8 as i32 as u32 };
        x = x.wrapping_add(b);
        x = x.wrapping_add(x << 10);
        x ^= x >> 6;
    }
    x = x.wrapping_add(x << 3);
    x ^= x >> 11;
    x.wrapping_add(x << 15)
}

/// Completion and title from a story save's first bytes, when they are a whole, valid header.
pub fn read_header(b: &[u8]) -> Option<(f32, String)> {
    if b.len() < HEADER || &b[..4] != b"ASAV" {
        return None;
    }
    if u32::from_le_bytes(b[CHECKSUM..CHECKSUM + 4].try_into().ok()?) != checksum(b) {
        return None;
    }
    let pct = f32::from_le_bytes(b[0x158..0x15c].try_into().ok()?);
    if !(0.0..=100.0).contains(&pct) {
        return None;
    }
    let words: Vec<u16> = b[0x28..0x128].chunks(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|w| *w != 0).collect();
    Some((pct, String::from_utf16_lossy(&words)))
}

/// The newest story save under the given `saves` folders: completion, title, when written.
/// Layout: `saves\<user>\<id>\SARC<n>~<hash>\v<version>\0`.
pub fn newest(roots: &[PathBuf]) -> Option<(f32, String, SystemTime)> {
    let kids = |p: &Path| -> Vec<PathBuf> { std::fs::read_dir(p).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect() };
    let mut best: Option<(SystemTime, PathBuf)> = None;
    for root in roots {
        for slot in kids(root).iter().flat_map(|u| kids(u)).flat_map(|i| kids(&i)) {
            if !slot.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("SARC")) {
                continue;
            }
            let version = |p: &PathBuf| p.file_name().and_then(|n| n.to_str()).and_then(|n| n.strip_prefix('v')).and_then(|v| v.parse::<u64>().ok());
            let Some(v) = kids(&slot).into_iter().filter(|p| version(p).is_some()).max_by_key(|p| version(p)) else { continue };
            let file = v.join("0");
            let Ok(t) = std::fs::metadata(&file).and_then(|m| m.modified()) else { continue };
            if best.as_ref().is_none_or(|(bt, _)| t > *bt) {
                best = Some((t, file));
            }
        }
    }
    let (t, file) = best?;
    let mut head = vec![0u8; HEADER];
    use std::io::Read;
    std::fs::File::open(&file).ok()?.read_exact(&mut head).ok()?;
    let (pct, title) = read_header(&head)?;
    Some((pct, title, t))
}

/// Achievements that count something: (id, goal, in dollars).
const COUNTS: [(u32, u32, bool); 13] = [
    (14, 250, false),
    (16, 42, false),
    (18, 20, false),
    (24, 8, false),
    (27, 18, false),
    (29, 3, false),
    (30, 100, false),
    (31, 50, false),
    (34, 100, false),
    (39, 5, false),
    (54, 10, false),
    (51, 250_000, true),
    (52, 100_000, true),
];

/// How far a counting achievement is: (have, goal, in dollars). The game reports a share in
/// whole percent, so `have` is that share of the goal, rounded down.
pub fn count(id: u32, pct: u8) -> Option<(u32, u32, bool)> {
    let &(_, need, money) = COUNTS.iter().find(|c| c.0 == id)?;
    Some(((need as u64 * pct.min(100) as u64 / 100) as u32, need, money))
}

/// A number as the menu shows it: its digits in groups, dollars with their sign.
pub fn number(n: u32, money: bool) -> String {
    let digits = n.to_string();
    let mut out = String::from(if money { "US$ " } else { "" });
    for (i, digit) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push('.');
        }
        out.push(digit);
    }
    out
}

/// Where a line of the list gets its count from without the game's figures.
#[derive(Clone, Copy)]
enum From {
    Unknown,
    /// The achievements of the chapters, one for each.
    Chapters,
    /// One that counts the same thing.
    Ach(u32),
}

/// The parts of the list.
pub const GROUPS: [&str; 3] = ["História e tarefas", "Exploração e atividades", "Descobertas"];

/// The game's own list (Progress > Stats > 100% Completion): part, name, goal, its share of the 100 %, in dollars, where its count comes from, and
/// the qualifier of its row in the game's figure `totalprogressmade`. Goals and shares as listed by GTABase.
#[allow(clippy::type_complexity)]
const LIST: [(u8, &str, u32, u8, bool, From, u32); 35] = [
    (0, "Capítulos da história", 5, 50, false, From::Chapters, 0xae6e_9c22),
    (0, "Tarefas opcionais", 101, 6, false, From::Unknown, 0x9cf7_e52d),
    (0, "Operações de gangues desmanteladas", 39, 3, false, From::Unknown, 0x3361_65a1),
    (0, "Roubos a bancos", 22, 2, false, From::Unknown, 0xff8e_60ab),
    (0, "Roubos a agiotas", 7, 2, false, From::Unknown, 0x394a_10cc),
    (0, "Roubos de vitrine", 34, 2, false, From::Unknown, 0x03db_1ca3),
    (0, "Assaltos a lojas", 50, 2, false, From::Unknown, 0x9fd5_c77f),
    (0, "Narcóticos vendidos", 100_000, 2, true, From::Unknown, 0x986f_9d9b),
    (0, "Joias vendidas", 100_000, 2, true, From::Unknown, 0x830d_57d1),
    (0, "Notas marcadas lavadas", 250_000, 2, true, From::Ach(51), 0xf210_0f6e),
    (0, "Cofres assaltados", 8, 2, false, From::Ach(39), 0x7aee_1fa5),
    (0, "Veículos vendidos", 200_000, 2, true, From::Unknown, 0x45d2_d4c4),
    (1, "Conjuntos do Kenton", 5, 1, false, From::Unknown, 0x064b_814a),
    (1, "Coleções de cartas", 15, 1, false, From::Ach(29), 0x0905_5145),
    (1, "Locais do WAiNK", 100, 1, false, From::Ach(30), 0x3854_e2d1),
    (1, "Descobertas subaquáticas", 33, 1, false, From::Unknown, 0x3c1f_f692),
    (1, "Revistas, livros e quadrinhos", 30, 1, false, From::Unknown, 0xa224_761e),
    (1, "Pontos de meditação", 15, 1, false, From::Ach(27), 0xe07d_ddc2),
    (1, "Flamingos de cocaína", 100, 1, false, From::Unknown, 0x66d7_b9dd),
    (1, "Playlists únicas", 2, 1, false, From::Unknown, 0x69ed_6abb),
    (1, "Estilos descobertos", 70, 1, false, From::Unknown, 0x8b41_af94),
    (1, "Corridas vencidas", 30, 1, false, From::Ach(18), 0xd70b_b3fc),
    (1, "Ouros em desafios de corrida", 10, 1, false, From::Unknown, 0x785b_43aa),
    (1, "Ouros no estande de tiro", 42, 1, false, From::Ach(16), 0x3568_f5fe),
    (1, "Videogames jogados", 4, 1, false, From::Unknown, 0xe922_06e3),
    (1, "Adversários de sinuca vencidos", 5, 1, false, From::Unknown, 0xda95_6bab),
    (1, "Campos de minigolfe", 2, 1, false, From::Unknown, 0xef2d_00a2),
    (1, "Cestas de basquete", 90, 1, false, From::Unknown, 0x5768_2bab),
    (1, "Contrarrelógios de drone", 42, 1, false, From::Unknown, 0xed95_c41d),
    (1, "Manobras", 300, 1, false, From::Ach(14), 0x0a1a_8fe7),
    (1, "Desafios", 70, 1, false, From::Ach(31), 0xa1a4_b648),
    (1, "Alvos do Bret", 15, 1, false, From::Unknown, 0xa49f_352b),
    (2, "Veículos escaneados", 200, 1, false, From::Ach(34), 0x7fda_f325),
    (2, "Armas padrão encontradas", 50, 1, false, From::Unknown, 0x7f85_cc27),
    (2, "Animais estudados", 100, 1, false, From::Unknown, 0xe759_c3f0),
];

/// Chapter 1 to 5.
const CHAPTERS: [u32; 5] = [2, 3, 4, 5, 6];

/// The qualifiers of the list's rows.
pub const QUALIFIERS: [u32; 35] = {
    let mut all = [0; 35];
    let mut i = 0;
    while i < 35 {
        all[i] = LIST[i].6;
        i += 1;
    }
    all
};

/// A line of the list.
#[derive(Clone, Debug, PartialEq)]
pub struct Goal {
    pub group: u8,
    pub name: &'static str,
    /// Nothing tells it.
    pub have: Option<u32>,
    pub need: u32,
    /// There may be more.
    pub at_least: bool,
    pub money: bool,
    /// Its share of the 100 %.
    pub weight: u8,
}

/// `live`: the game's figures ([`super::stats`]), a row's qualifier and how much of it is done in percent; empty: they could not be read.
pub fn list(p: &Progress, live: &HashMap<u32, f32>) -> Vec<Goal> {
    let one = |&(group, name, need, weight, money, from, qualifier): &(u8, &'static str, u32, u8, bool, From, u32)| {
        let (have, at_least) = match (from, live.get(&qualifier)) {
            (From::Chapters, _) => (Some(CHAPTERS.iter().filter(|&&id| p.get(id).unlocked()).count() as u32), false),
            (_, Some(&share)) => (Some((f64::from(need) * f64::from(share) / 100.0).round() as u32), false),
            (From::Unknown, _) => (None, false),
            (From::Ach(id), _) => {
                let entry = p.get(id);
                let (have, goal, _) = count(id, entry.pct).unwrap_or((0, need, money));
                // (Past its own goal the achievement says nothing more.)
                (Some(have.min(need)), entry.unlocked() && goal < need)
            }
        };
        Goal { group, name, have, need, at_least, money, weight }
    };
    LIST.iter().map(one).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_header() {
        let mut h = vec![0u8; HEADER + 16];
        h[..4].copy_from_slice(b"ASAV");
        h[4] = 2;
        for (i, w) in "Save".encode_utf16().enumerate() {
            h[0x28 + i * 2..0x2a + i * 2].copy_from_slice(&w.to_le_bytes());
        }
        h[0x158..0x15c].copy_from_slice(&56.43f32.to_le_bytes());
        let c = checksum(&h);
        h[CHECKSUM..CHECKSUM + 4].copy_from_slice(&c.to_le_bytes());
        assert_eq!(read_header(&h), Some((56.43, "Save".to_string())));
        h[0x30] ^= 1;
        assert_eq!(read_header(&h), None);
        assert_eq!(read_header(b"ASAV"), None);
    }

    #[test]
    fn the_games_figures_win_over_the_achievements() {
        let mut p = Progress::new();
        for (id, percent) in [(14, 36), (51, 100), (2, 100), (3, 100)] {
            p.apply(id, percent, 1);
        }
        assert_eq!((count(14, 36), count(20, 50)), (Some((90, 250, false)), None));
        assert_eq!((number(18_000, true), number(100, false)), ("US$ 18.000".to_owned(), "100".to_owned()));
        let of = |all: &[Goal], name: &str| all.iter().find(|goal| goal.name == name).unwrap().clone();
        let all = list(&p, &HashMap::new());
        assert_eq!(all.iter().map(|goal| u32::from(goal.weight)).sum::<u32>(), 100);
        assert_eq!((of(&all, "Capítulos da história").have, of(&all, "Manobras").have, of(&all, "Roubos a bancos").have), (Some(2), Some(90), None));
        p.apply(14, 100, 1);
        let stunts = of(&list(&p, &HashMap::new()), "Manobras");
        assert_eq!((stunts.have, stunts.need, stunts.at_least), (Some(250), 300, true));
        let all = list(&p, &[(0x0a1a_8fe7, 2.0), (0x9cf7_e52d, 52.47)].into());
        assert_eq!((of(&all, "Manobras").have, of(&all, "Tarefas opcionais").have), (Some(6), Some(53)));
    }
}
