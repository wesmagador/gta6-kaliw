//! Coordinates for the full-screen 1920 x 1080 GTA VI pause-menu layout.
//! Drawing and pointer hit-testing share every rectangle and text metric.

use super::{Control, InputPrompt, Row, Screen, Setting, SettingsView, Target, SIZE};
use crate::text::{fit, measure, wrap, Face, TextStyle};
use crate::{Point, Rect};

// Palette matching GTA VI's native Pause Menu / Settings screen.
pub(crate) const PLUM_TL: crate::Rgb = crate::Rgb([0x5A, 0x2E, 0x63]);
pub(crate) const PLUM_BL: crate::Rgb = crate::Rgb([0x45, 0x24, 0x56]);
pub(crate) const PLUM_TR: crate::Rgb = crate::Rgb([0x92, 0x4D, 0x8A]);
pub(crate) const PLUM_BR: crate::Rgb = crate::Rgb([0x5B, 0x25, 0x65]);
pub(super) const MODAL_BG: crate::Rgb = crate::Rgb([0x72, 0x3A, 0x60]);
pub(crate) const WHITE: crate::Rgb = crate::Rgb([0xFF, 0xFF, 0xFF]);
pub(crate) const IVORY: crate::Rgb = crate::Rgb([0xFB, 0xF3, 0xED]);
pub(super) const LILAC: crate::Rgb = crate::Rgb([0xD5, 0xA2, 0xD4]);
pub(crate) const INK: crate::Rgb = crate::Rgb([0x24, 0x00, 0x38]);
pub(crate) const PINK: crate::Rgb = crate::Rgb([0xFD, 0x74, 0xAF]);
pub(crate) const DIM: crate::Rgb = crate::Rgb([0xB8, 0x9C, 0xC0]);

// Typography matching condensed uppercase display headings + clean body text.
pub(super) const TITLE_STYLE: TextStyle = TextStyle::condensed(Face::Heading, 32.0, 74);
pub(super) const TAB_STYLE: TextStyle = TextStyle::condensed(Face::Bold, 19.5, 75);
pub(super) const HEADING_STYLE: TextStyle = TextStyle::condensed(Face::Heading, 26.0, 76);
pub(super) const INFO_TITLE_STYLE: TextStyle = TextStyle::condensed(Face::Heading, 28.0, 76);
pub(super) const LABEL_STYLE: TextStyle = TextStyle::new(Face::Regular, 22.0);
pub(super) const VALUE_STYLE: TextStyle = TextStyle::new(Face::SemiBold, 20.5);
pub(super) const COUNT_STYLE: TextStyle = TextStyle::new(Face::Regular, 19.5);
pub(super) const NOTE_STYLE: TextStyle = TextStyle::new(Face::Regular, 18.0);
pub(super) const HELP_STYLE: TextStyle = TextStyle::new(Face::Regular, 21.0);
pub(super) const HELP_BOLD: TextStyle = TextStyle::new(Face::Bold, 21.0);
pub(super) const HELP_SMALL: TextStyle = TextStyle::new(Face::Regular, 19.0);
pub(super) const TAG_STYLE: TextStyle = TextStyle::new(Face::SemiBold, 14.5);
pub(super) const BADGE_STYLE: TextStyle = TextStyle::condensed(Face::Bold, 16.0, 82);
pub(super) const FOOT_STYLE: TextStyle = TextStyle::condensed(Face::Bold, 21.5, 76);
pub(super) const MODAL_TITLE_STYLE: TextStyle = TextStyle::condensed(Face::Heading, 64.0, 74);

// Reference layout (1920 x 1080).
pub(super) const HEADER_X: f32 = 33.0;
pub(super) const HEADER_Y: f32 = 42.0;

pub(super) const TAB_Y0: f32 = 77.0;
pub(super) const TAB_Y1: f32 = 113.0;
pub(super) const TAB_ROOM_X0: f32 = 78.0;
pub(super) const TAB_ROOM_X1: f32 = 1120.0;
pub(super) const TAB_PAD_X: f32 = 13.0;
pub(super) const TAB_GAP: f32 = 6.0;
pub(super) const TAB_SLANT: f32 = 7.0;
pub(super) const PREV_BADGE: Rect = Rect::new(31.0, 82.0, 34.0, 26.0);

pub(super) const LIST_X0: f32 = 33.0;
pub(super) const LIST_X1: f32 = 970.0;
pub(super) const LIST_TOP: f32 = 171.0;
pub(super) const LIST_BOTTOM: f32 = 850.0;
pub(super) const LIST: Rect = Rect::new(LIST_X0, LIST_TOP, LIST_X1 - LIST_X0, LIST_BOTTOM - LIST_TOP);
pub(super) const ROW_HEIGHT: f32 = 66.0;
pub(super) const HEADING_HEIGHT: f32 = 62.0;
pub(super) const HEADING_GAP: f32 = 28.0;
pub(super) const NOTE_HEIGHT: f32 = 26.0;
pub(super) const RULE_X1: f32 = 950.0;
pub(super) const LABEL_X: f32 = LIST_X0 + 18.0;
pub(super) const DOT_X: f32 = LIST_X0 + 7.5;
pub(super) const DOT_RADIUS: f32 = 3.5;

pub(super) const SCROLL_X0: f32 = 978.0;
pub(super) const SCROLL_W: f32 = 7.0;
pub(super) const TRACK: Rect = Rect::new(SCROLL_X0 - 6.0, LIST_TOP, SCROLL_W + 12.0, LIST_BOTTOM - LIST_TOP);
pub(super) const COUNTER_Y: f32 = 884.0;

pub(super) const CONTROL_RIGHT: f32 = 950.0;
pub(super) const STEP_ARROW_W: f32 = 30.0;
pub(super) const SWITCH_W: f32 = 54.0;
pub(super) const SWITCH_H: f32 = 28.0;
pub(super) const SLIDER_W: f32 = 176.0;
pub(super) const SLIDER_H: f32 = 28.0;
pub(super) const SLIDER_KNOB_R: f32 = 9.0;
pub(super) const BUTTON_H: f32 = 40.0;

pub(super) const INFO_X0: f32 = 1182.0;
pub(super) const INFO_X1: f32 = 1869.0;
pub(super) const INFO_W: f32 = INFO_X1 - INFO_X0;
pub(super) const INFO_LINE_Y: f32 = LIST_TOP + 59.0;
pub(super) const HELP_STEP: f32 = 33.0;
pub(super) const OPTION_STEP: f32 = 35.0;
pub(super) const OPTION_MAX_VISIBLE: usize = 8;
pub(super) const INFO_MAX_Y: f32 = 965.0;

pub(super) const FOOT_Y: f32 = 1036.0;
pub(super) const FOOT_RIGHT: f32 = 1884.0;
pub(super) const FOOT_GAP: f32 = 34.0;

pub(super) const MODAL_X: f32 = 480.0;
pub(super) const MODAL_TITLE_Y: f32 = 448.0;

pub(super) struct TabStrip {
    pub rects: Vec<Rect>,
    pub shift: f32,
    pub row_len: f32,
    pub next_badge: Rect,
}

impl TabStrip {
    pub fn new(view: &SettingsView) -> Self {
        let mut rects = Vec::with_capacity(view.tabs.len());
        let mut x = 0.0;
        for name in &view.tabs {
            let label = name.to_uppercase();
            let w = measure(&label, TAB_STYLE) + 2.0 * TAB_PAD_X;
            rects.push(Rect::new(x, TAB_Y0, w, TAB_Y1 - TAB_Y0));
            x += w + TAB_GAP;
        }
        let row_len = (x - TAB_GAP).max(0.0);
        let room = TAB_ROOM_X1 - TAB_ROOM_X0;
        let fade = 56.0;
        let active = view.tab.min(rects.len().saturating_sub(1));
        let shift = if let Some(r) = rects.get(active) {
            let extra = if active + 1 < rects.len() { fade } else { 0.0 };
            (r.right() + extra - room).max(0.0).min((row_len - room).max(0.0))
        } else {
            0.0
        };
        let next_x = (TAB_ROOM_X0 + row_len.min(room) + 18.0).min(TAB_ROOM_X1 + 18.0);
        let next_badge = Rect::new(next_x, 82.0, 34.0, 26.0);
        Self { rects, shift, row_len, next_badge }
    }

    pub fn screen_rect(&self, index: usize) -> Option<Rect> {
        let r = self.rects.get(index)?;
        Some(Rect::new(TAB_ROOM_X0 + r.x - self.shift, r.y, r.width, r.height))
    }
}

pub(super) struct List {
    rows: Vec<Line>,
    pub most: f32,
    pub scroll: f32,
    pub content_end: f32,
}

pub(super) struct Line {
    rect: Rect,
    reveal_from: usize,
    pub notes: Vec<String>,
    pub title_y: f32,
    pub note_y: f32,
}

impl List {
    pub fn new(view: &SettingsView) -> Self {
        let mut top = 0.0;
        let mut rows = Vec::with_capacity(view.rows.len());
        let mut reveal_from = 0;
        for (index, row) in view.rows.iter().enumerate() {
            if index > 0 && matches!(view.rows[index - 1], Row::Setting(_)) {
                reveal_from = index;
            }
            let mut notes = Vec::new();
            let (mut title_y, mut note_y) = (0.0, 0.0);
            let height = match row {
                Row::Setting(_) => ROW_HEIGHT,
                Row::Heading { major, note, .. } => {
                    if index > 0 {
                        top += HEADING_GAP;
                    }
                    let extra = if *major { 12.0 } else { 0.0 };
                    top += extra;
                    title_y = 33.0;
                    note_y = HEADING_HEIGHT - 8.0;
                    let mut h = HEADING_HEIGHT;
                    if let Some(note) = note {
                        notes = wrap(note, NOTE_STYLE, LIST.width - 24.0, 4);
                        h = note_y + notes.len() as f32 * NOTE_HEIGHT + 10.0;
                    }
                    h
                }
            };
            let rect = Rect::new(LIST_X0, top, LIST.width, height);
            rows.push(Line { rect, reveal_from, notes, title_y, note_y });
            top = rect.bottom();
        }
        let most = (top - LIST.height).max(0.0);
        Self { rows, most, scroll: view.scroll.clamp(0.0, most), content_end: top }
    }

    pub fn visible_rows(&self) -> impl Iterator<Item = (usize, Rect, &Line)> {
        self.rows
            .iter()
            .enumerate()
            .skip_while(|(_, line)| line.rect.bottom() <= self.scroll)
            .take_while(|(_, line)| line.rect.y < self.scroll + LIST.height)
            .map(|(i, line)| (i, Rect { y: LIST.y + line.rect.y - self.scroll, ..line.rect }, line))
    }

    pub fn scroll_to(&self, index: usize) -> f32 {
        let Some(line) = self.rows.get(index) else { return self.scroll };
        if line.reveal_from == 0 {
            return 0.0;
        }
        let top = self.rows[line.reveal_from].rect.y;
        let bottom = line.rect.bottom() - LIST.height;
        self.scroll.min(top).max(bottom).clamp(0.0, self.most)
    }

    pub fn thumb(&self) -> Option<Rect> {
        if self.most <= 0.0 {
            return None;
        }
        let total = self.content_end.max(LIST.height);
        let h = (LIST.height * LIST.height / total).max(36.0);
        let y = LIST.y + (self.scroll / self.most) * (LIST.height - h);
        Some(Rect::new(SCROLL_X0, y, SCROLL_W, h))
    }

    pub fn scroll_at(&self, at: Point) -> f32 {
        let Some(thumb) = self.thumb() else { return 0.0 };
        let first = LIST.y + thumb.height / 2.0;
        let last = LIST.bottom() - thumb.height / 2.0;
        if last <= first {
            return 0.0;
        }
        ((at.y - first) / (last - first)).clamp(0.0, 1.0) * self.most
    }
}

pub(super) struct StepperHit {
    pub previous: Rect,
    pub next: Rect,
    pub right_of_count: f32,
}

pub(super) fn stepper_hit(middle: f32) -> StepperHit {
    let h = 48.0;
    let y = middle - h / 2.0;
    let next = Rect::new(CONTROL_RIGHT - STEP_ARROW_W, y, STEP_ARROW_W, h);
    let previous = Rect::new(next.x - 4.0 - STEP_ARROW_W, y, STEP_ARROW_W, h);
    StepperHit { previous, next, right_of_count: previous.x - 12.0 }
}

pub(super) fn control_rect(control: &Control, middle: f32) -> Rect {
    let place = |right: f32, w: f32, h: f32| Rect::new(right - w, middle - h / 2.0, w, h);
    match control {
        Control::Switch(_) => place(CONTROL_RIGHT, SWITCH_W, SWITCH_H),
        Control::Slider { .. } => place(CONTROL_RIGHT - measure("4000 nits", VALUE_STYLE).ceil() - 16.0, SLIDER_W, SLIDER_H),
        Control::Key { text, .. } => place(CONTROL_RIGHT, (measure(text, VALUE_STYLE) + 32.0).clamp(140.0, 320.0), BUTTON_H),
        Control::Button(text) => place(CONTROL_RIGHT, (measure(text, VALUE_STYLE) + 36.0).clamp(140.0, 360.0), BUTTON_H),
        Control::Stepper { .. } => {
            let hit = stepper_hit(middle);
            Rect::new(hit.previous.x, middle - 24.0, CONTROL_RIGHT - hit.previous.x, 48.0)
        }
        Control::Fixed(value) => {
            let w = measure(value, VALUE_STYLE).min(300.0);
            place(CONTROL_RIGHT, w, BUTTON_H)
        }
    }
}

pub(super) fn slider_value_rect(track: Rect) -> Rect {
    let x = track.right() + 14.0;
    Rect::new(x, track.y, CONTROL_RIGHT - x, track.height)
}

pub(super) fn slider_fraction(rect: Rect, x: f32) -> f32 {
    let start = rect.x + SLIDER_KNOB_R;
    let travel = (rect.width - 2.0 * SLIDER_KNOB_R).max(0.0);
    if travel > 0.0 {
        ((x - start) / travel).clamp(0.0, 1.0)
    } else {
        0.0
    }
}

pub(super) fn stepper_value_width(count: usize) -> f32 {
    let sample = format!("{} / {}", count.max(1), count.max(1));
    measure(&sample, COUNT_STYLE) + 18.0
}

pub(super) struct LabelInfo {
    pub text: String,
    pub tag: Option<Rect>,
}

pub(super) fn row_label(setting: &Setting, middle: f32) -> LabelInfo {
    let right_limit = match &setting.control {
        Control::Stepper { value, count, .. } => {
            let hit = stepper_hit(middle);
            hit.right_of_count - stepper_value_width(*count) - measure(value, VALUE_STYLE).min(240.0) - 24.0
        }
        Control::Switch(on) => {
            let text = if *on { "ativado" } else { "desativado" };
            CONTROL_RIGHT - SWITCH_W - 16.0 - measure(text, VALUE_STYLE) - 24.0
        }
        Control::Slider { .. } => control_rect(&setting.control, middle).x - 24.0,
        Control::Key { .. } | Control::Button(_) | Control::Fixed(_) => {
            control_rect(&setting.control, middle).x - 24.0
        }
    };
    let max_room = (right_limit - LABEL_X).max(160.0);
    let tag_w = setting
        .tag
        .as_ref()
        .map(|s| (measure(&s.text, TAG_STYLE) + 18.0).min(180.0));
    let reserve = tag_w.map_or(0.0, |w| w + 12.0);
    let text = fit(&setting.label, LABEL_STYLE, (max_room - reserve).max(80.0));
    let tag = tag_w.map(|w| {
        let tx = (LABEL_X + measure(&text, LABEL_STYLE) + 12.0).min(right_limit - w);
        Rect::new(tx.max(LABEL_X), middle - 12.0, w, 24.0)
    });
    LabelInfo { text, tag }
}

pub(super) struct InfoLayout {
    pub title: Vec<String>,
    pub notice: Vec<String>,
    pub about: Vec<String>,
    pub options_header_y: Option<f32>,
    pub default_y: Option<f32>,
    pub option_rects: Vec<(usize, Rect)>,
    pub more_above: bool,
    pub more_below: bool,
    pub vram_y: Option<f32>,
    pub apply_y: Option<f32>,
    pub footnote_y: Option<f32>,
    pub title_y: f32,
    pub line_y: f32,
    pub notice_y: f32,
    pub about_y: f32,
}

impl InfoLayout {
    pub fn new(view: &SettingsView) -> Self {
        let info = &view.info;
        let title = wrap(&info.title.to_uppercase(), INFO_TITLE_STYLE, INFO_W, 2);
        let title_y = LIST_TOP + 33.0;
        let line_y = if title.len() > 1 { LIST_TOP + 92.0 } else { INFO_LINE_Y };
        let mut y = line_y + 38.0;

        let notice = info
            .notice
            .as_deref()
            .map(|n| wrap(n, HELP_STYLE, INFO_W, 5))
            .unwrap_or_default();
        let notice_y = y;
        if !notice.is_empty() {
            y += notice.len() as f32 * HELP_STEP + 14.0;
        }

        let about = wrap(&info.about, HELP_STYLE, INFO_W, 6);
        let about_y = y;
        if !about.is_empty() {
            y += about.len() as f32 * HELP_STEP + 18.0;
        }

        if view.screen != Screen::Settings {
            y += info.facts.len() as f32 * 45.0 + 24.0;
        }
        let mut options_header_y = None;
        let mut default_y = None;
        let mut option_rects = Vec::new();
        let mut more_above = false;
        let mut more_below = false;
        if !info.options.is_empty() {
            options_header_y = Some(y);
            y += 38.0;
            if info.default_label.is_some() {
                default_y = Some(y);
                y += 34.0;
            }
            let total = info.options.len();
            let active = info.options.iter().position(|(_, cur)| *cur).unwrap_or(0);
            let count = total.min(OPTION_MAX_VISIBLE);
            let start = active.saturating_sub(count / 2).min(total.saturating_sub(count));
            let end = (start + count).min(total);
            more_above = start > 0;
            more_below = end < total;
            for idx in start..end {
                if y + 20.0 > INFO_MAX_Y - 120.0 {
                    more_below = true;
                    break;
                }
                option_rects.push((idx, Rect::new(INFO_X0, y - 17.0, INFO_W, 32.0)));
                y += OPTION_STEP;
            }
            y += 14.0;
        }

        let apply_lines = info.apply_note.as_deref().map_or(0, |s| wrap(s, HELP_SMALL, INFO_W, 2).len());
        let footnote_lines = info.footnote.as_deref().map_or(0, |s| wrap(s, HELP_SMALL, INFO_W, 3).len());
        let footer_reserve = (apply_lines as f32 * 28.0)
            + (footnote_lines as f32 * 28.0)
            + if apply_lines > 0 && footnote_lines > 0 { 10.0 } else { 0.0 };

        let mut apply_y = None;
        let mut footnote_y = None;
        if apply_lines > 0 {
            apply_y = Some(y);
            y += apply_lines as f32 * 28.0 + 10.0;
        }
        if footnote_lines > 0 {
            footnote_y = Some(y);
            y += footnote_lines as f32 * 28.0 + 14.0;
        }

        let vram_y = (view.vram.is_some() && y + 74.0 <= INFO_MAX_Y + 4.0).then_some(y.max(INFO_MAX_Y - 76.0).min(INFO_MAX_Y - 68.0));
        let _ = footer_reserve;

        Self {
            title,
            notice,
            about,
            options_header_y,
            default_y,
            option_rects,
            more_above,
            more_below,
            vram_y,
            apply_y,
            footnote_y,
            title_y,
            line_y,
            notice_y,
            about_y,
        }
    }
}

/// A footer button's clickable rectangle and layout metrics.
pub(super) struct FooterItem {
    pub target: Target,
    pub label: &'static str,
    pub key: FooterKey,
    pub rect: Rect,
    pub label_x: f32,
    pub glyph_cx: f32,
    pub glyph_w: f32,
}

#[derive(Clone, Copy)]
pub(super) enum FooterKey {
    ResetTab,
    Reset,
    Tab,
    Select,
    Back,
}

pub(super) fn footer_badge_text(key: FooterKey, prompt: InputPrompt) -> &'static str {
    match (prompt, key) {
        (InputPrompt::PlayStation, FooterKey::ResetTab) => "△",
        (InputPrompt::PlayStation, FooterKey::Reset) => "□",
        (InputPrompt::PlayStation, FooterKey::Tab) => "L1 / R1",
        (InputPrompt::PlayStation, FooterKey::Select) => "✕",
        (InputPrompt::PlayStation, FooterKey::Back) => "○",
        (InputPrompt::Xbox, FooterKey::ResetTab) => "Y",
        (InputPrompt::Xbox, FooterKey::Reset) => "X",
        (InputPrompt::Xbox, FooterKey::Tab) => "LB / RB",
        (InputPrompt::Xbox, FooterKey::Select) => "A",
        (InputPrompt::Xbox, FooterKey::Back) => "B",
        (InputPrompt::KeyboardMouse, FooterKey::ResetTab) => "F",
        (InputPrompt::KeyboardMouse, FooterKey::Reset) => "DEL",
        (InputPrompt::KeyboardMouse, FooterKey::Tab) => "Q / E",
        (InputPrompt::KeyboardMouse, FooterKey::Select) => "ENTER",
        (InputPrompt::KeyboardMouse, FooterKey::Back) => "ESC",
    }
}

pub(super) fn footer_items(view: &SettingsView) -> Vec<FooterItem> {
    let entries: Vec<(Target, &'static str, FooterKey)> = if view.ask_reset.is_some() {
        vec![
            (Target::ConfirmSelection, "SIM", FooterKey::Select),
            (Target::CancelReset, "NÃO", FooterKey::Back),
        ]
    } else if view.screen == Screen::Online {
        // Nothing to pick: VI:MP is missing, or no server answered.
        if !view.rows.iter().any(|row| matches!(row, Row::Setting(_))) {
            return place_footer(view, vec![
                (Target::Reset, "ATUALIZAR", FooterKey::Reset),
                (Target::NextTab, "TROCAR ABA", FooterKey::Tab),
                (Target::Close, "VOLTAR", FooterKey::Back),
            ]);
        }
        let servers = view.tab == 0;
        vec![
            (Target::Reset, if servers { "ATUALIZAR" } else { "RESTAURAR PADRÃO" }, FooterKey::Reset),
            (Target::NextTab, "TROCAR ABA", FooterKey::Tab),
            (Target::ConfirmSelection, if servers { "ENTRAR" } else { "ALTERAR" }, FooterKey::Select),
            (Target::Close, "VOLTAR", FooterKey::Back),
        ]
    } else if view.screen == Screen::Mods {
        let mut actions = Vec::new();
        if view.tab == 2 {
            actions.push((Target::Reset, "LIMPAR ATALHO", FooterKey::Reset));
        }
        actions.extend([
            (Target::NextTab, "TROCAR ABA", FooterKey::Tab),
            (Target::ConfirmSelection, if view.tab == 0 { "ATIVAR / DESATIVAR" } else { "ATRIBUIR" }, FooterKey::Select),
            (Target::Close, "VOLTAR", FooterKey::Back),
        ]);
        actions
    } else {
        vec![
            (Target::ResetTab, "REDEFINIR ABA", FooterKey::ResetTab),
            (Target::Reset, "RESTAURAR PADRÃO", FooterKey::Reset),
            (Target::NextTab, "TROCAR ABA", FooterKey::Tab),
            (Target::ConfirmSelection, "SELECIONAR", FooterKey::Select),
            (Target::Close, "VOLTAR", FooterKey::Back),
        ]
    };
    place_footer(view, entries)
}

fn place_footer(view: &SettingsView, entries: Vec<(Target, &'static str, FooterKey)>) -> Vec<FooterItem> {
    let mut out = Vec::with_capacity(entries.len());
    let mut right = FOOT_RIGHT;
    for (target, label, key) in entries.into_iter().rev() {
        let badge = footer_badge_text(key, view.prompt);
        let is_round = view.prompt != InputPrompt::KeyboardMouse && !matches!(key, FooterKey::Tab);
        let glyph_w = if is_round {
            30.0
        } else {
            (measure(badge, BADGE_STYLE) + 16.0).max(32.0)
        };
        let label_w = measure(label, FOOT_STYLE);
        let total = label_w + 10.0 + glyph_w;
        let x0 = right - total;
        let rect = Rect::new(x0 - 6.0, FOOT_Y - 22.0, total + 12.0, 44.0);
        out.push(FooterItem {
            target,
            label,
            key,
            rect,
            label_x: x0,
            glyph_cx: right - glyph_w / 2.0,
            glyph_w,
        });
        right = x0 - FOOT_GAP;
    }
    out.reverse();
    out
}

pub(super) fn target(view: &SettingsView, at: Point) -> Option<Target> {
    if at.x < 0.0 || at.y < 0.0 || at.x > SIZE.width || at.y > SIZE.height {
        return None;
    }
    for item in footer_items(view) {
        if item.rect.contains(at) {
            return Some(item.target);
        }
    }
    if view.ask_reset.is_some() {
        return None;
    }
    let strip = TabStrip::new(view);
    if PREV_BADGE.contains(at) {
        return Some(Target::PrevTab);
    }
    if strip.next_badge.contains(at) {
        return Some(Target::NextTab);
    }
    if at.y >= TAB_Y0 - 4.0 && at.y <= TAB_Y1 + 4.0 && at.x >= TAB_ROOM_X0 && at.x <= TAB_ROOM_X1 {
        for i in 0..strip.rects.len() {
            if let Some(r) = strip.screen_rect(i) && r.contains(at) {
                return Some(Target::Tab(i));
            }
        }
    }
    if at.x >= INFO_X0 && !view.info.options.is_empty() {
        let info = InfoLayout::new(view);
        for (idx, rect) in info.option_rects {
            if rect.contains(at) {
                return Some(Target::OptionChoice(idx));
            }
        }
    }
    if !LIST.contains(at) && !TRACK.contains(at) {
        return None;
    }
    let list = List::new(view);
    if TRACK.contains(at) && list.most > 0.0 {
        return Some(Target::Scrollbar(list.scroll_at(at)));
    }
    let (i, row, _) = list.visible_rows().find(|(_, rect, _)| rect.contains(at))?;
    let Row::Setting(setting) = &view.rows[i] else { return None };
    let mid = row.center().y;
    match setting.control {
        Control::Stepper { index, count, .. } => {
            let hit = stepper_hit(mid);
            if index > 0 && hit.previous.contains(at) {
                return Some(Target::Previous(i));
            }
            if index + 1 < count && hit.next.contains(at) {
                return Some(Target::Next(i));
            }
        }
        Control::Switch(_) => {
            let rect = control_rect(&setting.control, mid);
            if rect.contains(at) {
                return Some(Target::Switch(i));
            }
        }
        Control::Slider { .. } => {
            let rect = control_rect(&setting.control, mid);
            let hit = Rect::new(rect.x - 8.0, rect.y - 6.0, rect.width + 16.0, rect.height + 12.0);
            if hit.contains(at) {
                return Some(Target::Slider(i, slider_fraction(rect, at.x)));
            }
        }
        Control::Key { .. } | Control::Button(_) => {
            let rect = control_rect(&setting.control, mid);
            if rect.contains(at) {
                return Some(Target::Press(i));
            }
        }
        Control::Fixed(_) => {}
    }
    Some(Target::Row(i))
}
