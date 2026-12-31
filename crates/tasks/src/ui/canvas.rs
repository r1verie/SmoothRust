use std::ptr::null_mut;
use winapi::shared::windef::{HBRUSH, HDC, HGDIOBJ, POINT, RECT};
use winapi::um::{wingdi::*, winuser::*};
use super::{Font, Fonts, R, Rgb, Theme};

/// Контекст рисования: DC + масштаб + тема + шрифты.
pub struct G<'a> {
    pub dc: HDC,
    /// The window itself, as far as it has to be painted.
    pub seen: HDC,
    pub s: f64,
    pub th: Theme,
    pub fonts: &'a Fonts,
}

impl<'a> G<'a> {
    pub fn px(&self, v: f64) -> i32 {
        (v * self.s).round() as i32
    }

    /// Is any of this painted now? The rest would be drawn for nothing.
    pub fn shown(&self, r: R) -> bool {
        self.seen.is_null() || unsafe { RectVisible(self.seen, &r.rc()) != 0 }
    }

    pub fn fill(&self, r: R, c: Rgb) {
        unsafe {
            let prev = SetDCBrushColor(self.dc, c.c());
            FillRect(self.dc, &r.rc(), GetStockObject(DC_BRUSH as i32) as HBRUSH);
            SetDCBrushColor(self.dc, prev);
        }
    }

    pub fn frame(&self, r: R, c: Rgb) {
        unsafe {
            let prev = SetDCBrushColor(self.dc, c.c());
            FrameRect(self.dc, &r.rc(), GetStockObject(DC_BRUSH as i32) as HBRUSH);
            SetDCBrushColor(self.dc, prev);
        }
    }

    pub fn hline(&self, x0: i32, x1: i32, y: i32, c: Rgb) {
        self.fill(R::new(x0, y, x1, y + 1.max(self.px(1.0) / 2)), c)
    }

    pub fn vline(&self, x: i32, y0: i32, y1: i32, c: Rgb) {
        self.fill(R::new(x, y0, x + 1.max(self.px(1.0) / 2), y1), c)
    }

    pub fn round(&self, r: R, radius: i32, fill: Option<Rgb>, border: Option<Rgb>) {
        let corner = if winrust_common::style::style().square() { 0 } else { radius };
        unsafe {
            let brush: HBRUSH = match fill {
                Some(c) => CreateSolidBrush(c.c()),
                None => GetStockObject(NULL_BRUSH as i32) as HBRUSH,
            };
            let pen = match border {
                Some(c) => CreatePen(PS_SOLID as i32, 1, c.c()),
                None => GetStockObject(NULL_PEN as i32) as _,
            };
            let (ob, op) = (SelectObject(self.dc, brush as HGDIOBJ), SelectObject(self.dc, pen as HGDIOBJ));
            RoundRect(self.dc, r.l, r.t, r.r + 1, r.b + 1, corner * 2, corner * 2);
            SelectObject(self.dc, ob);
            SelectObject(self.dc, op);
            if fill.is_some() {
                DeleteObject(brush as HGDIOBJ);
            }
            if border.is_some() {
                DeleteObject(pen as HGDIOBJ);
            }
            if let Some(c) = fill {
                let rc = windows_sys::Win32::Foundation::RECT { left: r.l, top: r.t, right: r.r, bottom: r.b };
                winrust_common::style::finish(self.dc as _, rc, c.c(), radius * 2);
            }
        }
    }

    /// Lays `c` over what is painted, 1.0 hides it.
    pub fn veil(&self, r: R, c: Rgb, much: f32) {
        unsafe {
            let one = CreateCompatibleDC(self.dc);
            let bmp = CreateCompatibleBitmap(self.dc, 1, 1);
            let old = SelectObject(one, bmp as HGDIOBJ);
            SetPixel(one, 0, 0, c.c());
            let mix = BLENDFUNCTION { BlendOp: 0, BlendFlags: 0, SourceConstantAlpha: (much.clamp(0.0, 1.0) * 255.0) as u8, AlphaFormat: 0 };
            GdiAlphaBlend(self.dc, r.l, r.t, r.w(), r.h(), one, 0, 0, 1, 1, mix);
            SelectObject(one, old);
            DeleteObject(bmp as HGDIOBJ);
            DeleteDC(one);
        }
    }

    /// Draws something that comes in (`much` 0 to 1) over what is painted.
    pub fn coming(&self, area: R, much: f32, draw: impl FnOnce()) {
        if much >= 1.0 {
            return draw();
        }
        unsafe {
            let under = CreateCompatibleDC(self.dc);
            let bmp = CreateCompatibleBitmap(self.dc, area.w().max(1), area.h().max(1));
            let old = SelectObject(under, bmp as HGDIOBJ);
            BitBlt(under, 0, 0, area.w(), area.h(), self.dc, area.l, area.t, SRCCOPY);
            draw();
            let mix = BLENDFUNCTION { BlendOp: 0, BlendFlags: 0, SourceConstantAlpha: ((1.0 - much.clamp(0.0, 1.0)) * 255.0) as u8, AlphaFormat: 0 };
            GdiAlphaBlend(self.dc, area.l, area.t, area.w(), area.h(), under, 0, 0, area.w(), area.h(), mix);
            SelectObject(under, old);
            DeleteObject(bmp as HGDIOBJ);
            DeleteDC(under);
        }
    }

    /// Glass like that of the bar: what is behind shines through blurred and tinted, inside of a thin bright rim.
    pub fn glass(&self, r: R, radius: i32, tint: Rgb, much: f32, rim: Rgb) {
        self.glass_over(r, radius, tint, much, rim, None);
    }

    /// What is behind `r`, blurred: `r.w()` * `r.h()` pixels.
    pub fn behind(&self, r: R) -> Vec<u32> {
        let mut kept = Vec::new();
        self.with_behind(r, |_, sharp, by, fw| {
            let mut px = sharp.to_vec();
            let (fh, w) = (px.len() / fw, r.w() as usize);
            for _ in 0..2 {
                blur(&mut px, fw, fh, by);
            }
            kept = px.chunks(fw).skip(by).take(r.h() as usize).flat_map(|l| l[by..by + w].iter().copied()).collect();
            false
        });
        kept
    }

    /// The picture round `r` as pixels, with `by` more on every side: (all of them, by, their width). True: `r` is painted back.
    fn with_behind(&self, r: R, change: impl FnOnce(&mut [u32], &[u32], usize, usize) -> bool) -> bool {
        let (w, h) = (r.w(), r.h());
        if w <= 0 || h <= 0 {
            return true;
        }
        let by = self.px(9.0).max(1);
        // with the surroundings, or the edges would only see themselves
        let (fw, fh) = (w + 2 * by, h + 2 * by);
        unsafe {
            let mut bi: BITMAPINFO = std::mem::zeroed();
            bi.bmiHeader = BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: fw, biHeight: -fh, biPlanes: 1, biBitCount: 32, ..std::mem::zeroed() };
            let dc = CreateCompatibleDC(self.dc);
            let mut bits = null_mut();
            let bmp = CreateDIBSection(dc, &bi, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
            if bmp.is_null() {
                DeleteDC(dc);
                return false;
            }
            let old = SelectObject(dc, bmp as HGDIOBJ);
            BitBlt(dc, 0, 0, fw, fh, self.dc, r.l - by, r.t - by, SRCCOPY);
            GdiFlush();
            let px = std::slice::from_raw_parts_mut(bits as *mut u32, (fw * fh) as usize);
            let sharp = px.to_vec();
            if change(px, &sharp, by as usize, fw as usize) {
                BitBlt(self.dc, r.l, r.t, w, h, dc, by, by, SRCCOPY);
            }
            SelectObject(dc, old);
            DeleteObject(bmp as HGDIOBJ);
            DeleteDC(dc);
        }
        true
    }

    /// The same over a blurred picture kept from before (`behind`), so that it stays as it is while only parts of what
    /// is under it are painted anew: a part would blur the glass that is there already.
    pub fn glass_over(&self, r: R, radius: i32, tint: Rgb, much: f32, rim: Rgb, kept: Option<&[u32]>) {
        let (w, h) = (r.w(), r.h());
        let new = if kept.is_some_and(|k| k.len() == (w.max(0) * h.max(0)) as usize) { Vec::new() } else { self.behind(r) };
        let soft = if new.is_empty() { kept.unwrap_or_default() } else { &new };
        let done = !soft.is_empty() && self.with_behind(r, |px, _, by, fw| {
            let radius = if winrust_common::style::style().square() { 0.0 } else { radius.min(h / 2).min(w / 2) as f32 };
            let (hw, hh) = (w as f32 / 2.0, h as f32 / 2.0);
            for y in 0..h {
                for x in 0..w {
                    let (qx, qy) = ((x as f32 + 0.5 - hw).abs() - hw + radius, (y as f32 + 0.5 - hh).abs() - hh + radius);
                    let d = qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - radius;
                    let i = (y as usize + by) * fw + x as usize + by;
                    let (inside, line) = ((0.5 - d).clamp(0.0, 1.0), (1.0 - (d + 0.5).abs()).clamp(0.0, 1.0));
                    let of = |p: u32| Rgb((p >> 16) as u8, (p >> 8) as u8, p as u8);
                    let c = of(px[i]).lerp(of(soft[(y * w + x) as usize]).lerp(tint, much).lerp(rim, line), inside);
                    px[i] = (c.0 as u32) << 16 | (c.1 as u32) << 8 | c.2 as u32;
                }
            }
            true
        });
        if !done && w > 0 && h > 0 {
            self.soft(r, radius, tint);
        }
    }

    /// A rounded shape with smooth edges, as the bar draws them. `radius` up to half the height: then the ends are round.
    pub fn soft(&self, r: R, radius: i32, c: Rgb) {
        self.soft_at(r, r.t as f32, r.b as f32, radius, c);
    }

    /// The same between any two heights, not only whole pixels, for what is moving.
    pub fn soft_at(&self, r: R, top: f32, bottom: f32, radius: i32, c: Rgb) {
        let r = R::new(r.l, top.round() as i32, r.r, bottom.round() as i32);
        use windows_sys::Win32::Graphics::GdiPlus::*;
        static READY: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| unsafe {
            let (mut token, mut input): (usize, GdiplusStartupInput) = (0, std::mem::zeroed());
            input.GdiplusVersion = 1;
            GdiplusStartup(&mut token, &input, null_mut()) == 0
        });
        let d = (radius * 2).min(r.w()).min(r.h());
        if d <= 0 || winrust_common::style::style().square() || !*READY {
            return self.round(r, radius, Some(c), None);
        }
        let (x, y, w, h, d) = (r.l as f32, top, r.w() as f32, bottom - top, (d as f32).min(bottom - top));
        unsafe {
            let (mut g, mut path, mut brush) = (null_mut(), null_mut(), null_mut());
            if GdipCreateFromHDC(self.dc as _, &mut g) != 0 {
                return self.round(r, radius, Some(c), None);
            }
            GdipSetSmoothingMode(g, SmoothingModeAntiAlias);
            GdipSetPixelOffsetMode(g, PixelOffsetModeHalf); // straight edges stay crisp
            GdipCreatePath(FillModeAlternate, &mut path);
            GdipAddPathArc(path, x, y, d, d, 180.0, 90.0);
            GdipAddPathArc(path, x + w - d, y, d, d, 270.0, 90.0);
            GdipAddPathArc(path, x + w - d, y + h - d, d, d, 0.0, 90.0);
            GdipAddPathArc(path, x, y + h - d, d, d, 90.0, 90.0);
            GdipClosePathFigure(path);
            if GdipCreateSolidFill(0xFF00_0000 | (c.0 as u32) << 16 | (c.1 as u32) << 8 | c.2 as u32, &mut brush) == 0 {
                GdipFillPath(g, brush as *mut GpBrush, path);
                GdipDeleteBrush(brush as *mut GpBrush);
            }
            GdipDeletePath(path);
            GdipDeleteGraphics(g);
        }
    }

    /// Текст в прямоугольнике. `flags` — DT_*; по умолчанию слева, по центру по вертикали, с многоточием.
    pub fn text_in(&self, r: R, s: &str, f: Font, c: Rgb, flags: u32) {
        if s.is_empty() || !self.shown(r) {
            return;
        }
        let w: Vec<u16> = s.encode_utf16().collect();
        unsafe {
            let old = SelectObject(self.dc, self.fonts.get(f) as HGDIOBJ);
            SetBkMode(self.dc, TRANSPARENT as i32);
            SetTextColor(self.dc, c.c());
            let icon = matches!(f, Font::Icons | Font::IconsSm) && flags & DT_CENTER != 0;
            let at = windows_sys::Win32::Foundation::RECT { left: r.l, top: r.t, right: r.r, bottom: r.b };
            if !(icon && winrust_common::glyph::centred(self.dc as _, s, at, c.c())) && !self.line(r, &w, f, flags) {
                let mut rc = r.rc();
                DrawTextW(self.dc, w.as_ptr(), w.len() as i32, &mut rc, flags | DT_NOPREFIX);
            }
            SelectObject(self.dc, old);
        }
    }

    /// One line that fits, as DrawTextW would show it, for a fraction of the price. false: it has to do it itself.
    fn line(&self, r: R, w: &[u16], f: Font, flags: u32) -> bool {
        flags & (DT_SINGLELINE | DT_VCENTER) == DT_SINGLELINE | DT_VCENTER && self.fonts.with_run(self.dc, f, w, |run| {
            let free = r.w() - run.width;
            if free < 0 || run.height > r.h() {
                return false;
            }
            let x = r.l + if flags & DT_RIGHT != 0 { free } else if flags & DT_CENTER != 0 { free / 2 } else { 0 };
            let y = r.t + (r.h() - run.height) / 2;
            unsafe { ExtTextOutW(self.dc, x, y, ETO_GLYPH_INDEX | ETO_CLIPPED, &r.rc(), run.glyphs.as_ptr(), run.glyphs.len() as u32, run.steps.as_ptr()) != 0 }
        })
    }

    pub fn text(&self, r: R, s: &str, f: Font, c: Rgb) {
        self.text_in(r, s, f, c, DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS)
    }

    pub fn text_right(&self, r: R, s: &str, f: Font, c: Rgb) {
        self.text_in(r, s, f, c, DT_RIGHT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS)
    }

    pub fn text_center(&self, r: R, s: &str, f: Font, c: Rgb) {
        self.text_in(r, s, f, c, DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS)
    }

    /// Высота текста с переносом по словам при заданной ширине; слово длиннее строки (путь) тоже переносится.
    pub fn wrap_h(&self, s: &str, f: Font, w: i32) -> i32 {
        // with an end: Windows crashes over an empty text without one
        let ws: Vec<u16> = s.encode_utf16().chain([0]).collect();
        unsafe {
            let old = SelectObject(self.dc, self.fonts.get(f) as HGDIOBJ);
            let mut rc = RECT { left: 0, top: 0, right: w.max(10), bottom: 0 };
            DrawTextW(self.dc, ws.as_ptr(), -1, &mut rc, DT_CALCRECT | DT_WORDBREAK | DT_EDITCONTROL | DT_NOPREFIX);
            SelectObject(self.dc, old);
            rc.bottom
        }
    }

    pub fn text_wrapped(&self, r: R, s: &str, f: Font, c: Rgb) {
        self.text_in(r, s, f, c, DT_LEFT | DT_TOP | DT_WORDBREAK | DT_EDITCONTROL);
    }

    pub fn text_w(&self, s: &str, f: Font) -> i32 {
        let w: Vec<u16> = s.encode_utf16().collect();
        unsafe {
            let old = SelectObject(self.dc, self.fonts.get(f) as HGDIOBJ);
            let mut sz = std::mem::zeroed();
            GetTextExtentPoint32W(self.dc, w.as_ptr(), w.len() as i32, &mut sz);
            SelectObject(self.dc, old);
            sz.cx
        }
    }

    /// An icon of the font in the middle of `r`: what is seen of it, for the font leaves more room on some sides.
    pub fn small_icon_width(&self, ch: char) -> i32 {
        unsafe {
            let old = SelectObject(self.dc, self.fonts.get(Font::IconsSm) as HGDIOBJ);
            let width = self.fonts.ink(self.dc, Font::IconsSm, ch).map(|k| k.w());
            SelectObject(self.dc, old);
            width.unwrap_or_else(|| self.px(12.0))
        }
    }

    pub fn glyph(&self, r: R, ch: char, c: Rgb, small: bool) {
        let f = if small { Font::IconsSm } else { Font::Icons };
        let mut b = [0u16; 2];
        let w = ch.encode_utf16(&mut b);
        let drawn = unsafe {
            let old = SelectObject(self.dc, self.fonts.get(f) as HGDIOBJ);
            let drawn = self.fonts.ink(self.dc, f, ch).is_some_and(|k| {
                SetBkMode(self.dc, TRANSPARENT as i32);
                SetTextColor(self.dc, c.c());
                let (x, y) = (r.l + (r.w() - k.w()) / 2 - k.l, r.t + (r.h() - k.h()) / 2 - k.t);
                ExtTextOutW(self.dc, x, y, 0, null_mut(), w.as_ptr(), w.len() as u32, null_mut()) != 0
            });
            SelectObject(self.dc, old);
            drawn
        };
        if !drawn {
            self.text_center(r, &String::from_utf16_lossy(w), f, c);
        }
    }

    pub fn polyline(&self, pts: &[POINT], c: Rgb, width: i32) {
        if pts.len() < 2 {
            return;
        }
        unsafe {
            let pen = CreatePen(PS_SOLID as i32, width, c.c());
            let old = SelectObject(self.dc, pen as HGDIOBJ);
            Polyline(self.dc, pts.as_ptr(), pts.len() as i32);
            SelectObject(self.dc, old);
            DeleteObject(pen as HGDIOBJ);
        }
    }

    pub fn polygon(&self, pts: &[POINT], c: Rgb) {
        if pts.len() < 3 {
            return;
        }
        unsafe {
            let brush = CreateSolidBrush(c.c());
            let (ob, op) = (SelectObject(self.dc, brush as HGDIOBJ), SelectObject(self.dc, GetStockObject(NULL_PEN as i32)));
            Polygon(self.dc, pts.as_ptr(), pts.len() as i32);
            SelectObject(self.dc, ob);
            SelectObject(self.dc, op);
            DeleteObject(brush as HGDIOBJ);
        }
    }

    pub fn icon(&self, hicon: isize, x: i32, y: i32, size: i32) {
        if hicon != 0 {
            unsafe { DrawIconEx(self.dc, x, y, hicon as _, size, size, 0, null_mut(), 3 /*DI_NORMAL*/) };
        }
    }

    pub fn clip(&self, r: R) {
        unsafe {
            let rgn = CreateRectRgn(r.l, r.t, r.r, r.b);
            SelectClipRgn(self.dc, rgn);
            DeleteObject(rgn as HGDIOBJ);
        }
    }

    pub fn unclip(&self) {
        unsafe { SelectClipRgn(self.dc, null_mut()) };
    }

    /// Intersects `r` with the current DC clip region and restores the previous clip on return.
    pub fn with_clip(&self, r: R, f: impl FnOnce()) {
        let saved = unsafe {
            let s = SaveDC(self.dc);
            IntersectClipRect(self.dc, r.l, r.t, r.r, r.b);
            s
        };
        f();
        if saved != 0 {
            unsafe { RestoreDC(self.dc, saved) };
        }
    }
}

/// Every pixel becomes the mean of those up to `by` away, along the rows and then along the columns.
fn blur(px: &mut [u32], w: usize, h: usize, by: usize) {
    let mut line = vec![0u32; w.max(h)];
    let mut run = |px: &mut [u32], at: usize, step: usize, n: usize| {
        for (i, l) in line[..n].iter_mut().enumerate() {
            *l = px[at + i * step];
        }
        let get = |i: isize| line[i.clamp(0, n as isize - 1) as usize];
        let (mut r, mut g, mut b) = (0u32, 0u32, 0u32);
        let by = by as isize;
        for i in -by..=by {
            let p = get(i);
            (r, g, b) = (r + (p >> 16 & 255), g + (p >> 8 & 255), b + (p & 255));
        }
        let n_all = 2 * by as u32 + 1;
        for i in 0..n {
            px[at + i * step] = (r / n_all) << 16 | (g / n_all) << 8 | b / n_all;
            let (old, new) = (get(i as isize - by), get(i as isize + by + 1));
            r = r + (new >> 16 & 255) - (old >> 16 & 255);
            g = g + (new >> 8 & 255) - (old >> 8 & 255);
            b = b + (new & 255) - (old & 255);
        }
    };
    (0..h).for_each(|y| run(px, y * w, 1, w));
    (0..w).for_each(|x| run(px, x, w, h));
}

#[cfg(test)]
mod tests {
    use super::blur;
    #[test]
    fn an_even_ground_stays_and_an_edge_gets_soft() {
        let mut p = vec![0x0010_2030; 20 * 10];
        blur(&mut p, 20, 10, 4);
        assert!(p.iter().all(|c| *c == 0x0010_2030));
        let mut p: Vec<u32> = (0..200).map(|i| if i % 20 < 10 { 0 } else { 0x00FF_FFFF }).collect();
        blur(&mut p, 20, 10, 4);
        assert!(p[0] == 0 && p[19] == 0x00FF_FFFF && (p[9] & 255) > 60 && (p[9] & 255) < 200);
    }
}
