//! Choosing what to record: the screen under the pointer, or what the user drags over.
use super::*;
use std::cell::Cell;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{RegisterHotKey, ReleaseCapture, SetCapture, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent, UnregisterHotKey, VK_ESCAPE};

const SHADE: u8 = 120; // how much the rest of the screens darkens
const SLIP: i32 = 6; // a hand that moves this little has clicked

#[derive(Clone, Copy)]
struct Pick {
    from: Option<POINT>, // where the button went down
    now: Rt,
    done: Option<Option<Rt>>,
    label: HWND,
    hot: bool, // the pointer is on the button
}

thread_local! {
    static PICK: Cell<Pick> = const { Cell::new(Pick { from: None, now: (0, 0, 0, 0), done: None, label: null_mut(), hot: false }) };
}

unsafe fn monitor(m: HMONITOR) -> Rt {
    let mut i: MONITORINFO = zeroed();
    i.cbSize = size_of::<MONITORINFO>() as u32;
    GetMonitorInfoW(m, &mut i);
    (i.rcMonitor.left, i.rcMonitor.top, i.rcMonitor.right, i.rcMonitor.bottom)
}
fn rect(r: Rt) -> RECT {
    RECT { left: r.0, top: r.1, right: r.2, bottom: r.3 }
}
unsafe fn pointer() -> POINT {
    let mut p: POINT = zeroed();
    GetCursorPos(&mut p);
    p
}
pub(super) unsafe fn screen_of(r: Rt) -> Rt {
    monitor(MonitorFromRect(&rect(r), MONITOR_DEFAULTTONEAREST))
}
/// `v` in the scale of the screen `r` is on.
pub(super) unsafe fn px(r: Rt, v: i32) -> i32 {
    let (mut x, mut y) = (96, 96);
    GetDpiForMonitor(MonitorFromRect(&rect(r), MONITOR_DEFAULTTONEAREST), MDT_EFFECTIVE_DPI, &mut x, &mut y);
    v * x.max(96) as i32 / 96
}

/// The whole screen the pointer is on.
pub(super) unsafe fn here() -> Option<Rt> {
    let r = monitor(MonitorFromPoint(pointer(), MONITOR_DEFAULTTONEAREST));
    (r.2 > r.0).then_some(r)
}

/// What is chosen by going from `a` to `b`, on the screen `on` where it began: only one screen can be copied quickly.
/// None for a click, which means all of it.
fn dragged(a: (i32, i32), b: (i32, i32), on: Rt) -> Option<Rt> {
    let b = (b.0.clamp(on.0, on.2), b.1.clamp(on.1, on.3));
    let slip = (a.0 - b.0).abs() < SLIP && (a.1 - b.1).abs() < SLIP;
    (!slip).then_some((a.0.min(b.0), a.1.min(b.1), a.0.max(b.0), a.1.max(b.1)))
}

/// Darkens the screens until the user has chosen. Takes the keyboard from nobody.
pub(super) unsafe fn area() -> Option<Rt> {
    let at = |i| GetSystemMetrics(i);
    let all = (at(SM_XVIRTUALSCREEN), at(SM_YVIRTUALSCREEN), at(SM_CXVIRTUALSCREEN), at(SM_CYVIRTUALSCREEN));
    let hi = GetModuleHandleW(null());
    let ex = WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
    let name = frame::class("SmoothRecordPick", Some(answer), GetStockObject(BLACK_BRUSH), LoadCursorW(null_mut(), IDC_CROSS));
    let shade = CreateWindowExW(ex | WS_EX_LAYERED, name.as_ptr(), null(), WS_POPUP, all.0, all.1, all.2, all.3, null_mut(), null_mut(), hi, null());
    if shade.is_null() {
        return None;
    }
    SetLayeredWindowAttributes(shade, 0, SHADE, LWA_ALPHA);
    let screen = here()?;
    let (w, h) = (px(screen, 460), px(screen, 52));
    let name = frame::class("SmoothRecordHint", Some(hint), null_mut(), LoadCursorW(null_mut(), IDC_ARROW));
    let label = CreateWindowExW(ex | WS_EX_LAYERED, name.as_ptr(), null(), WS_POPUP, (screen.0 + screen.2 - w) / 2, screen.1 + px(screen, 48), w, h, null_mut(), null_mut(), hi, null());
    SetLayeredWindowAttributes(label, 0, 255, LWA_ALPHA);
    let round: i32 = 2;
    windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute(label, 33, &round as *const _ as *const _, 4); // DWMWA_WINDOW_CORNER_PREFERENCE
    PICK.set(Pick { from: None, now: (0, 0, 0, 0), done: None, label, hot: false });
    ShowWindow(shade, SW_SHOWNOACTIVATE);
    ShowWindow(label, SW_SHOWNOACTIVATE);
    // Esc for as long as this takes, whoever has the keyboard
    RegisterHotKey(shade, 1, 0, VK_ESCAPE as u32);
    let mut m: MSG = zeroed();
    while PICK.get().done.is_none() && !STOP.load(Relaxed) && GetMessageW(&mut m, null_mut(), 0, 0) > 0 {
        DispatchMessageW(&m);
    }
    UnregisterHotKey(shade, 1);
    DestroyWindow(label);
    DestroyWindow(shade);
    windows_sys::Win32::Graphics::Dwm::DwmFlush(); // it is gone from the screen before the first picture
    PICK.get().done.flatten().map(|r| plan::grow(r, screen_of(r)))
}

unsafe extern "system" fn answer(hw: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let mut p = PICK.get();
    match msg {
        WM_MOUSEACTIVATE => return MA_NOACTIVATE as LRESULT,
        WM_LBUTTONDOWN => {
            SetCapture(hw);
            PICK.set(Pick { from: Some(pointer()), ..p });
        }
        WM_MOUSEMOVE => {
            let Some(a) = p.from else { return 0 };
            let b = pointer();
            let now = dragged((a.x, a.y), (b.x, b.y), monitor(MonitorFromPoint(a, MONITOR_DEFAULTTONEAREST))).unwrap_or_default();
            if now != p.now {
                p.now = now;
                PICK.set(p);
                // what is chosen stays as bright as it is
                let mut w: RECT = zeroed();
                GetWindowRect(hw, &mut w);
                let all = CreateRectRgn(0, 0, w.right - w.left, w.bottom - w.top);
                let hole = CreateRectRgn(now.0 - w.left, now.1 - w.top, now.2 - w.left, now.3 - w.top);
                CombineRgn(all, all, hole, RGN_DIFF);
                DeleteObject(hole);
                SetWindowRgn(hw, all, 1);
                InvalidateRect(p.label, null(), 0);
            }
        }
        WM_LBUTTONUP => {
            let Some(a) = p.from else { return 0 };
            let (b, on) = (pointer(), monitor(MonitorFromPoint(a, MONITOR_DEFAULTTONEAREST)));
            p.done = Some(Some(dragged((a.x, a.y), (b.x, b.y), on).unwrap_or(on)));
            PICK.set(p);
            ReleaseCapture();
        }
        WM_RBUTTONUP | WM_HOTKEY | WM_CLOSE => {
            p.done = Some(None);
            PICK.set(p);
            ReleaseCapture();
        }
        _ => return DefWindowProcW(hw, msg, wp, lp),
    }
    0
}

const WM_MOUSELEAVE: u32 = 0x02A3;

/// Where the button for the whole screen is, in a hint of this size.
fn button(w: i32, h: i32) -> RECT {
    let gap = h * 8 / 52;
    RECT { left: w - gap - h * 150 / 52, top: gap, right: w - gap, bottom: h - gap }
}

unsafe extern "system" fn hint(hw: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let mut p = PICK.get();
    let mut c: RECT = zeroed();
    GetClientRect(hw, &mut c);
    let b = button(c.right, c.bottom);
    let on = || PtInRect(&b, POINT { x: (lp & 0xffff) as i16 as i32, y: (lp >> 16 & 0xffff) as i16 as i32 }) != 0;
    match msg {
        WM_PAINT => paint(hw, c, b, p),
        WM_MOUSEACTIVATE => return MA_NOACTIVATE as LRESULT,
        WM_MOUSEMOVE | WM_MOUSELEAVE => {
            let hot = msg == WM_MOUSEMOVE && on();
            if hot != p.hot {
                p.hot = hot;
                PICK.set(p);
                InvalidateRect(hw, null(), 0);
            }
            if msg == WM_MOUSEMOVE {
                TrackMouseEvent(&mut TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hw, dwHoverTime: 0 });
            }
        }
        WM_LBUTTONUP if on() => {
            let mut w: RECT = zeroed();
            GetWindowRect(hw, &mut w);
            p.done = Some(Some(screen_of((w.left, w.top, w.right, w.bottom))));
            PICK.set(p);
        }
        WM_RBUTTONUP => {
            p.done = Some(None);
            PICK.set(p);
        }
        _ => return DefWindowProcW(hw, msg, wp, lp),
    }
    0
}

/// While something is being dragged, its size; else what to do, and the button.
unsafe fn paint(hw: HWND, c: RECT, b: RECT, p: Pick) {
    let mut ps: PAINTSTRUCT = zeroed();
    let to = BeginPaint(hw, &mut ps);
    let (dc, bmp) = (CreateCompatibleDC(to), CreateCompatibleBitmap(to, c.right, c.bottom));
    let blank = SelectObject(dc, bmp);
    let fill = |r: &RECT, color| {
        let brush = CreateSolidBrush(color);
        FillRect(dc, r, brush);
        DeleteObject(brush);
    };
    fill(&c, 0x0024_2020);
    let font = CreateFontW(-(c.bottom * 14 / 52), 0, 0, 0, 600, 0, 0, 0, 1, 0, 0, 5, 0, wide("Segoe UI").as_ptr());
    let old = SelectObject(dc, font);
    SetBkMode(dc, TRANSPARENT as i32);
    SetTextColor(dc, 0x00FF_FFFF);
    let write = |text: &str, mut r: RECT| {
        DrawTextW(dc, wide(text).as_ptr(), -1, &mut r, DT_SINGLELINE | DT_VCENTER | DT_CENTER | DT_NOPREFIX);
    };
    let r = p.now;
    if r.2 > r.0 {
        write(&format!("{} × {}", r.2 - r.0, r.3 - r.1), c);
    } else {
        write(t!("Выделите область. Esc — отмена", "Drag over an area. Esc cancels"), RECT { right: b.left, ..c });
        let brush = CreateSolidBrush(if p.hot { 0x0064_5858 } else { 0x0046_3E3E });
        let (olds, pen) = (SelectObject(dc, brush), SelectObject(dc, GetStockObject(NULL_PEN)));
        let round = (b.bottom - b.top) / 2;
        RoundRect(dc, b.left, b.top, b.right, b.bottom, round, round);
        SelectObject(dc, pen);
        SelectObject(dc, olds);
        DeleteObject(brush);
        write(t!("Весь экран", "Full screen"), b);
    }
    BitBlt(to, 0, 0, c.right, c.bottom, dc, 0, 0, SRCCOPY);
    SelectObject(dc, old);
    DeleteObject(font);
    SelectObject(dc, blank);
    DeleteObject(bmp);
    DeleteDC(dc);
    EndPaint(hw, &ps);
}

#[cfg(test)]
mod tests {
    use super::{button, dragged};

    #[test]
    fn the_button_fits_into_the_hint() {
        for scale in [100, 150, 250] {
            let (w, h) = (460 * scale / 100, 52 * scale / 100);
            let b = button(w, h);
            assert!(b.left > w / 2 && b.right < w && b.top > 0 && b.bottom < h && b.top == h - b.bottom);
        }
    }

    #[test]
    fn a_click_is_the_whole_screen_and_a_drag_stays_on_its_own() {
        let on = (0, 0, 1920, 1080);
        assert_eq!(dragged((100, 100), (103, 98), on), None);
        assert_eq!(dragged((100, 100), (300, 200), on), Some((100, 100, 300, 200)));
        assert_eq!(dragged((300, 200), (100, 100), on), Some((100, 100, 300, 200)));
        assert_eq!(dragged((1800, 900), (2500, 1300), on), Some((1800, 900, 1920, 1080)));
        assert_eq!(dragged((-100, 50), (400, 90), (-1920, 0, 0, 1080)), Some((-100, 50, 0, 90)));
        assert_eq!(dragged((100, 100), (101, 400), on), Some((100, 100, 101, 400)), "narrow is not a click");
    }
}
