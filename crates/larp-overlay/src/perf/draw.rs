use super::graph;
use super::layout::{BADGE_STYLE, Block, FPS_STYLE, FPS_UNIT_STYLE, LABEL, Layout, PAD, TITLE, VALUE};
use crate::hud::{self, AMBER, AQUA, CORNER, GREEN, PINK, PLATE, PURPLE, RED, RULE, SOFT, Sign, WHITE};
use crate::text::{TextStyle, baseline, fit, measure};
use crate::{Canvas, Picture, Point, Rect, Rgb, Theme};

/// So many frames a second fill the rim of the disc.
const FULL_RATE: f32 = 120.0;

impl Layout<'_> {
    pub fn draw(self, _t: &Theme, scale: f32, opacity: u32) -> Picture {
        let mut canvas = Canvas::panel(self.size, scale, PLATE, opacity);
        for (r, block) in self.blocks {
            let y = r.center().y;
            match block {
                Block::Rate { displayed, real, frame_ms, badge } => rate(&mut canvas, r, displayed, real, frame_ms, badge.as_deref()),
                Block::Divider => canvas.fill(Rect::new(r.x + PAD, r.y, r.width - 2.0 * PAD, r.height), RULE),
                Block::Line { label, value, warn } => {
                    let end = left(&mut canvas, r.x, y, label, LABEL, SOFT);
                    let room = (r.right() - end - 8.0).max(0.0);
                    let colour = if warn { AMBER } else { WHITE };
                    right(&mut canvas, r.right(), y, &fit(&value, VALUE, room), VALUE, colour);
                }
                Block::Meter { sign, label, value, fraction, warn } => {
                    let own = match sign {
                        Sign::Card => PINK,
                        Sign::Chip => AQUA,
                        Sign::Layers => PURPLE,
                        Sign::Stick => GREEN,
                    };
                    let at = Point::new(r.x + 9.5, y);
                    hud::disc(&mut canvas, at, 9.5);
                    hud::sign(&mut canvas, sign, at, own);
                    left(&mut canvas, r.x + 25.0, y, label, LABEL, WHITE);
                    let bar = Rect::new(r.x + 64.0, y - 4.5, r.width - 64.0 - 80.0, 9.0);
                    if bar.width > 20.0 {
                        let part = fraction.filter(|f| f.is_finite()).unwrap_or(0.0);
                        hud::bar(&mut canvas, bar, part, if warn { AMBER } else { own });
                    }
                    let colour = if warn { AMBER } else { WHITE };
                    right(&mut canvas, r.right(), y, &fit(&value, VALUE, 74.0), VALUE, colour);
                }
                Block::Limiter { heading, tip, urgent } => {
                    let accent = if urgent { RED } else { AMBER };
                    canvas.fill(Rect::new(PAD, r.y + 8.0, 3.0, r.height - 16.0), accent);
                    let mut mid = r.y + 8.0 + 8.0;
                    for line in heading {
                        left(&mut canvas, PAD + 9.0, mid, &line, TITLE, accent);
                        mid += 16.0;
                    }
                    for line in tip {
                        left(&mut canvas, PAD + 9.0, mid, &line, LABEL, SOFT);
                        mid += 16.0;
                    }
                }
                Block::Graph(view) => graph::draw(&mut canvas, r, view),
            }
        }
        canvas.finish(CORNER)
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

fn rate(c: &mut Canvas, r: Rect, displayed: f32, real: Option<f32>, frame_ms: Option<f32>, badge: Option<&str>) {
    let y = r.center().y;
    let valid = displayed.is_finite() && displayed >= 0.0;
    let number = if valid { format!("{:.0}", displayed.clamp(0.0, 9999.0)) } else { "--".to_owned() };
    let colour = if !valid {
        SOFT
    } else if displayed >= 55.0 {
        GREEN
    } else if displayed >= 30.0 {
        WHITE
    } else {
        AMBER
    };
    // A needle in a disc whose rim fills with the rate.
    let at = Point::new(PAD + 16.0, y);
    let part = if valid { (displayed / FULL_RATE).min(1.0) } else { 0.0 };
    hud::gauge(c, at, 16.0, part, colour);
    let turn = (part * 1.5 - 0.75) * std::f32::consts::PI;
    let tip = Point::new(at.x + turn.sin() * 8.5, at.y - turn.cos() * 8.5);
    c.line(&[at, tip], 2.2, colour);
    c.circle(at, 2.4, colour);

    let end = left(c, PAD + 42.0, y, &number, FPS_STYLE, WHITE);
    let unit_end = left(c, end + 4.0, y + 4.0, "FPS", FPS_UNIT_STYLE, SOFT);

    // (Where there is little room, how long a frame takes says less than the rate it is made of.)
    let known = |v: Option<f32>| v.filter(|v| v.is_finite() && *v >= 0.0);
    let (base, ms) = (known(real).map(|v| format!("{v:.0} base")), known(frame_ms).map(|v| format!("{v:.1} ms")));
    let both = base.iter().chain(&ms).cloned().collect::<Vec<_>>().join(" · ");
    let room = (r.right() - PAD - unit_end - 8.0).max(0.0);
    if let Some(badge) = badge {
        right(c, r.right() - PAD, y - 7.5, &fit(badge, BADGE_STYLE, room), BADGE_STYLE, WHITE);
    }
    let side = if measure(&both, LABEL) <= room { both } else { base.or(ms).unwrap_or_default() };
    right(c, r.right() - PAD, y + 8.0, &fit(&side, LABEL, room), LABEL, SOFT);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bar_is_as_full_as_it_says() {
        let mut canvas = Canvas::new(crate::Size::new(120.0, 12.0), 1.0, PLATE);
        hud::bar(&mut canvas, Rect::new(9.0, 1.0, 102.0, 9.0), 0.5, PINK);
        let picture = canvas.finish(0.0);
        let row = &picture.pixels[5 * 120..6 * 120];
        assert_eq!([row[9], row[12], row[58], row[62], row[110]], [hud::RING.0, PINK.0, PINK.0, hud::DISC.0, hud::RING.0]);
    }
}
