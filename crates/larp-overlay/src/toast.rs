//! A new achievement, said for a few seconds at an edge of the picture, in the look of the advanced settings.

use crate::settings::look::{INK, IVORY, PINK, PLUM_BL, PLUM_BR, PLUM_TL, PLUM_TR, WHITE};
use crate::text::{Face, TextStyle, baseline, fit, measure};
use crate::{Canvas, Picture, Point, Rect, Size};

const HEIGHT: f32 = 112.0;
const MARK: f32 = 96.0;
const LEAN: f32 = 18.0;
const SMALL: TextStyle = TextStyle::condensed(Face::Bold, 19.0, 78);
const NAME: TextStyle = TextStyle::condensed(Face::Heading, 34.0, 76);
const ABOUT: TextStyle = TextStyle::new(Face::Regular, 19.0);

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Toast {
    /// "CONQUISTA DESBLOQUEADA", and "12 / 54" at its right.
    pub heading: String,
    pub count: String,
    pub name: String,
    pub about: String,
}

impl Toast {
    /// In units of a 1920 x 1080 picture.
    pub fn size(&self) -> Size {
        let widest = [(&self.name, NAME), (&self.about, ABOUT)].map(|(text, style)| measure(text, style)).into_iter().fold(0.0, f32::max);
        let first = measure(&self.heading, SMALL) + 40.0 + measure(&self.count, SMALL);
        Size::new((MARK + LEAN + 14.0 + widest.max(first) + 28.0).clamp(480.0, 860.0), HEIGHT)
    }

    pub fn draw(&self, scale: f32) -> Picture {
        let size = self.size();
        let mut c = Canvas::plum_backdrop(size, scale, 94, PLUM_TL, PLUM_BL, PLUM_TR, PLUM_BR);
        c.polygon(&[Point::new(0.0, 0.0), Point::new(MARK + LEAN, 0.0), Point::new(MARK, HEIGHT), Point::new(0.0, HEIGHT)], PINK);
        cup(&mut c, Point::new(MARK / 2.0 + 3.0, HEIGHT / 2.0));
        let left = MARK + LEAN + 14.0;
        let right = size.width - 28.0;
        c.text(Point::new(left, baseline(26.0, SMALL)), &self.heading, SMALL, PINK);
        c.text(Point::new(right - measure(&self.count, SMALL), baseline(26.0, SMALL)), &self.count, SMALL, IVORY);
        c.text(Point::new(left, baseline(56.0, NAME)), &fit(&self.name, NAME, right - left), NAME, WHITE);
        c.text(Point::new(left, baseline(87.0, ABOUT)), &fit(&self.about, ABOUT, right - left), ABOUT, IVORY);
        c.finish(8.0)
    }
}

/// A cup, about 52 units high.
fn cup(c: &mut Canvas, at: Point) {
    let p = |x: f32, y: f32| Point::new(at.x + x, at.y + y);
    c.line(&[p(-15.0, -18.0), p(-25.0, -18.0), p(-23.0, -5.0), p(-12.0, 1.0)], 4.0, INK);
    c.line(&[p(15.0, -18.0), p(25.0, -18.0), p(23.0, -5.0), p(12.0, 1.0)], 4.0, INK);
    c.polygon(&[p(-17.0, -26.0), p(17.0, -26.0), p(15.0, -5.0), p(9.0, 4.0), p(-9.0, 4.0), p(-15.0, -5.0)], INK);
    c.fill(Rect::new(at.x - 3.5, at.y + 3.0, 7.0, 13.0), INK);
    c.rounded(Rect::new(at.x - 14.0, at.y + 16.0, 28.0, 8.0), 2.0, INK);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_is_as_wide_as_its_words_within_bounds() {
        let toast = |name: &str| Toast { heading: "CONQUISTA DESBLOQUEADA".into(), count: "3 / 54".into(), name: name.into(), about: "Conclua o capítulo 2.".into() };
        assert_eq!(toast("Trust").size().width, 480.0);
        assert_eq!(toast(&"W".repeat(90)).size().width, 860.0);
        let picture = toast("Vice City, Baby!").draw(2.0);
        assert_eq!((picture.width, picture.height), (960, 224));
        assert_eq!(picture.pixels.len(), 960 * 224);
    }
}
