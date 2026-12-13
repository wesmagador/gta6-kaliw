//! AMD Anti-Lag 2 (`VK_AMD_anti_lag`), chosen by `display.frame_start = "anti_lag"`. The extension is enabled whenever
//! the card offers it, so the menu switches Anti-Lag 2 on and off while the title runs. Enabled but off, RADV's frame
//! pacer (Mesa 26.3.1's `vk_frame_pacer.c`) only reads whether it is on at each submit and present: its timestamp
//! queries are made only while it is on. RADV sleeps inside the INPUT update until its deadline (`radv_anti_lag.c`), so the call is made on the
//! thread that begins the title's frames, at its pace wait, before the frame begins ([`crate::pacing`]). No lock of
//! ours is held across it; RADV locks its own state.
//! The PRESENT update only turns RADV's pacer on (26.3.1 reads nothing else from it). RADV is told the frame interval
//! as its cap: without it, at a capped rate, its pacer held the frame's beginning no later than the title began it
//! (37.5 ms from the frame's beginning to its first pixel in the start menu at 30 fps, against 7.4 told the cap).
//! RADV's pacer stays on until an update turns it off, so a choice moved off Anti-Lag 2 turns it off once ([`leave`]),
//! which waits once for the timestamp queries of the frames in flight.

use std::sync::atomic::{AtomicBool, Ordering};

use super::context::VkContext;
use super::ffi::{
    VK_ANTI_LAG_MODE_OFF_AMD, VK_ANTI_LAG_MODE_ON_AMD, VK_ANTI_LAG_STAGE_INPUT_AMD,
    VK_ANTI_LAG_STAGE_PRESENT_AMD, VK_STRUCTURE_TYPE_ANTI_LAG_DATA_AMD,
    VK_STRUCTURE_TYPE_ANTI_LAG_PRESENTATION_INFO_AMD, VkAntiLagDataAMD,
    VkAntiLagPresentationInfoAMD,
};

/// Whether the card offers it: it is enabled then, chosen or not.
pub(crate) fn offered() -> bool {
    device().is_some()
}

fn device() -> Option<&'static VkContext> {
    let ctx = crate::d3d12x::backend::initialized()?.ctx;
    ctx.extensions.anti_lag.then_some(ctx)
}

/// The device, while Anti-Lag 2 holds the title's frame beginnings.
fn ctx() -> Option<&'static VkContext> {
    (crate::pacing::frame_start_running() == crate::settings::FrameStart::AntiLag).then(device).flatten()
}

/// Whether RADV's pacer was last turned on by an update of ours.
static PACING: AtomicBool = AtomicBool::new(false);

/// The title's frames no longer begin by Anti-Lag 2: RADV's pacer, on since our last update, is turned off once.
pub(crate) fn leave() {
    if !PACING.swap(false, Ordering::Relaxed) {
        return;
    }
    let Some(ctx) = device() else { return };
    let Some(update) = ctx.dev.anti_lag_update_amd else { return };
    let data = VkAntiLagDataAMD {
        sType: VK_STRUCTURE_TYPE_ANTI_LAG_DATA_AMD,
        pNext: std::ptr::null(),
        mode: VK_ANTI_LAG_MODE_OFF_AMD,
        maxFPS: 0,
        pPresentationInfo: std::ptr::null(),
    };
    // SAFETY: the device is live for the process, `data` outlives the call, and RADV locks its own state.
    unsafe { update(ctx.device, &data) };
    tracing::info!("AMD Anti-Lag 2 off (display.frame_start)");
}

/// The title's frame `frame` is about to begin: RADV waits here to its deadline.
pub(crate) fn input(frame: u64) {
    if let Some(ctx) = ctx() {
        update(ctx, VK_ANTI_LAG_STAGE_INPUT_AMD, frame);
    }
}

/// Right before `vkQueuePresentKHR` of the frame current at PresentX, with the index its INPUT carried.
pub(crate) fn present(frame: u64) {
    if let Some(ctx) = ctx() {
        update(ctx, VK_ANTI_LAG_STAGE_PRESENT_AMD, frame);
    }
}

fn update(ctx: &VkContext, stage: u32, frame: u64) {
    let Some(update) = ctx.dev.anti_lag_update_amd else {
        return;
    };
    static OFF: AtomicBool = AtomicBool::new(false);
    // AMD's frame generation presents through its own swapchain, which RADV's pacer cannot see. Once it gives
    // up, PengVIn's swapchain presents again and the next update turns Anti-Lag back on.
    let generating = super::framegen::holds_queue() || super::dlssg::generating();
    if OFF.swap(generating, Ordering::Relaxed) && generating {
        return;
    }
    let info = VkAntiLagPresentationInfoAMD {
        sType: VK_STRUCTURE_TYPE_ANTI_LAG_PRESENTATION_INFO_AMD,
        pNext: std::ptr::null_mut(),
        stage,
        frameIndex: frame,
    };
    let data = VkAntiLagDataAMD {
        sType: VK_STRUCTURE_TYPE_ANTI_LAG_DATA_AMD,
        pNext: std::ptr::null(),
        mode: if generating {
            VK_ANTI_LAG_MODE_OFF_AMD
        } else {
            VK_ANTI_LAG_MODE_ON_AMD
        },
        maxFPS: max_fps(crate::pacing::policy().interval()),
        pPresentationInfo: if generating { std::ptr::null() } else { &info },
    };
    // SAFETY: the device is live for the process, `data` and `info` outlive the call, and RADV locks its own state.
    unsafe { update(ctx.device, &data) };
    let was_on = PACING.swap(!generating, Ordering::Relaxed);
    if generating {
        tracing::warn!("AMD Anti-Lag 2 off: frame generation controls presentation");
    } else if !was_on {
        tracing::info!("AMD Anti-Lag 2 on (display.frame_start)");
    }
}

/// Anti-Lag 2's cap for a frame interval of `interval` nanoseconds: its rate to the nearest whole frame a second, 0
/// (no cap) for none.
fn max_fps(interval: u64) -> u32 {
    if interval == 0 {
        return 0;
    }
    ((2_000_000_000 + interval) / (2 * interval)).clamp(1, u64::from(u32::MAX)) as u32
}

#[cfg(test)]
mod tests {
    use super::max_fps;

    #[test]
    fn the_cap_is_the_frame_interval_s_rate_to_the_nearest_whole_frame_a_second() {
        // (case, interval in nanoseconds, maxFPS)
        let cases = [
            ("the title's 30 Hz, rounded up to 33,333,334 ns", 33_333_334, 30),
            ("a 33.333 ms setting", 33_333_000, 30),
            ("40 a second", 25_000_000, 40),
            ("7 ms, 142.9 a second", 7_000_000, 143),
            ("no interval: no cap", 0, 0),
        ];
        for (case, interval, want) in cases {
            assert_eq!(max_fps(interval), want, "{case}");
        }
    }
}
