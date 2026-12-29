use super::{Cpu, FrameGeneration, FrameWarp, Full, PerfView, Pipelines};
use crate::text::{self, Face, TextStyle};
use crate::{Rect, Rgb, Size, count};

// GTA V Online HUD/menu palette.
pub(super) const GTA_BG: Rgb = Rgb([0x0A, 0x0D, 0x12]);
pub(super) const GTA_SUB: Rgb = Rgb([0x05, 0x07, 0x0A]);
pub(super) const GTA_LINE: Rgb = Rgb([0x24, 0x2E, 0x3D]);
pub(super) const GTA_BLUE_L: Rgb = Rgb([0x0D, 0x2C, 0x54]);
pub(super) const GTA_BLUE_R: Rgb = Rgb([0x1B, 0x56, 0x9E]);
pub(super) const GTA_ACCENT: Rgb = Rgb([0x4D, 0x94, 0xDB]);
pub(super) const GTA_TRACK: Rgb = Rgb([0x22, 0x2B, 0x38]);
pub(super) const GTA_GREEN: Rgb = Rgb([0x5D, 0xB6, 0x63]);
pub(super) const GTA_WARN: Rgb = Rgb([0xF0, 0xB2, 0x32]);
pub(super) const GTA_DANGER: Rgb = Rgb([0xE0, 0x32, 0x32]);
pub(super) const GTA_WHITE: Rgb = Rgb([0xF2, 0xF5, 0xF8]);
pub(super) const GTA_MUTED: Rgb = Rgb([0x9B, 0xA6, 0xB5]);

pub(super) const SIMPLE_WIDTH: f32 = 236.0;
pub(super) const FULL_WIDTH: f32 = 276.0;
pub(super) const HEADER_H: f32 = 26.0;
pub(super) const SIMPLE_RATE_H: f32 = 32.0;
pub(super) const FULL_RATE_H: f32 = 34.0;
pub(super) const PAD: f32 = 10.0;
pub(super) const METER_H: f32 = 22.0;
pub(super) const ROW_H: f32 = 20.0;
pub(super) const CAPTION: f32 = 22.0;
pub(super) const GRAPH_H: f32 = CAPTION + 36.0;

pub(super) const HEADER_STYLE: TextStyle = TextStyle::condensed(Face::Heading, 13.5, 86);
pub(super) const BADGE_STYLE: TextStyle = TextStyle::condensed(Face::Bold, 11.5, 88);
pub(super) const FPS_STYLE: TextStyle = TextStyle::condensed(Face::Heading, 20.5, 88);
pub(super) const FPS_UNIT_STYLE: TextStyle = TextStyle::condensed(Face::Bold, 12.0, 90);
pub(super) const LABEL: TextStyle = TextStyle::new(Face::Regular, 12.0);
pub(super) const VALUE: TextStyle = TextStyle::new(Face::SemiBold, 12.0);
pub(super) const TITLE: TextStyle = TextStyle::new(Face::Bold, 12.5);

pub(super) struct Layout<'a> {
    pub size: Size,
    pub blocks: Vec<(Rect, Block<'a>)>,
}

pub(super) enum Block<'a> {
    Header { badge: Option<String> },
    Rate { displayed: f32, real: Option<f32>, frame_ms: Option<f32> },
    Line { label: &'static str, value: String, warn: bool },
    Meter { label: &'static str, value: String, fraction: Option<f32>, warn: bool },
    Limiter { heading: Vec<String>, tip: Vec<String>, urgent: bool },
    Graph(&'a PerfView),
    Divider,
}

impl<'a> Layout<'a> {
    pub fn new(view: &'a PerfView) -> Self {
        let full = view.full.as_deref();
        let width = if full.is_some() { FULL_WIDTH } else { SIMPLE_WIDTH };
        let mut layout = Self { size: Size::new(width, 0.0), blocks: Vec::with_capacity(14) };

        let fg = view.frame_generation.as_ref();
        let badge = if let Some(fg) = fg {
            Some(fg_badge(fg))
        } else {
            view.render.map(|(_, [_, oh])| format!("{oh}P"))
        };
        layout.push_full(HEADER_H, Block::Header { badge });

        let displayed = fg.map(|f| f.fps).or(view.fps).unwrap_or(f32::NAN);
        let rate_h = if full.is_some() { FULL_RATE_H } else { SIMPLE_RATE_H };
        layout.push_full(rate_h, Block::Rate {
            displayed,
            real: fg.and(view.fps),
            frame_ms: view.frame_ms,
        });

        if let Some(full) = full {
            layout.full_body(view, full);
        } else {
            layout.simple_body(view);
        }

        if let Some(limit) = &view.limiter {
            let text_w = width - 2.0 * PAD - 5.0;
            let headline = limit.figure.as_ref().filter(|_| full.is_none())
                .map(|figure| format!("{}, {figure}", limit.headline));
            let heading = text::wrap(headline.as_deref().unwrap_or(&limit.headline), TITLE, text_w, 2);
            let tip = limit.tip.as_deref().filter(|s| !s.is_empty())
                .map(|s| text::wrap(s, LABEL, text_w, 2)).unwrap_or_default();
            let height = 8.0 + 16.0 * (heading.len() + tip.len()) as f32 + 8.0;
            layout.push_full(1.0, Block::Divider);
            layout.push_full(height, Block::Limiter { heading, tip, urgent: limit.urgent });
        }

        if full.is_some() && !view.frames_ms.is_empty() {
            layout.push_full(1.0, Block::Divider);
            layout.push_full(GRAPH_H, Block::Graph(view));
        }

        layout
    }

    fn simple_body(&mut self, view: &'a PerfView) {
        let mut added = false;
        if let Some(lows) = view.lows {
            self.push_full(1.0, Block::Divider);
            self.push_row(ROW_H + 2.0, "1% Low", format!("{} FPS", low_fps(lows.one_percent_ms)), false);
            added = true;
        }
        if let Some(([rw, rh], [ow, oh])) = view.render && [rw, rh] != [ow, oh] {
            self.push_full(1.0, Block::Divider);
            self.push_row(ROW_H + 2.0, "Escala", format!("{rw}×{rh}"), false);
            added = true;
        }
        if added {
            self.size.height += 2.0;
        }
    }

    fn full_body(&mut self, view: &'a PerfView, full: &'a Full) {
        self.size.height += 4.0;
        if let Some(gpu) = full.gpu_percent {
            self.meter("GPU", percent(gpu), Some(gpu / 100.0), gpu >= 95.0);
        }
        if let Some(Cpu { own, .. }) = full.cpu {
            self.meter("CPU", percent(own), Some(own / 100.0), own >= 90.0);
        }
        if let Some(vram) = &full.vram {
            let limit = vram.target.filter(|&n| n > 0).unwrap_or(vram.budget);
            let frac = (limit > 0).then(|| vram.used as f32 / limit as f32);
            let text = if limit > 0 {
                format!("{:.1}/{:.1} GB", gb(vram.used), gb(limit))
            } else {
                format!("{:.1} GB", gb(vram.used))
            };
            self.meter("VRAM", text, frac, limit > 0 && vram.used > limit);
        }
        let ram_frac = (full.ram_total > 0).then(|| full.ram as f32 / full.ram_total as f32);
        self.meter("RAM", format!("{:.1} GB", gb(full.ram)), ram_frac, ram_frac.is_some_and(|f| f >= 0.92));

        self.size.height += 3.0;
        self.push_full(1.0, Block::Divider);
        self.size.height += 3.0;

        if let Some(lows) = view.lows {
            self.push_row(
                ROW_H,
                "1% / 0.1% Low",
                format!("{} / {} FPS", low_fps(lows.one_percent_ms), low_fps(lows.tenth_percent_ms)),
                false,
            );
        }
        if let Some(([rw, rh], [ow, oh])) = view.render {
            self.push_row(ROW_H, "Resolução", format!("{rw}×{rh} → {ow}×{oh}"), false);
        }
        if let Some(warp) = &full.frame_warp {
            match warp {
                FrameWarp::Active { degrees, .. } => {
                    self.push_row(ROW_H, "Frame Warp", format!("{degrees:.1}°"), false);
                }
                FrameWarp::Note { text, problem } if *problem => {
                    self.push_row(ROW_H, "Frame Warp", text.clone(), true);
                }
                _ => {}
            }
        }
        self.pipelines(full.pipelines);
        self.size.height += 4.0;
    }

    fn pipelines(&mut self, p: Pipelines) {
        if p.making > 0 || p.queued > 0 {
            self.push_row(ROW_H, "Shaders", format!("{} compilando", count(p.making.saturating_add(p.queued))), false);
        } else if p.ready > 0 {
            self.push_row(ROW_H, "Shaders", format!("{} prontos", count(p.ready)), false);
        }
    }

    fn push_full(&mut self, height: f32, block: Block<'a>) {
        let rect = Rect::new(0.0, self.size.height, self.size.width, height);
        self.blocks.push((rect, block));
        self.size.height = rect.bottom();
    }

    fn push_row(&mut self, height: f32, label: &'static str, value: String, warn: bool) {
        let rect = Rect::new(PAD, self.size.height, self.size.width - 2.0 * PAD, height);
        self.blocks.push((rect, Block::Line { label, value, warn }));
        self.size.height = rect.bottom();
    }

    fn meter(&mut self, label: &'static str, value: String, fraction: Option<f32>, warn: bool) {
        let rect = Rect::new(PAD, self.size.height, self.size.width - 2.0 * PAD, METER_H);
        self.blocks.push((rect, Block::Meter { label, value, fraction, warn }));
        self.size.height = rect.bottom();
    }
}

pub(super) fn fg_badge(fg: &FrameGeneration) -> String {
    let backend = if fg.backend.is_empty() { "FG" } else { &fg.backend };
    let ratio = fg.ratio;
    let nearest = ratio.round();
    let mult = if (nearest - 0.15..=nearest + 0.15).contains(&ratio) {
        format!("{nearest:.0}X")
    } else {
        format!("{ratio:.1}X")
    };
    format!("{} {mult}", backend.to_uppercase())
}

pub(super) fn low_fps(ms: f32) -> String {
    if ms.is_finite() && ms > 0.0 {
        format!("{:.0}", (1000.0 / ms).min(9999.0))
    } else {
        "-".to_owned()
    }
}

pub(super) fn gb(bytes: u64) -> f64 {
    bytes as f64 / (1u64 << 30) as f64
}

fn percent(value: f32) -> String {
    format!("{:.0}%", value.clamp(0.0, 100.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fg_badge_formats_clean_uppercase_multiplier() {
        let badge_for = |backend: &str, ratio| fg_badge(&FrameGeneration { backend: backend.into(), ratio, fps: 120.0 });
        for ratio in [1.85, 2.0, 2.15] {
            assert_eq!(badge_for("DLSS", ratio), "DLSS 2X");
        }
        assert_eq!(badge_for("fsr", 3.0), "FSR 3X");
        assert_eq!(badge_for("XeSS", 1.6), "XESS 1.6X");
        assert_eq!(badge_for("", 2.0), "FG 2X");
    }
}
