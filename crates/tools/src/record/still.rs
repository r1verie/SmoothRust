//! The screens as they were at one moment: a picture is cut out of it, so an open menu or a film stands still.
use super::*;

pub(super) struct Still {
    pub(super) at: Rt,
    pub(super) dc: HDC,
    bmp: HBITMAP,
    before: HGDIOBJ,
    bits: *const u8,
}

impl Still {
    pub(super) unsafe fn take(at: Rt) -> Option<Still> {
        let (w, h) = (at.2 - at.0, at.3 - at.1);
        if w <= 0 || h <= 0 {
            return None;
        }
        let mut i: BITMAPINFO = zeroed();
        i.bmiHeader = BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, ..zeroed() };
        let screen = GetDC(null_mut());
        let dc = CreateCompatibleDC(screen);
        let mut bits = null_mut();
        let bmp = CreateDIBSection(screen, &i, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
        let mut still = None;
        if bmp.is_null() {
            DeleteDC(dc);
        } else {
            let before = SelectObject(dc, bmp);
            let ok = BitBlt(dc, 0, 0, w, h, screen, at.0, at.1, SRCCOPY | CAPTUREBLT) != 0;
            GdiFlush();
            still = Some(Still { at, dc, bmp, before, bits: bits.cast() }).filter(|_| ok);
        }
        ReleaseDC(null_mut(), screen);
        still
    }
    /// The part `r`, row by row: blue, green, red and 255.
    pub(super) fn cut(&self, r: Rt) -> (u32, u32, Vec<u8>) {
        let a = self.at;
        let r = plan::within(r, a);
        let (w, h, line) = ((r.2 - r.0).max(0) as usize, (r.3 - r.1).max(0) as usize, (a.2 - a.0) as usize * 4);
        // Safe: the bitmap has as many bytes as `at` says, and lives as long as `self`.
        let all = unsafe { std::slice::from_raw_parts(self.bits, line * (a.3 - a.1) as usize) };
        let mut px = Vec::with_capacity(w * h * 4);
        for y in 0..h {
            px.extend_from_slice(&all[((r.1 - a.1) as usize + y) * line + (r.0 - a.0) as usize * 4..][..w * 4]);
        }
        px.chunks_exact_mut(4).for_each(|p| p[3] = 255);
        (w as u32, h as u32, px)
    }
}

impl Drop for Still {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.before);
            DeleteObject(self.bmp);
            DeleteDC(self.dc);
        }
    }
}
