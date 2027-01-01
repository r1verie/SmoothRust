//! The colours of the text: those of our windows, and sixteen that go with them.
use alacritty_terminal::term::color::Colors;
use alacritty_terminal::vte::ansi::{Color, NamedColor, Rgb};
use winrust_common::style::{mix, pal, rgb};

/// Black, red, green, yellow, blue, magenta, cyan and white, then the bright ones.
const DARK: [u32; 16] = [
    rgb(58, 61, 72), rgb(240, 98, 104), rgb(126, 200, 110), rgb(229, 190, 105), rgb(97, 160, 245), rgb(198, 125, 235), rgb(84, 190, 200), rgb(205, 209, 218),
    rgb(112, 118, 134), rgb(255, 130, 134), rgb(155, 225, 135), rgb(250, 215, 130), rgb(135, 185, 255), rgb(218, 155, 250), rgb(115, 218, 226), rgb(245, 247, 250),
];
/// White stays readable on a white window: it is a grey there.
const LIGHT: [u32; 16] = [
    rgb(42, 44, 52), rgb(200, 40, 50), rgb(50, 130, 50), rgb(160, 100, 0), rgb(20, 95, 205), rgb(150, 40, 165), rgb(0, 125, 140), rgb(120, 123, 132),
    rgb(95, 98, 108), rgb(220, 60, 70), rgb(60, 150, 60), rgb(180, 115, 10), rgb(45, 115, 225), rgb(170, 60, 185), rgb(10, 145, 160), rgb(70, 73, 82),
];

pub struct Look {
    pub bg: u32,
    pub text: u32,
    pub chosen: u32,
    /// What was looked for.
    pub found: u32,
    sixteen: &'static [u32; 16],
}

pub fn look() -> Look {
    let p = pal();
    let light = (p.bg & 255) + (p.bg >> 8 & 255) + (p.bg >> 16 & 255) > 380;
    Look { bg: p.bg, text: p.text, chosen: mix(p.bg, p.accent, 0.38), found: mix(p.bg, rgb(235, 170, 40), if light { 0.45 } else { 0.38 }), sixteen: if light { &LIGHT } else { &DARK } }
}

impl Look {
    /// The colour with this number, when no program has changed it.
    pub fn numbered(&self, i: usize) -> u32 {
        match i {
            0..16 => self.sixteen[i],
            16..232 => {
                let part = |n: usize| if n == 0 { 0 } else { (55 + 40 * n) as u8 };
                let i = i - 16;
                rgb(part(i / 36), part(i / 6 % 6), part(i % 6))
            }
            232..=255 => { let v = (8 + 10 * (i - 232)) as u8; rgb(v, v, v) }
            257 => self.bg,
            259..=266 => mix(self.bg, self.sixteen[i - 259], 0.66),
            268 => mix(self.bg, self.text, 0.66),
            _ => self.text, // the text, its bright form and the cursor
        }
    }
    pub fn of(&self, c: Color, changed: &Colors) -> u32 {
        let i = match c {
            Color::Spec(c) => return rgb(c.r, c.g, c.b),
            Color::Indexed(i) => i as usize,
            Color::Named(n) => n as usize,
        };
        changed[i].map_or_else(|| self.numbered(i), |c| rgb(c.r, c.g, c.b))
    }
}

/// The bright one of the first eight.
pub fn bright(c: Color) -> Color {
    match c {
        Color::Named(n) if (n as usize) < 8 || n == NamedColor::Foreground => Color::Named(n.to_bright()),
        Color::Indexed(i @ 0..8) => Color::Indexed(i + 8),
        c => c,
    }
}
pub fn parts(c: u32) -> Rgb {
    Rgb { r: c as u8, g: (c >> 8) as u8, b: (c >> 16) as u8 }
}

#[test]
fn every_number_has_its_colour() {
    let l = look();
    assert_eq!((l.numbered(16), l.numbered(231), l.numbered(196)), (0, 0xFF_FFFF, 255));
    assert_eq!((l.numbered(232), l.numbered(255)), (rgb(8, 8, 8), rgb(238, 238, 238)));
    assert_eq!((l.numbered(NamedColor::Background as usize), l.numbered(NamedColor::Foreground as usize)), (l.bg, l.text));
    let mut changed = Colors::default();
    changed[1] = Some(Rgb { r: 1, g: 2, b: 3 });
    assert_eq!(l.of(Color::Indexed(1), &changed), rgb(1, 2, 3));
    assert_eq!(bright(Color::Indexed(3)), Color::Indexed(11));
    assert_eq!(bright(Color::Indexed(100)), Color::Indexed(100));
}
