//! The window's picture: a row with the way back, the path and the drives, the map, and a line about what is pointed at.
use crate::layout::{App, OTHER, Spot, color, other, page, squarify};
use std::ptr::null_mut;
use windows_sys::Win32::{Foundation::*, Graphics::Gdi::*};
use winrust_common::mft::{ROOT, human, path_of};
use winrust_common::style::{mix, pal, style};

/// 32-bit pixels that GDI can write on, too.
pub(crate) struct Canvas {
    pub(crate) dc: HDC,
    bmp: HBITMAP,
    old: HGDIOBJ,
    px: *mut u32,
    pub(crate) w: i32,
    pub(crate) h: i32,
}

impl Canvas {
    pub(crate) fn new(w: i32, h: i32) -> Option<Canvas> {
        let (w, h) = (w.max(1), h.max(1));
        unsafe {
            let mut bi: BITMAPINFO = std::mem::zeroed();
            bi.bmiHeader = BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, ..std::mem::zeroed() };
            let dc = CreateCompatibleDC(null_mut());
            let mut px = null_mut();
            let bmp = CreateDIBSection(dc, &bi, DIB_RGB_COLORS, &mut px, null_mut(), 0);
            if bmp.is_null() {
                DeleteDC(dc);
                return None;
            }
            let old = SelectObject(dc, bmp);
            SetBkMode(dc, TRANSPARENT as i32);
            Some(Canvas { dc, bmp, old, px: px.cast(), w, h })
        }
    }

    pub(crate) fn pixels(&mut self) -> &mut [u32] {
        unsafe {
            GdiFlush();
            std::slice::from_raw_parts_mut(self.px, (self.w * self.h) as usize)
        }
    }

    /// A box with round, smooth corners. `c` as GDI has it, 0x00BBGGRR.
    pub(crate) fn round(&mut self, r: RECT, radius: i32, c: u32) {
        let (w, h) = (self.w, self.h);
        let radius = (if style().square() { 0 } else { radius }).min((r.right - r.left) / 2).min((r.bottom - r.top) / 2).max(0);
        let turned = |c: u32| (c & 0xFF) << 16 | c & 0xFF00 | c >> 16 & 0xFF;
        let px = self.pixels();
        for y in r.top.max(0)..r.bottom.min(h) {
            let line = (y * w) as usize;
            // how far the row is from the straight part of the sides
            let dy = (r.top + radius - y - 1).max(y - (r.bottom - radius)) as f32 + 0.5;
            for x in r.left.max(0)..r.right.min(w) {
                let dx = (r.left + radius - x - 1).max(x - (r.right - radius)) as f32 + 0.5;
                let much = if dx > 0.0 && dy > 0.0 { (radius as f32 + 0.5 - dx.hypot(dy)).clamp(0.0, 1.0) } else { 1.0 };
                let p = &mut px[line + x as usize];
                *p = if much >= 1.0 { turned(c) } else { mix(*p, turned(c), much) };
            }
        }
    }

    fn text(&mut self, s: &str, mut r: RECT, c: u32, font: HFONT, how: u32) {
        if s.is_empty() {
            return; // DrawText reads one even when it is told that there is none
        }
        let s: Vec<u16> = s.encode_utf16().collect();
        unsafe {
            let old = SelectObject(self.dc, font);
            SetTextColor(self.dc, c);
            DrawTextW(self.dc, s.as_ptr(), s.len() as i32, &mut r, how | DT_NOPREFIX);
            SelectObject(self.dc, old);
        }
    }

    fn width(&self, s: &str, font: HFONT) -> i32 {
        let s: Vec<u16> = s.encode_utf16().collect();
        let mut size = SIZE { cx: 0, cy: 0 };
        unsafe {
            let old = SelectObject(self.dc, font);
            GetTextExtentPoint32W(self.dc, s.as_ptr(), s.len() as i32, &mut size);
            SelectObject(self.dc, old);
        }
        size.cx
    }
}

impl Drop for Canvas {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.old);
            DeleteObject(self.bmp);
            DeleteDC(self.dc);
        }
    }
}

pub(crate) struct Fonts {
    dpi: i32,
    text: HFONT,
    strong: HFONT,
    glyphs: HFONT,
}

impl Fonts {
    pub(crate) fn new(dpi: i32) -> Fonts {
        let make = |face: &str, size: i32, weight: i32| unsafe {
            CreateFontW(-(size * dpi / 96), 0, 0, 0, weight, 0, 0, 0, DEFAULT_CHARSET as u32, 0, 0, CLEARTYPE_QUALITY as u32, 0, crate::wide(face).as_ptr())
        };
        let (sans, icons) = (winrust_common::style::sans_face(), winrust_common::style::icon_face());
        Fonts { dpi, text: make(sans, 13, 400), strong: make(sans, 15, 600), glyphs: make(icons, 14, 400) }
    }
    pub(crate) fn fits(&self, dpi: i32) -> bool {
        self.dpi == dpi
    }
}

impl Drop for Fonts {
    fn drop(&mut self) {
        for f in [self.text, self.strong, self.glyphs] {
            unsafe { DeleteObject(f) };
        }
    }
}

const ONE: u32 = DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS;

/// The line at the bottom: what is pointed at, else what there is to know about the drive.
pub(crate) fn foot(a: &App) -> String {
    let Some(t) = &a.tree else { return String::new() };
    let of = |id: u32| t.tot.get(&id).copied().unwrap_or(0);
    match a.hot {
        Some(Spot::Back) => "Back".into(),
        Some(Spot::Again) => "Read the drive again".into(),
        Some(Spot::Drive(d)) => format!("Show drive {d}:"),
        Some(Spot::Cell(n)) if a.cells.get(n).is_some_and(|c| c.1 == OTHER) => "Smaller ones: click to see them".into(),
        Some(Spot::Cell(n)) if n < a.cells.len() => {
            let id = a.cells[n].1;
            let part = of(id) as f64 * 100.0 / of(a.cur).max(1) as f64;
            format!("{}    {}    {part:.1} % of this folder", path_of(&t.recs, id, a.drive).0, human(of(id)))
        }
        _ if !a.status.is_empty() => a.status.clone(),
        _ if a.unseen > 0 => format!("Click a folder to look inside. {} more is in use where only Windows or an administrator may look.", human(a.unseen)),
        _ => "Click a folder to look inside, right-click for more".into(),
    }
}

/// Draws all of it below `top`, where the title bar ends, and notes where everything is.
pub(crate) fn draw(c: &mut Canvas, a: &mut App, f: &Fonts, top: i32) {
    let p = pal();
    let (w, h) = (c.w, c.h);
    let (head, foot_h) = a.bars();
    let (pad, gap) = (a.px(12), a.px(4));
    c.round(RECT { left: 0, top: 0, right: w, bottom: h }, 0, p.bg);
    a.buttons.clear();

    // the row above the map
    let (side, y) = (a.px(32), top + (head - a.px(32)) / 2);
    let button = |c: &mut Canvas, a: &mut App, x: i32, wide: i32, s: Spot, text: &str, font: HFONT, on: bool, can: bool| {
        let r = RECT { left: x, top: y, right: x + wide, bottom: y + side };
        let hot = can && a.hot == Some(s);
        if on || hot {
            let base = if on { p.accent } else { p.hover };
            c.round(r, a.px(8), if on && hot { mix(base, p.text, 0.12) } else { base });
        }
        let ink = if on { winrust_common::style::on_accent() } else if can { p.text } else { mix(p.bg, p.dim, 0.45) };
        c.text(text, r, ink, font, ONE | DT_CENTER);
        if can {
            a.buttons.push((r, s));
        }
    };
    let can = !a.history.is_empty();
    button(c, a, pad, side, Spot::Back, "\u{E72B}", f.glyphs, false, can);
    let mut right = w - pad - side;
    button(c, a, right, side, Spot::Again, "\u{E72C}", f.glyphs, false, true);
    right -= a.px(8);
    for d in a.drives.clone().into_iter().rev() {
        right -= a.px(40);
        button(c, a, right, a.px(36), Spot::Drive(d), &format!("{d}:"), f.text, d == a.drive, true);
    }

    let k = a.dpi;
    let px = |v: i32| (v * k + 48) / 96;
    let map = RECT { left: pad, top: top + head, right: w - pad, bottom: h - foot_h };
    a.cells.clear();
    if let Some(t) = &a.tree {
        let view = a.page.get_or_insert_with(|| page(t, a.cur, a.offset));
        let label = other(view.count);
        let name = if a.cur == ROOT { format!("{}:", a.drive) } else { path_of(&t.recs, a.cur, a.drive).0 };
        let size = human(if a.offset == 0 { t.tot.get(&a.cur).copied().unwrap_or(0) } else { view.items.iter().map(|i| i.1).sum() });
        let x = pad + side + px(10);
        let size_w = c.width(&size, f.text);
        let name_w = c.width(&name, f.strong).min((right - x - size_w - px(24)).max(0));
        c.text(&name, RECT { left: x, top: y, right: x + name_w, bottom: y + side }, p.text, f.strong, DT_VCENTER | DT_SINGLELINE | DT_PATH_ELLIPSIS);
        let x = x + name_w + px(12);
        c.text(&size, RECT { left: x, top: y, right: right.max(x), bottom: y + side }, p.dim, f.text, ONE);

        let items = squarify(&view.items, (map.left as f64, map.top as f64, (map.right - map.left) as f64, (map.bottom - map.top) as f64));
        if items.is_empty() {
            c.text("Nothing in here takes space", map, p.dim, f.text, ONE | DT_CENTER);
        }
        for (id, r) in items {
            a.cells.push((RECT { left: r[0] as i32, top: r[1] as i32, right: r[2] as i32, bottom: r[3] as i32 }, id));
        }
        for (n, (cell, id)) in a.cells.iter().enumerate() {
            let (name, size, tint) = if *id == OTHER {
                (&label, view.rest, p.dim)
            } else {
                let rec = &t.recs[id];
                (&rec.name, t.tot[id], color(&rec.name, rec.dir))
            };
            // muted into the window's own colour, so that the names are readable on the light and on the dark one
            let mut fill = mix(p.bg, tint, if style().light() { 0.32 } else { 0.62 });
            if a.hot == Some(Spot::Cell(n)) {
                fill = mix(fill, p.text, 0.18);
            }
            let (cw, ch) = (cell.right - cell.left, cell.bottom - cell.top);
            let room = |v: i32| if v > gap * 3 { gap / 2 } else { (v > 2) as i32 };
            let (gx, gy) = (room(cw), room(ch));
            let r = RECT { left: cell.left + gx, top: cell.top + gy, right: cell.right - gx, bottom: cell.bottom - gy };
            c.round(r, px(8).min(cw.min(ch) / 5), fill);
            let line = px(18);
            if cw > px(64) && ch > px(28) {
                let mut t = RECT { left: r.left + px(8), top: r.top + px(5), right: r.right - px(6), bottom: r.top + px(5) + line };
                c.text(name, t, p.text, f.text, ONE);
                if ch > px(48) {
                    (t.top, t.bottom) = (t.bottom, t.bottom + line);
                    c.text(&human(size), t, mix(fill, p.text, 0.7), f.text, ONE);
                }
            }
        }
    } else {
        c.text(&a.status, map, p.dim, f.strong, ONE | DT_CENTER);
    }
    let line = foot(a);
    c.text(&line, RECT { left: pad + px(4), top: h - foot_h, right: w - pad, bottom: h }, p.dim, f.text, DT_VCENTER | DT_SINGLELINE | DT_PATH_ELLIPSIS);
}
