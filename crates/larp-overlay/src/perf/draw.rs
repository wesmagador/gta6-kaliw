use super::graph;
use super::layout::{
    BADGE_STYLE, Block, FPS_STYLE, FPS_UNIT_STYLE, GTA_ACCENT, GTA_BG, GTA_BLUE_L, GTA_BLUE_R,
    GTA_DANGER, GTA_GREEN, GTA_LINE, GTA_MUTED, GTA_SUB, GTA_TRACK, GTA_WARN, GTA_WHITE,
    HEADER_STYLE, LABEL, Layout, PAD, TITLE, VALUE,
};
use crate::text::{TextStyle, baseline, fit, measure};
use crate::{Canvas, Picture, Point, Rect, Rgb, Theme};

const SEGMENTS: usize = 5;
const SEG_GAP: f32 = 2.0;

impl Layout<'_> {
    pub fn draw(self, _t: &Theme, scale: f32, opacity: u32) -> Picture {
        let mut canvas = Canvas::panel(self.size, scale, GTA_BG, opacity);
        for (r, block) in self.blocks {
            let y = r.center().y;
            match block {
                Block::Header { badge } => header(&mut canvas, r, badge.as_deref()),
                Block::Rate { displayed, real, frame_ms } => rate(&mut canvas, r, displayed, real, frame_ms),
                Block::Divider => canvas.fill(r, GTA_LINE),
                Block::Line { label, value, warn } => {
                    let end = left(&mut canvas, r.x, y, label, LABEL, GTA_MUTED);
                    let room = (r.right() - end - 8.0).max(0.0);
                    let colour = if warn { GTA_WARN } else { GTA_WHITE };
                    right(&mut canvas, r.right(), y, &fit(&value, VALUE, room), VALUE, colour);
                }
                Block::Meter { label, value, fraction, warn } => {
                    left(&mut canvas, r.x, y, label, LABEL, GTA_MUTED);
                    let bar_x = r.x + 54.0;
                    let bar_r = r.right() - 78.0;
                    if bar_r > bar_x + 20.0 {
                        let fill_col = if warn { GTA_WARN } else { GTA_ACCENT };
                        let frac = fraction.filter(|f| f.is_finite()).unwrap_or(0.0).clamp(0.0, 1.0);
                        segmented_bar(&mut canvas, Rect::new(bar_x, y - 2.5, bar_r - bar_x, 5.0), frac, fill_col);
                    }
                    let colour = if warn { GTA_WARN } else { GTA_WHITE };
                    right(&mut canvas, r.right(), y, &fit(&value, VALUE, 74.0), VALUE, colour);
                }
                Block::Limiter { heading, tip, urgent } => {
                    let accent = if urgent { GTA_DANGER } else { GTA_WARN };
                    canvas.surface(r, 0.0, GTA_SUB);
                    canvas.fill(Rect::new(r.x, r.y, 3.0, r.height), accent);
                    let mut mid = r.y + 8.0 + 8.0;
                    for line in heading {
                        left(&mut canvas, PAD + 4.0, mid, &line, TITLE, accent);
                        mid += 16.0;
                    }
                    for line in tip {
                        left(&mut canvas, PAD + 4.0, mid, &line, LABEL, GTA_MUTED);
                        mid += 16.0;
                    }
                }
                Block::Graph(view) => graph::draw(&mut canvas, r, view),
            }
        }
        canvas.outline(Rect::new(0.0, 0.0, self.size.width, self.size.height), 0.0, 1.0, GTA_LINE);
        canvas.finish(0.0)
    }
}

pub(super) fn left(c: &mut Canvas, x: f32, y: f32, text: &str, style: TextStyle, colour: Rgb) -> f32 {
    x + c.text(Point::new(x, baseline(y, style)), text, style, colour)
}

pub(super) fn right(c: &mut Canvas, x: f32, y: f32, text: &str, style: TextStyle, colour: Rgb) -> f32 {
    let start = x - measure(text, style);
    left(c, start, y, text, style, colour);
    start
}

fn header(c: &mut Canvas, r: Rect, badge: Option<&str>) {
    c.h_gradient(r, GTA_BLUE_L, GTA_BLUE_R);
    c.fill(Rect::new(r.x, r.bottom() - 2.0, r.width, 2.0), GTA_ACCENT);
    let y = r.center().y - 0.5;
    left(c, PAD, y, "DESEMPENHO", HEADER_STYLE, GTA_WHITE);
    if let Some(badge) = badge {
        let max_w = (r.width * 0.45).max(40.0);
        let text = fit(badge, BADGE_STYLE, max_w);
        right(c, r.right() - PAD, y, &text, BADGE_STYLE, GTA_WHITE);
    }
}

fn rate(c: &mut Canvas, r: Rect, displayed: f32, real: Option<f32>, frame_ms: Option<f32>) {
    c.surface(r, 0.0, GTA_SUB);
    c.fill(Rect::new(r.x, r.bottom() - 1.0, r.width, 1.0), GTA_LINE);
    let y = r.center().y;
    let valid = displayed.is_finite() && displayed >= 0.0;
    let number = if valid { format!("{:.0}", displayed.clamp(0.0, 9999.0)) } else { "--".to_owned() };
    let fps_col = if !valid {
        GTA_MUTED
    } else if displayed >= 55.0 {
        GTA_GREEN
    } else if displayed >= 30.0 {
        GTA_WHITE
    } else {
        GTA_WARN
    };
    let end = left(c, PAD, y, &number, FPS_STYLE, fps_col);
    let unit_end = left(c, end + 4.0, y + 2.5, "FPS", FPS_UNIT_STYLE, GTA_MUTED);

    let side = match (real.filter(|v| v.is_finite() && *v >= 0.0), frame_ms.filter(|v| v.is_finite() && *v >= 0.0)) {
        (Some(base), Some(ms)) => Some(format!("{base:.0} base · {ms:.1} ms")),
        (Some(base), None) => Some(format!("{base:.0} base")),
        (None, Some(ms)) => Some(format!("{ms:.1} ms")),
        (None, None) => None,
    };
    if let Some(side) = side {
        let room = (r.right() - PAD - unit_end - 8.0).max(0.0);
        right(c, r.right() - PAD, y + 1.0, &fit(&side, LABEL, room), LABEL, GTA_MUTED);
    }
}

fn segmented_bar(c: &mut Canvas, rect: Rect, fraction: f32, fill: Rgb) {
    let seg_w = (rect.width - SEG_GAP * (SEGMENTS - 1) as f32) / SEGMENTS as f32;
    if seg_w <= 1.0 {
        return;
    }
    let filled = fraction.clamp(0.0, 1.0) * SEGMENTS as f32;
    for i in 0..SEGMENTS {
        let x = rect.x + i as f32 * (seg_w + SEG_GAP);
        let seg = Rect::new(x, rect.y, seg_w, rect.height);
        c.fill(seg, GTA_TRACK);
        let part = (filled - i as f32).clamp(0.0, 1.0);
        if part > 0.0 {
            c.fill(Rect::new(seg.x, seg.y, seg.width * part, seg.height), fill);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn segmented_bar_fills_exact_proportion_with_gaps() {
        let mut canvas = Canvas::new(crate::Size::new(120.0, 12.0), 1.0, GTA_BG);
        segmented_bar(&mut canvas, Rect::new(10.0, 3.0, 100.0, 5.0), 0.5, GTA_ACCENT);
        let pic = canvas.finish(0.0);
        let row = &pic.pixels[5 * 120..6 * 120];
        // First two segments filled, third segment half-filled, last two empty track.
        assert_eq!(row[12], GTA_ACCENT.0);
        assert_eq!(row[58], GTA_ACCENT.0);
        assert_eq!(row[62], GTA_TRACK.0);
        assert_eq!(row[105], GTA_TRACK.0);
    }
}
