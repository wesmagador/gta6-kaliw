//! Draws the full-screen GTA VI Pause-Menu-styled settings screen.

use super::layout::*;
use super::{Control, InputPrompt, ResetPrompt, Row, Screen, Setting, SettingsView, Target, SIZE};
use crate::text::{baseline, fit, measure, wrap, TextStyle};
use crate::widgets;
use crate::{Canvas, Picture, Point, Rect, Rgb, Theme, Vram};

pub(super) fn panel(view: &SettingsView, theme: &Theme, scale: f32, opacity: u32) -> Picture {
    let mut c = Canvas::plum_backdrop(SIZE, scale, if view.from_pause { 100 } else { opacity }, PLUM_TL, PLUM_BL, PLUM_TR, PLUM_BR);
    if let Some(prompt) = &view.ask_reset {
        reset_modal(&mut c, view, prompt, opacity);
        return c.finish(0.0);
    }
    header(&mut c, view);
    tabs(&mut c, view);
    status_pill(&mut c, view);
    list(&mut c, view);
    if view.info != Default::default() {
        info_panel(&mut c, theme, view);
    }
    footer(&mut c, view);
    c.finish(0.0)
}

fn text_mid(c: &mut Canvas, x: f32, mid: f32, s: &str, style: TextStyle, colour: Rgb) -> f32 {
    c.text(Point::new(x, baseline(mid, style)), s, style, colour)
}

fn header(c: &mut Canvas, view: &SettingsView) {
    let title = match view.screen {
        Screen::Settings => "CONFIGURAÇÕES AVANÇADAS",
        Screen::Mods => "MODS",
        Screen::Online => "ONLINE",
    };
    text_mid(c, HEADER_X, HEADER_Y, title, TITLE_STYLE, WHITE);
}

fn badge(c: &mut Canvas, rect: Rect, label: &str, round: bool, hover: bool) {
    if round {
        let r = rect.height.min(rect.width) / 2.0;
        let center = rect.center();
        if hover {
            c.circle(center, r + 1.5, PINK);
        }
        c.circle(center, r, WHITE);
    } else {
        if hover {
            c.rounded(Rect::new(rect.x - 1.5, rect.y - 1.5, rect.width + 3.0, rect.height + 3.0), 4.0, PINK);
        }
        c.rounded(rect, 3.0, WHITE);
    }
    let w = measure(label, BADGE_STYLE);
    text_mid(c, rect.center().x - w / 2.0, rect.center().y, label, BADGE_STYLE, INK);
}

fn tabs(c: &mut Canvas, view: &SettingsView) {
    let strip = TabStrip::new(view);
    let (key_l, key_r) = match view.prompt {
        InputPrompt::PlayStation => ("L1", "R1"),
        InputPrompt::Xbox => ("LB", "RB"),
        InputPrompt::KeyboardMouse => ("Q", "E"),
    };
    badge(c, PREV_BADGE, key_l, false, view.hover == Some(Target::PrevTab));

    let clip = Rect::new(TAB_ROOM_X0 - TAB_SLANT, TAB_Y0 - 2.0, TAB_ROOM_X1 - TAB_ROOM_X0 + TAB_SLANT * 2.0, TAB_Y1 - TAB_Y0 + 4.0);
    c.clipped(clip, |c| {
        for (i, name) in view.tabs.iter().enumerate() {
            let Some(rect) = strip.screen_rect(i) else { continue };
            if rect.right() <= clip.x || rect.x >= clip.right() {
                continue;
            }
            let active = i == view.tab;
            let hovered = view.hover == Some(Target::Tab(i));
            if active {
                c.slanted_tab(rect, TAB_SLANT, WHITE, 1.0, true);
            } else {
                let alpha = if hovered { 0.28 } else { 0.16 };
                c.slanted_tab(rect, TAB_SLANT, WHITE, alpha, false);
            }
            let upper = name.to_uppercase();
            let tw = measure(&upper, TAB_STYLE);
            text_mid(c, rect.center().x - tw / 2.0, rect.center().y, &upper, TAB_STYLE, if active { INK } else { WHITE });
        }
    });
    // Subtle fade indicator at right edge if more tabs extend past TAB_ROOM_X1.
    if strip.row_len - strip.shift > (TAB_ROOM_X1 - TAB_ROOM_X0) + 1.0 {
        let fade_rect = Rect::new(TAB_ROOM_X1 - 36.0, TAB_Y0 - 2.0, 38.0, TAB_Y1 - TAB_Y0 + 4.0);
        c.tint_rect(fade_rect, 0.0, PLUM_TR, 0.45);
    }

    badge(c, strip.next_badge, key_r, false, view.hover == Some(Target::NextTab));
}

fn status_pill(c: &mut Canvas, view: &SettingsView) {
    let fps = view.fps.filter(|v| v.is_finite() && *v >= 0.0);
    if fps.is_none() && view.limiter.is_none() {
        return;
    }
    let mut parts = Vec::new();
    if let Some(fps) = fps {
        parts.push(format!("{fps:.0} FPS"));
    }
    if let Some(limit) = &view.limiter {
        parts.push(limit.headline.clone());
    }
    let text = parts.join("  ·  ");
    let tw = measure(&text, NOTE_STYLE);
    let w = (tw + 28.0).min(560.0);
    let rect = Rect::new(INFO_X1 - w, 28.0, w, 34.0);
    c.tint_rect(rect, 6.0, INK, 0.42);
    let line = fit(&text, NOTE_STYLE, w - 24.0);
    let lw = measure(&line, NOTE_STYLE);
    let col = if view.limiter.as_ref().is_some_and(|l| l.urgent) { PINK } else { IVORY };
    text_mid(c, rect.center().x - lw / 2.0, rect.center().y, &line, NOTE_STYLE, col);
}

fn list(c: &mut Canvas, view: &SettingsView) {
    let list = List::new(view);
    let mut counter = (0usize, 0usize);
    for (i, row) in view.rows.iter().enumerate() {
        if matches!(row, Row::Setting(_)) {
            counter.1 += 1;
            if i == view.selected {
                counter.0 = counter.1;
            }
        }
    }

    c.clipped(LIST, |c| {
        for (i, rect, line) in list.visible_rows() {
            match &view.rows[i] {
                Row::Heading { title, .. } => {
                    // Never leave a heading stranded at the bottom without its first row.
                    if i + 1 < view.rows.len()
                        && matches!(view.rows[i + 1], Row::Setting(_))
                        && rect.bottom() + ROW_HEIGHT > LIST.bottom() + 4.0
                    {
                        continue;
                    }
                    let upper = title.to_uppercase();
                    text_mid(c, LIST_X0, rect.y + line.title_y, &fit(&upper, HEADING_STYLE, LIST.width), HEADING_STYLE, WHITE);
                    let mut ny = rect.y + line.note_y;
                    for note in &line.notes {
                        text_mid(c, LIST_X0, ny + NOTE_HEIGHT / 2.0, note, NOTE_STYLE, DIM);
                        ny += NOTE_HEIGHT;
                    }
                }
                Row::Setting(setting) => row(c, view, i, rect, setting),
            }
        }
    });

    if counter.0 > 0 {
        let here = counter.0.to_string();
        let rest = format!("  /  {}", counter.1);
        let w = text_mid(c, LIST_X0, COUNTER_Y, &here, COUNT_STYLE, WHITE);
        text_mid(c, LIST_X0 + w, COUNTER_Y, &rest, COUNT_STYLE, DIM);
    }

    if let Some(thumb) = list.thumb() {
        let hovered = matches!(view.hover, Some(Target::Scrollbar(_)));
        c.tint_rect(thumb, 3.0, WHITE, if hovered { 0.55 } else { 0.30 });
    }
}

fn chevron(c: &mut Canvas, center: Point, dir: f32, colour: Rgb) {
    let dx = 5.5 * dir;
    let dy = 8.0;
    let pts = [
        Point::new(center.x - dx, center.y - dy),
        Point::new(center.x + dx, center.y),
        Point::new(center.x - dx, center.y + dy),
    ];
    c.line(&pts, 2.3, colour);
}

fn row(c: &mut Canvas, view: &SettingsView, i: usize, rect: Rect, setting: &Setting) {
    let selected = view.selected == i;
    let hovered_row = matches!(
        view.hover,
        Some(Target::Row(n) | Target::Previous(n) | Target::Next(n) | Target::Switch(n) | Target::Slider(n, _) | Target::Press(n))
            if n == i
    );
    let ink = if selected { INK } else { WHITE };
    let dim_ink = if selected { Rgb([0x59, 0x35, 0x6A]) } else { DIM };

    if selected {
        c.h_gradient(Rect::new(LIST_X0, rect.y + 2.0, LIST.width, rect.height - 4.0), IVORY, LILAC);
    } else {
        if hovered_row {
            c.tint_rect(Rect::new(LIST_X0, rect.y + 2.0, LIST.width, rect.height - 4.0), 0.0, WHITE, 0.10);
        }
        c.tint_rect(Rect::new(LIST_X0, rect.bottom() - 1.5, RULE_X1 - LIST_X0, 1.5), 0.0, WHITE, 0.18);
    }

    let mid = rect.center().y;
    if setting.changed {
        c.circle(Point::new(DOT_X, mid), DOT_RADIUS, PINK);
    }

    let label = row_label(setting, mid);
    text_mid(c, LABEL_X, mid, &label.text, LABEL_STYLE, ink);
    if let (Some(tag), Some(bounds)) = (&setting.tag, label.tag) {
        if tag.warn {
            c.rounded(bounds, 5.0, if selected { INK } else { PINK });
            let tw = measure(&tag.text, TAG_STYLE);
            text_mid(c, bounds.center().x - tw / 2.0, mid, &tag.text, TAG_STYLE, if selected { IVORY } else { INK });
        } else {
            c.tint_rect(bounds, 5.0, if selected { INK } else { WHITE }, if selected { 0.14 } else { 0.16 });
            let tw = measure(&tag.text, TAG_STYLE);
            text_mid(c, bounds.center().x - tw / 2.0, mid, &tag.text, TAG_STYLE, ink);
        }
    }

    match &setting.control {
        Control::Stepper { value, index, count } => {
            let hit = stepper_hit(mid);
            let prev_on = *index > 0;
            let next_on = *index + 1 < *count;
            let prev_hover = view.hover == Some(Target::Previous(i));
            let next_hover = view.hover == Some(Target::Next(i));
            chevron(c, hit.previous.center(), -1.0, if prev_hover { PINK } else if prev_on { ink } else { dim_ink });
            chevron(c, hit.next.center(), 1.0, if next_hover { PINK } else if next_on { ink } else { dim_ink });

            let count_txt = format!("{} / {}", index + 1, (*count).max(1));
            let cw = measure(&count_txt, COUNT_STYLE);
            let count_x = hit.right_of_count - cw;
            text_mid(c, count_x, mid, &count_txt, COUNT_STYLE, dim_ink);

            let val = fit(value, VALUE_STYLE, 240.0);
            let vw = measure(&val, VALUE_STYLE);
            text_mid(c, count_x - 20.0 - vw, mid, &val, VALUE_STYLE, ink);
        }
        Control::Switch(on) => {
            let rect = control_rect(&setting.control, mid);
            let hovered = view.hover == Some(Target::Switch(i));
            let end = rect.height / 2.0;
            if *on {
                c.rounded(rect, end, if hovered { Rgb([0xFF, 0x8F, 0xC0]) } else { PINK });
                c.circle(Point::new(rect.right() - end, mid), end - 4.0, WHITE);
            } else {
                if selected {
                    c.rounded(rect, end, Rgb([0x7E, 0x5A, 0x8C]));
                } else {
                    c.tint_rect(rect, end, WHITE, if hovered { 0.30 } else { 0.22 });
                }
                c.circle(Point::new(rect.x + end, mid), end - 4.0, if selected { IVORY } else { WHITE });
            }
            let txt = if *on { "ativado" } else { "desativado" };
            let tw = measure(txt, VALUE_STYLE);
            text_mid(c, rect.x - 16.0 - tw, mid, txt, VALUE_STYLE, if *on { ink } else { dim_ink });
        }
        Control::Slider { value, fraction } => {
            let rect = control_rect(&setting.control, mid);
            let f = fraction.clamp(0.0, 1.0);
            let track = Rect::new(rect.x, mid - 3.5, rect.width, 7.0);
            if selected {
                c.rounded(track, 3.5, Rgb([0x8C, 0x67, 0x99]));
            } else {
                c.tint_rect(track, 3.5, WHITE, 0.24);
            }
            let start = rect.x + SLIDER_KNOB_R;
            let travel = (rect.width - 2.0 * SLIDER_KNOB_R).max(0.0);
            let knob_x = start + travel * f;
            c.rounded(Rect::new(track.x, track.y, (knob_x - track.x).max(0.0), track.height), 3.5, PINK);
            c.circle(Point::new(knob_x, mid), SLIDER_KNOB_R, if selected { INK } else { WHITE });
            let vr = slider_value_rect(rect);
            let s = fit(value, VALUE_STYLE, vr.width);
            text_mid(c, vr.right() - measure(&s, VALUE_STYLE), mid, &s, VALUE_STYLE, ink);
        }
        Control::Key { text, listening } => {
            let rect = control_rect(&setting.control, mid);
            let hovered = view.hover == Some(Target::Press(i));
            if *listening {
                c.rounded(rect, 6.0, PINK);
            } else if selected {
                c.rounded(rect, 6.0, if hovered { Rgb([0x3A, 0x0A, 0x52]) } else { INK });
            } else {
                c.tint_rect(rect, 6.0, WHITE, if hovered { 0.28 } else { 0.16 });
                c.outline(rect, 6.0, 1.2, DIM);
            }
            let s = fit(text, VALUE_STYLE, rect.width - 20.0);
            let sw = measure(&s, VALUE_STYLE);
            text_mid(c, rect.center().x - sw / 2.0, mid, &s, VALUE_STYLE, if *listening { INK } else { WHITE });
        }
        Control::Button(text) => {
            let rect = control_rect(&setting.control, mid);
            let hovered = view.hover == Some(Target::Press(i));
            if selected {
                c.rounded(rect, 6.0, if hovered { Rgb([0x3A, 0x0A, 0x52]) } else { INK });
            } else {
                c.tint_rect(rect, 6.0, WHITE, if hovered { 0.30 } else { 0.18 });
            }
            let s = fit(text, VALUE_STYLE, rect.width - 24.0);
            let sw = measure(&s, VALUE_STYLE);
            text_mid(c, rect.center().x - sw / 2.0, mid, &s, VALUE_STYLE, WHITE);
        }
        Control::Fixed(value) => {
            let s = fit(value, VALUE_STYLE, 260.0);
            let sw = measure(&s, VALUE_STYLE);
            text_mid(c, CONTROL_RIGHT - sw, mid, &s, VALUE_STYLE, dim_ink);
        }
    }
}

fn info_panel(c: &mut Canvas, theme: &Theme, view: &SettingsView) {
    let layout = InfoLayout::new(view);
    let mut ty = layout.title_y;
    for line in &layout.title {
        text_mid(c, INFO_X0, ty, line, INFO_TITLE_STYLE, WHITE);
        ty += 31.0;
    }
    c.rounded(Rect::new(INFO_X0, layout.line_y, INFO_W, 2.0), 1.0, PINK);

    let mut ny = layout.notice_y;
    for line in &layout.notice {
        text_mid(c, INFO_X0, ny, line, HELP_STYLE, PINK);
        ny += HELP_STEP;
    }

    let mut ay = layout.about_y;
    for line in &layout.about {
        text_mid(c, INFO_X0, ay, line, HELP_STYLE, WHITE);
        ay += HELP_STEP;
    }

    if view.screen != Screen::Settings {
        let mut y = ay + 18.0;
        for (label, value) in &view.info.facts {
            let value = fit(value, HELP_BOLD, INFO_W * 0.65);
            let right = INFO_X0 + INFO_W - measure(&value, HELP_BOLD);
            text_mid(c, INFO_X0, y, label, HELP_STYLE, WHITE);
            text_mid(c, right, y, &value, HELP_BOLD, IVORY);
            c.tint_rect(Rect::new(INFO_X0, y + 22.0, INFO_W, 1.0), 0.0, WHITE, 0.18);
            y += 45.0;
        }
    }
    if let Some(hy) = layout.options_header_y {
        text_mid(c, INFO_X0, hy, "Opções", HELP_BOLD, WHITE);
        if let Some(dy) = layout.default_y && let Some(def) = &view.info.default_label {
            text_mid(c, INFO_X0 + 26.0, dy, &fit(def, HELP_STYLE, INFO_W - 28.0), HELP_STYLE, DIM);
        }
        if layout.more_above && let Some((_, first_r)) = layout.option_rects.first() {
            text_mid(c, INFO_X0 + 26.0, first_r.y - 4.0, "…", HELP_SMALL, DIM);
        }
        for &(idx, rect) in &layout.option_rects {
            let (label, current) = &view.info.options[idx];
            let hovered = view.hover == Some(Target::OptionChoice(idx));
            if hovered {
                c.tint_rect(rect, 0.0, WHITE, 0.22);
                c.rounded(Rect::new(rect.x, rect.y, 6.0, rect.height), 0.0, PINK);
            } else if *current {
                c.tint_rect(rect, 0.0, WHITE, 0.08);
            }
            let style = if *current { HELP_BOLD } else { HELP_STYLE };
            let col = if *current { IVORY } else { WHITE };
            text_mid(c, INFO_X0 + 26.0, rect.center().y, &fit(label, style, INFO_W - 32.0), style, col);
        }
        if layout.more_below && let Some((_, last_r)) = layout.option_rects.last() {
            text_mid(c, INFO_X0 + 26.0, last_r.bottom() + 8.0, "…", HELP_SMALL, DIM);
        }
    }

    if let Some(mut y) = layout.apply_y && let Some(note) = &view.info.apply_note {
        for line in wrap(note, HELP_SMALL, INFO_W, 2) {
            text_mid(c, INFO_X0, y, &line, HELP_SMALL, PINK);
            y += 28.0;
        }
    }
    if let Some(mut y) = layout.footnote_y && let Some(note) = &view.info.footnote {
        for line in wrap(note, HELP_SMALL, INFO_W, 3) {
            text_mid(c, INFO_X0, y, &line, HELP_SMALL, IVORY);
            y += 28.0;
        }
    }
    if let Some(vy) = layout.vram_y && let Some(mem) = &view.vram {
        vram_bar(c, theme, mem, vy);
    }
}

fn vram_bar(c: &mut Canvas, theme: &Theme, mem: &Vram, y: f32) {
    let rect = Rect::new(INFO_X0, y, INFO_W, 64.0);
    c.tint_rect(rect, 8.0, INK, 0.34);
    let inner_x = INFO_X0 + 18.0;
    let inner_w = INFO_W - 36.0;
    let gb = |b: u64| b as f64 / 1_073_741_824.0;
    let limit = mem.target.unwrap_or(mem.budget);
    text_mid(c, inner_x, y + 22.0, "Uso de VRAM", HELP_SMALL, WHITE);
    let suffix = if limit == 0 {
        format!("{:.1} GB", gb(mem.used))
    } else {
        format!("{:.1} de {:.1} GB", gb(mem.used), gb(limit))
    };
    let sw = measure(&suffix, HELP_SMALL);
    text_mid(c, inner_x + inner_w - sw, y + 22.0, &suffix, HELP_SMALL, IVORY);
    let bar = Rect::new(inner_x, y + 40.0, inner_w, 10.0);
    let vram_theme = Theme { accent: PINK, bg: INK, fg: IVORY, warn: Rgb([0xFF, 0xA8, 0x4C]), line_strong: Rgb([0x6E, 0x47, 0x7A]), ..*theme };
    widgets::vram_bar(c, &vram_theme, bar, mem);
}

fn draw_ps_symbol(c: &mut Canvas, center: Point, key: FooterKey) {
    let (cx, cy) = (center.x, center.y);
    match key {
        FooterKey::ResetTab => {
            c.line(
                &[
                    Point::new(cx, cy - 6.0),
                    Point::new(cx + 6.2, cy + 5.0),
                    Point::new(cx - 6.2, cy + 5.0),
                    Point::new(cx, cy - 6.0),
                ],
                2.1,
                INK,
            );
        }
        FooterKey::Reset => {
            c.outline(Rect::new(cx - 5.5, cy - 5.5, 11.0, 11.0), 1.0, 2.1, INK);
        }
        FooterKey::Select => {
            c.line(&[Point::new(cx - 5.2, cy - 5.2), Point::new(cx + 5.2, cy + 5.2)], 2.2, INK);
            c.line(&[Point::new(cx + 5.2, cy - 5.2), Point::new(cx - 5.2, cy + 5.2)], 2.2, INK);
        }
        FooterKey::Back => {
            c.outline(Rect::new(cx - 6.0, cy - 6.0, 12.0, 12.0), 6.0, 2.1, INK);
        }
        FooterKey::Tab => {}
    }
}

fn draw_footer_items(c: &mut Canvas, view: &SettingsView) {
    for item in footer_items(view) {
        let hovered = view.hover == Some(item.target);
        if hovered {
            c.tint_rect(item.rect, 6.0, WHITE, 0.14);
        }
        text_mid(c, item.label_x, FOOT_Y, item.label, FOOT_STYLE, if hovered { IVORY } else { WHITE });
        let is_round = view.prompt != InputPrompt::KeyboardMouse && !matches!(item.key, FooterKey::Tab);
        let h = if is_round { 30.0 } else { 26.0 };
        let b = Rect::new(item.glyph_cx - item.glyph_w / 2.0, FOOT_Y - h / 2.0, item.glyph_w, h);
        if view.prompt == InputPrompt::PlayStation && is_round {
            let r = b.height.min(b.width) / 2.0;
            let center = b.center();
            if hovered {
                c.circle(center, r + 1.5, PINK);
            }
            c.circle(center, r, WHITE);
            draw_ps_symbol(c, center, item.key);
        } else {
            badge(c, b, footer_badge_text(item.key, view.prompt), is_round, hovered);
        }
    }
}

fn footer(c: &mut Canvas, view: &SettingsView) {
    draw_footer_items(c, view);
    if let Some(status) = &view.status {
        let items = footer_items(view);
        let right_bound = items.first().map_or(FOOT_RIGHT, |it| it.rect.x - 24.0);
        let room = (right_bound - LIST_X0).max(0.0);
        if room > 80.0 {
            let col = if status.problem { Rgb([0xFF, 0x82, 0x99]) } else { PINK };
            text_mid(c, LIST_X0, FOOT_Y, &fit(&status.text, HELP_SMALL, room), HELP_SMALL, col);
        }
    }
}

fn reset_modal(c: &mut Canvas, view: &SettingsView, prompt: &ResetPrompt, opacity: u32) {
    let alpha = (opacity.max(92) as f32 / 100.0).min(1.0);
    c.tint_rect(Rect::new(0.0, 0.0, SIZE.width, SIZE.height), 0.0, MODAL_BG, alpha);
    let mut yy = MODAL_TITLE_Y;
    for line in wrap(&prompt.title.to_uppercase(), MODAL_TITLE_STYLE, 920.0, 2) {
        text_mid(c, MODAL_X, yy, &line, MODAL_TITLE_STYLE, WHITE);
        yy += 74.0;
    }
    let ly = yy - 74.0 + 48.0;
    c.h_gradient(Rect::new(MODAL_X, ly, 650.0, 2.5), PINK, MODAL_BG.mix(PINK, 0.2));
    let mut ty = ly + 46.0;
    for line in wrap(&prompt.body, HELP_STYLE, 640.0, 6) {
        text_mid(c, MODAL_X, ty, &line, HELP_STYLE, WHITE);
        ty += HELP_STEP;
    }
    draw_footer_items(c, view);
}
