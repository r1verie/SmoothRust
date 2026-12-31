//! A caret that glides to where the text goes on, and fades instead of blinking, for the plain text fields of Windows.
//! It is a small window of its own over the field. It moves only while somebody types, and nothing runs once it is at rest.
#![allow(unsafe_op_in_unsafe_fn)]
use std::{cell::Cell, ptr, time::Instant};
use windows_sys::Win32::{
    Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, SIZE, WPARAM},
    Graphics::Gdi::{AC_SRC_ALPHA, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION, CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, GetTextColor, GetTextMetricsW, HFONT, MapWindowPoints, ReleaseDC, SelectObject, TEXTMETRICW},
    UI::{
        HiDpi::GetDpiForWindow,
        Input::KeyboardAndMouse::GetFocus,
        Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
        WindowsAndMessaging::*,
    },
};

const TICK: usize = 0x5CA2;
const ID: usize = 0x5CA2;
/// How long it stays, goes, is away and comes, and when it stops doing so: as long as Windows itself blinks.
const HOLD: f32 = 520.0;
const FADE: f32 = 150.0;
const AWAY: f32 = 330.0;
const REST: f32 = 5000.0;

struct Caret {
    win: Cell<HWND>,
    ink: Option<COLORREF>,
    colour: Cell<COLORREF>,
    /// Where it is, and where it goes.
    at: Cell<f32>,
    to: Cell<(i32, i32)>,
    on: Cell<bool>,
    native_hidden: Cell<bool>,
    painted: Cell<Option<(COLORREF, u8, i32, i32)>>,
    typed: Cell<Instant>,
    step: Cell<Instant>,
}

/// How much of it there is `ms` after the last key, and how long that stays so (0: it changes with every frame).
fn light(ms: f32) -> (f32, f32) {
    if ms >= REST {
        return (1.0, f32::INFINITY);
    }
    let t = ms % (HOLD + FADE + AWAY + FADE);
    match t {
        t if t < HOLD => (1.0, HOLD - t),
        t if t < HOLD + FADE => (1.0 - (t - HOLD) / FADE, 0.0),
        t if t < HOLD + FADE + AWAY => (0.0, HOLD + FADE + AWAY - t),
        t => ((t - HOLD - FADE - AWAY) / FADE, 0.0),
    }
}

fn file() -> std::path::PathBuf {
    std::path::PathBuf::from(crate::home::roaming().unwrap_or_default()).join("rust-explorer").join("smooth-writing")
}

/// Smooth writing is on, unless it was switched off. Asked whenever a field gets the keyboard, so it counts at once everywhere.
pub fn on() -> bool {
    std::fs::read_to_string(file()).map_or(true, |s| s.trim() != "0")
}

pub fn toggle() {
    let f = file();
    let next = if on() { "0" } else { "1" };
    let _ = f.parent().map(std::fs::create_dir_all);
    let _ = std::fs::write(f, next);
}

/// How high a line of the field's own font is. A field of that height in the middle of its box has its text there too.
///
/// # Safety
/// `h` must be an EDIT control of this thread.
pub unsafe fn line_height(h: HWND) -> i32 {
    let dc = GetDC(h);
    let old = SelectObject(dc, SendMessageW(h, WM_GETFONT, 0, 0) as HFONT);
    let mut m: TEXTMETRICW = std::mem::zeroed();
    GetTextMetricsW(dc, &mut m);
    SelectObject(dc, old);
    ReleaseDC(h, dc);
    m.tmHeight.max(1)
}

unsafe extern "system" fn bar(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match m {
        WM_NCHITTEST => HTTRANSPARENT as LRESULT,
        _ => DefWindowProcW(h, m, w, l),
    }
}

/// Gives the bar its picture. Windows keeps it: a bar that paints itself stayed empty at times, when its field had been
/// hidden before.
unsafe fn fill(h: HWND, c: COLORREF, alpha: u8, (wide, tall): (i32, i32)) -> bool {
    let mut bi: BITMAPINFO = std::mem::zeroed();
    bi.bmiHeader = BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: wide, biHeight: tall, biPlanes: 1, biBitCount: 32, ..std::mem::zeroed() };
    let dc = CreateCompatibleDC(ptr::null_mut());
    let mut bits = ptr::null_mut();
    let bmp = CreateDIBSection(dc, &bi, DIB_RGB_COLORS, &mut bits, ptr::null_mut(), 0);
    let mut updated = false;
    if !bmp.is_null() {
        let old = SelectObject(dc, bmp);
        let bgra = 0xFF00_0000 | (c & 0xFF) << 16 | (c & 0xFF00) | (c >> 16 & 0xFF);
        std::slice::from_raw_parts_mut(bits as *mut u32, (wide * tall) as usize).fill(bgra);
        let mix = BLENDFUNCTION { BlendOp: 0, BlendFlags: 0, SourceConstantAlpha: alpha, AlphaFormat: AC_SRC_ALPHA as u8 };
        updated = UpdateLayeredWindow(h, ptr::null_mut(), ptr::null(), &SIZE { cx: wide, cy: tall }, dc, &POINT { x: 0, y: 0 }, 0, &mix, ULW_ALPHA) != 0;
        SelectObject(dc, old);
        DeleteObject(bmp);
    }
    DeleteDC(dc);
    updated
}

impl Caret {
    /// The window it is in: the field, or the one that has the field when that is cut out along a region, where Windows
    /// does not show it.
    unsafe fn ground(&self, h: HWND) -> HWND { if self.ink.is_some() { GetParent(h) } else { h } }
    unsafe fn begin(&self, h: HWND) {
        if self.win.get().is_null() {
            let class: Vec<u16> = "SmoothCaret\0".encode_utf16().collect();
            let c = WNDCLASSW { lpfnWndProc: Some(bar), lpszClassName: class.as_ptr(), ..std::mem::zeroed() };
            RegisterClassW(&c);
            self.win.set(CreateWindowExW(WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE, class.as_ptr(), ptr::null(), WS_CHILD, 0, 0, 1, 1, self.ground(h), ptr::null_mut(), ptr::null_mut(), ptr::null()));
        }
        let ink = self.ink.unwrap_or_else(|| {
            // the colour the parent gives the text
            let dc = GetDC(h);
            SendMessageW(GetParent(h), WM_CTLCOLOREDIT, dc as usize, h as isize);
            let ink = GetTextColor(dc);
            ReleaseDC(h, dc);
            ink
        });
        if self.win.get().is_null() { return; }
        self.colour.set(ink);
        self.step.set(Instant::now());
        self.on.set(true);
        self.to.set((i32::MIN, 0));
        self.follow(h, true);
    }
    unsafe fn end(&self, h: HWND) {
        self.on.set(false);
        self.restore_native(h);
        KillTimer(h, TICK);
        ShowWindow(self.win.get(), SW_HIDE);
    }
    unsafe fn restore_native(&self, h: HWND) {
        if self.native_hidden.replace(false) && GetFocus() == h {
            ShowCaret(h);
        }
    }

    /// The text or the selection may be another one.
    unsafe fn follow(&self, h: HWND, key: bool) {
        let mut p = POINT::default();
        if GetFocus() != h || IsWindowVisible(h) == 0 || GetCaretPos(&mut p) == 0 {
            self.restore_native(h);
            ShowWindow(self.win.get(), SW_HIDE);
            return;
        }
        let was = self.to.replace((p.x, p.y));
        if was.0 == i32::MIN {
            self.at.set(p.x as f32);
        }
        if was != (p.x, p.y) || key || !self.native_hidden.get() {
            if (self.at.get() - was.0 as f32).abs() <= 0.5 {
                self.step.set(Instant::now()); // it was at rest: the way begins now, not with a jump
            }
            self.typed.set(Instant::now());
            self.tick(h);
        }
    }
    unsafe fn tick(&self, h: HWND) {
        KillTimer(h, TICK);
        if !self.on.get() { return; }
        if GetFocus() != h || IsWindowVisible(h) == 0 {
            self.restore_native(h);
            ShowWindow(self.win.get(), SW_HIDE);
            return;
        }
        let dt = self.step.replace(Instant::now()).elapsed().as_secs_f32().min(0.02);
        let (to, y) = self.to.get();
        let left = to as f32 - self.at.get();
        let moves = left.abs() > 0.5;
        self.at.set(if moves { self.at.get() + left * (1.0 - (-dt / 0.038).exp()) } else { to as f32 });
        let (much, stays) = light(self.typed.get().elapsed().as_secs_f32() * 1000.0);
        let k = GetDpiForWindow(h) as f32 / 96.0;
        let tall = line_height(h);
        let trim = (tall as f32 * 0.08).round() as i32;
        let size = ((k * 1.3).round().max(1.0) as i32, (tall - 2 * trim).max(1));
        let stamp = (self.colour.get(), (much * 255.0) as u8, size.0, size.1);
        if self.painted.get() != Some(stamp) {
            if !fill(self.win.get(), stamp.0, stamp.1, size) {
                self.restore_native(h);
                ShowWindow(self.win.get(), SW_HIDE);
                return;
            }
            self.painted.set(Some(stamp));
        }
        let mut at = POINT { x: self.at.get().round() as i32, y: y + trim };
        MapWindowPoints(h, self.ground(h), &mut at, 1);
        if SetWindowPos(self.win.get(), HWND_TOP, at.x, at.y, size.0, size.1, SWP_NOACTIVATE | SWP_SHOWWINDOW) == 0 {
            self.restore_native(h);
            return;
        }
        // Keep the native caret until we have a working custom one.
        if !self.native_hidden.get() {
            if HideCaret(h) == 0 {
                ShowWindow(self.win.get(), SW_HIDE);
                return;
            }
            self.native_hidden.set(true);
        }
        if moves || stays == 0.0 {
            crate::frames::next(h, TICK);
        } else if stays.is_finite() {
            SetTimer(h, TICK, stays as u32 + 1, None);
        }
    }
}

unsafe extern "system" fn field(h: HWND, m: u32, w: WPARAM, l: LPARAM, _: usize, data: usize) -> LRESULT {
    let c = &*(data as *const Caret);
    if m == WM_TIMER && w == TICK {
        c.tick(h);
        return 0;
    }
    if m == WM_NCDESTROY {
        c.restore_native(h);
        RemoveWindowSubclass(h, Some(field), ID);
        if c.ink.is_some() {
            DestroyWindow(c.win.get());
        }
        let r = DefSubclassProc(h, m, w, l);
        drop(Box::from_raw(data as *mut Caret));
        return r;
    }
    let r = DefSubclassProc(h, m, w, l);
    match m {
        // without animations it is the one of Windows
        WM_SETFOCUS if on() && crate::motion::enabled() && GetFocus() == h => c.begin(h),
        WM_KILLFOCUS if c.on.get() => c.end(h),
        // it had the keyboard before one could see it
        WM_SHOWWINDOW | WM_WINDOWPOSCHANGED if c.on.get() => c.follow(h, true),
        WM_CHAR | WM_KEYDOWN | WM_LBUTTONDOWN if c.on.get() => c.follow(h, true),
        WM_MOUSEMOVE | WM_LBUTTONUP | WM_LBUTTONDBLCLK | WM_PAINT | WM_SETTEXT | WM_PASTE | WM_CUT | WM_CLEAR | WM_UNDO | WM_SIZE | WM_IME_COMPOSITION | 0x00B1 | 0x00C2 if c.on.get() => c.follow(h, false),
        _ => {}
    }
    r
}

/// Gives the field `h` the gliding caret, for as long as it is there.
///
/// # Safety
/// `h` must be an EDIT control of this thread.
pub unsafe fn smooth(h: HWND) {
    smooth_in(h, None);
}

/// The same in a colour of its own, for a field with a region whose parent does not know the colour of the text.
///
/// # Safety
/// As `smooth`.
pub unsafe fn smooth_in(h: HWND, ink: Option<COLORREF>) {
    let now = Instant::now();
    let c = Box::new(Caret { ink, colour: Cell::new(0), win: Cell::new(ptr::null_mut()), at: Cell::new(0.0), to: Cell::new((i32::MIN, 0)), on: Cell::new(false), native_hidden: Cell::new(false), painted: Cell::new(None), typed: Cell::new(now), step: Cell::new(now) });
    let c = Box::into_raw(c);
    if SetWindowSubclass(h, Some(field), ID, c as usize) == 0 {
        drop(Box::from_raw(c));
    } else if GetFocus() == h && on() && crate::motion::enabled() {
        (*c).begin(h); // it already has the keyboard
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_fades_and_then_rests() {
        assert_eq!(light(0.0), (1.0, HOLD));
        assert_eq!(light(HOLD + FADE).0, 0.0);
        assert!((light(HOLD + FADE / 2.0).0 - 0.5).abs() < 0.01 && light(HOLD + FADE / 2.0).1 == 0.0);
        assert_eq!(light(REST), (1.0, f32::INFINITY));
    }
}
