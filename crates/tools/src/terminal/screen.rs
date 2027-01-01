//! The picture of the text. What is to be seen is taken from the terminal in one go, and only the lines that differ from
//! the last time are drawn: while one types that is one of them.
use super::colours::{Look, bright};
use crate::draw::{Font, fill};
use crate::gui::*;
use alacritty_terminal::{
    Term,
    event::EventListener,
    grid::Dimensions,
    index::Point,
    term::cell::Flags,
    vte::ansi::CursorShape,
};
use std::cell::RefCell;
use std::ops::RangeInclusive;
use std::ptr::null_mut;
use windows_sys::Win32::Graphics::Gdi::*;
use winrust_common::style::mix;

const BOLD: u16 = 1;
const ITALIC: u16 = 2;
const UNDER: u16 = 4;
const STRIKE: u16 = 8;
const WIDE: u16 = 16;
/// The second half of the one before.
const REST: u16 = 32;
const BAR: u16 = 64;
const LINE: u16 = 128;
const BOX: u16 = 256;
const CURSOR: u16 = BAR | LINE | BOX;

/// One place of the picture, with the colours it has in the end.
#[derive(Clone, PartialEq, Debug)]
pub struct Place {
    c: char,
    /// What is put on top of it: accents and the like.
    more: Option<Box<str>>,
    text: u32,
    bg: u32,
    how: u16,
}

/// How the cursor is now.
#[derive(Clone, Copy, PartialEq)]
pub enum Blink {
    On,
    Off,
    /// The window is not the one that is typed in.
    Away,
}

/// What `t` shows, line after line. `found`: what was looked for.
pub fn take<T: EventListener>(t: &Term<T>, look: &Look, blink: Blink, found: &[RangeInclusive<Point>], out: &mut Vec<Place>) {
    let all = t.renderable_content();
    let first = -(all.display_offset as i32);
    let cursor = all.cursor;
    out.clear();
    for it in all.display_iter {
        let (cell, flags) = (it.cell, it.cell.flags);
        let intense = flags.contains(Flags::BOLD) && !flags.contains(Flags::DIM);
        let mut text = look.of(if intense { bright(cell.fg) } else { cell.fg }, all.colors);
        let mut bg = look.of(cell.bg, all.colors);
        if flags.contains(Flags::DIM) { text = mix(bg, text, 0.62) }
        if flags.contains(Flags::INVERSE) { std::mem::swap(&mut text, &mut bg) }
        if flags.contains(Flags::HIDDEN) { text = bg }
        if found.iter().any(|f| f.contains(&it.point)) { (text, bg) = (look.text, look.found) }
        if all.selection.is_some_and(|s| s.contains(it.point)) { bg = look.chosen }
        let mut how = 0;
        for (f, h) in [(Flags::BOLD, BOLD), (Flags::ITALIC, ITALIC), (Flags::ALL_UNDERLINES, UNDER), (Flags::STRIKEOUT, STRIKE), (Flags::WIDE_CHAR, WIDE), (Flags::WIDE_CHAR_SPACER, REST)] {
            if flags.intersects(f) { how |= h }
        }
        if it.point == cursor.point && blink != Blink::Off {
            match cursor.shape {
                CursorShape::Hidden => {}
                _ if blink == Blink::Away => how |= BOX,
                CursorShape::Beam => how |= BAR,
                CursorShape::Underline => how |= LINE,
                CursorShape::HollowBlock => how |= BOX,
                CursorShape::Block => (text, bg) = (look.bg, look.text),
            }
        }
        let c = if cell.c == '\t' || cell.c.is_control() { ' ' } else { cell.c };
        let more = cell.zerowidth().filter(|z| !z.is_empty()).map(|z| z.iter().collect::<String>().into());
        out.push(Place { c, more, text, bg, how });
    }
    debug_assert!(first <= 0 && out.len() == t.columns() * t.screen_lines());
}

/// The full blocks and parts of them, in eighths of a place: left, top, right, bottom. Those of a font leave seams.
fn block(c: char) -> Option<Vec<(i32, i32, i32, i32)>> {
    let n = c as i32 - 0x2580;
    Some(match n {
        0 => vec![(0, 0, 8, 4)],
        1..=8 => vec![(0, 8 - n, 8, 8)],
        9..=15 => vec![(0, 0, 16 - n, 8)],
        16 => vec![(4, 0, 8, 8)],
        20 => vec![(0, 0, 8, 1)],
        21 => vec![(7, 0, 8, 8)],
        22..=31 => {
            // which quarters: upper left, upper right, lower left, lower right
            let which = [0b0010, 0b0001, 0b1000, 0b1011, 0b1001, 0b1110, 0b1101, 0b0100, 0b0110, 0b0111][n as usize - 22];
            let all = [(8, (0, 0, 4, 4)), (4, (4, 0, 8, 4)), (2, (0, 4, 4, 8)), (1, (4, 4, 8, 8))];
            all.iter().filter(|q| which & q.0 != 0).map(|q| q.1).collect()
        }
        _ => return None,
    })
}

/// The number of the picture of each character in a font, found out once. 0xFFFF: it has none.
type Glyphs = RefCell<Vec<u16>>;
const UNKNOWN: u16 = 0xFFFE;
const NONE: u16 = 0xFFFF;

pub struct Fonts {
    /// Plain, bold, italic and both.
    all: [(Font, Glyphs); 4],
    /// The size of one place.
    pub cell: (i32, i32),
    ascent: i32,
}

fn has_font(face: &str) -> bool {
    unsafe {
        let dc = CreateCompatibleDC(null_mut());
        let f = made(face, 16, 0);
        let old = SelectObject(dc, f.0);
        let mut name = [0u16; 64];
        GetTextFaceW(dc, 64, name.as_mut_ptr());
        SelectObject(dc, old);
        DeleteDC(dc);
        from_w(&name) == face
    }
}
fn made(face: &str, height: i32, how: u16) -> Font {
    Font(unsafe { CreateFontW(-height, 0, 0, 0, if how & BOLD != 0 { 700 } else { 400 }, (how & ITALIC != 0) as u32, 0, 0, DEFAULT_CHARSET as u32, 0, 0, CLEARTYPE_QUALITY as u32, FIXED_PITCH as u32, w(face).as_ptr()) })
}

impl Fonts {
    /// `height` of the text in pixels.
    pub fn new(height: i32) -> Fonts {
        let face = ["Cascadia Mono", "Consolas"].into_iter().find(|f| has_font(f)).unwrap_or("Courier New");
        let all = [0, BOLD, ITALIC, BOLD | ITALIC].map(|how| (made(face, height, how), RefCell::new(vec![])));
        unsafe {
            let dc = CreateCompatibleDC(null_mut());
            let old = SelectObject(dc, all[0].0.0);
            let mut m: TEXTMETRICW = std::mem::zeroed();
            GetTextMetricsW(dc, &mut m);
            let mut wide = SIZE { cx: 0, cy: 0 };
            GetTextExtentPoint32W(dc, w("M").as_ptr(), 1, &mut wide);
            SelectObject(dc, old);
            DeleteDC(dc);
            Fonts { all, cell: (wide.cx.max(1), m.tmHeight.max(1)), ascent: m.tmAscent }
        }
    }
    /// `dc` has the font already.
    fn glyph(&self, dc: HDC, how: u16, c: char) -> Option<u16> {
        let unit = u16::try_from(c as u32).ok()?;
        let mut known = self.all[(how & 3) as usize].1.borrow_mut();
        if known.is_empty() { known.resize(0x1_0000, UNKNOWN) }
        let g = &mut known[unit as usize];
        if *g == UNKNOWN {
            *g = NONE;
            unsafe { GetGlyphIndicesW(dc, &unit, 1, g, GGI_MARK_NONEXISTING_GLYPHS) };
        }
        (*g != NONE).then_some(*g)
    }
}

/// The picture, kept so that the window can be painted again without asking anybody.
pub struct Picture {
    dc: HDC,
    bitmap: HBITMAP,
    old: HGDIOBJ,
    size: (i32, i32),
    /// What is in it.
    shown: Vec<Place>,
    next: Vec<Place>,
    columns: usize,
    pub bg: u32,
}

impl Drop for Picture {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.old);
            DeleteObject(self.bitmap);
            DeleteDC(self.dc);
        }
    }
}

impl Picture {
    /// For `columns` and `lines` of text.
    pub fn new((columns, lines): (usize, usize), (cw, ch): (i32, i32), bg: u32) -> Option<Picture> {
        let size = (columns as i32 * cw, lines as i32 * ch);
        unsafe {
            let dc = CreateCompatibleDC(null_mut());
            let mut info: BITMAPINFO = std::mem::zeroed();
            info.bmiHeader = BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: size.0, biHeight: -size.1, biPlanes: 1, biBitCount: 32, ..std::mem::zeroed() };
            let bitmap = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut null_mut(), null_mut(), 0);
            if bitmap.is_null() {
                DeleteDC(dc);
                return None;
            }
            let old = SelectObject(dc, bitmap);
            fill(dc, &RECT { left: 0, top: 0, right: size.0, bottom: size.1 }, bg);
            Some(Picture { dc, bitmap, old, size, shown: vec![], next: vec![], columns, bg })
        }
    }

    /// Take what is to be seen now with `f`, and draw the lines that changed. Returns the first and the last of them.
    pub fn renew(&mut self, fonts: &Fonts, f: impl FnOnce(&mut Vec<Place>)) -> Option<(usize, usize)> {
        f(&mut self.next);
        let n = self.columns;
        let mut changed: Option<(usize, usize)> = None;
        for (i, line) in self.next.chunks(n).enumerate() {
            if self.shown.get(i * n..(i + 1) * n) != Some(line) {
                unsafe { self.line(fonts, i as i32 * fonts.cell.1, line) };
                changed = Some((changed.map_or(i, |c| c.0), i));
            }
        }
        unsafe { GdiFlush() };
        std::mem::swap(&mut self.shown, &mut self.next);
        changed
    }

    unsafe fn line(&self, fonts: &Fonts, top: i32, line: &[Place]) {
        let (cw, ch) = fonts.cell;
        let dc = self.dc;
        let same = |a: &Place, b: &Place| (a.text, a.bg, a.how & 15) == (b.text, b.bg, b.how & 15);
        let (mut glyphs, mut steps): (Vec<u16>, Vec<i32>) = (vec![], vec![]);
        let (mut lone, mut full) = (vec![], vec![]);
        let mut from = 0;
        unsafe {
            SetBkMode(dc, OPAQUE as i32);
            SetTextAlign(dc, TA_BASELINE);
            while from < line.len() {
                let p = &line[from];
                let to = line[from..].iter().position(|q| !same(p, q)).map_or(line.len(), |n| from + n);
                let old = SelectObject(dc, fonts.all[(p.how & 3) as usize].0.0);
                glyphs.clear();
                steps.clear();
                for (i, q) in line[from..to].iter().enumerate() {
                    if let Some(parts) = block(q.c) {
                        full.push((from + i, parts));
                        glyphs.push(fonts.glyph(dc, q.how, ' ').unwrap_or(0));
                        steps.push(cw);
                        continue;
                    }
                    let g = if q.more.is_none() && q.how & REST == 0 { fonts.glyph(dc, q.how, q.c) } else { None };
                    if g.is_none() && q.how & REST == 0 { lone.push(from + i) }
                    glyphs.push(g.or_else(|| fonts.glyph(dc, q.how, ' ')).unwrap_or(0));
                    steps.push(cw);
                }
                let r = RECT { left: from as i32 * cw, top, right: to as i32 * cw, bottom: top + ch };
                SetTextColor(dc, p.text);
                SetBkColor(dc, p.bg);
                ExtTextOutW(dc, r.left, top + fonts.ascent, ETO_OPAQUE | ETO_CLIPPED | ETO_GLYPH_INDEX, &r, glyphs.as_ptr(), glyphs.len() as u32, steps.as_ptr());
                SelectObject(dc, old);
                let thick = (ch / 16).max(1);
                if p.how & UNDER != 0 {
                    let y = (top + fonts.ascent + thick + 1).min(top + ch - thick);
                    fill(dc, &RECT { top: y, bottom: y + thick, ..r }, p.text);
                }
                if p.how & STRIKE != 0 {
                    let y = top + fonts.ascent - ch / 4;
                    fill(dc, &RECT { top: y, bottom: y + thick, ..r }, p.text);
                }
                from = to;
            }
            for (i, parts) in full {
                let left = i as i32 * cw;
                for (x0, y0, x1, y1) in parts {
                    let at = |eighths: i32, of: i32| (eighths * of + 4) / 8;
                    fill(dc, &RECT { left: left + at(x0, cw), top: top + at(y0, ch), right: left + at(x1, cw).max(at(x0, cw) + 1), bottom: top + at(y1, ch).max(at(y0, ch) + 1) }, line[i].text);
                }
            }
            // Those the font does not have: pictures, other scripts. Windows knows where to find them.
            SetTextAlign(dc, TA_TOP);
            for i in lone {
                let p = &line[i];
                let places = if p.how & WIDE != 0 { 2 } else { 1 };
                let r = RECT { left: i as i32 * cw, top, right: (i as i32 + places) * cw, bottom: top + ch };
                let s: String = std::iter::once(p.c).chain(p.more.iter().flat_map(|m| m.chars())).collect();
                let saved = SaveDC(dc);
                IntersectClipRect(dc, r.left, r.top, r.right, r.bottom);
                crate::draw::text(dc, &s, r, p.text, &fonts.all[(p.how & 3) as usize].0, DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOCLIP);
                RestoreDC(dc, saved);
            }
            if let Some((i, p)) = line.iter().enumerate().find(|(_, p)| p.how & CURSOR != 0) {
                let places = if p.how & WIDE != 0 { 2 } else { 1 };
                let r = RECT { left: i as i32 * cw, top, right: (i as i32 + places) * cw, bottom: top + ch };
                let thick = (ch / 12).max(1);
                match p.how & CURSOR {
                    BAR => fill(dc, &RECT { right: r.left + thick, ..r }, p.text),
                    LINE => fill(dc, &RECT { top: r.bottom - thick, ..r }, p.text),
                    _ => {
                        let b = CreateSolidBrush(p.text);
                        FrameRect(dc, &r, b);
                        DeleteObject(b);
                    }
                }
            }
        }
    }

    /// The lines from `first` to `last` to `dc`, where the picture begins at `at`.
    pub fn put(&self, dc: HDC, (x, y): (i32, i32), part: Option<(usize, usize)>, line: i32) {
        let (top, bottom) = part.map_or((0, self.size.1), |(a, b)| (a as i32 * line, (b as i32 + 1) * line));
        unsafe { BitBlt(dc, x, y + top, self.size.0, bottom - top, self.dc, 0, top, SRCCOPY) };
    }
    pub fn size(&self) -> (i32, i32) {
        self.size
    }
}


#[cfg(test)]
mod tests {
    use super::*;
    use alacritty_terminal::{event::VoidListener, selection::{Selection, SelectionType}, index::{Column, Line, Side}, term::Config, vte::ansi::Processor};
    use super::super::{Size, colours::look};

    fn shown(text: &str, size: Size, blink: Blink, f: impl FnOnce(&mut Term<VoidListener>)) -> Vec<Place> {
        let mut t = Term::new(Config::default(), &size, VoidListener);
        Processor::<alacritty_terminal::vte::ansi::StdSyncHandler>::new().advance(&mut t, text.as_bytes());
        f(&mut t);
        let mut v = vec![];
        take(&t, &look(), blink, &[], &mut v);
        v
    }

    #[test]
    fn colours_and_signs_come_out_as_meant() {
        let l = look();
        let v = shown("a\x1b[31mb\x1b[1mc\x1b[7md\x1b[0;4me\x1b[38;2;1;2;3mf", Size(8, 2), Blink::Off, |_| {});
        assert_eq!(v.len(), 16);
        assert_eq!((v[0].c, v[0].text, v[0].bg), ('a', l.text, l.bg));
        assert_eq!((v[1].text, v[2].text, v[2].how), (l.numbered(1), l.numbered(9), BOLD));
        assert_eq!((v[3].text, v[3].bg), (l.bg, l.numbered(9)));
        assert_eq!((v[4].how, v[5].text), (UNDER, 0x03_0201));
    }
    #[test]
    fn the_cursor_is_where_it_is_and_hollow_when_away() {
        let l = look();
        let v = shown("ab\x1b[2 q", Size(8, 2), Blink::On, |_| {});
        assert_eq!((v[2].text, v[2].bg), (l.bg, l.text));
        assert_eq!(shown("ab", Size(8, 2), Blink::Away, |_| {})[2].how, BOX);
        assert!(shown("ab", Size(8, 2), Blink::Off, |_| {}).iter().all(|p| p.how == 0 && p.bg == l.bg));
        assert!(shown("ab\x1b[?25l", Size(8, 2), Blink::On, |_| {}).iter().all(|p| p.bg == l.bg));
    }
    #[test]
    fn what_is_chosen_and_wide_ones() {
        let l = look();
        let v = shown("a漢b", Size(8, 1), Blink::Off, |t| {
            let mut s = Selection::new(SelectionType::Simple, Point::new(Line(0), Column(0)), Side::Left);
            s.update(Point::new(Line(0), Column(0)), Side::Right);
            t.selection = Some(s);
        });
        assert_eq!((v[0].bg, v[3].bg), (l.chosen, l.bg));
        assert_eq!((v[1].how, v[2].how, v[3].c), (WIDE, REST, 'b'));
    }
    #[test]
    fn blocks_are_drawn_without_a_font() {
        assert_eq!((block('█'), block('▄'), block('▌')), (Some(vec![(0, 0, 8, 8)]), Some(vec![(0, 4, 8, 8)]), Some(vec![(0, 0, 4, 8)])));
        assert_eq!((block('▖'), block('▟').map(|b| b.len()), block('▚')), (Some(vec![(0, 4, 4, 8)]), Some(3), Some(vec![(0, 0, 4, 4), (4, 4, 8, 8)])));
        assert!([' ', '░', '▒', '▓', 'a', '─'].iter().all(|c| block(*c).is_none()));
    }
    #[test]
    fn only_lines_that_changed_are_drawn() {
        let fonts = Fonts::new(16);
        let mut p = Picture::new((8, 3), fonts.cell, look().bg).unwrap();
        let mut draw = |text: &str| { let v = shown(text, Size(8, 3), Blink::Off, |_| {}); p.renew(&fonts, |out| *out = v) };
        assert_eq!(draw("a\r\nb\r\nc 漢 😀"), Some((0, 2)));
        assert_eq!(draw("a\r\nb\r\nc 漢 😀"), None);
        assert_eq!(draw("a\r\nx\r\nc 漢 😀"), Some((1, 1)));
    }
}
