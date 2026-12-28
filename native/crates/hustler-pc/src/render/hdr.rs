// Kaliw, 2026-12-28. Ported from Kaliw's `larp-gpu/src/hdr.rs`, which is ported from Darner / bandaid (`hdr.rs`), GPL-3.0-or-later.
//! A picture for a screen in HDR (HDR10: PQ, BT.2020), with `hdr = on` or `LARP_HDR=1`.
//!
//! The engine asks once whether the screen can show one ([`screen`]). If it can, it makes its picture for that; the interface stays an ordinary
//! one, and the present brings it there ([`super::screen`]), its white as bright as the player wants it ([`white`]).
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::*};

use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::core::Interface;

/// The player wants it.
static WANTED: AtomicBool = AtomicBool::new(false);
/// The window shows one now.
static SHOWN: AtomicBool = AtomicBool::new(false);
/// How bright white is, in nits (the bits of a float); 0: nobody said.
static WHITE: AtomicU32 = AtomicU32::new(0);

/// As bright as white is if nobody says anything.
const USUAL: f32 = 150.0;

/// The player's choice. (It counts when the engine asks, which it does once.)
pub(crate) fn choose(value: Option<f64>) {
    WANTED.store(value == Some(1.0), Relaxed);
}

/// ... for how bright the interface's white is, in nits.
pub(crate) fn choose_white(value: Option<f64>) {
    WHITE.store(value.map(|v| v as f32).and_then(held).map_or(0, f32::to_bits), Relaxed);
}

fn held(nits: f32) -> Option<f32> {
    nits.is_finite().then(|| nits.clamp(80.0, 500.0))
}

pub(crate) fn white() -> f32 {
    match WHITE.load(Relaxed) {
        0 => USUAL,
        bits => f32::from_bits(bits),
    }
}

/// The window shows a picture for a screen in HDR.
pub(crate) fn shown() -> bool {
    SHOWN.load(Relaxed)
}

/// What the screen can do, in nits: its darkest, its brightest, its brightest all over. Nothing: the picture is an ordinary one, for the player does
/// not want another, or Windows has HDR switched off.
pub(crate) fn screen() -> Option<[f32; 3]> {
    static ASKED: OnceLock<Option<[f32; 3]>> = OnceLock::new();
    *ASKED.get_or_init(|| {
        if !WANTED.load(Relaxed) {
            return None;
        }
        let Some(screen) = outputs().into_iter().find(|o| o.ColorSpace == DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020) else {
            tracing::warn!("HDR: Windows has it switched off for every screen; the picture is an ordinary one");
            return None;
        };
        let most = std::env::var("LARP_HDR_MAX_NITS").ok().and_then(|text| text.trim().parse::<f32>().ok()).filter(|n| n.is_finite());
        let can = able([screen.MinLuminance, screen.MaxLuminance, screen.MaxFullFrameLuminance], most);
        tracing::info!("HDR: the screen says {} to {} nits, {} all over; the game is told {can:?}", screen.MinLuminance, screen.MaxLuminance, screen.MaxFullFrameLuminance);
        Some(can)
    })
}

/// What the game is told of a screen that says so much of itself. `most`: what the player says its brightest is.
fn able([darkest, brightest, all_over]: [f32; 3], most: Option<f32>) -> [f32; 3] {
    let or = |nits: f32, least: f32, else_: f32| if nits.is_finite() && nits > least { nits } else { else_ };
    let brightest = or(brightest, 100.0, 1000.0);
    let all_over = or(all_over, 100.0, brightest);
    let brightest = most.map_or(brightest, |most| most.clamp(200.0, 10_000.0));
    [or(darkest, 0.0, 0.001), brightest, all_over.min(brightest)]
}

/// Every screen of every card.
fn outputs() -> Vec<DXGI_OUTPUT_DESC1> {
    let mut all = Vec::new();
    // SAFETY: plain questions to interfaces of ours.
    unsafe {
        let Ok(factory) = CreateDXGIFactory1::<IDXGIFactory1>() else { return all };
        for adapter in (0..).map_while(|n| factory.EnumAdapters1(n).ok()) {
            let screens = (0..).map_while(|n| adapter.EnumOutputs(n).ok());
            all.extend(screens.filter_map(|screen| screen.cast::<IDXGIOutput6>().ok()?.GetDesc1().ok()));
        }
    }
    all
}

/// The window's buffers have this format from now on: they are told what the colours in them mean. Whether that is a picture for a screen in HDR.
pub(super) fn tell(swap: &IDXGISwapChain3, format: DXGI_FORMAT) -> bool {
    let can = screen().filter(|_| format == DXGI_FORMAT_R10G10B10A2_UNORM);
    // (Nobody ever wanted it: they are what they are.)
    if screen().is_none() {
        return false;
    }
    // SAFETY: the window's live buffers.
    let told = unsafe {
        swap.SetColorSpace1(if can.is_some() { DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020 } else { DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709 })
    };
    if let Err(why) = &told {
        tracing::warn!("HDR: the window does not take its colours: {why}");
    }
    let shown = can.is_some() && told.is_ok();
    SHOWN.store(shown, Relaxed);
    if let Some(can) = can.filter(|_| shown) {
        let about = metadata(can);
        // SAFETY: as above; the bytes of a structure of plain numbers without gaps, for the call.
        let done = unsafe {
            let bytes = std::slice::from_raw_parts((&raw const about).cast::<u8>(), size_of_val(&about));
            swap.cast::<IDXGISwapChain4>().and_then(|swap| swap.SetHDRMetaData(DXGI_HDR_METADATA_TYPE_HDR10, Some(bytes)))
        };
        if let Err(why) = done {
            tracing::info!("HDR: the screen is not told what the picture has in it: {why}");
        }
        tracing::info!("HDR: the window shows it, with the interface's white at {} nits", white());
    }
    shown
}

fn metadata([darkest, brightest, all_over]: [f32; 3]) -> DXGI_HDR_METADATA_HDR10 {
    let xy = |x: f64, y: f64| [(x * 50000.0).round() as u16, (y * 50000.0).round() as u16];
    let nits = |n: f32| n.clamp(0.0, 10_000.0).round();
    DXGI_HDR_METADATA_HDR10 {
        RedPrimary: xy(0.708, 0.292),
        GreenPrimary: xy(0.170, 0.797),
        BluePrimary: xy(0.131, 0.046),
        WhitePoint: xy(0.3127, 0.3290),
        MaxMasteringLuminance: nits(brightest) as u32,
        MinMasteringLuminance: (darkest.clamp(0.0, 1.0) * 10_000.0).round() as u32,
        MaxContentLightLevel: nits(brightest) as u16,
        MaxFrameAverageLightLevel: nits(all_over) as u16,
    }
}

/// For the log: nothing if nobody wants it.
pub(crate) fn line() -> Option<String> {
    let can = WANTED.load(Relaxed).then(screen)?;
    Some(match can {
        Some(can) => format!("HDR: {}, for a screen of {can:?} nits, white at {}", if shown() { "shown" } else { "not shown" }, white()),
        None => "HDR: wanted, and Windows has it switched off".into(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_screen_that_says_nothing_of_itself_gets_the_usual() {
        assert_eq!(able([0.05, 800.0, 400.0], None), [0.05, 800.0, 400.0]);
        assert_eq!(able([0.0, 0.0, 0.0], None), [0.001, 1000.0, 1000.0]);
        assert_eq!(able([f32::NAN, f32::INFINITY, 250.0], None), [0.001, 1000.0, 250.0]);
        assert_eq!(able([0.01, 1500.0, 800.0], Some(600.0)), [0.01, 600.0, 600.0]);
        assert_eq!(able([0.01, 400.0, 300.0], Some(1.0)), [0.01, 200.0, 200.0]);
    }

    #[test]
    fn white_is_held_within_what_a_screen_shows() {
        for (said, is) in [(Some(203.0), 203.0), (Some(1e9), 500.0), (Some(1.0), 80.0), (Some(f64::NAN), USUAL), (None, USUAL)] {
            choose_white(said);
            assert_eq!(white(), is, "{said:?}");
        }
    }

    #[test]
    fn what_the_screen_is_told_counts_in_its_steps() {
        let about = metadata([0.001, 1000.0, 400.0]);
        assert_eq!((about.MinMasteringLuminance, about.MaxMasteringLuminance), (10, 1000));
        assert_eq!((about.MaxContentLightLevel, about.MaxFrameAverageLightLevel), (1000, 400));
        assert_eq!(about.WhitePoint, [15635, 16450]);
    }
}
