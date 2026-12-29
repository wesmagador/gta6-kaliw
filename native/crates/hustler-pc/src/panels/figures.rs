//! How the game runs, in a corner of the picture: how long its frames take, and what they cost the PC.
use larp_overlay::PerfView;
use larp_overlay::perf::{Cpu, FrameGeneration, Full, Lows, Pipelines};

/// The numbers. Whatever is not known has no line.
#[derive(Clone, Default, Debug)]
pub(super) struct Figures {
    /// How long a frame took on average in the last second (milliseconds, as all of them here).
    pub(super) frame: Option<f32>,
    /// So many frames the screen gets for one of the engine's, where the card generates some between them.
    pub(super) shown: Option<f32>,
    /// ... on average the slowest hundredth of the frames of the last minute, the slowest thousandth, and the longest.
    pub(super) slow: Option<[f32; 3]>,
    /// The last frames, one after the other.
    pub(super) last: Vec<f32>,
    /// How busy the graphics card is (percent), and its memory: what the game has of it, and what it may have.
    pub(super) card: Option<f32>,
    pub(super) card_memory: Option<[u64; 2]>,
    /// How busy the processor is: with the game, with everything.
    pub(super) processor: Option<[f32; 2]>,
    /// Ordinary memory: what the game has, and what the PC has.
    pub(super) memory: Option<[u64; 2]>,
    /// Pipelines that are being made.
    pub(super) waiting: u64,
    /// The size of the pictures the upscaler gets, and of those it makes.
    pub(super) sizes: Option<[[u32; 2]; 2]>,
}

/// Columns of the graph.
const COLUMNS: usize = 120;

impl Figures {
    /// What the times of the last minute's frames say, the oldest first.
    pub(super) fn of_frames(times: &[f32]) -> Figures {
        let mut second = 0.0;
        let recent = times.iter().rev().take_while(|&&t| {
            let within = second < 1000.0;
            second += t;
            within
        });
        let recent: Vec<_> = recent.copied().collect();
        let mean = |of: &[f32]| of.iter().sum::<f32>() / of.len() as f32;
        let mut sorted = times.to_vec();
        sorted.sort_by(|a, b| b.total_cmp(a));
        let slowest = |part: usize| mean(&sorted[..sorted.len().div_ceil(part)]);
        Figures {
            frame: (!recent.is_empty()).then(|| mean(&recent)),
            slow: (!sorted.is_empty()).then(|| [slowest(100), slowest(1000), sorted[0]]),
            last: times[times.len().saturating_sub(COLUMNS)..].to_vec(),
            ..Figures::default()
        }
    }

    /// The panel, which is the one of Kaliw's normal renderer: all of it, or only how fast the game runs.
    pub(super) fn view(&self, all: bool) -> PerfView {
        let fps = self.frame.filter(|&ms| ms > 0.0).map(|ms| 1000.0 / ms);
        let generated = |fps: f32| self.shown.map(|ratio| FrameGeneration { backend: "DLSS".into(), ratio, fps: fps * ratio });
        PerfView {
            version: String::new(),
            fps,
            frame_ms: self.frame,
            frames_ms: self.last.clone(),
            frame_generation: fps.and_then(generated),
            render: self.sizes.map(|[from, to]| (from, to)),
            lows: self.slow.map(|[one_percent_ms, tenth_percent_ms, longest_ms]| Lows { one_percent_ms, tenth_percent_ms, longest_ms }),
            limiter: None,
            full: all.then(|| {
                let [ram, ram_total] = self.memory.unwrap_or_default();
                Box::new(Full {
                    gpu_percent: self.card,
                    cpu: self.processor.map(|[own, pc]| Cpu { own, pc, busiest_thread: None }),
                    ram,
                    ram_total,
                    vram: self.card_memory.map(|[used, budget]| larp_overlay::Vram { used, target: None, budget, pools: Vec::new() }),
                    pipelines: Pipelines { queued: self.waiting, ..Default::default() },
                    ..Default::default()
                })
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_last_second_and_the_slowest_frames_of_a_minute() {
        // A minute of sixty a second, of which three frames are late, then a second of a hundred.
        let mut times = vec![1000.0 / 60.0; 3600];
        (times[7], times[900], times[1800]) = (300.0, 60.0, 90.0);
        times.extend([10.0; 100]);
        let f = Figures::of_frames(&times);
        assert_eq!(f.frame, Some(10.0));
        let [hundredth, thousandth, longest] = f.slow.unwrap();
        // Thirty-seven of 3700, and four.
        let usual = 1000.0 / 60.0;
        assert!((hundredth - (450.0 + 34.0 * usual) / 37.0).abs() < 1e-2, "{hundredth}");
        assert!((thousandth - (450.0 + usual) / 4.0).abs() < 1e-2, "{thousandth}");
        assert_eq!((longest, f.last.len()), (300.0, COLUMNS));
        // One frame longer than a second is the last second's; and before the first there is nothing.
        assert_eq!(Figures::of_frames(&[5.0, 2000.0]).frame, Some(2000.0));
        let none = Figures::of_frames(&[]);
        assert!(none.frame.is_none() && none.slow.is_none() && none.last.is_empty());
    }

    #[test]
    fn the_panel_says_what_is_known() {
        let mut f = Figures::of_frames(&[25.0; 100]);
        let short = f.view(false);
        assert_eq!((short.fps, short.frame_generation, short.full), (Some(40.0), None, None));
        f.shown = Some(3.0);
        f.card = Some(97.4);
        f.card_memory = Some([7 << 30, 8 << 30]);
        f.processor = Some([41.6, 55.0]);
        f.memory = Some([13 << 30, 32 << 30]);
        f.waiting = 12;
        let all = f.view(true);
        assert_eq!(all.frame_generation.as_ref().map(|g| (g.ratio, g.fps)), Some((3.0, 120.0)));
        let full = all.full.as_ref().unwrap();
        assert_eq!((full.gpu_percent, full.ram, full.ram_total, full.pipelines.queued), (Some(97.4), 13 << 30, 32 << 30, 12));
        assert!(all.size().height > f.view(false).size().height);
        // Without a frame nothing is divided by nought.
        assert_eq!(Figures::default().view(false).fps, None);
        Figures::default().view(true).size();
    }
}
