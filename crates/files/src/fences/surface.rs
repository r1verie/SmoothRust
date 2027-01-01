use super::*;

// ---------- painting ----------

/// The fence's colours follow the bar: the bar's background colour and the bar's opacity. The sheet tabs sit on it
/// with a lifted tint (grey on a dark bar, white on a light one) so they read against the body; the text is the
/// theme's own text colour, which is white in dark mode and black in light mode.
pub(crate) struct Colors { pub(crate) body: u32, pub(crate) tab: u32, pub(crate) tab_active: u32, pub(crate) accent: u32, pub(crate) text: u32, pub(crate) dim: u32, pub(crate) line: u32, pub(crate) dark: bool }

pub(crate) fn colors() -> Colors {
    let p = style::pal();
    // luminance of the bar colour: below half is a dark bar
    let dark = luminance(p.bg) < 0.5;
    let lift = if dark { style::mix(p.bg, 0xFFFFFF, 0.10) } else { style::mix(p.bg, 0x000000, 0.08) };
    let lift_active = if dark { style::mix(p.bg, 0xFFFFFF, 0.20) } else { style::mix(p.bg, 0x000000, 0.16) };
    Colors {
        body: p.bg,
        tab: lift,
        tab_active: lift_active,
        accent: p.accent,
        text: p.text,
        dim: p.dim,
        line: if dark { style::mix(p.bg, 0xFFFFFF, 0.16) } else { style::mix(p.bg, 0x000000, 0.14) },
        dark,
    }
}

/// Alpha mask for an icon shadow. Dark surfaces keep a near-black shadow for depth; light surfaces use a much lighter
/// neutral-gray drop shadow so colored icons do not acquire a heavy black outline. Text never uses this mask anymore:
/// DirectWrite draws crisp glyphs directly, while any underlay behind them only blurs the edges.
pub(crate) fn icon_shadow_pixels(pixels: &[u32], dark: bool) -> Vec<u32> {
    const GRAY: u32 = 0x0080_8080;
    pixels.iter().map(|p| {
        let a = (p >> 24) & 255;
        if a == 0 { 0 } else if dark { (a / 2) << 24 } else { (((a * 64 + 127) / 255) << 24) | GRAY }
    }).collect()
}

/// The inline name box reads as a recessed field: the active tab's tint pulled back toward the body, with an accent ring.
pub(crate) fn rename_bg(c: &Colors) -> u32 { style::mix(c.tab_active, c.body, 0.35) }

/// Relative luminance of a COLORREF (0..1), the simple perceived-brightness weight.
pub(crate) fn luminance(c: u32) -> f32 {
    let (r, g, b) = (c & 255, (c >> 8) & 255, (c >> 16) & 255);
    (0.299 * r as f32 + 0.587 * g as f32 + 0.114 * b as f32) / 255.0
}

/// The fence's compositor. A layered window shows one premultiplied ARGB surface; everything is composed into a
/// `Vec<u32>` here (straight alpha) and premultiplied at the end, because GDI+ drawing onto a DC loses the alpha
/// channel (it composites against the black behind). Shapes are filled by hand with their alpha; text and icons are
/// drawn by GDI+ onto a scratch surface each, read back, and source-over blended.
pub(crate) struct Surface { pub(crate) w: i32, pub(crate) h: i32, pub(crate) px: Vec<u32> }

impl Surface {
    pub(crate) fn new(w: i32, h: i32) -> Surface { Surface { w, h, px: vec![0; (w.max(1) * h.max(1)) as usize] } }

    /// Source-over of a straight-alpha colour onto the buffer, inside a rounded rect `r` (rad 0 = square).
    pub(crate) fn fill_round(&mut self, r: RECT, argb: u32, rad: i32) {
        let (l, t, rr, b) = (r.left.max(0), r.top.max(0), r.right.min(self.w), r.bottom.min(self.h));
        if rr <= l || b <= t { return; }
        let d = (rad as f32).min((rr - l) as f32).min((b - t) as f32);
        let (sa, sr, sg, sb) = ((argb >> 24) & 255, (argb >> 16) & 255, (argb >> 8) & 255, argb & 255);
        // Almost everywhere the same colour lies below: what came of it last time is used again.
        let mut last = (0, blended(0, sa, sr, sg, sb));
        let round = (d / 2.0).ceil() as i32;
        for y in t..b {
            let row = (y * self.w) as usize;
            let corners = y < t + round || y >= b - round;
            for x in l..rr {
                if d > 0.0 && corners && (x < l + round || x >= rr - round) {
                    // the four corner circles
                    let (xf, yf) = ((x as f32) + 0.5, (y as f32) + 0.5);
                    let (lt, rt, tt, bt) = ((l as f32) + d / 2.0, (rr as f32) - d / 2.0, (t as f32) + d / 2.0, (b as f32) - d / 2.0);
                    let (cx, cy) = if xf < lt && yf < tt { (lt, tt) }
                        else if xf > rt && yf < tt { (rt, tt) }
                        else if xf < lt && yf > bt { (lt, bt) }
                        else if xf > rt && yf > bt { (rt, bt) }
                        else { (-1.0, -1.0) };
                    if cx >= 0.0 && (xf - cx).powi(2) + (yf - cy).powi(2) > (d / 2.0).powi(2) { continue; }
                }
                let p = &mut self.px[row + x as usize];
                if *p != last.0 { last = (*p, blended(*p, sa, sr, sg, sb)); }
                *p = last.1;
            }
        }
    }

    #[inline]
    pub(crate) fn blend(&mut self, x: i32, y: i32, sa: u32, sr: u32, sg: u32, sb: u32) {
        let k = (y * self.w + x) as usize;
        self.px[k] = blended(self.px[k], sa, sr, sg, sb);
    }

    /// Source-over a premultiplied RGBA scratch surface (DirectWrite grayscale coverage on a layered surface).
    pub(crate) fn over_premultiplied(&mut self, scratch: &[u32], sw: i32, sh: i32, x0: i32, y0: i32) {
        let px: Vec<u32> = scratch.iter().map(|&p| straightened(p)).collect();
        self.over(&px, sw, sh, x0, y0);
    }

    /// Source-over a straight-alpha scratch surface (read back from a GDI+ bitmap) at (x0, y0).
    pub(crate) fn over(&mut self, scratch: &[u32], sw: i32, sh: i32, x0: i32, y0: i32) {
        for sy in 0..sh {
            let y = y0 + sy;
            if y < 0 || y >= self.h { continue; }
            for sx in 0..sw {
                let x = x0 + sx;
                if x < 0 || x >= self.w { continue; }
                let s = scratch[(sy * sw + sx) as usize];
                let sa = (s >> 24) & 255;
                if sa == 0 { continue; }
                self.blend(x, y, sa, (s >> 16) & 255, (s >> 8) & 255, s & 255);
            }
        }
    }

    /// Premultiplies the buffer in place for UpdateLayeredWindow.
    pub(crate) fn premultiply(&mut self) {
        let mut last = (0, 0);
        for p in self.px.iter_mut() {
            let v = *p;
            let a = (v >> 24) & 255;
            if a == 255 || a == 0 { continue; }
            if v == last.0 { *p = last.1; continue; }
            let f = |c: u32| (c * a + 127) / 255;
            *p = (a << 24) | (f((v >> 16) & 255) << 16) | (f((v >> 8) & 255) << 8) | f(v & 255);
            last = (v, *p);
        }
    }
}

/// The straight-alpha colour `d` with another over it.
#[inline]
fn blended(d: u32, sa: u32, sr: u32, sg: u32, sb: u32) -> u32 {
    let da = (d >> 24) & 255;
    let oa = sa + da * (255 - sa) / 255;
    if oa == 0 { return 0; }
    let mix = |s: u32, d: u32| if sa == 255 { s } else { (s * sa + d * da * (255 - sa) / 255) / oa };
    (oa << 24) | (mix(sr, (d >> 16) & 255) << 16) | (mix(sg, (d >> 8) & 255) << 8) | mix(sb, d & 255)
}

/// A premultiplied pixel in straight alpha: its colour is divided by its coverage, as `over` would multiply it a second
/// time and darken the edges of the letters.
#[inline]
fn straightened(p: u32) -> u32 {
    let a = p >> 24;
    if a == 0 { return 0; }
    let straight = |c: u32| ((c * 255 + a / 2) / a).min(255);
    a << 24 | straight(p >> 16 & 255) << 16 | straight(p >> 8 & 255) << 8 | straight(p & 255)
}

/// A finished piece of a fence, a name or an icon with its shadow, in straight alpha.
pub(crate) struct Tile { pub(crate) w: i32, pub(crate) h: i32, pub(crate) px: Vec<u32> }

#[derive(PartialEq, Eq, Hash)]
pub(crate) enum TileKey {
    Text { text: String, w: i32, h: i32, color: u32, lines: usize },
    Icon { idx: i32, px: i32, dark: bool, era: u32 },
}

/// At about 10 KB each: some 4 MB at most.
const TILES: usize = 400;
thread_local! { pub(super) static KEPT: std::cell::RefCell<std::collections::HashMap<TileKey, std::rc::Rc<Tile>>> = std::cell::RefCell::new(std::collections::HashMap::new()); }

/// The picture of `key`, made by `draw` the first time only. While a fence is resized its names and icons only change places.
pub(crate) fn tile(key: TileKey, draw: impl FnOnce() -> Option<Tile>) -> Option<std::rc::Rc<Tile>> {
    if let Some(t) = KEPT.with_borrow(|m| m.get(&key).cloned()) { return Some(t); }
    let t = std::rc::Rc::new(draw()?);
    KEPT.with_borrow_mut(|m| {
        if m.len() >= TILES { m.clear(); }
        m.insert(key, t.clone());
    });
    Some(t)
}

impl Tile {
    /// What was drawn on `s`. `premultiplied`: by DirectWrite.
    pub(crate) unsafe fn of(s: &Scratch, premultiplied: bool) -> Tile {
        let mut px = unsafe { s.pixels() };
        if premultiplied { px.iter_mut().for_each(|p| *p = straightened(*p)); }
        Tile { w: s.w, h: s.h, px }
    }
}

/// A GDI+ scratch surface: a 32-bit DIB section with a memory DC, read back as straight alpha pixels.
pub(crate) struct Scratch { pub(crate) dc: HDC, pub(crate) bmp: HBITMAP, pub(crate) bits: *mut std::ffi::c_void, pub(crate) w: i32, pub(crate) h: i32, pub(crate) old: HGDIOBJ }

impl Scratch {
    pub(crate) unsafe fn new(w: i32, h: i32) -> Option<Scratch> {
        unsafe {
        let (w, h) = (w.max(1), h.max(1));
        let mut bmi: BITMAPINFO = std::mem::zeroed();
        bmi.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
        bmi.bmiHeader.biWidth = w;
        bmi.bmiHeader.biHeight = -h;
        bmi.bmiHeader.biPlanes = 1;
        bmi.bmiHeader.biBitCount = 32;
        let mut bits: *mut std::ffi::c_void = ptr::null_mut();
        let bmp = CreateDIBSection(ptr::null_mut(), &bmi, DIB_RGB_COLORS, &mut bits, ptr::null_mut(), 0);
        if bmp.is_null() || bits.is_null() { return None; }
        let screen = GetDC(ptr::null_mut());
        let dc = CreateCompatibleDC(screen);
        ReleaseDC(ptr::null_mut(), screen);
        let old = SelectObject(dc, bmp);
        std::ptr::write_bytes(bits as *mut u32, 0, (w * h) as usize);
        Some(Scratch { dc, bmp, bits, w, h, old })
        }
    }

    pub(crate) unsafe fn pixels(&self) -> Vec<u32> {
        unsafe { std::slice::from_raw_parts(self.bits as *const u32, (self.w * self.h) as usize).to_vec() }
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        unsafe { SelectObject(self.dc, self.old); DeleteDC(self.dc); DeleteObject(self.bmp); }
    }
}

/// Decodes the signed client x/y packed into a mouse message's lParam. Both halves must be extracted independently.
pub(crate) fn mouse_point(lp: LPARAM) -> POINT { POINT { x: lp as i16 as i32, y: (lp >> 16) as i16 as i32 } }

/// Keeps a fence just above its desktop owner but below every ordinary application window. An owned popup can be
/// raised by activation/focus on its own. `HWND_BOTTOM` joins the owner's z-order group, so it must NOT be combined
/// with `SWP_NOOWNERZORDER`: that placed the popup below the desktop and made it disappear. Windows needs a second
/// pass when the popup was previously below its owner; verify the adjacency and retry until the desktop is next below.
pub(crate) fn lower_fence(h: HWND) {
    unsafe {
        let owner = GetWindow(h, GW_OWNER);
        for _ in 0..2 {
            let _ = SetWindowPos(h, HWND_BOTTOM, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
            if !owner.is_null() && GetWindow(h, GW_HWNDNEXT) == owner { break; }
        }
    }
}