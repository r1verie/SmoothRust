//! A window that takes other colours fades over to them: a picture of how it was lies on it for a moment and dissolves.
//! There is nothing here before and after that.
#![allow(unsafe_op_in_unsafe_fn)]
use std::ptr;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Dwm::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::Storage::Xps::PrintWindow;
use windows_sys::Win32::System::SystemInformation::GetTickCount64;
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const TIME: f32 = 260.0;
const SINCE: *const u16 = windows_sys::core::w!("SmoothFadeSince");
const ON_IT: *const u16 = windows_sys::core::w!("SmoothFade");

/// How much of the old picture is left.
fn left(ms: u64) -> f32 {
    let t = (ms as f32 / TIME).min(1.0);
    1.0 - t * t * (3.0 - 2.0 * t)
}

/// Call it before the window takes its new colours.
/// # Safety
/// `h` is a window of the calling thread, which runs a message loop.
pub unsafe fn over(h: HWND) {
    // One is on its way already: the picture on it is the right one.
    if !crate::motion::enabled() || IsWindowVisible(h) == 0 || IsIconic(h) != 0 || !GetPropW(h, ON_IT).is_null() { return; }
    let (mut all, mut seen) = (RECT::default(), RECT::default());
    GetWindowRect(h, &mut all);
    if DwmGetWindowAttribute(h, DWMWA_EXTENDED_FRAME_BOUNDS as u32, (&mut seen as *mut RECT).cast(), size_of::<RECT>() as u32) != 0 || seen.left < all.left || seen.right > all.right { seen = all; }
    let (w, t) = (seen.right - seen.left, seen.bottom - seen.top);
    if w <= 0 || t <= 0 { return; }
    let Some(picture) = shoot(h, &all, &seen) else { return };
    const SS_BITMAP: u32 = 0xE;
    let o = CreateWindowExW(WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW, windows_sys::core::w!("STATIC"), ptr::null(), WS_POPUP | SS_BITMAP, seen.left, seen.top, w, t, h, ptr::null_mut(), ptr::null_mut(), ptr::null());
    if o.is_null() { DeleteObject(picture); return; }
    SendMessageW(o, STM_SETIMAGE, IMAGE_BITMAP as usize, picture as isize);
    if IsZoomed(h) == 0 {
        let d = (16 * GetDpiForWindow(h).max(96) / 96) as i32;
        SetWindowRgn(o, CreateRoundRectRgn(0, 0, w + 1, t + 1, d, d), 0);
    }
    SetPropW(o, SINCE, (GetTickCount64() | 1) as _);
    SetPropW(h, ON_IT, o);
    SetLayeredWindowAttributes(o, 0, 255, LWA_ALPHA);
    ShowWindow(o, SW_SHOWNOACTIVATE);
    UpdateWindow(o);
    if SetTimer(o, 1, 10, Some(step)) == 0 { end(o); }
}

/// The part of the window that is seen, without the invisible border around it.
unsafe fn shoot(h: HWND, all: &RECT, seen: &RECT) -> Option<HBITMAP> {
    const FULL: u32 = 2; // PW_RENDERFULLCONTENT
    let screen = GetDC(ptr::null_mut());
    let make = |w: i32, t: i32| {
        // Without transparency, or the picture would be mixed with what it holds there.
        let mut i: BITMAPINFO = std::mem::zeroed();
        i.bmiHeader = BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -t, biPlanes: 1, biBitCount: 24, ..std::mem::zeroed() };
        CreateDIBSection(screen, &i, DIB_RGB_COLORS, &mut ptr::null_mut(), ptr::null_mut(), 0)
    };
    let (a, b) = (CreateCompatibleDC(screen), CreateCompatibleDC(screen));
    let (w, t) = (seen.right - seen.left, seen.bottom - seen.top);
    let (whole, part) = (make(all.right - all.left, all.bottom - all.top), make(w, t));
    let mut done = false;
    if !whole.is_null() && !part.is_null() {
        let (x, y) = (SelectObject(a, whole), SelectObject(b, part));
        done = PrintWindow(h, a, FULL) != 0 && BitBlt(b, 0, 0, w, t, a, seen.left - all.left, seen.top - all.top, SRCCOPY) != 0;
        SelectObject(a, x);
        SelectObject(b, y);
    }
    DeleteDC(a);
    DeleteDC(b);
    ReleaseDC(ptr::null_mut(), screen);
    if !whole.is_null() { DeleteObject(whole); }
    if !done && !part.is_null() { DeleteObject(part); }
    done.then_some(part)
}

unsafe extern "system" fn step(o: HWND, _: u32, _: usize, _: u32) {
    let ms = GetTickCount64().saturating_sub(GetPropW(o, SINCE) as u64);
    if ms as f32 >= TIME { return end(o); }
    SetLayeredWindowAttributes(o, 0, (left(ms) * 255.0) as u8, LWA_ALPHA);
}
unsafe fn end(o: HWND) {
    KillTimer(o, 1);
    let h = GetWindow(o, GW_OWNER);
    if !h.is_null() { RemovePropW(h, ON_IT); }
    RemovePropW(o, SINCE);
    let picture = SendMessageW(o, STM_SETIMAGE, IMAGE_BITMAP as usize, 0);
    DestroyWindow(o);
    if picture != 0 { DeleteObject(picture as _); }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_lie_on_the_window_first_and_end_at_the_goal() {
        let f = RECT { left: 100, top: 50, right: 900, bottom: 650 };
        for goal in [(500, 1000), (500, 10)] {
            for i in 0..64 {
                let y = (600 * i / 64, 600 * (i + 1) / 64);
                let at = |t| strip_at(&f, goal, y, i as f32 / 63.0, t);
                assert_eq!(at(0.0), [100, 50 + y.0, 900, 50 + y.1]);
                assert_eq!(at(1.0), [goal.0 - 5, goal.1, goal.0 + 5, goal.1 + 2]);
                // no gap to the next one on the way
                if i < 63 {
                    let next = strip_at(&f, goal, (y.1, 600 * (i + 2) / 64), (i + 1) as f32 / 63.0, 0.4);
                    assert_eq!(at(0.4)[3].max(next[1]) - next[1] <= 2, true);
                }
            }
        }
    }

    #[test]
    fn it_dissolves_evenly_and_ends() {
        assert_eq!((left(0), left(TIME as u64), left(9999)), (1.0, 0.0, 0.0));
        assert!((left(130) - 0.5).abs() < 0.01);
        assert!((0..26).all(|i| left(i * 10) >= left(i * 10 + 10)));
    }
}


/// Animates a foreground window into a point on the bar while the requested
/// close or minimize takes place. The frame lives only in memory.
pub fn genie(window: isize, target: (i32, i32), action: impl FnOnce() + Send + 'static) {
    std::thread::spawn(move || unsafe {
        let window = window as HWND;
        let mut frame = RECT::default();
        if GetForegroundWindow() != window || IsIconic(window) != 0
            || DwmGetWindowAttribute(window, DWMWA_EXTENDED_FRAME_BOUNDS as u32, (&mut frame as *mut RECT).cast(), size_of::<RECT>() as u32) != 0
        {
            return action();
        }
        let (width, height) = (frame.right - frame.left, frame.bottom - frame.top);
        if width <= 0 || height <= 0 || i64::from(width) * i64::from(height) > 24_000_000 {
            return action();
        }
        let screen = GetDC(ptr::null_mut());
        let source = CreateCompatibleDC(screen);
        let bitmap = CreateCompatibleBitmap(screen, width, height);
        let old = SelectObject(source, bitmap);
        let captured = !bitmap.is_null() && !source.is_null()
            && BitBlt(source, 0, 0, width, height, screen, frame.left, frame.top, SRCCOPY) != 0;
        ReleaseDC(ptr::null_mut(), screen);
        if captured {
            sweep(&frame, target, source, action);
        } else {
            action();
        }
        if !source.is_null() {
            if !old.is_null() { SelectObject(source, old); }
            DeleteDC(source);
        }
        if !bitmap.is_null() { DeleteObject(bitmap); }
    });
}

/// How long a window takes to the bar.
const WAY: f32 = 0.34;
/// Where a strip of the window is at `t`: its left, top, right and bottom edge. `row`: 0 for the topmost, 1 for the last.
fn strip_at(frame: &RECT, target: (i32, i32), (y0, y1): (i32, i32), row: f32, t: f32) -> [i32; 4] {
    let lerp = |a: i32, b: i32, k: f32| (a as f32 + (b - a) as f32 * k).round() as i32;
    let near = if target.1 >= frame.bottom { row } else { 1.0 - row };
    let pull = (t + t * (1.0 - t) * (near - 0.5)).clamp(0.0, 1.0);
    [lerp(frame.left, target.0 - 5, pull), lerp(frame.top + y0, target.1, t), lerp(frame.right, target.0 + 5, pull), lerp(frame.top + y1, target.1 + 2, t)]
}
fn eased(t: f32) -> f32 { t * t * (3.0 - 2.0 * t) }

/// The same for a window that has just been minimised by something else. Windows still has its picture, and paints it.
pub fn genie_minimised(window: isize, target: (i32, i32)) {
    use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
    static ON: AtomicU32 = AtomicU32::new(0);
    // "Show desktop" puts all of them away at once: that is no moment for a show.
    if ON.fetch_add(1, Relaxed) >= 2 { ON.fetch_sub(1, Relaxed); return; }
    let h = window as HWND;
    // The animation of Windows would be seen behind ours.
    let quiet = crate::fg::NoTransitions::new(h);
    let done = std::thread::Builder::new().spawn({ let quiet = Held(quiet); move || unsafe { let _quiet = quiet; fly(window as HWND, target); ON.fetch_sub(1, Relaxed); } });
    if done.is_err() { ON.fetch_sub(1, Relaxed); }
}
/// A window handle may be used from any thread.
struct Held(#[allow(dead_code)] crate::fg::NoTransitions);
unsafe impl Send for Held {}

/// Where a minimised window was, without the invisible border around it; `size` as Windows shows it.
unsafe fn was_at(h: HWND, size: SIZE) -> Option<RECT> {
    let mut p = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..std::mem::zeroed() };
    if GetWindowPlacement(h, &mut p) == 0 { return None; }
    let mut m = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..std::mem::zeroed() };
    if GetMonitorInfoW(MonitorFromRect(&p.rcNormalPosition, MONITOR_DEFAULTTONEAREST), &mut m) == 0 { return None; }
    if p.flags & WPF_RESTORETOMAXIMIZED != 0 { return Some(m.rcWork); }
    let n = p.rcNormalPosition;
    // It is counted from the corner of the work area.
    let (x, y) = (n.left + m.rcWork.left - m.rcMonitor.left + (n.right - n.left - size.cx) / 2, n.top + m.rcWork.top - m.rcMonitor.top);
    Some(RECT { left: x, top: y, right: x + size.cx, bottom: y + size.cy })
}

unsafe fn fly(h: HWND, target: (i32, i32)) {
    const STRIPS: i32 = 64;
    windows_sys::Win32::UI::HiDpi::SetThreadDpiAwarenessContext(windows_sys::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    let o = CreateWindowExW(
        WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOREDIRECTIONBITMAP,
        windows_sys::core::w!("STATIC"), ptr::null(), WS_POPUP, 0, 0, 1, 1, ptr::null_mut(), ptr::null_mut(), ptr::null_mut(), ptr::null(),
    );
    if o.is_null() { return; }
    struct Strips(Vec<isize>, HWND);
    impl Drop for Strips { fn drop(&mut self) { unsafe { for &t in &self.0 { DwmUnregisterThumbnail(t); } DestroyWindow(self.1); } } }
    let mut all = Strips(Vec::with_capacity(STRIPS as usize), o);
    let mut size = SIZE::default();
    for _ in 0..STRIPS {
        let mut t = 0isize;
        if DwmRegisterThumbnail(o, h, &mut t) != 0 { return; }
        all.0.push(t);
    }
    if DwmQueryThumbnailSourceSize(all.0[0], &mut size) != 0 || size.cx <= 0 || size.cy <= 0 { return; }
    let Some(frame) = was_at(h, size) else { return };
    let (left, top) = (frame.left.min(target.0 - 8), frame.top.min(target.1 - 8));
    let (w, t) = (frame.right.max(target.0 + 8) - left, frame.bottom.max(target.1 + 8) - top);
    let tall = frame.bottom - frame.top;
    let put = |k: f32, first: bool| {
        for (i, &id) in all.0.iter().enumerate() {
            let i = i as i32;
            let part = |of: i32| (of * i / STRIPS, of * (i + 1) / STRIPS);
            let [x0, a, x1, b] = strip_at(&frame, target, part(tall), i as f32 / (STRIPS - 1) as f32, k);
            let (s0, s1) = part(size.cy);
            let mut p: DWM_THUMBNAIL_PROPERTIES = std::mem::zeroed();
            p.dwFlags = DWM_TNP_RECTDESTINATION | if first { DWM_TNP_RECTSOURCE | DWM_TNP_VISIBLE | DWM_TNP_OPACITY } else { 0 };
            p.rcDestination = RECT { left: x0 - left, top: a - top, right: x1.max(x0 + 1) - left, bottom: b.max(a + 1) - top };
            p.rcSource = RECT { left: 0, top: s0, right: size.cx, bottom: s1 };
            (p.fVisible, p.opacity) = (1, 255);
            DwmUpdateThumbnailProperties(id, &p);
        }
    };
    put(0.0, true);
    SetLayeredWindowAttributes(o, 0, 255, LWA_ALPHA);
    SetWindowPos(o, HWND_TOPMOST, left, top, w, t, SWP_NOACTIVATE | SWP_SHOWWINDOW);
    let start = std::time::Instant::now();
    loop {
        let k = start.elapsed().as_secs_f32() / WAY;
        // Back already: the real one is in its place.
        if k >= 1.0 || IsIconic(h) == 0 { break; }
        put(eased(k), false);
        if DwmFlush() != 0 { std::thread::sleep(std::time::Duration::from_millis(8)); }
    }
}

unsafe fn sweep(frame: &RECT, target: (i32, i32), source: HDC, action: impl FnOnce()) {
    let (left, top) = (frame.left.min(target.0 - 8), frame.top.min(target.1 - 8));
    let (width, height) = (frame.right.max(target.0 + 8) - left, frame.bottom.max(target.1 + 8) - top);
    if i64::from(width) * i64::from(height) > 24_000_000 { return action(); }
    let overlay = CreateWindowExW(
        WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
        windows_sys::core::w!("STATIC"), ptr::null(), WS_POPUP,
        left, top, width, height, ptr::null_mut(), ptr::null_mut(), ptr::null_mut(), ptr::null(),
    );
    if overlay.is_null() { return action(); }
    let dc = GetDC(overlay);
    let buffer = CreateCompatibleDC(dc);
    let bitmap = CreateCompatibleBitmap(dc, width, height);
    let old = SelectObject(buffer, bitmap);
    const KEY: u32 = 0x00ff00ff;
    let brush = CreateSolidBrush(KEY);
    let area = RECT { left: 0, top: 0, right: width, bottom: height };
    if !buffer.is_null() && !bitmap.is_null() && !brush.is_null() {
        let origin = POINT { x: left, y: top };
        let size = SIZE { cx: width, cy: height };
        let zero = POINT::default();
        let (sw, sh) = (frame.right - frame.left, frame.bottom - frame.top);
        let draw = |t: f32| {
            FillRect(buffer, &area, brush);
            for strip in 0..96 {
                let (y0, y1) = (sh * strip / 96, sh * (strip + 1) / 96);
                if y0 == y1 { continue; }
                let [x0, a, x1, b] = strip_at(frame, target, (y0, y1), strip as f32 / 95.0, t);
                StretchBlt(buffer, x0 - left, a - top, (x1 - x0).max(1), (b - a).max(1),
                    source, 0, y0, sw, y1 - y0, SRCCOPY);
            }
            UpdateLayeredWindow(overlay, dc, &origin, &size, buffer, &zero, KEY, ptr::null(), ULW_COLORKEY);
        };
        draw(0.0);
        ShowWindow(overlay, SW_SHOWNOACTIVATE);
        action();
        let start = std::time::Instant::now();
        loop {
            let time = (start.elapsed().as_secs_f32() / WAY).min(1.0);
            if time >= 1.0 { break; }
            draw(eased(time));
            std::thread::sleep(std::time::Duration::from_millis(12));
        }
    } else {
        action();
    }
    if !brush.is_null() { DeleteObject(brush); }
    if !buffer.is_null() {
        if !old.is_null() { SelectObject(buffer, old); }
        DeleteDC(buffer);
    }
    if !bitmap.is_null() { DeleteObject(bitmap); }
    ReleaseDC(overlay, dc);
    DestroyWindow(overlay);
}
