// Kaliw, 2026-12-29: GPL-3.0-or-later.
//! Steam's list of games from outside its shop (`userdata\<account>\config\shortcuts.vdf`): finds ours in it and adds
//! it. The rest of the file is never written anew, only our entry is put in.
//!
//! A map is a run of values and an 8; a value is its kind (0 a map, 1 a text, 2 four bytes, 7 eight), its name and what
//! it holds, texts with a zero at the end. The file is a map with one in it, `shortcuts`, which has a map for each game.

const NAME: &str = "Grand Theft Auto VI";
const EMPTY: &[u8] = b"\0shortcuts\0\x08\x08";

#[derive(Debug, PartialEq)]
pub struct Unknown;

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

enum Value<'a> {
    Map,
    Text(&'a [u8]),
    Number(u32),
    Other,
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], Unknown> {
        let part = self.bytes.get(self.at..self.at + n).ok_or(Unknown)?;
        self.at += n;
        Ok(part)
    }

    fn text(&mut self) -> Result<&'a [u8], Unknown> {
        let rest = self.bytes.get(self.at..).ok_or(Unknown)?;
        let end = rest.iter().position(|b| *b == 0).ok_or(Unknown)?;
        self.at += end + 1;
        Ok(&rest[..end])
    }

    /// The next value of a map, or its end. What is in a map comes next.
    fn next(&mut self) -> Result<Option<(&'a [u8], Value<'a>)>, Unknown> {
        let kind = self.take(1)?[0];
        if kind == 8 {
            return Ok(None);
        }
        let name = self.text()?;
        let value = match kind {
            0 => Value::Map,
            1 => Value::Text(self.text()?),
            2 => Value::Number(u32::from_le_bytes(self.take(4)?.try_into().map_err(|_| Unknown)?)),
            7 => {
                self.take(8)?;
                Value::Other
            }
            _ => return Err(Unknown),
        };
        Ok(Some((name, value)))
    }

    fn skip_map(&mut self) -> Result<(), Unknown> {
        let mut deep = 1;
        while deep > 0 {
            match self.next()? {
                None => deep -= 1,
                Some((_, Value::Map)) => deep += 1,
                Some(_) => {}
            }
        }
        Ok(())
    }
}

struct List {
    /// Ours, by the number Steam knows it by.
    ours: Option<u32>,
    /// Where the list ends, and the number of the next game in it.
    end: usize,
    next: u32,
}

fn read(bytes: &[u8], program: &str, argument: &str) -> Result<List, Unknown> {
    let mut from = Reader { bytes, at: 0 };
    match from.next()? {
        Some((name, Value::Map)) if name.eq_ignore_ascii_case(b"shortcuts") => {}
        _ => return Err(Unknown),
    }
    let mut list = List { ours: None, end: 0, next: 0 };
    loop {
        let before = from.at;
        let Some((name, value)) = from.next()? else {
            list.end = before;
            break;
        };
        let Value::Map = value else { return Err(Unknown) };
        let number: u32 = std::str::from_utf8(name).ok().and_then(|n| n.parse().ok()).ok_or(Unknown)?;
        list.next = list.next.max(number.checked_add(1).ok_or(Unknown)?);
        let (mut id, mut starts, mut with) = (None, false, false);
        while let Some((name, value)) = from.next()? {
            match value {
                Value::Map => from.skip_map()?,
                Value::Number(n) if name.eq_ignore_ascii_case(b"appid") => id = Some(n),
                Value::Text(t) if name.eq_ignore_ascii_case(b"exe") => {
                    starts = String::from_utf8_lossy(t).trim_matches('"').eq_ignore_ascii_case(program);
                }
                Value::Text(t) if name.eq_ignore_ascii_case(b"launchoptions") => with = t == argument.as_bytes(),
                _ => {}
            }
        }
        if starts && with {
            list.ours = id.filter(|id| *id != 0).or(list.ours);
        }
    }
    // The end of the file's own map, and nothing after it.
    if from.next()?.is_some() || from.at != bytes.len() { Err(Unknown) } else { Ok(list) }
}

/// The number of `program` with `argument` in the list `bytes` (empty: there is none yet).
pub fn find(bytes: &[u8], program: &str, argument: &str) -> Result<Option<u32>, Unknown> {
    if bytes.is_empty() { Ok(None) } else { read(bytes, program, argument).map(|list| list.ours) }
}

fn crc(bytes: &[u8]) -> u32 {
    !bytes.iter().fold(!0u32, |crc, b| (0..8).fold(crc ^ u32::from(*b), |c, _| (c >> 1) ^ (0xEDB8_8320 & (c & 1).wrapping_neg())))
}

/// The list with `program` in it, started in `folder` with `argument`. Without Steam's overlay: this program does not draw.
pub fn with(bytes: &[u8], program: &str, folder: &str, argument: &str) -> Result<Vec<u8>, Unknown> {
    let bytes = if bytes.is_empty() { EMPTY } else { bytes };
    let list = read(bytes, program, argument)?;
    if [program, folder, argument].iter().any(|text| text.contains(['\0', '"'])) {
        return Err(Unknown);
    }
    let exe = format!("\"{program}\"");
    let id = crc(format!("{exe}{NAME}").as_bytes()) | 0x8000_0000;
    let mut entry = Vec::new();
    let mut head = |kind: u8, name: &str, value: &[u8]| {
        entry.push(kind);
        entry.extend(name.as_bytes());
        entry.push(0);
        entry.extend(value);
    };
    head(0, &list.next.to_string(), &[]);
    head(2, "appid", &id.to_le_bytes());
    for (name, value) in [
        ("AppName", NAME), ("Exe", exe.as_str()), ("StartDir", &format!("\"{folder}\"")), ("icon", program),
        ("ShortcutPath", ""), ("LaunchOptions", argument),
    ] {
        head(1, name, &[value.as_bytes(), &[0]].concat());
    }
    for (name, value) in [
        ("IsHidden", 0u32), ("AllowDesktopConfig", 1), ("AllowOverlay", 0), ("OpenVR", 0), ("Devkit", 0),
    ] {
        head(2, name, &value.to_le_bytes());
    }
    head(1, "DevkitGameID", &[0]);
    head(2, "DevkitOverrideAppID", &[0; 4]);
    head(2, "LastPlayTime", &[0; 4]);
    head(1, "FlatpakAppID", &[0]);
    head(0, "tags", &[8, 8]);
    Ok([&bytes[..list.end], &entry, &bytes[list.end..]].concat())
}

/// How Steam is asked to start the game with this number.
pub fn address(id: u32) -> String {
    format!("steam://rungameid/{}", u64::from(id) << 32 | 0x0200_0000)
}

#[cfg(test)]
mod tests {
    use super::*;

    const GAME: &str = r"D:\Games\VI\x64\GTA6.exe";

    #[test]
    fn ours_is_added_once_and_the_rest_stays() {
        assert_eq!(crc(b"123456789"), 0xCBF4_3926);
        assert_eq!(find(&[], GAME, "steam"), Ok(None));
        let other = with(&[], r"C:\other.exe", r"C:\", "").unwrap();
        assert_eq!(find(&other, GAME, "steam"), Ok(None));
        let both = with(&other, GAME, r"D:\Games\VI\x64", "steam").unwrap();
        let id = find(&both, &GAME.to_lowercase(), "steam").unwrap().unwrap();
        assert!(id & 0x8000_0000 != 0);
        assert_eq!(find(&both, r"C:\other.exe", "").unwrap(), find(&other, r"C:\other.exe", "").unwrap());
        // The same program, started by the player's own entry, is not ours.
        assert_eq!(find(&both, GAME, ""), Ok(None));
        let end = other.len() - 2;
        assert!(both.starts_with(&other[..end]) && both.ends_with(&[8, 8]) && both[end..].starts_with(b"\x001\0\x02appid\0"));
    }

    #[test]
    fn a_file_that_is_not_understood_is_left_alone() {
        let good = with(&[], GAME, "x", "steam").unwrap();
        for n in 1..good.len() {
            assert_eq!(find(&good[..n], GAME, "steam"), Err(Unknown), "{n}");
        }
        for bad in [&b"text"[..], b"\0others\0\x08\x08", b"\0shortcuts\0\x05x\0\x08\x08", &[&good[..], b"x"].concat()] {
            assert!(find(bad, GAME, "steam").is_err() && with(bad, GAME, "x", "steam").is_err());
        }
    }

    #[test]
    fn the_address_is_the_number_steam_goes_by() {
        assert_eq!(address(0x8000_0001), "steam://rungameid/9223372041183297536");
    }
}
