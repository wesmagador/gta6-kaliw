//! The screen before the title's own window is there: the whole monitor in
//! the look of the advanced settings, with what is being done, how far it is,
//! and what can be pressed.

use crate::settings::look::{DIM, INK, IVORY, PINK, PLUM_BL, PLUM_BR, PLUM_TL, PLUM_TR, WHITE};
use crate::text::{Face, TextStyle, baseline, measure, wrap};
use crate::{Canvas, Picture, Point, Rect, Size};

const MARGIN: f32 = 96.0;
const HEADING: TextStyle = TextStyle::condensed(Face::Heading, 72.0, 74);
const MARK: TextStyle = TextStyle::condensed(Face::Heading, 32.0, 74);
const DETAIL: TextStyle = TextStyle::new(Face::Regular, 25.0);
const STATUS: TextStyle = TextStyle::new(Face::SemiBold, 25.0);
const SMALL: TextStyle = TextStyle::new(Face::Regular, 20.0);
const PRESS: TextStyle = TextStyle::condensed(Face::Bold, 26.0, 78);
const LINE: f32 = 36.0;

/// What can be pressed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum Spot {
    #[default]
    None,
    Button,
    Close,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Loading {
    pub heading: String,
    pub detail: String,
    /// How far it is, all being one. `None`: nobody knows.
    pub part: Option<f32>,
    /// Below the bar, left and right.
    pub status: String,
    pub right: String,
    /// The button, and what comes of pressing it.
    pub button: Option<(String, String)>,
    /// What closing does. Empty: it cannot be closed now.
    pub close: String,
    /// What the pointer is over.
    pub over: Spot,
}

/// Design units on a screen of so many pixels, and how large one is.
fn room(pixels: [u32; 2]) -> (Size, f32) {
    let [w, h] = pixels.map(|n| n.max(1) as f32);
    let scale = (w / 1920.0).min(h / 1080.0).max(0.25);
    (Size::new(w / scale, h / scale), scale)
}

fn close_at(size: Size) -> Rect {
    Rect::new(size.width - MARGIN - 44.0, 64.0, 44.0, 44.0)
}

impl Loading {
    fn button_at(&self, size: Size) -> Option<Rect> {
        let (label, _) = self.button.as_ref()?;
        let width = (measure(label, PRESS) + 72.0).max(220.0);
        Some(Rect::new(size.width - MARGIN - width, size.height - 278.0, width, 62.0))
    }

    /// What a pixel of the screen belongs to.
    pub fn spot(&self, pixels: [u32; 2], at: [f32; 2]) -> Spot {
        let (size, scale) = room(pixels);
        let at = Point::new(at[0] / scale, at[1] / scale);
        if !self.close.is_empty() && close_at(size).contains(at) {
            Spot::Close
        } else if self.button_at(size).is_some_and(|r| r.contains(at)) {
            Spot::Button
        } else {
            Spot::None
        }
    }

    pub fn draw(&self, pixels: [u32; 2]) -> Picture {
        let (size, scale) = room(pixels);
        let (w, h) = (size.width, size.height);
        let mut c = Canvas::plum_backdrop(size, scale, 100, PLUM_TL, PLUM_BL, PLUM_TR, PLUM_BR);
        // Two of the menu's leaning slabs, large and faint.
        c.slanted_tab(Rect::new(w * 0.60, 0.0, 300.0, h), h * 0.18, WHITE, 0.035, true);
        c.slanted_tab(Rect::new(w * 0.78, 0.0, 130.0, h), h * 0.18, PINK, 0.06, true);

        c.text(Point::new(MARGIN, baseline(86.0, MARK)), "GRAND THEFT AUTO VI", MARK, WHITE);
        if !self.close.is_empty() {
            let rect = close_at(size);
            let over = self.over == Spot::Close;
            let m = rect.center();
            c.circle(m, 22.0, if over { PINK } else { WHITE });
            for d in [-1.0, 1.0] {
                c.line(&[Point::new(m.x - 7.0, m.y - 7.0 * d), Point::new(m.x + 7.0, m.y + 7.0 * d)], 3.0, INK);
            }
            let wide = measure(&self.close, SMALL);
            c.text(Point::new(rect.x - 18.0 - wide, baseline(m.y, SMALL)), &self.close, SMALL, if over { WHITE } else { DIM });
        }

        let button = self.button_at(size);
        let text_room = (button.map_or(w - MARGIN, |r| r.x.min(w - MARGIN - 460.0) - 60.0) - MARGIN).min(1080.0);
        let lines = wrap(&self.detail, DETAIL, text_room, 5);
        let first = h - 216.0 - LINE * lines.len() as f32;
        c.text(Point::new(MARGIN, first - 34.0), &self.heading, HEADING, WHITE);
        for (i, line) in lines.iter().enumerate() {
            c.text(Point::new(MARGIN, baseline(first + LINE * (i as f32 + 0.5), DETAIL)), line, DETAIL, IVORY);
        }

        if let (Some(rect), Some((label, then))) = (button, &self.button) {
            let over = self.over == Spot::Button;
            c.rounded(rect, 6.0, if over { PINK } else { IVORY });
            let wide = measure(label, PRESS);
            c.text(Point::new(rect.center().x - wide / 2.0, baseline(rect.center().y, PRESS)), label, PRESS, INK);
            let notes = wrap(then, SMALL, 460.0, 3);
            for (i, line) in notes.iter().rev().enumerate() {
                let x = w - MARGIN - measure(line, SMALL);
                c.text(Point::new(x, baseline(rect.y - 26.0 - 28.0 * i as f32, SMALL)), line, SMALL, DIM);
            }
        }

        let bar = Rect::new(MARGIN, h - 164.0, w - 2.0 * MARGIN, 10.0);
        c.tint_rect(bar, 5.0, WHITE, 0.22);
        if let Some(part) = self.part.filter(|p| *p > 0.0) {
            c.rounded(Rect::new(bar.x, bar.y, (bar.width * part.min(1.0)).max(10.0), bar.height), 5.0, PINK);
        }
        let y = baseline(h - 118.0, STATUS);
        c.text(Point::new(MARGIN, y), &self.status, STATUS, WHITE);
        c.text(Point::new(w - MARGIN - measure(&self.right, DETAIL), y), &self.right, DETAIL, DIM);
        c.finish(0.0)
    }
}

/// How long the rest takes, in the menu's language.
pub fn how_long(seconds: Option<u64>) -> String {
    match seconds {
        None => "Calculando o tempo restante".into(),
        Some(0..60) => "Falta menos de um minuto".into(),
        Some(n) => match n.div_ceil(60) {
            1 => "Falta cerca de 1 minuto".into(),
            n => format!("Faltam cerca de {n} minutos"),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn full() -> Loading {
        Loading {
            heading: "PREPARANDO O JOGO".into(),
            detail: "Isso acontece na primeira vez e depois de atualizações.".into(),
            part: Some(0.4),
            status: "40%".into(),
            right: how_long(Some(341)),
            button: Some(("JOGAR AGORA".into(), "O jogo pode travar um pouco em lugares novos.".into())),
            close: "Cancelar".into(),
            over: Spot::None,
        }
    }

    #[test]
    fn it_is_as_large_as_the_screen() {
        for size in [[1280, 720], [1920, 1080], [1920, 1200], [3440, 1440], [800, 600]] {
            let made = full().draw(size);
            assert_eq!([made.width, made.height], size);
            assert!(made.alpha.iter().all(|&a| a == 255), "{size:?}");
        }
    }

    #[test]
    fn what_is_drawn_can_be_pressed() {
        for size in [[1280, 720], [1920, 1080], [3440, 1440]] {
            let view = full();
            let (room, scale) = room(size);
            let middle = |r: Rect| [r.center().x * scale, r.center().y * scale];
            assert_eq!(view.spot(size, middle(close_at(room))), Spot::Close);
            assert_eq!(view.spot(size, middle(view.button_at(room).unwrap())), Spot::Button);
            assert_eq!(view.spot(size, [5.0, 5.0]), Spot::None);
            let bare = Loading { button: None, close: String::new(), ..view.clone() };
            assert_eq!(bare.spot(size, middle(close_at(room))), Spot::None);
            assert_eq!(bare.spot(size, middle(view.button_at(room).unwrap())), Spot::None);
        }
    }

    #[test]
    fn it_says_how_long() {
        assert_eq!([0, 59, 60, 61].map(|s| how_long(Some(s))),
            ["Falta menos de um minuto", "Falta menos de um minuto", "Falta cerca de 1 minuto", "Faltam cerca de 2 minutos"]);
    }
}
