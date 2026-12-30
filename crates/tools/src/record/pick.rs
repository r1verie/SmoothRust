//! Choosing what to take a picture of or to record: what the user drags over, a window, or a whole screen.
use super::*;
use std::cell::{Cell, RefCell};
use windows_sys::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DwmFlush, DwmGetWindowAttribute, DwmSetWindowAttribute};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{RegisterHotKey, ReleaseCapture, SetCapture, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent, UnregisterHotKey, VK_ESCAPE};

const SHADE: u8 = 120; // how much the rest of the screens darkens
const SLIP: i32 = 6; // a hand that moves this little has clicked

/// What was chosen, and how.
pub(super) enum Choice {
    Picture(Rt, still::Still),
    Film(Rt),
}

#[derive(Clone, Copy, PartialEq)]
enum Part {
    Picture,
    Film,
    Screen,
}

const NONE: Rt = (0, 0, 0, 0);

#[derive(Clone, Copy)]
struct Pick {
    from: Option<POINT>, // where the button went down
    now: Rt,             // what is dragged over
    over: Rt,            // the window under the pointer
    done: Option<Option<Rt>>,
    shade: HWND,
    under: HWND,
    label: HWND,
    still: HDC,
    hot: Option<Part>, // what of the hint the pointer is on
    picture: bool,
    film: bool, // may be chosen
    all: Rt,    // every screen
}

thread_local! {
    static PICK: Cell<Pick> = const { Cell::new(Pick { from: None, now: NONE, over: NONE, done: None, shade: null_mut(), under: null_mut(), label: null_mut(), still: null_mut(), hot: None, picture: false, film: false, all: NONE }) };
    static WINDOWS: RefCell<Vec<Rt>> = const { RefCell::new(vec![]) }; // the front one first
    static READY: RefCell<Option<thread::JoinHandle<()>>> = const { RefCell::new(None) };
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

/// What is chosen by going from `a` to `b` inside of `on`. A film stays on the screen where it began: only one can be copied quickly.
/// None for a click, which means the window there.
fn dragged(a: (i32, i32), b: (i32, i32), on: Rt) -> Option<Rt> {
    let b = (b.0.clamp(on.0, on.2), b.1.clamp(on.1, on.3));
    let slip = (a.0 - b.0).abs() < SLIP && (a.1 - b.1).abs() < SLIP;
    (!slip).then_some((a.0.min(b.0), a.1.min(b.1), a.0.max(b.0), a.1.max(b.1)))
}

/// The front window at `p`, or nothing.
fn window_at(windows: &[Rt], p: (i32, i32)) -> Rt {
    windows.iter().copied().find(|r| (r.0..r.2).contains(&p.0) && (r.1..r.3).contains(&p.1)).unwrap_or(NONE)
}

unsafe extern "system" fn collect(h: HWND, _: LPARAM) -> i32 {
    let ex = GetWindowLongPtrW(h, GWL_EXSTYLE) as u32;
    // the bar, tips and what other programs lay over the whole screen are nothing to click on
    let aside = ex & (WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT) != 0 && ex & WS_EX_APPWINDOW == 0;
    let mut cloaked = 0u32;
    DwmGetWindowAttribute(h, DWMWA_CLOAKED as u32, &mut cloaked as *mut _ as *mut _, 4);
    if aside || cloaked != 0 || IsWindowVisible(h) == 0 || IsIconic(h) != 0 {
        return 1;
    }
    let mut class = [0u16; 32];
    let n = GetClassNameW(h, class.as_mut_ptr(), 32).max(0) as usize;
    if ["Progman", "WorkerW"].contains(&String::from_utf16_lossy(&class[..n]).as_str()) {
        return 1;
    }
    let mut r: RECT = zeroed();
    // without the shadow
    if DwmGetWindowAttribute(h, DWMWA_EXTENDED_FRAME_BOUNDS as u32, &mut r as *mut _ as *mut _, size_of::<RECT>() as u32) == 0 && r.right - r.left > SLIP && r.bottom - r.top > SLIP {
        WINDOWS.with_borrow_mut(|w| w.push((r.left, r.top, r.right, r.bottom)));
    }
    1
}

/// The encoder of the graphics card takes a while, so it begins as soon as a film is wanted, and never for a picture.
fn soon() {
    READY.with_borrow_mut(|r| _ = r.get_or_insert_with(|| thread::spawn(|| unsafe { capture::get_ready() })));
}

/// Darkens the screens until the user has chosen. Takes the keyboard from nobody. For a picture they stand still.
pub(super) unsafe fn area(picture: bool, film: bool) -> Option<Choice> {
    let at = |i| GetSystemMetrics(i);
    let (x, y) = (at(SM_XVIRTUALSCREEN), at(SM_YVIRTUALSCREEN));
    let all = (x, y, x + at(SM_CXVIRTUALSCREEN), y + at(SM_CYVIRTUALSCREEN));
    let still = still::Still::take(all)?;
    let screen = here()?;
    EnumWindows(Some(collect), 0);
    let hi = GetModuleHandleW(null());
    let ex = WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED;
    let cross = LoadCursorW(null_mut(), IDC_CROSS);
    let window = |name: &str, answer: WNDPROC, brush, cursor, r: Rt| {
        let name = frame::class(name, answer, brush, cursor);
        CreateWindowExW(ex, name.as_ptr(), null(), WS_POPUP, r.0, r.1, r.2 - r.0, r.3 - r.1, null_mut(), null_mut(), hi, null())
    };
    // What stands still, over it the shade with a hole for what is dragged over, and the hint.
    let under = window("SmoothSnipStill", Some(answer), null_mut(), cross, all);
    let shade = window("SmoothRecordPick", Some(answer), GetStockObject(BLACK_BRUSH), cross, all);
    let (w, h) = (px(screen, if film { WIDE } else { WIDE - SWITCH }), px(screen, HIGH));
    let (l, t) = ((screen.0 + screen.2 - w) / 2, screen.1 + px(screen, 48));
    let label = window("SmoothRecordHint", Some(hint), null_mut(), LoadCursorW(null_mut(), IDC_ARROW), (l, t, l + w, t + h));
    if under.is_null() || shade.is_null() {
        return None;
    }
    SetLayeredWindowAttributes(shade, 0, SHADE, LWA_ALPHA);
    SetLayeredWindowAttributes(label, 0, 255, LWA_ALPHA);
    let round: i32 = 2;
    DwmSetWindowAttribute(label, 33, &round as *const _ as *const _, 4); // DWMWA_WINDOW_CORNER_PREFERENCE
    PICK.set(Pick { from: None, now: NONE, over: NONE, done: None, shade, under, label, still: still.dc, hot: None, picture, film, all });
    kind(picture);
    look_under();
    for w in [under, shade, label] {
        ShowWindow(w, SW_SHOWNOACTIVATE);
    }
    // Esc for as long as this takes, whoever has the keyboard
    RegisterHotKey(shade, 1, 0, VK_ESCAPE as u32);
    let mut m: MSG = zeroed();
    while PICK.get().done.is_none() && !STOP.load(Relaxed) && GetMessageW(&mut m, null_mut(), 0, 0) > 0 {
        DispatchMessageW(&m);
    }
    UnregisterHotKey(shade, 1);
    for w in [label, shade, under] {
        DestroyWindow(w);
    }
    let p = PICK.get();
    if !p.picture {
        DwmFlush(); // it is gone from the screen before the first picture
    }
    if let Some(r) = READY.take() {
        // Whoever cancels does not wait for it.
        if !p.picture && p.done.flatten().is_some() {
            _ = r.join();
        }
    }
    p.done.flatten().map(|r| if p.picture { Choice::Picture(plan::within(r, all), still) } else { let on = screen_of(r); Choice::Film(plan::grow(plan::within(r, on), on)) })
}

/// A picture or a film. For a film the screens go on; what is under the shade then only keeps clicks from getting through.
unsafe fn kind(picture: bool) {
    let p = PICK.get();
    PICK.set(Pick { picture, ..p });
    SetLayeredWindowAttributes(p.under, 0, if picture { 255 } else { 1 }, LWA_ALPHA);
    InvalidateRect(p.label, null(), 0);
    if !picture {
        soon();
    }
}

/// What is chosen stays as bright as it is.
unsafe fn bright(r: Rt) {
    let p = PICK.get();
    let (w, h) = (p.all.2 - p.all.0, p.all.3 - p.all.1);
    let all = CreateRectRgn(0, 0, w, h);
    let hole = CreateRectRgn(r.0 - p.all.0, r.1 - p.all.1, r.2 - p.all.0, r.3 - p.all.1);
    CombineRgn(all, all, hole, RGN_DIFF);
    DeleteObject(hole);
    SetWindowRgn(p.shade, all, 1);
}

/// Remembers which window a click would take.
unsafe fn look_under() {
    let (p, at) = (PICK.get(), pointer());
    let over = WINDOWS.with_borrow(|w| window_at(w, (at.x, at.y)));
    if over != p.over {
        PICK.set(Pick { over, ..p });
    }
}

unsafe extern "system" fn answer(hw: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let mut p = PICK.get();
    let on = |a: POINT| if p.picture { p.all } else { monitor(MonitorFromPoint(a, MONITOR_DEFAULTTONEAREST)) };
    match msg {
        WM_MOUSEACTIVATE => return MA_NOACTIVATE as LRESULT,
        WM_ERASEBKGND if hw == p.under => return 1,
        WM_PAINT if hw == p.under => {
            let mut ps: PAINTSTRUCT = zeroed();
            let to = BeginPaint(hw, &mut ps);
            let r = ps.rcPaint;
            BitBlt(to, r.left, r.top, r.right - r.left, r.bottom - r.top, p.still, r.left, r.top, SRCCOPY);
            EndPaint(hw, &ps);
        }
        WM_LBUTTONDOWN => {
            SetCapture(hw);
            PICK.set(Pick { from: Some(pointer()), ..p });
        }
        WM_MOUSEMOVE => {
            let Some(a) = p.from else {
                look_under();
                return 0;
            };
            let b = pointer();
            let now = dragged((a.x, a.y), (b.x, b.y), on(a)).unwrap_or_default();
            if now != p.now {
                p.now = now;
                PICK.set(p);
                bright(now);
                InvalidateRect(p.label, null(), 0);
            }
        }
        WM_LBUTTONUP => {
            let Some(a) = p.from else { return 0 };
            let b = pointer();
            let click = if p.over == NONE { monitor(MonitorFromPoint(a, MONITOR_DEFAULTTONEAREST)) } else { p.over };
            p.done = Some(Some(dragged((a.x, a.y), (b.x, b.y), on(a)).unwrap_or(click)));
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
// The hint at 100 %: all of it, and what the choice between a picture and a film takes.
const HIGH: i32 = 52;
const WIDE: i32 = 720;
const SWITCH: i32 = 184;

/// Where the parts of the hint are at this height.
fn place(part: Part, w: i32, h: i32) -> RECT {
    let v = |x: i32| x * h / HIGH;
    let (l, r) = match part {
        Part::Picture => (v(8), v(8 + 88)),
        Part::Film => (v(8 + 88), v(SWITCH)),
        Part::Screen => (w - v(8 + 116), w - v(8)),
    };
    RECT { left: l, top: v(8), right: r, bottom: h - v(8) }
}
fn part_at(p: POINT, w: i32, h: i32, film: bool) -> Option<Part> {
    let in_it = |part| {
        let r = place(part, w, h);
        (r.left..r.right).contains(&p.x) && (r.top..r.bottom).contains(&p.y)
    };
    [Part::Picture, Part::Film, Part::Screen].into_iter().filter(|p| film || *p == Part::Screen).find(|p| in_it(*p))
}

unsafe extern "system" fn hint(hw: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let mut p = PICK.get();
    let mut c: RECT = zeroed();
    GetClientRect(hw, &mut c);
    let on = || part_at(POINT { x: (lp & 0xffff) as i16 as i32, y: (lp >> 16 & 0xffff) as i16 as i32 }, c.right, c.bottom, p.film);
    match msg {
        WM_PAINT => paint(hw, c, p),
        WM_MOUSEACTIVATE => return MA_NOACTIVATE as LRESULT,
        WM_MOUSEMOVE | WM_MOUSELEAVE => {
            let hot = if msg == WM_MOUSEMOVE { on() } else { None };
            if hot != p.hot {
                p.hot = hot;
                PICK.set(p);
                InvalidateRect(hw, null(), 0);
            }
            if msg == WM_MOUSEMOVE {
                TrackMouseEvent(&mut TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hw, dwHoverTime: 0 });
            }
        }
        WM_LBUTTONUP => match on() {
            Some(Part::Picture) => kind(true),
            Some(Part::Film) => kind(false),
            Some(Part::Screen) => {
                let mut w: RECT = zeroed();
                GetWindowRect(hw, &mut w);
                p.done = Some(Some(screen_of((w.left, w.top, w.right, w.bottom))));
                PICK.set(p);
            }
            None => {}
        },
        WM_RBUTTONUP => {
            p.done = Some(None);
            PICK.set(p);
        }
        _ => return DefWindowProcW(hw, msg, wp, lp),
    }
    0
}

/// While something is being dragged, its size; else what to do, and the buttons.
unsafe fn paint(hw: HWND, c: RECT, p: Pick) {
    let mut ps: PAINTSTRUCT = zeroed();
    let to = BeginPaint(hw, &mut ps);
    let (dc, bmp) = (CreateCompatibleDC(to), CreateCompatibleBitmap(to, c.right, c.bottom));
    let blank = SelectObject(dc, bmp);
    draw(dc, c, p);
    BitBlt(to, 0, 0, c.right, c.bottom, dc, 0, 0, SRCCOPY);
    SelectObject(dc, blank);
    DeleteObject(bmp);
    DeleteDC(dc);
    EndPaint(hw, &ps);
}

unsafe fn draw(dc: HDC, c: RECT, p: Pick) {
    let brush = CreateSolidBrush(0x0024_2020);
    FillRect(dc, &c, brush);
    DeleteObject(brush);
    let font = CreateFontW(-(c.bottom * 14 / HIGH), 0, 0, 0, 600, 0, 0, 0, 1, 0, 0, 5, 0, wide("Segoe UI").as_ptr());
    let old = SelectObject(dc, font);
    SetBkMode(dc, TRANSPARENT as i32);
    let write = |text: &str, mut r: RECT, color| {
        SetTextColor(dc, color);
        DrawTextW(dc, wide(text).as_ptr(), -1, &mut r, DT_SINGLELINE | DT_VCENTER | DT_CENTER | DT_NOPREFIX);
    };
    let round = |b: RECT, color| {
        let brush = CreateSolidBrush(color);
        let (olds, pen) = (SelectObject(dc, brush), SelectObject(dc, GetStockObject(NULL_PEN)));
        let d = (b.bottom - b.top) / 2;
        RoundRect(dc, b.left, b.top, b.right, b.bottom, d, d);
        SelectObject(dc, pen);
        SelectObject(dc, olds);
        DeleteObject(brush);
    };
    let (white, grey, calm, hot) = (0x00FF_FFFF, 0x00B8_B0B0, 0x0046_3E3E, 0x0064_5858);
    let r = p.now;
    if r != NONE {
        write(&format!("{} × {}", r.2 - r.0, r.3 - r.1), c, white);
    } else {
        let at = |part| place(part, c.right, c.bottom);
        if p.film {
            let (a, b) = (at(Part::Picture), at(Part::Film));
            round(RECT { right: b.right, ..a }, 0x0034_2E2E);
            for (part, r, name) in [(Part::Picture, a, t!("Снимок", "Picture")), (Part::Film, b, t!("Видео", "Video"))] {
                let chosen = p.picture == (part == Part::Picture);
                if chosen {
                    round(r, hot);
                }
                write(name, r, if chosen || p.hot == Some(part) { white } else { grey });
            }
        }
        let b = at(Part::Screen);
        let from = if p.film { at(Part::Film).right } else { 0 };
        write(t!("Выделите область или щёлкните окно. Esc — отмена", "Drag an area or click a window. Esc cancels"), RECT { left: from, right: b.left, ..c }, white);
        round(b, if p.hot == Some(Part::Screen) { hot } else { calm });
        write(t!("Весь экран", "Full screen"), b, white);
    }
    SelectObject(dc, old);
    DeleteObject(font);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_parts_fit_into_the_hint() {
        for scale in [100, 125, 150, 250] {
            let h = HIGH * scale / 100;
            for (w, film) in [(WIDE, true), (WIDE - SWITCH, false)] {
                let w = w * scale / 100;
                let [a, b, c] = [Part::Picture, Part::Film, Part::Screen].map(|p| place(p, w, h));
                assert!(a.left > 0 && a.right == b.left && c.right < w && c.top > 0 && c.bottom < h);
                assert!(c.left - if film { b.right } else { 0 } >= 350 * scale / 100, "room for the words");
                let at = |r: RECT| part_at(POINT { x: (r.left + r.right) / 2, y: h / 2 }, w, h, film);
                assert!(at(c) == Some(Part::Screen));
                assert!(at(a) == film.then_some(Part::Picture) && at(b) == film.then_some(Part::Film));
            }
        }
    }

    #[test]
    fn a_click_is_no_drag_and_a_drag_stays_inside() {
        let on = (0, 0, 1920, 1080);
        assert_eq!(dragged((100, 100), (103, 98), on), None);
        assert_eq!(dragged((100, 100), (300, 200), on), Some((100, 100, 300, 200)));
        assert_eq!(dragged((300, 200), (100, 100), on), Some((100, 100, 300, 200)));
        assert_eq!(dragged((1800, 900), (2500, 1300), on), Some((1800, 900, 1920, 1080)));
        assert_eq!(dragged((-100, 50), (400, 90), (-1920, 0, 0, 1080)), Some((-100, 50, 0, 90)));
        assert_eq!(dragged((100, 100), (101, 400), on), Some((100, 100, 101, 400)), "narrow is not a click");
    }

    #[test]
    fn the_front_window_is_taken() {
        let all = [(100, 100, 400, 300), (0, 0, 1920, 1000)];
        assert_eq!(window_at(&all, (150, 150)), all[0]);
        assert_eq!(window_at(&all, (400, 150)), all[1]);
        assert_eq!(window_at(&all, (5, 1050)), NONE, "the desktop");
        // One that hangs over the edge is taken as far as it can be seen.
        assert_eq!(plan::within((-8, -8, 1928, 1048), (0, 0, 1920, 1080)), (0, 0, 1920, 1048));
        assert_eq!(plan::within((3000, 5, 3100, 9), (0, 0, 1920, 1080)), (1920, 5, 1920, 9));
    }

    /// The hint as it looks, into the file named by SMOOTH_HINT. Nothing is shown.
    #[test]
    #[ignore]
    fn the_hint_is_drawn() {
        let Some(path) = std::env::var_os("SMOOTH_HINT") else { return };
        unsafe {
            let (w, h) = (WIDE * 3 / 2, HIGH * 3 / 2);
            let s = still::Still::take((0, 0, w, h * 4)).unwrap();
            let base = Pick { film: true, picture: true, ..PICK.get() };
            let looks = [base, Pick { picture: false, hot: Some(Part::Screen), ..base }, Pick { film: false, ..base }, Pick { now: (0, 0, 1280, 720), ..base }];
            for (i, p) in looks.into_iter().enumerate() {
                SetViewportOrgEx(s.dc, 0, h * i as i32, null_mut());
                draw(s.dc, RECT { left: 0, top: 0, right: w, bottom: h }, p);
            }
            GdiFlush();
            let (w, h, px) = s.cut(s.at);
            let head = [b"BM".as_slice(), &(54 + px.len() as u32).to_le_bytes(), &[0; 4], &54u32.to_le_bytes(), &40u32.to_le_bytes(), &(w as i32).to_le_bytes(), &(-(h as i32)).to_le_bytes(), &[1, 0, 32, 0], &[0; 24]].concat();
            std::fs::write(path, [head, px].concat()).unwrap();
        }
    }

    /// A picture made in memory comes out as it went in. Nothing is shown or read from the screen but its colours' format.
    #[test]
    fn a_part_is_cut_out() {
        unsafe {
            let Some(s) = still::Still::take((0, 0, 40, 30)) else { return }; // no desktop
            let brush = CreateSolidBrush(0x0033_2211);
            PatBlt(s.dc, 0, 0, 40, 30, BLACKNESS);
            FillRect(s.dc, &RECT { left: 10, top: 5, right: 12, bottom: 8 }, brush);
            DeleteObject(brush);
            GdiFlush();
            let (w, h, px) = s.cut((10, 5, 13, 8));
            assert_eq!((w, h, px.len()), (3, 3, 36));
            assert!(px.chunks_exact(12).all(|row| row == [0x33, 0x22, 0x11, 255, 0x33, 0x22, 0x11, 255, 0, 0, 0, 255]));
            assert_eq!(s.cut((38, 29, 90, 90)).0, 2);
        }
    }
}
