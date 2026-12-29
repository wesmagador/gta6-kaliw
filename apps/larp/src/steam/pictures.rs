// Kaliw, 2026-12-29: GPL-3.0-or-later.
//! The pictures of the game's page in the player's Steam library (`userdata\<account>\config\grid`), as a game from its
//! shop has them: the cover, the wide one, the one behind the page and the logo on it. They are the publisher's own,
//! from its page of artwork, fetched once and cut to Steam's sizes on the player's PC. None of them comes with Kaliw.
//!
//! A picture that is there already is the player's and stays, and one the player takes away later does not come back.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use windows::Win32::Foundation::GENERIC_READ;
use windows::Win32::Foundation::GENERIC_WRITE;
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_ContainerFormatPng, GUID_WICPixelFormat32bppBGRA, IWICBitmapSource, IWICImagingFactory,
    WICBitmapDitherTypeNone, WICBitmapEncoderNoCache, WICBitmapInterpolationModeHighQualityCubic, WICBitmapPaletteTypeCustom,
    WICDecodeMetadataCacheOnDemand, WICRect,
};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize};
use windows::core::{HSTRING, Result};

enum From {
    /// A part of the publisher's archive of all its artwork: where the file's entry begins, the length of its name, and its
    /// size there and unpacked.
    Archive { at: u64, name: u64, packed: u64, bytes: usize },
    Page(&'static str),
}

const ARCHIVE: &str = "https://media-rockstargames-com.akamaized.net/VI/downloads/artwork_wallpapers/GTAVI_Artwork_Wallpapers.zip";

struct Picture {
    /// What follows the game's number in the file's name.
    name: &'static str,
    from: From,
    /// The size of the picture at `from`: with another one it is not the picture this was made for.
    whole: (u32, u32),
    /// What is taken of it (left, top, width, height), and the size it gets.
    part: (i32, i32, i32, i32),
    size: (u32, u32),
}

const PICTURES: [Picture; 4] = [
    // Leonida_Map_and_Cover_Art_Poster/Cover_Art_Poster.jpg
    Picture {
        name: "p",
        from: From::Archive { at: 142_141_081, name: 53, packed: 2_605_799, bytes: 2_703_223 },
        whole: (2805, 3840),
        part: (180, 0, 2560, 3840),
        size: (600, 900),
    },
    // Jason_and_Lucia_Robbery_With_Logo/Jason_and_Lucia_Robbery_With_Logo_landscape.jpg
    Picture {
        name: "",
        from: From::Archive { at: 118_452_363, name: 81, packed: 1_042_727, bytes: 1_087_505 },
        whole: (3840, 2160),
        part: (0, 40, 3840, 1795),
        size: (920, 430),
    },
    // Jason_and_Lucia_Beach/Jason_and_Lucia_Beach_ultrawide.jpg
    Picture {
        name: "_hero",
        from: From::Archive { at: 93_815_366, name: 57, packed: 1_529_064, bytes: 1_597_946 },
        whole: (5120, 2160),
        part: (0, 0, 5120, 1653),
        size: (3840, 1240),
    },
    // (Not in the archive. Without it Steam writes the name in letters of its own.)
    Picture {
        name: "_logo",
        from: From::Page("https://www.rockstargames.com/VI/_next/static/media/vi.0hxa9~pf214xe.png"),
        whole: (807, 540),
        part: (5, 0, 698, 540),
        size: (698, 540),
    },
];

/// Where the logo stands on the page.
const LOGO_AT: &str = r#"{"nVersion":1,"logoPosition":{"pinnedPosition":"BottomLeft","nWidthPct":30,"nHeightPct":60}}"#;

fn grid(list: &Path) -> PathBuf {
    list.with_file_name("grid")
}

fn there(folder: &Path, id: u32, name: &str) -> bool {
    ["png", "jpg", "jpeg", "webp"].iter().any(|kind| folder.join(format!("{id}{name}.{kind}")).exists())
}

/// Puts the pictures of the game with the number `id` beside the list. Takes as long as the network does.
pub fn fill(list: &Path, id: u32) {
    let folder = grid(list);
    // (Steam takes no notice of a file of this kind.)
    let done = folder.join(format!("{id}.gta6"));
    if done.exists() {
        return;
    }
    if let Err(error) = std::fs::create_dir_all(&folder) {
        tracing::warn!(%error, "Steam: no folder for the pictures");
        return;
    }
    let mut all = true;
    for picture in &PICTURES {
        if there(&folder, id, picture.name) {
            continue;
        }
        match make(picture, &folder, id) {
            Ok(()) => tracing::info!("Steam: {id}{}.png is there", picture.name),
            Err(error) => {
                all = false;
                tracing::warn!(%error, "Steam: no picture {id}{}.png; the next start tries again", picture.name);
            }
        }
    }
    let place = folder.join(format!("{id}.json"));
    if !place.exists() && there(&folder, id, "_logo") {
        all &= std::fs::write(&place, LOGO_AT).is_ok();
    }
    if all {
        let _ = std::fs::write(&done, "");
    }
}

fn make(picture: &Picture, folder: &Path, id: u32) -> Result<()> {
    let part = |what: &str| folder.join(format!("{id}{}.{what}.gta6-part", picture.name));
    let (whole, cut) = (part("whole"), part("cut"));
    // SAFETY: this thread is ours; each beginning that worked has its end.
    let made = unsafe {
        let begun = CoInitializeEx(None, COINIT_MULTITHREADED);
        let made = fetch(&picture.from, &whole).map_err(Into::into).and_then(|()| resize(picture, &whole, &cut));
        if begun.is_ok() {
            CoUninitialize();
        }
        made
    };
    let made = made.and_then(|()| Ok(std::fs::rename(&cut, folder.join(format!("{id}{}.png", picture.name)))?));
    for rest in [whole, cut] {
        let _ = std::fs::remove_file(rest);
    }
    made
}

/// By Windows' own curl.
fn curl(address: &str, range: Option<String>, to: &Path) -> std::io::Result<()> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let system = std::env::var_os("SystemRoot").map_or_else(|| PathBuf::from(r"C:\Windows"), PathBuf::from);
    let mut curl = Command::new(system.join("System32").join("curl.exe"));
    // (Without the size, a server that does not know ranges would send the whole archive.)
    curl.args(["-q", "--proto", "=https", "-fsS", "--connect-timeout", "10", "--max-time", "120", "--max-filesize", "8000000"]);
    if let Some(range) = range {
        curl.args(["-r", &range]);
    }
    curl.arg("-o").arg(to).arg(address).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped());
    let out = curl.creation_flags(CREATE_NO_WINDOW).output()?;
    if out.status.success() { Ok(()) } else { Err(std::io::Error::other(String::from_utf8_lossy(&out.stderr).trim().to_owned())) }
}

fn fetch(from: &From, to: &Path) -> std::io::Result<()> {
    match *from {
        From::Page(address) => curl(address, None, to),
        From::Archive { at, name, packed, bytes } => {
            // (What more an entry's head may hold is not known: a little too much is asked for.)
            curl(ARCHIVE, Some(format!("{at}-{}", at + HEAD as u64 + name + 256 + packed)), to)?;
            let file = unpack(&std::fs::read(to)?, packed as usize, bytes).ok_or_else(|| std::io::Error::other("the archive is another one now"))?;
            std::fs::write(to, file)
        }
    }
}

const HEAD: usize = 30;

/// The file of a ZIP archive whose entry `entry` begins with.
fn unpack(entry: &[u8], packed: usize, bytes: usize) -> Option<Vec<u8>> {
    let word = |at: usize| Some(usize::from(u16::from_le_bytes(entry.get(at..at + 2)?.try_into().ok()?)));
    if !entry.starts_with(b"PK\x03\x04") || word(8)? != 8 {
        return None;
    }
    let begins = HEAD + word(26)? + word(28)?;
    let file = miniz_oxide::inflate::decompress_to_vec_with_limit(entry.get(begins..begins + packed)?, bytes).ok()?;
    (file.len() == bytes).then_some(file)
}

/// # Safety
/// COM is begun on this thread.
unsafe fn resize(picture: &Picture, from: &Path, to: &Path) -> Result<()> {
    // SAFETY: by the contract; Windows' own decoders and scaler, with places of ours for what they give.
    unsafe {
        let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let decoder = wic.CreateDecoderFromFilename(&HSTRING::from(from), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand)?;
        let frame = decoder.GetFrame(0)?;
        let mut is = (0, 0);
        frame.GetSize(&mut is.0, &mut is.1)?;
        if is != picture.whole {
            return Err(std::io::Error::other(format!("it is another picture now, of {} by {}", is.0, is.1)).into());
        }
        let plain = wic.CreateFormatConverter()?;
        plain.Initialize(&frame, &GUID_WICPixelFormat32bppBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)?;
        let (x, y, width, height) = picture.part;
        let clipped = wic.CreateBitmapClipper()?;
        clipped.Initialize(&plain, &WICRect { X: x, Y: y, Width: width, Height: height })?;
        let scaled = wic.CreateBitmapScaler()?;
        scaled.Initialize(&clipped, picture.size.0, picture.size.1, WICBitmapInterpolationModeHighQualityCubic)?;
        let stream = wic.CreateStream()?;
        stream.InitializeFromFilename(&HSTRING::from(to), GENERIC_WRITE.0)?;
        let encoder = wic.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())?;
        encoder.Initialize(&stream, WICBitmapEncoderNoCache)?;
        let (mut out, mut options) = (None, None);
        encoder.CreateNewFrame(&mut out, &mut options)?;
        let out = out.ok_or_else(windows::core::Error::empty)?;
        out.Initialize(options.as_ref())?;
        out.SetSize(picture.size.0, picture.size.1)?;
        let mut format = GUID_WICPixelFormat32bppBGRA;
        out.SetPixelFormat(&mut format)?;
        let source: IWICBitmapSource = windows::core::Interface::cast(&scaled)?;
        out.WriteSource(&source, std::ptr::null())?;
        out.Commit()?;
        encoder.Commit()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_picture_keeps_its_shape() {
        for p in &PICTURES {
            let (x, y, w, h) = p.part;
            assert!(x >= 0 && y >= 0 && (x + w) as u32 <= p.whole.0 && (y + h) as u32 <= p.whole.1, "{}", p.name);
            let (from, to) = (f64::from(w) / f64::from(h), f64::from(p.size.0) / f64::from(p.size.1));
            assert!((from / to - 1.0).abs() < 0.01, "{}: {from} {to}", p.name);
        }
    }

    #[test]
    fn a_picture_is_cut_and_the_players_own_stays() {
        let folder = std::env::temp_dir().join(format!("gta6-pictures-{}", std::process::id()));
        std::fs::create_dir_all(folder.join("grid")).unwrap();
        let list = folder.join("shortcuts.vdf");
        let icon = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/icon-512.png");
        let picture = Picture { name: "p", from: From::Page(""), whole: (512, 512), part: (100, 0, 300, 450), size: (600, 900) };
        // SAFETY: a thread of the test's own.
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            resize(&picture, &icon, &folder.join("cut.png")).unwrap();
            let again = Picture { whole: (600, 900), part: (0, 0, 600, 900), ..picture };
            resize(&again, &folder.join("cut.png"), &folder.join("again.png")).unwrap();
            let other = Picture { whole: (10, 10), ..again };
            assert!(resize(&other, &icon, &folder.join("other.png")).is_err());
        }
        // With all of them there, nothing is fetched, and nothing changed.
        for name in ["p.jpg", ".png", "_hero.webp", "_logo.png", ".json"] {
            std::fs::write(folder.join(format!("grid/7{name}")), "mine").unwrap();
        }
        fill(&list, 7);
        assert_eq!(std::fs::read_dir(folder.join("grid")).unwrap().count(), 6);
        assert_eq!(std::fs::read(folder.join("grid/7.json")).unwrap(), b"mine");
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_file_comes_out_of_its_entry() {
        let packed = miniz_oxide::deflate::compress_to_vec(b"a picture, a picture", 6);
        let entry = |kind: u8| {
            let mut entry = vec![0; HEAD];
            entry[..4].copy_from_slice(b"PK\x03\x04");
            (entry[8], entry[26], entry[28]) = (kind, 3, 2);
            [&entry[..], b"a/b", b"xx", &packed, b"PK\x03\x04 the next"].concat()
        };
        assert_eq!(unpack(&entry(8), packed.len(), 20).as_deref(), Some(&b"a picture, a picture"[..]));
        assert!(unpack(&entry(0), packed.len(), 20).is_none() && unpack(&entry(8), packed.len(), 21).is_none());
        assert!(unpack(&entry(8)[4..], packed.len(), 20).is_none() && unpack(&entry(8), 1000, 20).is_none());
    }

    /// Asks the publisher's site: `cargo test -p larp --bin GTA6 -- --ignored pictures`.
    #[test]
    #[ignore = "needs the network"]
    fn the_pictures_are_still_where_they_were() {
        let folder = std::env::temp_dir().join(format!("gta6-pictures-net-{}", std::process::id()));
        fill(&folder.join("shortcuts.vdf"), 7);
        let done = folder.join("grid/7.gta6").exists();
        std::fs::remove_dir_all(folder).unwrap();
        assert!(done);
    }
}
