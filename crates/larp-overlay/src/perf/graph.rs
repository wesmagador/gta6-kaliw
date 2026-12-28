use super::PerfView;
use super::draw::{left, right};
use super::layout::{
    CAPTION, GTA_ACCENT, GTA_BG, GTA_DANGER, GTA_LINE, GTA_MUTED, GTA_SUB, GTA_WHITE, LABEL, PAD,
    VALUE,
};
use crate::text::fit;
use crate::{Canvas, Point, Rect};

const BUCKET_PX: f32 = 4.5;

fn trace(frames: &[f32], width: f32) -> (Vec<f32>, f32) {
    let mut samples: Vec<_> = frames.iter().copied().filter(|v| v.is_finite() && *v >= 0.0).collect();
    let n = samples.len();
    if n == 0 {
        return (samples, 30.0);
    }
    let mut sorted = samples.clone();
    sorted.sort_unstable_by(f32::total_cmp);
    let median = sorted[n / 2] / 2.0 + sorted[(n - 1) / 2] / 2.0;
    let threshold = 30.0_f32.max(1.5 * median);
    let buckets = ((width / BUCKET_PX).round() as usize).clamp(24, 64);
    if n > buckets {
        for i in 0..buckets {
            let bucket = &samples[i * n / buckets..(i + 1) * n / buckets];
            let max = bucket.iter().copied().fold(0.0, f32::max);
            samples[i] = if max > threshold {
                max
            } else {
                (bucket.iter().map(|&v| f64::from(v)).sum::<f64>() / bucket.len() as f64) as f32
            };
        }
        samples.truncate(buckets);
    }
    (samples, threshold)
}

struct Spike {
    first: usize,
    last: usize,
}

fn peaks(samples: &[f32], threshold: f32) -> Vec<Spike> {
    let mut spikes = Vec::new();
    let mut i = 0;
    while i < samples.len() {
        if samples[i] > threshold {
            let first = i;
            while i + 1 < samples.len() && samples[i + 1] > threshold {
                i += 1;
            }
            spikes.push(Spike { first, last: i });
        }
        i += 1;
    }
    spikes
}

fn cap(points: &[Point], spike: &Spike, base: f32) -> Vec<Point> {
    let crossing = |a: Point, b: Point| {
        let fraction = if a.y == b.y { 0.5 } else { (base - a.y) / (b.y - a.y) };
        Point::new(a.x + (b.x - a.x) * fraction, base)
    };
    let mut path = Vec::with_capacity(spike.last - spike.first + 5);
    if spike.first > 0 {
        path.push(crossing(points[spike.first - 1], points[spike.first]));
    }
    path.extend_from_slice(&points[spike.first..=spike.last]);
    if spike.last + 1 < points.len() {
        path.push(crossing(points[spike.last], points[spike.last + 1]));
    }
    path
}

fn caption(c: &mut Canvas, r: Rect, view: &PerfView) {
    let y = r.y + CAPTION * 0.5;
    let label = if view.frame_generation.is_some() { "Quadro real" } else { "Tempo de quadro" };
    let start = left(c, r.x + PAD, y, label, LABEL, GTA_MUTED);
    if let Some(ms) = view.frame_ms.filter(|v| v.is_finite() && *v >= 0.0) {
        let room = (r.right() - PAD - start - 8.0).max(0.0);
        right(c, r.right() - PAD, y, &fit(&format!("{ms:.1} ms"), VALUE, room), VALUE, GTA_WHITE);
    }
}

pub(super) fn draw(c: &mut Canvas, r: Rect, view: &PerfView) {
    c.surface(r, 0.0, GTA_SUB);
    caption(c, r, view);
    let plot = Rect::new(r.x, r.y + CAPTION, r.width, r.height - CAPTION);
    let (samples, threshold) = trace(&view.frames_ms, plot.width);
    let longest = samples.iter().copied().fold(0.0, f32::max);
    let top = (f64::from(longest) * 1.1).clamp(46.0, 100.0);
    let y = |v: f32| (plot.bottom() - (f64::from(v) / top) as f32 * plot.height).clamp(plot.y, plot.bottom());
    // Subtle 16.7 ms and 33.3 ms reference lines.
    for target in [16.7, 33.3] {
        let ly = y(target);
        if ly > plot.y + 4.0 && ly < plot.bottom() - 4.0 {
            c.fill(Rect::new(plot.x, ly, plot.width, 1.0), GTA_LINE);
        }
    }
    if samples.len() < 2 {
        return;
    }
    let inset = 2.0;
    let points: Vec<_> = samples.iter().enumerate().map(|(i, &v)| {
        let x = plot.x + inset + i as f32 / (samples.len() - 1) as f32 * (plot.width - 2.0 * inset);
        Point::new(x, y(v))
    }).collect();
    c.clipped(plot, |c| {
        let mut fill = points.clone();
        fill.push(Point::new(plot.right() - inset, plot.bottom()));
        fill.push(Point::new(plot.x + inset, plot.bottom()));
        c.polygon(&fill, GTA_BG.mix(GTA_ACCENT, 0.24));
        c.line(&points, 1.6, GTA_ACCENT);

        let base = y(threshold);
        for spike in peaks(&samples, threshold) {
            let mut path = cap(&points, &spike, base);
            let n = path.len();
            path.push(Point::new(path[n - 1].x, base));
            path.push(Point::new(path[0].x, base));
            c.polygon(&path, GTA_BG.mix(GTA_DANGER, 0.34));
            c.clipped(Rect::new(plot.x, plot.y, plot.width, base - plot.y), |c| {
                c.line(&path[..n], 1.8, GTA_DANGER);
            });
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Theme;

    #[test]
    fn edge_spikes_survive_the_panel_outline() {
        let mut view = PerfView {
            frames_ms: vec![16.0; 480],
            full: Some(Box::default()),
            ..Default::default()
        };
        view.frames_ms[0] = 41.7;
        view.frames_ms[479] = 41.7;
        let picture = view.draw(&Theme::EMBER, 1.0);
        let width = picture.width as usize;
        for range in [0..4, width - 4..width] {
            let colored_rows = picture.pixels.chunks_exact(width)
                .filter(|row| row[range.clone()].contains(&GTA_DANGER.0)).count();
            assert!(colored_rows >= 4, "only {colored_rows} rows at {range:?}");
        }
    }

    #[test]
    fn pooling_smooths_normal_jitter_while_preserving_hitches_and_raw_median() {
        let mut frames = [8.0; 960];
        for i in (0..frames.len()).step_by(4) {
            frames[i] = 24.0;
        }
        frames[0] = 41.7;
        frames[302] = 31.0;
        frames[959] = 37.0;
        let (samples, threshold) = trace(&frames, 276.0);
        let expected_buckets = ((276.0 / BUCKET_PX).round() as usize).clamp(24, 64);
        assert_eq!(samples.len(), expected_buckets);
        assert_eq!(threshold, 30.0);
        assert_eq!(samples[0], 41.7);
        assert_eq!(samples[expected_buckets - 1], 37.0);
        assert!(samples.contains(&31.0));
        assert!((samples[5] - 12.0).abs() < 1.5, "got {}", samples[5]);
        assert_eq!(peaks(&samples, threshold).len(), 3);
        assert_eq!(trace(&[20.0, 30.0, 25.0, 40.0], 4.0).1, 41.25);
    }

    #[test]
    fn caps_interpolate_both_slopes_and_stop_at_plot_edges() {
        let samples = [40.0, 20.0, 50.0, 10.0, 30.0, 40.0, 45.0, 35.0, 20.0, 40.0];
        let points: Vec<_> = samples.iter().enumerate().map(|(i, v)| Point::new(i as f32 * 12.0, 50.0 - v)).collect();
        let spikes = peaks(&samples, 30.0);
        assert_eq!(spikes.len(), 4);
        assert_eq!(cap(&points, &spikes[0], 20.0), [points[0], Point::new(6.0, 20.0)]);
        assert_eq!(cap(&points, &spikes[1], 20.0), [Point::new(16.0, 20.0), points[2], Point::new(30.0, 20.0)]);
        assert_eq!(cap(&points, &spikes[2], 20.0), [
            points[4], points[5], points[6], points[7], Point::new(88.0, 20.0),
        ]);
        assert_eq!(cap(&points, &spikes[3], 20.0), [Point::new(102.0, 20.0), points[9]]);
    }

    #[test]
    fn a_frame_exactly_at_the_relative_threshold_is_not_a_spike() {
        let mut samples = [28.0; 120];
        samples[1] = 42.0;
        assert!(peaks(&samples, trace(&samples, 276.0).1).is_empty());
    }
}
