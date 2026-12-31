//! Forms of pipelines the engine creates only during play, foretold from the ones it creates while it starts (`docs/PC_RENDER.md`, "Pipelines before
//! play").
//!
//! No list has these before somebody has met them, and most held a draw up for 0.05 to 0.7 s when they came: in a session of 16 minutes all 24 the engine
//! made anew were of two kinds, and up to six came in one frame. Their programs were in the lists all the time, and so was every part of their state,
//! in another pipeline of the same programs. So what is missing can be written down without the engine.
use std::sync::LazyLock;

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;

use super::compiled::{Name, name};
use super::desc::{Graphics, Pipeline};

/// `0`: only what a list has is compiled before play.
const ASKED: &str = "LARP_PC_PIPELINES_KIN";
/// Another word whenever [`of`] foretells something else: a start that said "nothing is missing" looks again then.
const RULES: &[u8] = b"kin 1";

pub(super) fn on() -> bool {
    static ON: LazyLock<bool> = LazyLock::new(|| !std::env::var(ASKED).is_ok_and(|v| v.trim() == "0"));
    *ON
}

/// What a start that found nothing missing depends on besides its files.
pub(super) fn word(before: Name) -> Name {
    if on() { name(before, RULES) } else { before }
}

/// The form of `p` the engine may make during play, if `p` is of a kind that has one.
pub(super) fn of(p: &Pipeline) -> Option<Pipeline> {
    let g = p.graphics.as_ref().filter(|_| p.mesh.is_some() && p.pixel.is_some())?;
    let graphics = small(g).or_else(|| two_outputs(g))?;
    Some(Pipeline { graphics: Some(graphics), ..p.clone() })
}

fn formats(g: &Graphics) -> Vec<i32> {
    g.targets.RTFormats.iter().take(g.targets.NumRenderTargets as usize).map(|f| f.0).collect()
}

/// A material of the world's own pass, drawn into its first target alone with a depth of 16 bits.
fn small(g: &Graphics) -> Option<Graphics> {
    let stencil = g.depth.StencilEnable.as_bool();
    // (Of the forms that write the stencil only the plain one: the engine has the others beside it, and they would come out alike or are never met.)
    let whole = stencil && (g.depth.StencilReadMask, g.depth.StencilWriteMask) == (0xff, 0xff);
    let kind = match formats(g)[..] {
        [29, 28, 28, 28, 34, 28] => whole,
        [29, 28, 28, 28, 28, 28] => !stencil,
        _ => false,
    };
    (kind && g.depth_format == DXGI_FORMAT_D32_FLOAT_S8X24_UINT).then(|| {
        let mut targets = D3D12_RT_FORMAT_ARRAY { NumRenderTargets: 1, ..Default::default() };
        targets.RTFormats[0] = g.targets.RTFormats[0];
        Graphics { targets, depth_format: DXGI_FORMAT_D16_UNORM, ..g.clone() }
    })
}

/// What is mixed into the picture by its alpha, mixed by the pixel program's second output instead.
fn two_outputs(g: &Graphics) -> Option<Graphics> {
    let t = &g.blend.RenderTarget[0];
    let factors = [t.SrcBlend, t.DestBlend, t.SrcBlendAlpha, t.DestBlendAlpha];
    let by_alpha = t.BlendEnable.as_bool() && factors == [D3D12_BLEND_SRC_ALPHA, D3D12_BLEND_INV_SRC_ALPHA, D3D12_BLEND_SRC_ALPHA, D3D12_BLEND_INV_SRC_ALPHA];
    (by_alpha && formats(g) == [DXGI_FORMAT_R16G16B16A16_FLOAT.0] && g.depth_format == DXGI_FORMAT_D32_FLOAT_S8X24_UINT).then(|| {
        let mut out = g.clone();
        out.blend.IndependentBlendEnable = true.into();
        let first = &mut out.blend.RenderTarget[0];
        (first.SrcBlend, first.DestBlend) = (D3D12_BLEND_ONE, D3D12_BLEND_SRC1_COLOR);
        (first.SrcBlendAlpha, first.DestBlendAlpha) = (D3D12_BLEND_ONE, D3D12_BLEND_SRC1_ALPHA);
        out.blend.RenderTarget[1..].iter_mut().for_each(|t| t.RenderTargetWriteMask = 0);
        out
    })
}

#[cfg(test)]
mod tests {
    use super::super::ahead::name_of;
    use super::super::created::{self, plain};
    use super::*;
    use std::collections::{HashMap, HashSet};
    use std::path::PathBuf;

    fn drawing(formats: &[i32], depth: DXGI_FORMAT, change: impl Fn(&mut Graphics)) -> Pipeline {
        let mut g = plain();
        g.targets.NumRenderTargets = formats.len() as u32;
        formats.iter().enumerate().for_each(|(i, f)| g.targets.RTFormats[i] = DXGI_FORMAT(*f));
        g.depth_format = depth;
        change(&mut g);
        Pipeline { compute: None, mesh: Some(1), vertex: None, pixel: Some(2), graphics: Some(g) }
    }
    const WORLD: [i32; 6] = [29, 28, 28, 28, 34, 28];
    const DEPTH: DXGI_FORMAT = DXGI_FORMAT_D32_FLOAT_S8X24_UINT;

    #[test]
    fn a_material_of_the_world_has_a_form_with_one_target() {
        let stencil = |g: &mut Graphics| g.depth.StencilEnable = true.into();
        let world = drawing(&WORLD, DEPTH, stencil);
        let small = of(&world).expect("a form");
        // It is, to the last field, the description of one that has only this target and depth.
        assert_eq!(name_of(&small, false), name_of(&drawing(&[29], DXGI_FORMAT_D16_UNORM, stencil), false));
        // That has none itself; nor has another pass, a stencil written in part, or what has no pixel program or no mesh program.
        assert!(of(&small).is_none());
        assert!(of(&drawing(&[28, 49], DEPTH, stencil)).is_none() && of(&drawing(&WORLD, DXGI_FORMAT_D16_UNORM, stencil)).is_none());
        assert!(of(&drawing(&WORLD, DEPTH, |g| (g.depth.StencilEnable, g.depth.StencilWriteMask) = (true.into(), 0xb))).is_none());
        assert!(of(&Pipeline { pixel: None, ..world.clone() }).is_none() && of(&Pipeline { mesh: None, vertex: Some(1), ..world }).is_none());
        // What is laid over the world's surfaces has no stencil, and a target of another format.
        let over = [29, 28, 28, 28, 28, 28];
        assert!(of(&drawing(&over, DEPTH, |_| {})).is_some() && of(&drawing(&over, DEPTH, stencil)).is_none());
    }

    #[test]
    fn what_is_mixed_by_alpha_has_a_form_with_two_outputs() {
        let mixed = |g: &mut Graphics| {
            let t = &mut g.blend.RenderTarget[0];
            t.BlendEnable = true.into();
            (t.SrcBlend, t.DestBlend, t.SrcBlendAlpha, t.DestBlendAlpha) = (D3D12_BLEND_SRC_ALPHA, D3D12_BLEND_INV_SRC_ALPHA, D3D12_BLEND_SRC_ALPHA, D3D12_BLEND_INV_SRC_ALPHA);
        };
        let two = of(&drawing(&[10], DEPTH, mixed)).expect("a form");
        let b = &two.graphics.as_ref().unwrap().blend;
        assert!(b.IndependentBlendEnable.as_bool() && b.RenderTarget[0].DestBlend == D3D12_BLEND_SRC1_COLOR && b.RenderTarget[0].RenderTargetWriteMask == 15);
        assert!(b.RenderTarget[1..].iter().all(|t| t.RenderTargetWriteMask == 0));
        assert!(of(&two).is_none() && of(&drawing(&[10], DEPTH, |_| {})).is_none() && of(&drawing(&[26], DEPTH, mixed)).is_none());
    }

    /// How much of what this PC met during play is foretold from what stands before it in its list: `HUSTLER_TEST_CREATED=<created.bin>`,
    /// `HUSTLER_TEST_LAST=<n>`: so many at the end were met during play.
    #[test]
    #[ignore = "needs a player's list"]
    fn what_was_met_during_play_is_foretold() {
        let all = created::pipelines(&PathBuf::from(std::env::var("HUSTLER_TEST_CREATED").unwrap())).unwrap();
        let last = std::env::var("HUSTLER_TEST_LAST").unwrap().parse::<usize>().unwrap();
        let (before, met) = all.split_at(all.len() - last);
        let there: HashSet<Name> = before.iter().map(|p| name_of(p, false)).collect();
        let told: HashMap<Name, ()> = before.iter().filter_map(of).map(|p| (name_of(&p, false), ())).filter(|(n, ())| !there.contains(n)).collect();
        let hit = met.iter().filter(|p| told.contains_key(&name_of(p, false))).count();
        println!("{} in the list before, {} more foretold; of {last} met during play {hit} are among them", before.len(), told.len());
    }
}
