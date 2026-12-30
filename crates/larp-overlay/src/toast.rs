//! A new achievement, said for a few seconds at an edge of the picture, in the look of the game's HUD.

use crate::hud::{self, CORNER, PINK, PLATE, SOFT, WHITE};
use crate::text::{Face, TextStyle, baseline, fit, measure};
use crate::{Canvas, Picture, Point, Size};

const HEIGHT: f32 = 112.0;
const MARK: f32 = 96.0;
const SMALL: TextStyle = TextStyle::new(Face::HudBold, 16.0);
const NAME: TextStyle = TextStyle::new(Face::HudBold, 29.0);
const ABOUT: TextStyle = TextStyle::new(Face::Hud, 18.0);

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Toast {
    /// "CONQUISTA DESBLOQUEADA", and "12 / 54" at its right.
    pub heading: String,
    pub count: String,
    pub name: String,
    pub about: String,
    /// So much of all there is, for the rim of the disc.
    pub part: f32,
}

impl Toast {
    /// In units of a 1920 x 1080 picture.
    pub fn size(&self) -> Size {
        let widest = [(&self.name, NAME), (&self.about, ABOUT)].map(|(text, style)| measure(text, style)).into_iter().fold(0.0, f32::max);
        let first = measure(&self.heading, SMALL) + 40.0 + measure(&self.count, SMALL);
        Size::new((MARK + 8.0 + widest.max(first) + 28.0).clamp(480.0, 860.0), HEIGHT)
    }

    pub fn draw(&self, scale: f32) -> Picture {
        let size = self.size();
        let mut c = Canvas::panel(size, scale, PLATE, 86);
        let at = Point::new(MARK / 2.0 + 4.0, HEIGHT / 2.0);
        hud::gauge(&mut c, at, 40.0, self.part, PINK);
        cup(&mut c, at);
        let left = MARK + 8.0;
        let right = size.width - 28.0;
        c.text(Point::new(left, baseline(26.0, SMALL)), &self.heading, SMALL, PINK);
        c.text(Point::new(right - measure(&self.count, SMALL), baseline(26.0, SMALL)), &self.count, SMALL, SOFT);
        c.text(Point::new(left, baseline(56.0, NAME)), &fit(&self.name, NAME, right - left), NAME, WHITE);
        c.text(Point::new(left, baseline(87.0, ABOUT)), &fit(&self.about, ABOUT, right - left), ABOUT, SOFT);
        c.finish(CORNER)
    }
}

/// A cup, about 38 units high.
fn cup(c: &mut Canvas, at: Point) {
    let p = |x: f32, y: f32| Point::new(at.x + x * 0.72, at.y + 1.0 + y * 0.72);
    c.line(&[p(-15.0, -18.0), p(-25.0, -18.0), p(-23.0, -5.0), p(-12.0, 1.0)], 2.9, PINK);
    c.line(&[p(15.0, -18.0), p(25.0, -18.0), p(23.0, -5.0), p(12.0, 1.0)], 2.9, PINK);
    c.polygon(&[p(-17.0, -26.0), p(17.0, -26.0), p(15.0, -5.0), p(9.0, 4.0), p(-9.0, 4.0), p(-15.0, -5.0)], PINK);
    c.polygon(&[p(-3.5, 3.0), p(3.5, 3.0), p(3.5, 17.0), p(-3.5, 17.0)], PINK);
    c.polygon(&[p(-14.0, 16.0), p(14.0, 16.0), p(14.0, 24.0), p(-14.0, 24.0)], PINK);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_is_as_wide_as_its_words_within_bounds() {
        let toast = |name: &str| Toast { heading: "CONQUISTA DESBLOQUEADA".into(), count: "3 / 54".into(), name: name.into(), about: "Conclua o capítulo 2.".into(), part: 0.1 };
        assert_eq!(toast("Trust").size().width, 480.0);
        assert_eq!(toast(&"W".repeat(90)).size().width, 860.0);
        let picture = toast("Vice City, Baby!").draw(2.0);
        assert_eq!((picture.width, picture.height), (960, 224));
        assert_eq!(picture.pixels.len(), 960 * 224);
    }
}
