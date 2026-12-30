//! What the game's own HUD looks like, for the panels that stand beside it: dark discs with a coloured sign, thin square bars, white words on a
//! smoked plate. (The bars of health, stamina and focus are 138 x 13 beside discs of 26, in a 1920 x 1080 picture.)

use crate::{Canvas, Point, Rect, Rgb};

pub const PLATE: Rgb = Rgb([0x1C, 0x1C, 0x24]);
pub const DISC: Rgb = Rgb([0x30, 0x30, 0x34]);
pub const RING: Rgb = Rgb([0x10, 0x13, 0x1A]);
pub const RULE: Rgb = Rgb([0x3B, 0x3B, 0x47]);
pub const WHITE: Rgb = Rgb([0xFF, 0xFF, 0xFF]);
pub const SOFT: Rgb = Rgb([0xC6, 0xC6, 0xD0]);
pub const PINK: Rgb = Rgb([0xF4, 0xA9, 0xC4]);
pub const AQUA: Rgb = Rgb([0x6F, 0xE8, 0xD2]);
pub const PURPLE: Rgb = Rgb([0xA0, 0x7C, 0xFF]);
pub const GREEN: Rgb = Rgb([0x90, 0xE0, 0x8A]);
pub const AMBER: Rgb = Rgb([0xFF, 0xC8, 0x57]);
pub const RED: Rgb = Rgb([0xFF, 0x5D, 0x73]);

/// The corners of a plate.
pub const CORNER: f32 = 8.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sign {
    Card,
    Chip,
    Layers,
    Stick,
}

/// A disc of the game's with a sign in it.
pub fn disc(c: &mut Canvas, at: Point, radius: f32) {
    c.circle(at, radius, RING);
    c.circle(at, radius * 0.88, DISC);
}

/// A bar as that of the player's health: `part` of it full.
pub fn bar(c: &mut Canvas, at: Rect, part: f32, colour: Rgb) {
    c.fill(at, RING);
    let inside = Rect::new(at.x + 1.0, at.y + 1.0, at.width - 2.0, at.height - 2.0);
    c.fill(inside, DISC);
    c.fill(Rect::new(inside.x, inside.y, inside.width * part.clamp(0.0, 1.0), inside.height), colour);
}

/// A disc whose rim fills clockwise from its top, as those of the player's money.
pub fn gauge(c: &mut Canvas, at: Point, radius: f32, part: f32, colour: Rgb) {
    c.circle(at, radius, DISC);
    c.circle(at, radius * 0.92, RING);
    let part = part.clamp(0.0, 1.0);
    if part > 0.0 {
        let steps = (part * 48.0).ceil().max(1.0) as usize;
        let to = |i: usize| {
            let turn = part * i as f32 / steps as f32 * std::f32::consts::TAU;
            Point::new(at.x + turn.sin() * radius * 0.84, at.y - turn.cos() * radius * 0.84)
        };
        c.line(&(0..=steps).map(to).collect::<Vec<_>>(), radius * 0.16, colour);
    }
    c.circle(at, radius * 0.74, DISC);
}

pub fn sign(c: &mut Canvas, sign: Sign, at: Point, colour: Rgb) {
    let mut fill = |x: f32, y: f32, w: f32, h: f32, colour| c.fill(Rect::new(at.x + x, at.y + y, w, h), colour);
    match sign {
        Sign::Card => {
            fill(-5.0, -3.0, 10.0, 6.0, colour);
            fill(-5.0, 3.0, 1.5, 1.5, colour);
            c.circle(Point::new(at.x + 1.0, at.y), 2.0, DISC);
        }
        Sign::Chip => {
            for n in [-2.6, -0.5, 1.6] {
                fill(n, -5.0, 1.0, 10.0, colour);
                fill(-5.0, n, 10.0, 1.0, colour);
            }
            fill(-3.6, -3.6, 7.2, 7.2, colour);
            fill(-1.7, -1.7, 3.4, 3.4, DISC);
        }
        Sign::Layers => [-4.4, -1.2, 2.0].into_iter().for_each(|y| fill(-4.6, y, 9.2, 2.2, colour)),
        Sign::Stick => {
            fill(-5.4, -2.8, 10.8, 4.2, colour);
            [-5.0, -2.4, 0.2, 2.8].into_iter().for_each(|x| fill(x, 2.1, 1.8, 1.3, colour));
        }
    }
}
