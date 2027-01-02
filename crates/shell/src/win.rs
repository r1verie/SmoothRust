//! Windows and their messages. A window procedure only writes down what happened; the program
//! reads it later, so nothing is ever called back in the middle of something else.
use smooth_platform::util::{hwnd, id};
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use windows::core::*;
use winrust_common::touch;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Power::*;
use windows::Win32::System::RemoteDesktop::*;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::Ime::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Left,
    Right,
    Middle,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Ime {
    /// Text being composed inline, with the caret offset in characters.
    Preedit(String, usize),
    /// Final composed text to insert into the active field.
    Commit(String),
    /// The input method finished or cancelled composition.
    End,
}

/// What happened, in the order it happened. The first number is the window, points are desktop pixels.
#[derive(Clone, Debug, PartialEq)]
pub enum Ev {
    Move(isize, i32, i32),
    Leave(isize),
    Press(isize, Button, i32, i32),
    Release(isize, Button, i32, i32),
    /// The mouse was taken away in the middle of a drag.
    Lost,
    Wheel(isize, i32, i32, i32),
    /// A finger, or its momentum, moves a list by so many pixels. The point is where it was put down.
    Pan(isize, i32, i32, i32),
    Key(u16),
    Char(char),
    Ime(Ime),
    Active(isize, bool),
    /// The shell hook: code and window.
    Shell(u32, isize),
    Clipboard,
    Settings(u32),
    Display,
    /// Woke up from sleep.
    Resumed,
    /// The screen went on or off, or the session was locked or unlocked.
    Visible(bool),
    Power,
    Explorer,
    /// A drive with this letter was connected.
    Drive(char),
    /// Explorer reported that appbar positions changed (`ABN_POSCHANGED`).
    Strip,
    /// This window is being minimised.
    Leaving(isize),
    /// The session ends; keep what must be kept.
    Ending,
    /// Another instance was started with this request.
    Call(Call),
    /// A key the helper heard over a program that runs as administrator.
    Above(smooth_platform::keys::Key),
    /// Files or text dragged over a window; `None` when it leaves.
    /// Something is dragged over a window, or away from it. With it, whether it is a program.
    Drag(isize, Option<(i32, i32)>, bool),
    Drop(isize, Vec<String>, Option<String>),
    /// A screen reader or another tool wants something from the place with this number.
    Ask(isize, usize, crate::uia::Ask),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Call {
    Show = 1,
    Quit = 2,
}

thread_local! {
    static QUEUE: RefCell<VecDeque<Ev>> = const { RefCell::new(VecDeque::new()) };
    static TEXT_CURSOR: Cell<bool> = const { Cell::new(false) };
    static HIGH: Cell<u16> = const { Cell::new(0) };
    static CALLED: Cell<bool> = const { Cell::new(false) };
    /// The windows with lists that a finger can move, and where on the desktop those are.
    static LISTS: RefCell<Vec<(isize, Vec<RECT>)>> = const { RefCell::new(vec![]) };
    static PUT_DOWN: Cell<(i32, i32)> = const { Cell::new((0, 0)) };
    static WATCHED: Cell<isize> = const { Cell::new(0) };
    static IDS: Cell<[u32; 4]> = const { Cell::new([0; 4]) };
}

pub const WAKE: u32 = WM_APP + 1;
/// Callback of the reserved strips.
pub const STRIP: u32 = WM_APP + 2;

pub fn push(e: Ev) {
    QUEUE.with_borrow_mut(|q| {
        if let (Ev::Move(a, ..), Some(Ev::Move(b, ..))) = (&e, q.back()) {
            if a == b {
                q.pop_back();
            }
        }
        q.push_back(e);
    });
    // Many messages are sent, not posted, and `GetMessageW` handles those without returning. A
    // posted one makes it return, so that the event is not left until something else happens.
    if !CALLED.replace(true) {
        unsafe {
            let _ = PostThreadMessageW(GetCurrentThreadId(), WM_NULL, WPARAM(0), LPARAM(0));
        }
    }
}
pub fn next() -> Option<Ev> {
    let e = QUEUE.with_borrow_mut(|q| q.pop_front());
    if e.is_none() {
        CALLED.set(false);
    }
    e
}
/// Where a finger scrolls in this window. Anywhere else it drags, like a mouse.
pub fn lists(h: isize, at: Vec<RECT>) {
    LISTS.with_borrow_mut(|l| {
        l.retain(|w| w.0 != h);
        if !at.is_empty() {
            l.push((h, at));
        }
    });
}
fn on_list(h: isize, (x, y): (i32, i32)) -> bool {
    LISTS.with_borrow(|l| l.iter().filter(|w| w.0 == h).flat_map(|w| &w.1).any(|r| (r.left..r.right).contains(&x) && (r.top..r.bottom).contains(&y)))
}
/// The pointer over text: a text cursor.
pub fn text_cursor(on: bool) {
    if TEXT_CURSOR.replace(on) != on {
        unsafe {
            if let Ok(c) = LoadCursorW(None, if on { IDC_IBEAM } else { IDC_ARROW }) {
                SetCursor(Some(c));
            }
        }
    }
}

fn key_message() -> u32 {
    unsafe { RegisterWindowMessageW(w!("SmoothShellKey")) }
}
/// The helper that hears keys over programs that run as administrator. Ends with the shell.
pub fn keys_above() {
    if let Ok(h) = unsafe { FindWindowW(HOST, &home()) } {
        smooth_platform::keys::above(id(h), key_message(), |bar| crate::instead::keep(h, bar));
    }
}
/// The window of the running shell.
pub fn running() -> Option<HWND> {
    unsafe { FindWindowW(HOST, &home()).or_else(|_| FindWindowW(HOST, None)) }.ok()
}
/// As if the key had been pressed.
pub fn press(host: HWND, key: smooth_platform::keys::Key) -> bool {
    let (a, b) = key.pack();
    unsafe { PostMessageW(Some(host), key_message(), WPARAM(a), LPARAM(b)) }.is_ok()
}
fn call_message() -> u32 {
    unsafe { RegisterWindowMessageW(w!("SmoothShellCall")) }
}

unsafe extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        let me = id(h);
        let (x, y) = ((l.0 & 0xffff) as i16 as i32, (l.0 >> 16 & 0xffff) as i16 as i32);
        let screen = |x: i32, y: i32| {
            let mut p = POINT { x, y };
            let _ = ClientToScreen(h, &mut p);
            (p.x, p.y)
        };
        let [shell, explorer, call, above] = IDS.get();
        match m {
            WM_MOUSEMOVE => {
                if WATCHED.replace(me) != me {
                    let mut t = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: h, dwHoverTime: 0 };
                    let _ = TrackMouseEvent(&mut t);
                }
                let (sx, sy) = screen(x, y);
                push(Ev::Move(me, sx, sy));
            }
            // WM_MOUSELEAVE
            0x02A3 => {
                WATCHED.set(0);
                push(Ev::Leave(me));
            }
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
                let (sx, sy) = screen(x, y);
                push(Ev::Press(me, Button::Left, sx, sy));
            }
            WM_RBUTTONDOWN => {
                let (sx, sy) = screen(x, y);
                push(Ev::Press(me, Button::Right, sx, sy));
            }
            WM_MBUTTONDOWN => {
                let (sx, sy) = screen(x, y);
                push(Ev::Press(me, Button::Middle, sx, sy));
            }
            WM_LBUTTONUP => {
                let (sx, sy) = screen(x, y);
                push(Ev::Release(me, Button::Left, sx, sy));
            }
            WM_RBUTTONUP => {
                let (sx, sy) = screen(x, y);
                push(Ev::Release(me, Button::Right, sx, sy));
            }
            WM_MBUTTONUP => {
                let (sx, sy) = screen(x, y);
                push(Ev::Release(me, Button::Middle, sx, sy));
            }
            WM_CAPTURECHANGED => push(Ev::Lost),
            WM_MOUSEWHEEL => {
                push(Ev::Wheel(me, (w.0 >> 16) as i16 as i32, x, y));
            }
            // Then on to Windows, which asks for this before every touch.
            touch::WM_GESTURENOTIFY => {
                if let Some(at) = touch::began_at(l.0) {
                    PUT_DOWN.set(at);
                    if on_list(me, at) { touch::allow_vertical_pan(h.0 as _) } else { touch::refuse_pan(h.0 as _) }
                }
            }
            touch::WM_GESTURE => {
                if let Some(by) = touch::vertical_pan(h.0 as _, l.0) {
                    let (x, y) = PUT_DOWN.get();
                    if by != 0 {
                        push(Ev::Pan(me, by, x, y));
                    }
                    return LRESULT(0);
                }
            }
            WM_SETCURSOR => {
                if let Ok(c) = LoadCursorW(None, if TEXT_CURSOR.get() { IDC_IBEAM } else { IDC_ARROW }) {
                    SetCursor(Some(c));
                }
                return LRESULT(1);
            }
            WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
            WM_KEYDOWN | WM_SYSKEYDOWN => {
                // Keys consumed by an input method arrive as VK_PROCESSKEY; do not fire shell shortcuts for them.
                if w.0 as u16 != VK_PROCESSKEY.0 {
                    push(Ev::Key(w.0 as u16));
                }
                // Alt+F4 must reach nobody, F10 must not open a menu.
                if m == WM_KEYDOWN {
                    return LRESULT(0);
                }
            }
            WM_SYSCOMMAND | WM_CLOSE => return LRESULT(0),
            WM_IME_SETCONTEXT => {
                // We draw the composition string inline; keep only the candidate list window.
                let flags = l.0 & !(ISC_SHOWUICOMPOSITIONWINDOW as isize);
                return DefWindowProcW(h, m, w, LPARAM(flags));
            }
            WM_IME_STARTCOMPOSITION => {}
            WM_IME_COMPOSITION => {
                let flags = l.0 as u32;
                let c = ImmGetContext(h);
                if !c.is_invalid() {
                    if flags & GCS_RESULTSTR.0 != 0 {
                        if let Some(s) = ime_string(c, GCS_RESULTSTR) {
                            push(Ev::Ime(Ime::Commit(s)));
                        }
                    }
                    if flags & GCS_COMPSTR.0 != 0 {
                        if let Some(s) = ime_string(c, GCS_COMPSTR) {
                            let cur = ime_cursor(c, &s);
                            push(Ev::Ime(Ime::Preedit(s, cur)));
                        }
                    } else if flags == 0 {
                        push(Ev::Ime(Ime::Preedit(String::new(), 0)));
                    }
                    let _ = ImmReleaseContext(h, c);
                }
            }
            WM_IME_ENDCOMPOSITION => push(Ev::Ime(Ime::End)),
            WM_CHAR => {
                let u = w.0 as u16;
                if (0xD800..0xDC00).contains(&u) {
                    HIGH.set(u);
                } else {
                    let pair = [HIGH.take(), u];
                    let s = if (0xDC00..0xE000).contains(&u) { &pair[..] } else { &pair[1..] };
                    if let Some(Ok(c)) = char::decode_utf16(s.iter().copied()).next() {
                        push(Ev::Char(c));
                    }
                }
            }
            WM_ACTIVATE => {
                push(Ev::Active(me, w.0 & 0xffff != WA_INACTIVE as usize));
                // This is what gives the window the keyboard.
                return DefWindowProcW(h, m, w, l);
            }
            WM_CLIPBOARDUPDATE => push(Ev::Clipboard),
            WM_SETTINGCHANGE => push(Ev::Settings(w.0 as u32)),
            WM_DISPLAYCHANGE | WM_DPICHANGED => push(Ev::Display),
            WM_POWERBROADCAST => match w.0 as u32 {
                PBT_APMRESUMEAUTOMATIC => push(Ev::Resumed),
                PBT_POWERSETTINGCHANGE => {
                    let s = &*(l.0 as *const POWERBROADCAST_SETTING);
                    if s.PowerSetting == windows::Win32::System::SystemServices::GUID_CONSOLE_DISPLAY_STATE {
                        push(Ev::Visible(s.Data[0] != 0));
                    }
                }
                _ => push(Ev::Power),
            },
            // Explorer would say so, where there is one.
            WM_DEVICECHANGE if smooth_platform::shell::active() => {
                if let Some(d) = smooth_platform::shell::new_drive(w, l) {
                    push(Ev::Drive(d));
                }
                return LRESULT(1);
            }
            WM_WTSSESSION_CHANGE => match w.0 as u32 {
                WTS_SESSION_LOCK => push(Ev::Visible(false)),
                WTS_SESSION_UNLOCK => push(Ev::Visible(true)),
                _ => {}
            },
            WM_QUERYENDSESSION => {
                push(Ev::Ending);
                return LRESULT(1);
            }
            WM_ENDSESSION if w.0 != 0 => smooth_platform::taskbar::give_back(std::time::Duration::from_secs(2)),
            WM_GETOBJECT => {
                if let Some(r) = crate::uia::answer(h, w, l) {
                    return r;
                }
                return DefWindowProcW(h, m, w, l);
            }
            // ABN_POSCHANGED (1): Explorer recalculated the work area; check our strip.
            // ABN_FULLSCREENAPP (2) and friends: look at the windows again.
            STRIP if w.0 == 1 => push(Ev::Strip),
            STRIP => push(Ev::Shell(4, 0)),
            _ if m == shell && shell != 0 && w.0 == crate::goals::ASKED => return LRESULT(crate::goals::answer(l) as isize),
            _ if m == shell && shell != 0 => push(Ev::Shell(w.0 as u32, l.0)),
            _ if m == explorer && explorer != 0 => push(Ev::Explorer),
            _ if m == call && call != 0 => push(Ev::Call(if w.0 == Call::Quit as usize { Call::Quit } else { Call::Show })),
            _ if m == above && above != 0 => {
                if let Some(k) = smooth_platform::keys::Key::unpack(w.0, l.0) {
                    push(Ev::Above(k));
                }
            }
            _ => return DefWindowProcW(h, m, w, l),
        }
        LRESULT(0)
    }
}

pub const CLASS: PCWSTR = w!("SmoothShell");
const HOST: PCWSTR = w!("SmoothShellHost");

const FROST: PCWSTR = w!("SmoothPanelFrost");
/// `x, y, w, h`
pub fn place_of(h: isize) -> Option<(i32, i32, i32, i32)> {
    let mut r = RECT::default();
    unsafe { GetWindowRect(hwnd(h), &mut r) }.ok()?;
    Some((r.left, r.top, r.right - r.left, r.bottom - r.top))
}

/// How long one frame of the screen takes.
pub fn frame_time() -> std::time::Duration {
    use windows::Win32::{Graphics::Dwm::{DwmGetCompositionTimingInfo, DWM_TIMING_INFO}, System::Performance::QueryPerformanceFrequency};
    let mut t = DWM_TIMING_INFO { cbSize: size_of::<DWM_TIMING_INFO>() as u32, ..Default::default() };
    let mut per = 0i64;
    let ok = unsafe { DwmGetCompositionTimingInfo(HWND::default(), &mut t).is_ok() && QueryPerformanceFrequency(&mut per).is_ok() };
    let s = if ok && per > 0 { let one = t.qpcRefreshPeriod; one as f64 / per as f64 } else { 1.0 / 60.0 };
    std::time::Duration::from_secs_f64(s.clamp(0.002, 0.034))
}

/// The windows with the blur of a bar and its panels, which lie right below the window it is in.
pub fn blurs(show: isize) -> Vec<isize> {
    beneath(show).take_while(|h| smooth_platform::wins::class_of(*h) == "SmoothPanelFrost").collect()
}
/// The lowest window that belongs to it.
pub fn lowest(show: isize) -> isize {
    blurs(show).pop().unwrap_or(show)
}
/// All windows below this one, from the top down.
pub fn beneath(h: isize) -> impl Iterator<Item = isize> {
    let next = |h: isize| unsafe { GetWindow(hwnd(h), GW_HWNDNEXT) }.ok().map(id).filter(|h| *h != 0);
    std::iter::successors(next(h), move |h| next(*h))
}
/// What Windows blurs under a panel. It knows only whole pixels, so a round corner of one window alone would have steps. The
/// pixels that are only partly in the panel belong to further windows, which let as much through as the panel leaves free there:
/// so they show at any moment what is behind them, as the rest does.
pub struct Frost {
    /// From the thinnest to the one that covers all of its pixels.
    panes: [isize; STEPS],
    /// Width, height and corners they are cut for.
    cut: std::cell::Cell<[i32; 3]>,
    /// How much of the colour of the panel lies over it, see `through`.
    tint: std::cell::Cell<(f32, f32)>,
}
/// In how many steps a corner fades out.
const STEPS: usize = 3;

/// To which of the windows each pixel of the top left corner belongs, line by line: 0 to none, `STEPS` to the one that covers.
fn corner_steps(radius: i32) -> std::rc::Rc<Vec<u8>> {
    thread_local!(static KNOWN: std::cell::RefCell<Vec<(i32, std::rc::Rc<Vec<u8>>)>> = const { std::cell::RefCell::new(vec![]) });
    KNOWN.with_borrow_mut(|k| {
        if let Some(i) = k.iter().position(|k| k.0 == radius) {
            return k[i].1.clone();
        }
        const FINE: i32 = 8;
        let far = |p: i32, i: i32| radius as f32 - p as f32 - (i as f32 + 0.5) / FINE as f32;
        let step = |x: i32, y: i32| {
            let hits = (0..FINE * FINE).filter(|n| far(x, n % FINE).hypot(far(y, n / FINE)) <= radius as f32).count();
            (hits as f32 / (FINE * FINE) as f32 * STEPS as f32).round() as u8
        };
        let all = std::rc::Rc::new((0..radius * radius).map(|n| step(n % radius, n / radius)).collect::<Vec<_>>());
        // A panel that grows out of an island has only a few.
        if k.len() > 64 { k.clear(); }
        k.push((radius, all.clone()));
        all
    })
}
/// The part of a window of this size that belongs to a step, in lines from top to bottom and pieces from left to right.
fn pane_parts([w, h, r]: [i32; 3], step: usize) -> Vec<RECT> {
    let steps = corner_steps(r);
    let whole = step == STEPS;
    let mut out = vec![];
    let line = |y: i32, from: i32, out: &mut Vec<RECT>| {
        let row = &steps[(from * r) as usize..((from + 1) * r) as usize];
        if whole {
            let x = row.iter().position(|s| *s as usize == STEPS).unwrap_or(r as usize) as i32;
            out.push(RECT { left: x, top: y, right: w - x, bottom: y + 1 });
            return;
        }
        // All pixels of a step in a line lie side by side.
        let Some(a) = row.iter().position(|s| *s as usize == step) else { return };
        let b = row.iter().rposition(|s| *s as usize == step).unwrap() + 1;
        let (a, b) = (a as i32, b as i32);
        out.push(RECT { left: a, top: y, right: b, bottom: y + 1 });
        out.push(RECT { left: w - b, top: y, right: w - a, bottom: y + 1 });
    };
    (0..r).for_each(|y| line(y, y, &mut out));
    if whole && h > 2 * r {
        out.push(RECT { left: 0, top: r, right: w, bottom: h - r });
    }
    (0..r).rev().for_each(|y| line(h - 1 - y, y, &mut out));
    out.retain(|p| p.right > p.left);
    out
}
/// How dense the window under a pixel has to be of which `part` is in the panel, so that with the colour of the panel over it,
/// `tint` of it at full strength, just as much of what is behind shows as beside the panel.
fn through(part: f32, tint: f32) -> f32 {
    (part * (1.0 - tint) / (1.0 - part * tint).max(0.01)).clamp(0.0, 1.0)
}

#[cfg(test)]
mod frost_tests {
    use super::*;
    #[test]
    fn every_pixel_of_a_corner_has_one_window() {
        for r in [1, 10, 18, 23, 28, 51] {
            let (w, h) = (2 * r + 7, 2 * r + 4);
            let mut seen = vec![0u8; (w * h) as usize];
            for step in 1..=STEPS {
                let parts = pane_parts([w, h, r], step);
                assert!(parts.windows(2).all(|p| (p[0].top, p[0].right) <= (p[1].top, p[1].left) || p[0].bottom <= p[1].top), "Windows wants them in order");
                for p in parts {
                    for y in p.top..p.bottom {
                        for x in p.left..p.right {
                            assert_eq!(std::mem::replace(&mut seen[(y * w + x) as usize], step as u8), 0, "{r}: {x} {y}");
                        }
                    }
                }
            }
            let steps = corner_steps(r);
            for y in 0..h {
                for x in 0..w {
                    let (a, b) = (x.min(w - 1 - x), y.min(h - 1 - y));
                    let want = if a < r && b < r { steps[(b * r + a) as usize] } else { STEPS as u8 };
                    assert_eq!(seen[(y * w + x) as usize], want, "{r}: {x} {y}");
                }
            }
        }
    }
    #[test]
    fn the_colour_over_a_pane_is_counted_in() {
        for (part, tint) in [(0.5, 0.3), (0.2, 0.9), (0.8, 0.0)] {
            let behind = (1.0 - part * tint) * (1.0 - through(part, tint));
            assert!((behind - (1.0 - part)).abs() < 1e-5);
        }
        assert_eq!(through(1.0, 0.4), 1.0);
    }
}
impl Drop for Frost {
    fn drop(&mut self) {
        self.panes.iter().filter(|p| **p != 0).for_each(|p| destroy(*p));
    }
}
impl Frost {
    pub fn new(show: isize, at: [i32; 5], tint: f32) -> Result<Self> {
        let [x, y, w, h, _] = at;
        let mut me = Self { panes: [0; STEPS], cut: Default::default(), tint: std::cell::Cell::new((-1.0, 1.0)) };
        unsafe {
            let style = WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT | WS_EX_LAYERED | WS_EX_TOPMOST;
            for pane in &mut me.panes {
                let win = CreateWindowExW(style, FROST, w!(""), WS_POPUP, x,y,w,h,None,None,Some(GetModuleHandleW(None)?.into()),None)?;
                *pane = id(win);
                // The composited surface already paints the rim and shadow.
                use windows::Win32::Graphics::Dwm::*;
                let policy = DWMNCRP_DISABLED;
                let _ = DwmSetWindowAttribute(win, DWMWA_NCRENDERING_POLICY, &policy as *const _ as _, 4);
                let border = 0xfffffffeu32;
                let _ = DwmSetWindowAttribute(win, DWMWA_BORDER_COLOR, &border as *const _ as _, 4);
            }
            me.dense(tint, 1.0)?;
            me.place(show, at, false)?;
            for pane in me.panes {
                if !winrust_common::style::set_glass(hwnd(pane).0, 0x101010, Some(1)) {
                    return Err(Error::from_thread());
                }
                SetWindowPos(hwnd(pane), Some(hwnd(show)), x,y,w,h,SWP_SHOWWINDOW | SWP_NOACTIVATE)?;
            }
        }
        Ok(me)
    }
    /// `tint`: how much of the colour of the panel lies over it. `strength`: below 1 while the panel fades.
    pub fn dense(&self, tint: f32, strength: f32) -> Result<()> {
        if self.tint.replace((tint, strength)) != (tint, strength) {
            for (i, pane) in self.panes.iter().enumerate() {
                let a = through((i + 1) as f32 / STEPS as f32, tint * strength) * strength;
                unsafe { SetLayeredWindowAttributes(hwnd(*pane), COLORREF(0), (a * 255.0).round() as u8, LWA_ALPHA)? };
            }
        }
        Ok(())
    }
    /// Directly below this window again.
    pub fn follow(&self, show: isize) {
        for p in self.panes {
            let _ = unsafe { SetWindowPos(hwnd(p), Some(hwnd(show)), 0, 0, 0, 0, SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE) };
        }
    }
    /// Is this one of its windows?
    pub fn has(&self, h: isize) -> bool { self.panes.contains(&h) }
    pub fn lies(&self, [x,y,w,h,_]: [i32;5]) -> bool { self.panes.iter().all(|p| place_of(*p) == Some((x,y,w,h))) }
    pub fn place(&self, show: isize, [x,y,w,h,r]: [i32;5], moving: bool) -> Result<()> {
        unsafe {
            let r = r.min(w/2).min(h/2).max(0);
            if self.cut.get() != [w,h,r] {
                for (i, pane) in self.panes.iter().enumerate() {
                    let region = region_of(&pane_parts([w,h,r], i + 1));
                    if region.is_invalid() { return Err(Error::from_thread()); }
                    if SetWindowRgn(hwnd(*pane), Some(region), moving) == 0 {
                        let _ = DeleteObject(region.into());
                        return Err(Error::from_thread());
                    }
                }
                self.cut.set([w,h,r]);
            }
            if moving {
                // All in the same image of the screen.
                let mut all = BeginDeferWindowPos(STEPS as i32)?;
                for pane in self.panes {
                    all = DeferWindowPos(all, hwnd(pane), Some(hwnd(show)), x,y,w,h,SWP_NOACTIVATE)?;
                }
                EndDeferWindowPos(all)?;
            }
            Ok(())
        }
    }
}
/// `parts` in order, as `pane_parts` gives them.
unsafe fn region_of(parts: &[RECT]) -> HRGN {
    let head = RGNDATAHEADER { dwSize: size_of::<RGNDATAHEADER>() as u32, iType: RDH_RECTANGLES, nCount: parts.len() as u32, nRgnSize: size_of_val(parts) as u32,
        rcBound: RECT { left: 0, top: 0, right: parts.iter().map(|p| p.right).max().unwrap_or(0), bottom: parts.last().map_or(0, |p| p.bottom) } };
    let words = |p: *const u8, n: usize| unsafe { std::slice::from_raw_parts(p.cast::<u32>(), n / 4) }.to_vec();
    let mut data = words(&head as *const _ as _, size_of::<RGNDATAHEADER>());
    data.extend(words(parts.as_ptr() as _, size_of_val(parts)));
    unsafe { ExtCreateRegion(None, (data.len() * 4) as u32, data.as_ptr() as _) }
}

pub fn register() -> Result<()> {
    unsafe {
        let hi = GetModuleHandleW(None)?;
        IDS.set([RegisterWindowMessageW(w!("SHELLHOOK")), RegisterWindowMessageW(w!("TaskbarCreated")), call_message(), key_message()]);
        unsafe extern "system" fn frost_proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
            // Acrylic owns the entire client area, including newly exposed pixels.
            if m == WM_ERASEBKGND { return LRESULT(1); }
            unsafe { DefWindowProcW(h,m,w,l) }
        }
        let frost = WNDCLASSW { lpfnWndProc: Some(frost_proc), hInstance: hi.into(), lpszClassName: FROST,
            ..Default::default() };
        let _ = RegisterClassW(&frost);
        for name in [CLASS, HOST] {
            let wc = WNDCLASSW { style: CS_DBLCLKS, lpfnWndProc: Some(proc), hInstance: hi.into(), lpszClassName: name, hCursor: LoadCursorW(None, IDC_ARROW)?, ..Default::default() };
            if RegisterClassW(&wc) == 0 {
                return Err(Error::from_thread());
            }
        }
        Ok(())
    }
}

/// Instances with different data are different programs.
fn home() -> HSTRING {
    smooth_platform::util::data_dir().as_os_str().into()
}
/// The window that hears about the system. Never shown.
pub fn host() -> Result<isize> {
    unsafe {
        let hi = GetModuleHandleW(None)?;
        let h = CreateWindowExW(WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, HOST, &home(), WS_POPUP, 0, 0, 0, 0, None, None, Some(hi.into()), None)?;
        let _ = RegisterShellHookWindow(h);
        let _ = RegisterPowerSettingNotification(h.into(), &windows::Win32::System::SystemServices::GUID_CONSOLE_DISPLAY_STATE, DEVICE_NOTIFY_WINDOW_HANDLE);
        let _ = WTSRegisterSessionNotification(h, NOTIFY_FOR_THIS_SESSION);
        // Another instance may run without our rights, or with more.
        let _ = ChangeWindowMessageFilterEx(h, call_message(), MSGFLT_ALLOW, None);
        smooth_platform::clipboard::watch(id(h));
        Ok(id(h))
    }
}

/// A pair of windows for one screen: one covering it that shows things and lets every click through,
/// and one invisible window sized tightly to its active region so fullscreen detectors (such as live
/// wallpaper engines and Windows itself) do not mistake a focused panel for a fullscreen app.
pub fn pair(x: i32, y: i32, w: i32, h: i32) -> Result<(isize, isize)> {
    unsafe {
        let hi = GetModuleHandleW(None)?;
        let common = WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TOPMOST;
        let show = CreateWindowExW(common | WS_EX_TRANSPARENT | WS_EX_LAYERED, CLASS, w!(""), WS_POPUP, x, y, w, h, None, None, Some(hi.into()), None)?;
        let _ = SetLayeredWindowAttributes(show, COLORREF(0), 255, LWA_ALPHA);
        let input = CreateWindowExW(common, CLASS, &HSTRING::from(smooth_core::APP), WS_POPUP, x, y, 1, 1, None, None, Some(hi.into()), None).inspect_err(|_| destroy(id(show)))?;
        SetWindowRgn(input, Some(CreateRectRgn(0, 0, 0, 0)), false);
        for h in [show, input] {
            // They cover the whole screen, but are not a program in full screen. Without this mark Windows takes them for one,
            // turns on "do not disturb" by itself, and notifications arrive without a sound.
            let _ = SetPropW(h, w!("NonRudeHWND"), Some(HANDLE(1 as _)));
            let on = BOOL(1);
            use windows::Win32::Graphics::Dwm::*;
            // The input HWND carries a binary hit region, never a visual backdrop.
            if h == show {
                let _ = DwmSetWindowAttribute(h, DWMWA_USE_HOSTBACKDROPBRUSH, &on as *const _ as _, 4);
            }
            // Neither shows up in Win+Tab, and "show desktop" leaves them alone.
            let _ = DwmSetWindowAttribute(h, DWMWA_EXCLUDED_FROM_PEEK, &on as *const _ as _, 4);
        }
        Ok((id(show), id(input)))
    }
}

/// Move and resize a window without activating or redrawing it.
pub fn place(h: isize, x: i32, y: i32, w: i32, h_px: i32) {
    unsafe {
        let _ = SetWindowPos(hwnd(h), None, x, y, w, h_px, SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOREDRAW | SWP_NOOWNERZORDER);
    }
}
/// Let the window take clicks in these rounded boxes (`left, top, right, bottom, radius`) only.
pub fn region(input: isize, origin: (i32, i32), boxes: &[(i32, i32, i32, i32, i32)]) {
    let (ox, oy) = origin;
    unsafe {
        let all = CreateRectRgn(0, 0, 0, 0);
        for (l, t, r, b, q) in boxes {
            let one = CreateRoundRectRgn(*l - ox, *t - oy, *r - ox + 1, *b - oy + 1, *q * 2, *q * 2);
            CombineRgn(Some(all), Some(all), Some(one), RGN_OR);
            let _ = DeleteObject(one.into());
        }
        SetWindowRgn(hwnd(input), Some(all), false);
    }
}
pub fn visible(h: isize, on: bool) {
    unsafe {
        let _ = ShowWindow(hwnd(h), if on { SW_SHOWNOACTIVATE } else { SW_HIDE });
    }
}
pub fn raise(h: isize) {
    unsafe {
        let _ = SetWindowPos(hwnd(h), Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER);
    }
}
pub fn destroy(h: isize) {
    unsafe {
        let _ = DestroyWindow(hwnd(h));
    }
}
/// Make the thread that owns a window look at the list of events.
pub fn nudge(h: isize) {
    unsafe {
        let _ = PostMessageW(Some(hwnd(h)), WM_NULL, WPARAM(0), LPARAM(0));
    }
}
/// Does one of our windows hold the mouse?
pub fn captured() -> bool {
    unsafe { !GetCapture().is_invalid() }
}
pub fn capture(h: Option<isize>) {
    unsafe {
        match h {
            Some(h) => {
                SetCapture(hwnd(h));
            }
            None => {
                let _ = ReleaseCapture();
            }
        }
    }
}
pub fn cursor_confined() -> bool {
    unsafe {
        let mut r = RECT::default();
        GetClipCursor(&mut r).is_ok() && (r.right - r.left < GetSystemMetrics(SM_CXVIRTUALSCREEN) || r.bottom - r.top < GetSystemMetrics(SM_CYVIRTUALSCREEN))
    }
}
pub fn release_cursor() {
    unsafe {
        let _ = ClipCursor(None);
        if let Ok(arrow) = LoadCursorW(None, IDC_ARROW) {
            SetCursor(Some(arrow));
        }
    }
}
/// Take the keyboard.
pub fn focus(h: isize) {
    unsafe {
        smooth_platform::util::foreground(hwnd(h));
        let _ = SetFocus(Some(hwnd(h)));
    }
}
/// Did the user go elsewhere: with a click since this was asked last, or with keys that switch windows?
pub fn left_by_hand() -> bool {
    let now = |k: VIRTUAL_KEY| unsafe { GetAsyncKeyState(k.0 as i32) };
    // All of them are asked, for that is what makes Windows forget the clicks.
    let clicked = [VK_LBUTTON, VK_RBUTTON, VK_MBUTTON].map(|k| now(k) != 0).contains(&true);
    clicked || [VK_MENU, VK_LWIN, VK_RWIN].into_iter().any(|k| now(k) < 0)
}
pub fn held(k: VIRTUAL_KEY) -> bool {
    unsafe { GetKeyState(k.0 as i32) < 0 }
}
unsafe fn ime_string(c: HIMC, kind: IME_COMPOSITION_STRING) -> Option<String> {
    unsafe {
        let bytes = ImmGetCompositionStringW(c, kind, None, 0);
        if bytes < 0 {
            return None;
        }
        if bytes == 0 {
            return Some(String::new());
        }
        let mut buf = vec![0u16; bytes as usize / 2];
        let got = ImmGetCompositionStringW(c, kind, Some(buf.as_mut_ptr() as *mut _), bytes as u32);
        if got < 0 {
            return None;
        }
        buf.truncate(got as usize / 2);
        Some(String::from_utf16_lossy(&buf))
    }
}
fn utf16_to_char_offset(s: &str, utf16_pos: usize) -> usize {
    let mut units = 0;
    for (i, ch) in s.chars().enumerate() {
        if units >= utf16_pos {
            return i;
        }
        units += ch.len_utf16();
    }
    s.chars().count()
}
unsafe fn ime_cursor(c: HIMC, text: &str) -> usize {
    let pos = unsafe { ImmGetCompositionStringW(c, GCS_CURSORPOS, None, 0) };
    if pos <= 0 {
        0
    } else {
        utf16_to_char_offset(text, pos as usize)
    }
}
/// Tell the input method where the caret is, so its candidate window opens next to it.
pub fn caret(h: isize, x: i32, y: i32, height: i32) {
    unsafe {
        let c = ImmGetContext(hwnd(h));
        if !c.is_invalid() {
            let p = POINT { x, y };
            let _ = ImmSetCompositionWindow(c, &COMPOSITIONFORM { dwStyle: CFS_POINT, ptCurrentPos: p, rcArea: Default::default() });
            let _ = ImmSetCandidateWindow(c, &CANDIDATEFORM { dwIndex: 0, dwStyle: CFS_EXCLUDE, ptCurrentPos: p, rcArea: RECT { left: x, top: y, right: x + 1, bottom: y + height + 3 } });
            let _ = ImmReleaseContext(hwnd(h), c);
        }
    }
}
/// Cancel any active input-method composition on this window.
pub fn cancel_ime(h: isize) {
    unsafe {
        let c = ImmGetContext(hwnd(h));
        if !c.is_invalid() {
            let _ = ImmNotifyIME(c, NI_COMPOSITIONSTR, CPS_CANCEL, 0);
            let _ = ImmReleaseContext(hwnd(h), c);
        }
    }
}

/// The process of the instance that is running, once it has a window.
pub fn owner() -> Option<u32> {
    let h = unsafe { FindWindowW(HOST, &home()) }.ok()?;
    Some(smooth_platform::wins::pid(h)).filter(|p| *p != 0)
}
/// Is it there, and does it answer?
pub fn up() -> bool {
    unsafe {
        FindWindowW(HOST, &home()).is_ok_and(|h| !GetPropW(h, READY).is_invalid() && SendMessageTimeoutW(h, WM_NULL, WPARAM(0), LPARAM(0), SMTO_ABORTIFHUNG, 500, None).0 != 0)
    }
}
pub fn host_window() -> windows::core::Result<HWND> {
    unsafe { FindWindowW(HOST, &home()) }
}
/// The bar has been built.
pub fn ready(host: isize) {
    let _ = unsafe { SetPropW(hwnd(host), READY, Some(HANDLE(1 as _))) };
}
const READY: PCWSTR = w!("SmoothReady");

/// Send a request to the instance that is already running.
pub fn there() -> bool {
    unsafe { FindWindowW(HOST, &home()) }.is_ok()
}
pub fn call(c: Call) -> Option<u32> {
    unsafe {
        let h = FindWindowW(HOST, &home()).ok()?;
        let _ = AllowSetForegroundWindow(ASFW_ANY);
        let mut pid = 0;
        GetWindowThreadProcessId(h, Some(&mut pid));
        PostMessageW(Some(h), call_message(), WPARAM(c as usize), LPARAM(0)).ok().map(|_| pid)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn utf16_cursor_handles_cjk_and_surrogates() {
        assert_eq!(utf16_to_char_offset("hai'hao", 3), 3);
        assert_eq!(utf16_to_char_offset("明天下午", 2), 2);
        assert_eq!(utf16_to_char_offset("a😀b", 3), 2);
        assert_eq!(utf16_to_char_offset("a😀b", 4), 3);
        assert_eq!(utf16_to_char_offset("a😀b", 99), 3);
    }
}


/// What the acrylic of Windows makes of the colours behind it: it draws them a part of the way to one lightness, the others
/// less than those that are far from it. Measured with plain colours, and right to a step or two.
pub fn as_acrylic(bgra: &mut [u8]) {
    const PART: f32 = 0.172;
    const TO: f32 = 36.0;
    let light = |c: [f32; 3]| 0.11 * c[0] + 0.59 * c[1] + 0.3 * c[2];
    for p in bgra.chunks_exact_mut(4) {
        let c = [p[0] as f32, p[1] as f32, p[2] as f32];
        let by = TO - light(c);
        let mut to = c.map(|v| v + by);
        // Back into what a screen can show, without another lightness.
        let (low, high) = (to[0].min(to[1]).min(to[2]), to[0].max(to[1]).max(to[2]));
        if low < 0.0 {
            to = to.map(|v| TO + (v - TO) * TO / (TO - low));
        }
        if high > 255.0 {
            to = to.map(|v| TO + (v - TO) * (255.0 - TO) / (high - TO));
        }
        for i in 0..3 {
            p[i] = (c[i] + (to[i] - c[i]) * PART).round().clamp(0.0, 255.0) as u8;
        }
    }
}
#[cfg(test)]
#[test]
fn acrylic_has_the_colours_it_was_seen_with() {
    // What is behind it, and what was seen under a panel whose own colour covers a part of it.
    for (rgb, seen) in [([255, 255, 255], [147, 148, 149]), ([128, 128, 128], [79, 80, 81]), ([32, 32, 32], [26, 28, 29]), ([255, 0, 0], [154, 8, 9]), ([0, 255, 0], [7, 150, 10]), ([0, 0, 255], [7, 9, 170]), ([255, 255, 0], [148, 149, 10]), ([48, 96, 192], [32, 63, 122]), ([192, 96, 48], [116, 62, 35])] {
        let mut p = [rgb[2], rgb[1], rgb[0], 255];
        as_acrylic(&mut p);
        for (i, (got, want)) in [p[2], p[1], p[0]].into_iter().zip(seen).enumerate() {
            let under = [5.0, 6.0, 7.0][i] + 0.652 * got as f32;
            assert!((under - want as f32).abs() < 4.0, "{rgb:?}: {under} {want}");
        }
    }
}

/// One pixel of that picture for so many of the screen: with three box passes of `SOFT` it comes closest to the blur of Windows.
const COARSE: f32 = 6.5;
pub const SOFT: usize = 4;
/// What Windows will show in a panel at `at`, in pixels of a screen `wide` pixels wide, made of a small picture of all of that.
/// Its blur takes in only what is right beneath, and goes on with the outermost colours of that at the edges.
pub fn behind(screen: &smooth_platform::image::Pixels, wide: i32, at: [f32; 4]) -> smooth_platform::image::Pixels {
    use smooth_platform::image::Pixels;
    // A panel swings a little beyond its place.
    const MORE: usize = 8;
    let mut all = Pixels { w: screen.w, h: screen.h, bgra: screen.bgra.clone() };
    let (w, h, k) = (screen.w as usize, screen.h as usize, screen.w as f32 / wide.max(1) as f32);
    let near = |v: f32, n: usize| ((v * k).round().max(0.0) as usize).min(n);
    let (l, t, r, b) = (near(at[0], w), near(at[1], h), near(at[0] + at[2], w), near(at[1] + at[3], h));
    all.blur(SOFT);
    if l < r && t < b {
        // As in a mirror.
        const FAR: usize = 3 * SOFT + MORE;
        let fold = |i: usize, from: usize, n: usize| { let k = (i as isize - FAR as isize).rem_euclid(2 * n as isize) as usize; from + if k < n { k } else { 2 * n - 1 - k } };
        let (pw, ph) = (r - l + 2 * FAR, b - t + 2 * FAR);
        let mut part = Pixels { w: pw as u32, h: ph as u32, bgra: Vec::with_capacity(pw * ph * 4) };
        for y in 0..ph {
            for x in 0..pw {
                part.bgra.extend_from_slice(&screen.bgra[(fold(y, t, b - t) * w + fold(x, l, r - l)) * 4..][..4]);
            }
        }
        part.blur(SOFT);
        for y in t.saturating_sub(MORE)..(b + MORE).min(h) {
            for x in l.saturating_sub(MORE)..(r + MORE).min(w) {
                let from = ((y + FAR - t) * pw + x + FAR - l) * 4;
                all.bgra[(y * w + x) * 4..][..4].copy_from_slice(&part.bgra[from..][..4]);
            }
        }
    }
    as_acrylic(&mut all.bgra);
    all
}
#[cfg(test)]
#[test]
fn a_finger_scrolls_only_on_lists() {
    lists(7, vec![RECT { left: -100, top: 10, right: 50, bottom: 60 }]);
    assert!(on_list(7, (-100, 10)) && on_list(7, (49, 59)));
    assert!(!on_list(7, (50, 20)) && !on_list(8, (0, 20)));
    lists(7, vec![]);
    assert!(!on_list(7, (0, 20)));
}
#[cfg(test)]
#[test]
fn the_blur_of_a_panel_knows_only_what_is_beneath_it() {
    // White, but for what the panel lies on: nothing of the white comes in at its edges.
    let (w, h) = (100usize, 60usize);
    let bgra = (0..w * h).flat_map(|i| if (20..60).contains(&(i % w)) && (10..40).contains(&(i / w)) { [0, 0, 0, 255] } else { [255; 4] }).collect();
    let all = behind(&smooth_platform::image::Pixels { w: w as u32, h: h as u32, bgra }, 200, [40.0, 20.0, 80.0, 60.0]);
    let at = |x: usize, y: usize| all.bgra[(y * w + x) * 4];
    assert_eq!((at(20, 10), at(59, 39)), (at(40, 25), at(40, 25)));
    assert!(at(90, 50) > 150);
}
/// A small picture of a screen: made small before any of it is read back.
pub fn panel_background(x: i32, y: i32, width: i32, height: i32) -> Option<smooth_platform::image::Pixels> {
    let sample = |n: i32| (n as f32 / COARSE).round() as i32;
    let (w, h) = (sample(width), sample(height));
    if w < 1 || h < 1 { return None; }
    let mut info = BITMAPINFO::default();
    info.bmiHeader = BITMAPINFOHEADER {
        biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h,
        biPlanes: 1, biBitCount: 32, biCompression: BI_RGB.0, ..Default::default()
    };
    let mut bits = std::ptr::null_mut();
    let mut bgra = unsafe {
        let screen = GetDC(None);
        if screen.is_invalid() { return None; }
        let dc = CreateCompatibleDC(Some(screen));
        let result = (|| {
            if dc.is_invalid() { return None; }
            let bmp = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0).ok()?;
            let old = SelectObject(dc, bmp.into());
            SetStretchBltMode(dc, HALFTONE);
            let ok = StretchBlt(dc, 0, 0, w, h, Some(screen), x, y, width, height, SRCCOPY).as_bool();
            let data = (ok && !bits.is_null() && GdiFlush().as_bool()).then(|| {
                std::slice::from_raw_parts(bits.cast::<u8>(), w as usize * h as usize * 4).to_vec()
            });
            SelectObject(dc, old);
            let _ = DeleteObject(bmp.into());
            data
        })();
        if !dc.is_invalid() { let _ = DeleteDC(dc); }
        ReleaseDC(None, screen);
        result?
    };
    for pixel in bgra.chunks_exact_mut(4) { pixel[3] = 255; }
    Some(smooth_platform::image::Pixels { w: w as u32, h: h as u32, bgra })
}
