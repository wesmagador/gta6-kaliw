//! The F9 performance panel: compact, or with everything.

use crate::canvas::Picture;
use crate::geometry::Size;
use crate::theme::Theme;
use crate::{Limiter, Vram};

mod draw;
mod graph;
mod layout;

use layout::Layout;

#[derive(Debug, Clone, PartialEq, Default)]
pub struct PerfView {
    /// The version of the `vodka.exe` that runs.
    pub version: String,
    /// The title's own frames a second, over the last second.
    pub fps: Option<f32>,
    pub frame_ms: Option<f32>,
    /// The last frames' times in milliseconds, oldest first.
    pub frames_ms: Vec<f32>,
    /// What reaches the screen while frame generation runs.
    pub frame_generation: Option<FrameGeneration>,
    /// The size rendered at and the size put out.
    pub render: Option<([u32; 2], [u32; 2])>,
    pub lows: Option<Lows>,
    /// In the compact panel only memory problems are handed over.
    pub limiter: Option<Limiter>,
    /// Everything else; `None` draws the compact panel.
    pub full: Option<Box<Full>>,
}

/// The last minute's slowest frames, as frame times.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Lows {
    pub one_percent_ms: f32,
    pub tenth_percent_ms: f32,
    pub longest_ms: f32,
}

/// Estimated from the presents.
#[derive(Debug, Clone, PartialEq)]
pub struct FrameGeneration {
    pub backend: String,
    pub ratio: f32,
    pub fps: f32,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Full {
    pub gpu_percent: Option<f32>,
    pub copied_mb: Option<f32>,
    pub cpu: Option<Cpu>,
    pub ram: u64,
    /// Physical memory of the PC, for the RAM bar; 0 if not known.
    pub ram_total: u64,
    pub vram: Option<Vram>,
    /// The PC's memory shared with the card: used and budget.
    pub shared: Option<(u64, u64)>,
    pub frame_warp: Option<FrameWarp>,
    pub pipelines: Pipelines,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Cpu {
    /// Of all processors, in percent: this process and the whole PC.
    pub own: f32,
    pub pc: f32,
    /// Of one processor.
    pub busiest_thread: Option<f32>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum FrameWarp {
    Active { input_age_ms: f32, gpu_ms: f32, degrees: f32 },
    /// "Ready", or why it does not run.
    Note { text: String, problem: bool },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Pipelines {
    pub ready: u64,
    pub making: u64,
    pub queued: u64,
}

impl PerfView {
    pub fn size(&self) -> Size {
        Layout::new(self).size
    }

    pub fn draw(&self, theme: &Theme, scale: f32) -> Picture {
        self.draw_with_opacity(theme, scale, 100)
    }

    pub fn draw_with_opacity(&self, theme: &Theme, scale: f32, opacity: u32) -> Picture {
        Layout::new(self).draw(theme, scale, opacity)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::layout::Block;
    use crate::Pool;

    fn check_size(view: &PerfView, scale: f32) {
        let size = view.size();
        let picture = view.draw(&Theme::EMBER, scale);
        assert_eq!(picture.corner, 0);
        assert_eq!(picture.width, (size.width * scale).round() as u32);
        assert_eq!(picture.height, (size.height * scale).round() as u32);
        assert_eq!(picture.pixels.len(), (picture.width * picture.height) as usize);
    }

    #[test]
    fn optional_blocks_take_space_only_when_present() {
        let mut v = PerfView {
            version: "0.8.1".into(),
            fps: Some(61.0),
            frame_ms: Some(16.5),
            render: Some(([1280, 720], [1920, 1080])),
            lows: Some(Lows { one_percent_ms: 19.6, tenth_percent_ms: 26.3, longest_ms: 41.7 }),
            ..PerfView::default()
        };
        let simple_size = v.size();
        assert_eq!(simple_size.width, layout::SIMPLE_WIDTH);
        assert_eq!(simple_size.height, layout::HEADER_H + layout::SIMPLE_RATE_H + 2.0 * (1.0 + layout::ROW_H + 2.0) + 2.0);
        check_size(&v, 1.23);
        v.frame_generation = Some(FrameGeneration { backend: "DLSS".into(), ratio: 2.0, fps: 124.0 });
        assert_eq!(v.size(), simple_size);
        v.limiter = Some(Limiter {
            headline: "VRAM nearly full".into(), figure: None, tip: Some("Lower texture quality".into()), urgent: true,
        });
        assert!(v.size().height > simple_size.height);
        check_size(&v, 0.82);
        v.full = Some(Box::default());
        let sparse = Layout::new(&v);
        assert_eq!(sparse.size.width, layout::FULL_WIDTH);
        assert!(!sparse.blocks.iter().any(|(_, b)| matches!(b, Block::Graph(_))));
        let before = sparse.size.height;
        let full = v.full.as_mut().unwrap();
        full.gpu_percent = Some(82.0);
        full.cpu = Some(Cpu { own: 46.0, pc: 92.0, busiest_thread: Some(90.0) });
        full.vram = Some(Vram { used: 8 << 30, target: Some(7 << 30), budget: 8 << 30, pools: vec![] });
        let layout = Layout::new(&v);
        assert!(layout.size.height > before);
        assert_eq!(layout.blocks.iter().filter(|(_, b)| matches!(b, Block::Meter { warn: true, .. })).count(), 1);
        for n in [0, 1, 5, 120] {
            v.frames_ms = vec![5.0; n];
            check_size(&v, 1.17);
        }
    }

    #[test]
    fn simple_mode_stays_compact_and_hides_graph() {
        let mut v = PerfView {
            fps: Some(62.0), frame_ms: Some(16.1),
            frames_ms: vec![16.1; 120],
            render: Some(([1920, 1080], [1920, 1080])),
            ..Default::default()
        };
        let layout = Layout::new(&v);
        assert_eq!(layout.size, Size::new(layout::SIMPLE_WIDTH, layout::HEADER_H + layout::SIMPLE_RATE_H));
        assert!(!layout.blocks.iter().any(|(_, b)| matches!(b, Block::Graph(_))));
        v.limiter = Some(Limiter {
            headline: "VRAM nearly full".into(), figure: None, tip: None, urgent: true,
        });
        let layout = Layout::new(&v);
        assert!(layout.blocks.iter().any(|(_, b)| matches!(b, Block::Limiter { .. })));
        assert!(!layout.blocks.iter().any(|(_, b)| matches!(b, Block::Graph(_))));
        check_size(&v, 1.0);
    }

    #[test]
    fn full_mode_shows_header_rate_meters_and_graph() {
        let v = PerfView {
            fps: Some(60.0), frame_ms: Some(16.7), frames_ms: vec![16.7; 120],
            frame_generation: Some(FrameGeneration { backend: "DLSS".into(), ratio: 2.0, fps: 120.0 }),
            full: Some(Box::new(Full { pipelines: Pipelines { ready: 1200, ..Default::default() }, ..Default::default() })),
            ..Default::default()
        };
        let layout = Layout::new(&v);
        assert!(matches!(layout.blocks.first(), Some((_, Block::Header { badge: Some(b) })) if b == "DLSS 2X"));
        assert!(matches!(layout.blocks.get(1), Some((_, Block::Rate { displayed: 120.0, real: Some(60.0), .. }))));
        assert!(matches!(layout.blocks.last(), Some((_, Block::Graph(_)))));
        assert!(layout.size.height >= 160.0);
        check_size(&v, 11.0 / 13.5);
    }

    #[test]
    fn extremes_and_long_text_render() {
        let long = "A very long name × ".repeat(20);
        let v = PerfView {
            version: long.clone(),
            fps: Some(f32::MAX),
            frame_ms: Some(f32::INFINITY),
            frame_generation: Some(FrameGeneration { backend: long.clone(), ratio: 4.0, fps: 9999.0 }),
            render: Some(([u32::MAX; 2], [u32::MAX; 2])),
            lows: Some(Lows { one_percent_ms: 0.0, tenth_percent_ms: f32::NAN, longest_ms: f32::MAX }),
            limiter: Some(Limiter { headline: long.clone(), figure: None, tip: Some(long.clone()), urgent: true }),
            frames_ms: vec![5.0, 5.0, f32::MAX, 500.0, f32::NAN, -1.0, f32::INFINITY],
            full: Some(Box::new(Full {
                gpu_percent: Some(f32::NAN),
                ram: u64::MAX,
                vram: Some(Vram {
                    used: u64::MAX, target: Some(1), budget: 0,
                    pools: vec![Pool { name: long.clone(), bytes: u64::MAX }; 3],
                }),
                shared: Some((u64::MAX, 0)),
                frame_warp: Some(FrameWarp::Note { text: long, problem: true }),
                pipelines: Pipelines { ready: u64::MAX, making: u64::MAX, queued: u64::MAX },
                ..Full::default()
            })),
        };
        check_size(&v, 1.0);
    }
}
