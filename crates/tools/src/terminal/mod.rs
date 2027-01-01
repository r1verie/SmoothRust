//! A window for cmd and PowerShell. They are those of Windows; what is ours is the window: what they write is understood by
//! the core of Alacritty (alacritty_terminal, Apache-2.0) and drawn by us.
use crate::gui::*;
use alacritty_terminal::{
    grid::{Dimensions, Scroll},
    index::{Column, Line, Point, Side},
    selection::{Selection, SelectionType},
    term::TermMode,
};
use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::time::{Duration, Instant};
use windows_sys::Win32::{
    Graphics::{Dwm::*, Gdi::*},
    System::{DataExchange::*, LibraryLoader::GetModuleHandleW, Memory::*},
    UI::{HiDpi::GetDpiForWindow, Input::Ime::*, Shell::*},
};
use winrust_common::{caption, style, t};

mod colours;
mod find;
mod keep;
mod keys;
mod pty;
mod screen;
mod session;
mod strip;

use keep::{SIZE, SIZES, Shell, keep, kept};
use keys::{Key, Mouse};
use screen::{Blink, Fonts, Picture};
use session::*;

pub const CLASS: &str = "SmoothTerminal";
const MEMORY: &str = "smooth-terminal";
/// The size of the first window, in characters.
const FIRST: Size = Size(120, 30);
/// Around the text, at 100 %.
const EDGE: i32 = 10;
const ABOVE: i32 = 4;

/// Columns and lines.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Size(pub usize, pub usize);
impl Dimensions for Size {
    fn total_lines(&self) -> usize { self.1 }
    fn screen_lines(&self) -> usize { self.1 }
    fn columns(&self) -> usize { self.0 }
}

const T_DRAW: usize = 1; // what is new waits for its turn
const T_BLINK: usize = 2;
const T_PULL: usize = 3; // the mouse is held above or below the text
/// Between two pictures, while a program writes without a pause.
const PAUSE: Duration = Duration::from_millis(7);
/// So often the cursor goes and comes back, then it stays: nobody is typing, and the computer can sleep.
const BLINKS: u32 = 20;

struct App {
    fonts: Fonts,
    points: i32,
    picture: Option<Picture>,
    size: Size,
    tabs: Vec<Session>,
    active: usize,
    /// How many there were so far: each has a number of its own.
    count: usize,
    strip: strip::State,
    drawn: Option<Instant>,
    blinks: u32,
    /// The mouse chooses text.
    choosing: bool,
    /// A button that a program was told about.
    pressed: Option<u8>,
    pointer: (i32, i32),
    clicks: (u32, Instant, (i32, i32)),
    wheel: i32,
    /// The bar at the right is held, and how far below its upper end.
    thumb: Option<i32>,
    /// What is shown of the bar.
    bar: Option<RECT>,
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
    static ICON_ID: Cell<u16> = const { Cell::new(0) };
}

fn with<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> {
    APP.with(|a| a.try_borrow_mut().ok()?.as_mut().map(f))
}
fn sc(h: HWND, v: i32) -> i32 {
    v * unsafe { GetDpiForWindow(h) }.max(96) as i32 / 96
}
fn height(h: HWND, points: i32) -> i32 {
    points * unsafe { GetDpiForWindow(h) }.max(96) as i32 / 72
}
/// Where the text begins.
fn origin(h: HWND) -> (i32, i32) {
    (sc(h, EDGE), caption::height(h) + sc(h, ABOVE))
}
fn room(h: HWND, cell: (i32, i32)) -> Size {
    let (cx, cy) = client(h);
    let (x, y) = origin(h);
    Size(((cx - 2 * x) / cell.0).max(2) as usize, ((cy - y - sc(h, ABOVE)) / cell.1).max(1) as usize)
}

/// `cmd` or `powershell` first, a folder after it; both may be missing.
fn wanted(args: &[String]) -> (Option<Shell>, Option<PathBuf>) {
    let shell = args.first().and_then(|a| Shell::parse(a));
    let folder = args.get(shell.is_some() as usize).map(PathBuf::from).filter(|p| p.is_dir());
    (shell, folder)
}

/// The window, until it closes. `icon`: see winrust_common::icons.
pub fn run(name: &str, args: &[String], icon: u16) {
    let _ = winrust_common::dpi::per_monitor_aware_v2();
    ICON_ID.set(icon);
    let kept = kept();
    let (shell, folder) = wanted(args);
    let folder = folder.or_else(|| std::env::var_os("USERPROFILE").map(PathBuf::from));
    unsafe {
        let class = w(CLASS);
        let other = FindWindowW(class.as_ptr(), null());
        let wc = WNDCLASSW { lpfnWndProc: Some(proc), hInstance: GetModuleHandleW(null()), lpszClassName: class.as_ptr(), hCursor: LoadCursorW(null_mut(), IDC_ARROW), ..std::mem::zeroed() };
        RegisterClassW(&wc);
        let p = winrust_common::place::centered(900, 600);
        let h = CreateWindowExW(0, class.as_ptr(), w(name).as_ptr(), MAIN, p.x, p.y, p.w, p.h, null_mut(), null_mut(), wc.hInstance, null());
        if h.is_null() {
            return;
        }
        winrust_common::icons::apply(h, icon);
        dress(h);
        caption::invite(h, caption::Guest { paint: strip::paint, takes: strip::takes });
        let fonts = Fonts::new(height(h, kept.size));
        // as large as the text needs it, then where and how large the last one was
        let (x, y) = origin(h);
        let edge = { let (mut r, (cx, _)) = (std::mem::zeroed::<RECT>(), client(h)); GetWindowRect(h, &mut r); (r.right - r.left - cx, r.bottom - r.top - client(h).1) };
        let p = winrust_common::place::centered(FIRST.0 as i32 * fonts.cell.0 + 2 * x + edge.0, FIRST.1 as i32 * fonts.cell.1 + y + sc(h, ABOVE) + edge.1);
        SetWindowPos(h, null_mut(), p.x, p.y, p.w, p.h, SWP_NOZORDER | SWP_NOACTIVATE);
        let show = winrust_common::window_memory::restore(h, MEMORY);
        if !other.is_null() && show == SW_SHOW {
            aside(h, other);
        }
        let size = room(h, fonts.cell);
        let session = Session::start(h, shell.unwrap_or(kept.shell), folder.as_deref(), size, fonts.cell, 0);
        APP.set(Some(App {
            fonts, points: kept.size, picture: None, size, tabs: vec![session], active: 0, count: 1, strip: Default::default(), drawn: None, blinks: 0, choosing: false, pressed: None, pointer: (-1, -1),
            clicks: (0, Instant::now(), (0, 0)), wheel: 0, thumb: None, bar: None,
        }));
        DragAcceptFiles(h, 1);
        // Seen once it is painted, see the settings of Windows: until then it would be white.
        let cloak = |on: i32| _ = DwmSetWindowAttribute(h, DWMWA_CLOAK as u32, (&on as *const i32).cast(), 4);
        cloak(1);
        ShowWindow(h, show);
        fit(h);
        UpdateWindow(h);
        cloak(0);
        winrust_common::fg::force(h);
        let mut m: MSG = std::mem::zeroed();
        while winrust_common::msg::next(&mut m) {
            TranslateMessage(&m);
            DispatchMessageW(&m);
        }
        // the program in it is ended before this one is
        drop(APP.take());
    }
}

/// Not exactly over the other window of ours.
unsafe fn aside(h: HWND, other: HWND) {
    unsafe {
        let (mut a, mut b): (RECT, RECT) = (std::mem::zeroed(), std::mem::zeroed());
        GetWindowRect(h, &mut a);
        GetWindowRect(other, &mut b);
        if (a.left - b.left).abs() < 8 && (a.top - b.top).abs() < 8 {
            let by = sc(h, 32);
            SetWindowPos(h, null_mut(), b.left + by, b.top + by, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
        }
    }
}

fn dress(h: HWND) {
    let p = style::pal();
    unsafe {
        for (attr, value) in [(20, !style::style().light() as u32), (33, 2), (35, p.bg), (36, p.text)] {
            DwmSetWindowAttribute(h, attr, (&value as *const u32).cast(), 4);
        }
    }
    caption::dress(h, p.bg, p.text);
    style::menus();
}

/// Another window to start with this or another shell, in the folder of the person.
fn another(h: HWND, shell: Shell, admin: bool) {
    let Ok(exe) = std::env::current_exe() else { return };
    let args = winrust_common::launch::own_args(shell.word());
    unsafe { ShellExecuteW(h, if admin { w("runas").as_ptr() } else { null() }, w(&exe.to_string_lossy()).as_ptr(), w(&args).as_ptr(), null(), SW_SHOW) };
}

/// The size of the window, or of the text in it, changed.
fn fit(h: HWND) {
    if unsafe { IsIconic(h) } != 0 {
        return;
    }
    with(|a| {
        let size = room(h, a.fonts.cell);
        if size != a.size {
            a.size = size;
            a.picture = None;
        }
        // the others when they are seen again
        a.tabs[a.active].resize(size, a.fonts.cell);
    });
    find::place(h);
    draw(h, true);
}

/// Show what is new. `all`: also where nothing changed.
fn draw(h: HWND, all: bool) {
    let again = with(|a| {
        let again = a.tabs[a.active].looking();
        let blink = if unsafe { GetFocus() } != h { Blink::Away } else if a.blinks % 2 == 1 { Blink::Off } else { Blink::On };
        let look = colours::look();
        if a.picture.as_ref().is_some_and(|p| p.bg != look.bg) {
            a.picture = None;
        }
        let whole = a.picture.is_none() || all;
        if a.picture.is_none() {
            a.picture = Picture::new((a.size.0, a.size.1), a.fonts.cell, look.bg);
        }
        let Some(p) = &mut a.picture else { return again };
        let (text, mut bar) = (a.tabs[a.active].text.clone(), None);
        let changed = p.renew(&a.fonts, |out| {
            let t = text.lock();
            let found = find::seen(&t.term);
            screen::take(&t.term, &look, blink, &found, out);
            bar = thumb(h, &t.term, a.size);
        });
        a.drawn = Some(Instant::now());
        unsafe {
            if whole {
                (a.bar, _) = (bar, InvalidateRect(h, null(), 0));
                return again;
            }
            let dc = GetDC(h);
            if changed.is_some() {
                p.put(dc, origin(h), changed, a.fonts.cell.1);
            }
            if bar_key(&bar) != bar_key(&a.bar) {
                a.bar = bar;
                paint_bar(h, dc, &a.bar, a.thumb.is_some());
            }
            ReleaseDC(h, dc);
        }
        again
    });
    if let Some(Some(left)) = again {
        unsafe { SetTimer(h, T_DRAW, left.as_millis() as u32 + 1, None) };
    }
}

fn bar_key(r: &Option<RECT>) -> Option<(i32, i32)> {
    r.as_ref().map(|r| (r.top, r.bottom))
}
/// The strip at the right where the bar is.
fn strip(h: HWND) -> RECT {
    let (cx, cy) = client(h);
    RECT { left: cx - sc(h, EDGE), top: caption::height(h), right: cx, bottom: cy }
}
/// The bar at the right; not for a text that is all to be seen, nor when the end of it is.
fn thumb<T: alacritty_terminal::event::EventListener>(h: HWND, t: &alacritty_terminal::Term<T>, size: Size) -> Option<RECT> {
    let (past, back) = (t.history_size(), t.grid().display_offset());
    let held = with_thumb();
    if past == 0 || back == 0 && !held {
        return None;
    }
    let s = strip(h);
    let all = s.bottom - s.top - sc(h, 4);
    let tall = (all as i64 * size.1 as i64 / (past + size.1) as i64).max(sc(h, 28) as i64) as i32;
    let top = s.top + sc(h, 2) + ((all - tall) as i64 * (past - back) as i64 / past as i64) as i32;
    Some(RECT { left: s.right - sc(h, 7), top, right: s.right - sc(h, 2), bottom: top + tall })
}
thread_local!(static HELD: Cell<bool> = const { Cell::new(false) });
/// The mouse is over the strip or holds the bar: it is shown then.
fn with_thumb() -> bool {
    HELD.get()
}
fn paint_bar(h: HWND, dc: HDC, bar: &Option<RECT>, held: bool) {
    let p = style::pal();
    crate::draw::buffered(dc, strip(h), |dc, r| {
        crate::draw::fill(dc, &r, p.bg);
        if let Some(b) = bar {
            crate::draw::round(dc, b, sc(h, 5), style::mix(p.bg, p.text, if held { 0.5 } else { 0.3 }), None);
        }
    });
}

fn paint(h: HWND) {
    unsafe {
        let mut ps: PAINTSTRUCT = std::mem::zeroed();
        let dc = BeginPaint(h, &mut ps);
        with(|a| {
            let (cx, cy) = client(h);
            let (x, y) = origin(h);
            let (pw, ph) = a.picture.as_ref().map_or((0, 0), Picture::size);
            let bg = style::pal().bg;
            let (top, s) = (caption::height(h), strip(h));
            let text = RECT { left: x, top: y, right: x + pw, bottom: y + ph };
            for r in [RECT { left: 0, top, right: cx, bottom: text.top }, RECT { left: 0, top: text.bottom, right: cx, bottom: cy }, RECT { left: 0, top: text.top, right: text.left, bottom: text.bottom }, RECT { left: text.right, top: text.top, right: s.left.max(text.right), bottom: text.bottom }] {
                if r.right > r.left && r.bottom > r.top { crate::draw::fill(dc, &r, bg) }
            }
            if let Some(p) = &a.picture { p.put(dc, (x, y), None, a.fonts.cell.1) }
            paint_bar(h, dc, &a.bar, a.thumb.is_some());
        });
        EndPaint(h, &ps);
    }
}

/// Something new came. At once when there was a pause, or else with what comes meanwhile.
fn news(h: HWND, number: usize) {
    if with(|a| a.tabs[a.active].number != number) == Some(true) {
        return caption::repaint(h); // it gets its dot
    }
    match with(|a| a.drawn.is_some_and(|t| t.elapsed() < PAUSE)) {
        Some(true) => _ = unsafe { SetTimer(h, T_DRAW, USER_TIMER_MINIMUM, None) },
        Some(false) => draw(h, false),
        None => {}
    }
}

/// The cursor is to be seen from now on, and blinks for a while.
fn awake(h: HWND) {
    with(|a| a.blinks = 0);
    let pause = unsafe { GetCaretBlinkTime() };
    if pause != u32::MAX && pause > 0 {
        unsafe { SetTimer(h, T_BLINK, pause, None) };
    }
}

fn scroll(h: HWND, how: Scroll) {
    with(|a| a.tabs[a.active].text.lock().term.scroll_display(how));
    draw(h, false);
}

/// What is typed: the text goes back to its end, and nothing is chosen any more.
fn type_in(h: HWND, bytes: Vec<u8>) {
    with(|a| {
        let mut t = a.tabs[a.active].text.lock();
        t.term.selection = None;
        t.term.scroll_display(Scroll::Bottom);
        drop(t);
        a.tabs[a.active].send(bytes);
    });
    awake(h);
    draw(h, false);
}

fn chosen() -> Option<String> {
    with(|a| a.tabs[a.active].text.lock().term.selection_to_string())?.filter(|s| !s.is_empty())
}
/// Returns whether there was something to copy.
fn copy(h: HWND) -> bool {
    let Some(s) = chosen() else { return false };
    copy_text(h, &s.replace("\r\n", "\n").replace('\n', "\r\n"));
    with(|a| a.tabs[a.active].text.lock().term.selection = None);
    draw(h, false);
    true
}
fn clipboard(h: HWND) -> Option<String> {
    const CF_UNICODETEXT: u32 = 13;
    unsafe {
        if IsClipboardFormatAvailable(CF_UNICODETEXT) == 0 || OpenClipboard(h) == 0 {
            return None;
        }
        let block = GetClipboardData(CF_UNICODETEXT);
        let from = if block.is_null() { null_mut() } else { GlobalLock(block) } as *const u16;
        let s = (!from.is_null()).then(|| from_w(std::slice::from_raw_parts(from, GlobalSize(block) / 2)));
        if !from.is_null() { GlobalUnlock(block); }
        CloseClipboard();
        s
    }
}
fn paste(h: HWND) {
    if let Some(s) = clipboard(h) { paste_text(h, &s) }
}
fn paste_text(h: HWND, s: &str) {
    let Some(brackets) = with(|a| a.tabs[a.active].text.lock().term.mode().contains(TermMode::BRACKETED_PASTE)) else { return };
    if !brackets && keys::runs_at_once(s) {
        let n = s.trim_end().lines().count();
        let ask = winrust_common::tf!("Вставить строк: {}? Каждая выполнится сразу.", "Paste {} lines? Each of them runs at once.", n);
        if !confirm(h, &ask) {
            return;
        }
    }
    type_in(h, keys::pasted(s, brackets));
}
fn choose_all(h: HWND) {
    with(|a| {
        let t = &mut a.tabs[a.active].text.lock().term;
        let (top, bottom) = (t.topmost_line(), t.bottommost_line());
        let mut s = Selection::new(SelectionType::Simple, Point::new(top, Column(0)), Side::Left);
        s.update(Point::new(bottom, t.last_column()), Side::Right);
        t.selection = Some(s);
    });
    draw(h, false);
}

fn resize_text(h: HWND, points: i32) {
    let points = points.clamp(*SIZES.start(), *SIZES.end());
    let changed = with(|a| {
        let changed = points != a.points;
        if changed {
            (a.points, a.fonts, a.picture) = (points, Fonts::new(height(h, points)), None);
        }
        changed
    });
    if changed == Some(true) {
        keep(|k| k.size = points);
        fit(h);
    }
}

/// Our own shortcuts. Everything else is for the program.
fn shortcut(h: HWND, vk: u16) -> bool {
    let down = |k: u16| unsafe { GetKeyState(k as i32) } < 0;
    let (ctrl, shift, alt) = (down(VK_CONTROL), down(VK_SHIFT), down(VK_MENU));
    if alt {
        return false;
    }
    let points = with(|a| a.points).unwrap_or(SIZE);
    match (ctrl, shift, vk) {
        (true, false, 0x43) => return copy(h), // C: without a choice it stops what runs, as always
        (true, true, 0x43) | (true, false, VK_INSERT) => _ = copy(h),
        (true, _, 0x56) | (false, true, VK_INSERT) => paste(h),
        (true, true, 0x41) => choose_all(h),
        (true, true, 0x4E) => another(h, kept().shell, false),
        (true, true, 0x54) => open_tab(h, kept().shell), // T
        (true, true, 0x57) => close_tab(h, with(|a| a.active).unwrap_or(0)), // W
        (true, _, VK_TAB) => step(h, if shift { -1 } else { 1 }),
        (true, true, 0x46) => find::open(h), // F
        // in a full screen program it is that program's
        (true, false, 0x46) if with(|a| a.tabs[a.active].text.lock().term.mode().contains(TermMode::ALT_SCREEN)) == Some(false) => find::open(h),
        (true, false, VK_OEM_PLUS | VK_ADD) => resize_text(h, points + 1),
        (true, false, VK_OEM_MINUS | VK_SUBTRACT) => resize_text(h, points - 1),
        (true, false, 0x30 | VK_NUMPAD0) => resize_text(h, SIZE),
        (true, true, VK_UP) => scroll(h, Scroll::Delta(1)),
        (true, true, VK_DOWN) => scroll(h, Scroll::Delta(-1)),
        (true, true, VK_PRIOR) => scroll(h, Scroll::PageUp),
        (true, true, VK_NEXT) => scroll(h, Scroll::PageDown),
        (true, true, VK_HOME) => scroll(h, Scroll::Top),
        (true, true, VK_END) => scroll(h, Scroll::Bottom),
        _ => return false,
    }
    true
}

/// The characters Windows made of the key that is being told about.
fn units(h: HWND) -> Vec<u16> {
    let mut v = vec![];
    unsafe {
        let mut m: MSG = std::mem::zeroed();
        for (first, last) in [(WM_CHAR, WM_DEADCHAR), (WM_SYSCHAR, WM_SYSDEADCHAR)] {
            while PeekMessageW(&mut m, h, first, last, PM_REMOVE) != 0 {
                if m.message == WM_CHAR || m.message == WM_SYSCHAR { v.push(m.wParam as u16) }
            }
        }
    }
    v
}

fn key(h: HWND, wp: usize, lp: isize, down: bool) {
    if wp as u16 == VK_PROCESSKEY {
        return; // a character is being put together, which comes when it is done
    }
    let alone = [VK_SHIFT, VK_CONTROL, VK_MENU, VK_CAPITAL, VK_NUMLOCK, VK_SCROLL, VK_LWIN, VK_RWIN].contains(&(wp as u16));
    if !down {
        with(|a| a.tabs[a.active].send(Key::new(wp, lp, false, 0).bytes()));
        return;
    }
    let units = units(h);
    if shortcut(h, wp as u16) {
        return;
    }
    if with(|a| a.tabs[a.active].over) == Some(true) {
        if wp as u16 == VK_RETURN { restart(h) }
        return;
    }
    let bytes: Vec<u8> = if units.is_empty() { Key::new(wp, lp, true, 0).bytes() } else { units.iter().flat_map(|&u| Key::new(wp, lp, true, u).bytes()).collect() };
    if alone {
        with(|a| a.tabs[a.active].send(bytes));
    } else {
        type_in(h, bytes);
    }
}

fn restart(h: HWND) {
    with(|a| {
        let folder = std::env::var_os("USERPROFILE").map(PathBuf::from);
        a.tabs[a.active] = Session::start(h, a.tabs[a.active].shell, folder.as_deref(), a.size, a.fonts.cell, a.count);
        a.count += 1;
    });
    awake(h);
    draw(h, false);
}

// ---- the tabs ----

fn open_tab(h: HWND, shell: Shell) {
    let folder = std::env::var_os("USERPROFILE").map(PathBuf::from);
    let Some(at) = with(|a| {
        let s = Session::start(h, shell, folder.as_deref(), a.size, a.fonts.cell, a.count);
        a.count += 1;
        a.tabs.insert(a.active + 1, s);
        a.active + 1
    }) else { return };
    show_tab(h, at);
}
/// Show this one from now on.
fn show_tab(h: HWND, at: usize) {
    with(|a| {
        focus_told(a, false);
        a.active = at.min(a.tabs.len() - 1);
        focus_told(a, true);
    });
    shown_tab(h);
}
fn shown_tab(h: HWND) {
    with(|a| (a.choosing, a.pressed) = (false, None));
    awake(h);
    fit(h);
    named(h);
    find::renew(h);
}
fn step(h: HWND, by: isize) {
    if let Some((at, n)) = with(|a| (a.active, a.tabs.len())).filter(|(_, n)| *n > 1) {
        show_tab(h, (at as isize + by).rem_euclid(n as isize) as usize);
    }
}
/// The window goes with the last one.
fn close_tab(h: HWND, at: usize) {
    let gone = with(|a| {
        if a.tabs.len() < 2 || at >= a.tabs.len() {
            return None;
        }
        let gone = a.tabs.remove(at);
        if a.active > at || a.active == a.tabs.len() { a.active -= 1 }
        Some(gone)
    }).flatten();
    if gone.is_none() {
        unsafe { DestroyWindow(h) };
        return;
    }
    shown_tab(h);
    // the console is given the time it wants to end the program, without making the window wait
    std::thread::spawn(move || drop(gone));
}
fn close_others(h: HWND, at: usize) {
    let gone = with(|a| {
        let one = a.tabs.remove(at);
        a.active = 0;
        std::mem::replace(&mut a.tabs, vec![one])
    });
    shown_tab(h);
    std::thread::spawn(move || drop(gone));
}
fn focus_told(a: &App, here: bool) {
    let s = &a.tabs[a.active];
    if s.text.lock().term.mode().contains(TermMode::FOCUS_IN_OUT) {
        s.send(if here { b"\x1b[I" } else { b"\x1b[O" }.to_vec());
    }
}
/// The name of the window is that of the tab.
fn named(h: HWND) {
    if let Some(s) = with(|a| title(a.tabs[a.active].name(), a.tabs[a.active].shell)) { set_text(h, &s) }
}

// ---- the mouse ----

/// The place under the pointer, on which half of it, and whether the pointer is above (1) or below (-1) the text.
fn place_at(h: HWND, a: &App, (x, y): (i32, i32)) -> (usize, usize, Side, i32) {
    let (left, top) = origin(h);
    let (cw, ch) = a.fonts.cell;
    let x = (x - left).clamp(0, a.size.0 as i32 * cw - 1);
    let away = if y < top { 1 } else if y >= top + a.size.1 as i32 * ch { -1 } else { 0 };
    let y = (y - top).clamp(0, a.size.1 as i32 * ch - 1);
    ((x / cw) as usize, (y / ch) as usize, if x % cw * 2 < cw { Side::Left } else { Side::Right }, away)
}

/// Tell the program about the mouse, if it wants to know and Shift is not held: with it the mouse is ours.
fn report(h: HWND, at: (i32, i32), what: Mouse) -> bool {
    let held = keys::held();
    with(|a| {
        let mode = *a.tabs[a.active].text.lock().term.mode();
        let wants = match what {
            Mouse::Move(3) => TermMode::MOUSE_MOTION,
            Mouse::Move(_) => TermMode::MOUSE_MOTION | TermMode::MOUSE_DRAG,
            _ => TermMode::MOUSE_MODE,
        };
        if !mode.intersects(wants) || held & 0x10 != 0 && !matches!(what, Mouse::Up(_)) {
            return false;
        }
        let (column, line, ..) = place_at(h, a, at);
        a.tabs[a.active].send(keys::mouse(what, (column, line), held, mode.contains(TermMode::SGR_MOUSE)));
        true
    }) == Some(true)
}

fn begin_choice(h: HWND, at: (i32, i32)) {
    let (quick, near) = unsafe { (GetDoubleClickTime() as u128, GetSystemMetrics(SM_CXDOUBLECLK)) };
    let shift = unsafe { GetKeyState(VK_SHIFT as i32) } < 0;
    let alt = unsafe { GetKeyState(VK_MENU as i32) } < 0;
    with(|a| {
        let (n, when, was) = a.clicks;
        let again = when.elapsed().as_millis() < quick && (at.0 - was.0).abs() <= near && (at.1 - was.1).abs() <= near;
        a.clicks = (if again { n % 3 + 1 } else { 1 }, Instant::now(), at);
        let (column, line, side, _) = place_at(h, a, at);
        let t = &mut a.tabs[a.active].text.lock().term;
        let p = Point::new(Line(line as i32 - t.grid().display_offset() as i32), Column(column));
        let kind = match a.clicks.0 { 2 => SelectionType::Semantic, 3 => SelectionType::Lines, _ if alt => SelectionType::Block, _ => SelectionType::Simple };
        match &mut t.selection {
            Some(s) if shift => s.update(p, side),
            s => *s = Some(Selection::new(kind, p, side)),
        }
        a.choosing = true;
    });
    unsafe { SetCapture(h) };
    draw(h, false);
}
fn go_on_choosing(h: HWND, at: (i32, i32)) {
    let away = with(|a| {
        let (column, line, side, away) = place_at(h, a, at);
        let t = &mut a.tabs[a.active].text.lock().term;
        if away != 0 { t.scroll_display(Scroll::Delta(away)) }
        let p = Point::new(Line(line as i32 - t.grid().display_offset() as i32), Column(column));
        if let Some(s) = &mut t.selection { s.update(p, side) }
        away
    });
    unsafe { if away.is_some_and(|a| a != 0) { SetTimer(h, T_PULL, 30, None); } else { KillTimer(h, T_PULL); } }
    draw(h, false);
}

/// The bar was pulled, so that its upper end is at `y`.
fn pull_bar(h: HWND, y: i32) {
    with(|a| {
        let Some(b) = a.bar else { return };
        let s = strip(h);
        let way = (s.bottom - s.top - sc(h, 4) - (b.bottom - b.top)).max(1);
        let t = &mut a.tabs[a.active].text.lock().term;
        let past = t.history_size() as i64;
        let from_top = (y - s.top - sc(h, 2)).clamp(0, way) as i64 * past / way as i64;
        t.scroll_display(Scroll::Delta((past - from_top - t.grid().display_offset() as i64) as i32));
    });
    draw(h, false);
}

fn mouse_moved(h: HWND, at: (i32, i32), buttons: usize) {
    if with(|a| std::mem::replace(&mut a.pointer, at)) == Some(at) {
        return; // Windows says so too when something else moved
    }
    if strip::moved(h, at) {
        return;
    }
    if let Some(Some(grip)) = with(|a| a.thumb) {
        return pull_bar(h, at.1 - grip);
    }
    if with(|a| a.choosing) == Some(true) {
        return go_on_choosing(h, at);
    }
    let over = crate::draw::inside(&strip(h), at);
    if over != HELD.replace(over) {
        draw(h, false);
        if over { crate::draw::track_leave(h) }
    }
    let held = with(|a| a.pressed).flatten().filter(|_| buttons != 0).unwrap_or(3);
    report(h, at, Mouse::Move(held));
}

fn wheel(h: HWND, by: i32, lp: LPARAM) {
    let mut lines = 3u32;
    unsafe { SystemParametersInfoW(SPI_GETWHEELSCROLLLINES, 0, (&mut lines as *mut u32).cast(), 0) };
    let lines = if lines == u32::MAX { with(|a| a.size.1 as i32).unwrap_or(3) } else { lines as i32 };
    let (ctrl, points) = (unsafe { GetKeyState(VK_CONTROL as i32) } < 0, with(|a| a.points).unwrap_or(SIZE));
    let one = if ctrl { WHEEL_DELTA as i32 } else { WHEEL_DELTA as i32 / lines.max(1) };
    let Some(n) = with(|a| {
        // a touchpad tells of parts of a line; turned round, what is left of the other way is forgotten
        if (a.wheel ^ by) < 0 { a.wheel = 0 }
        a.wheel += by;
        let n = a.wheel / one;
        a.wheel -= n * one;
        n
    }).filter(|n| *n != 0) else { return };
    if ctrl {
        return resize_text(h, points + n);
    }
    let (x, y) = crate::draw::point(lp);
    let mut p = POINT { x, y };
    unsafe { ScreenToClient(h, &mut p) };
    let Some(mode) = with(|a| *a.tabs[a.active].text.lock().term.mode()) else { return };
    if mode.intersects(TermMode::MOUSE_MODE) {
        // one step for each notch, as it is with the mouse itself
        let notches = (n.abs() / lines.max(1)).max(1);
        for _ in 0..notches { report(h, (p.x, p.y), Mouse::Wheel { up: n > 0 }); }
    } else if mode.contains(TermMode::ALT_SCREEN | TermMode::ALTERNATE_SCROLL) {
        // there is nothing to scroll to: the program moves its text itself
        with(|a| a.tabs[a.active].send(keys::press(if n > 0 { VK_UP } else { VK_DOWN }, n.unsigned_abs() as usize)));
    } else {
        scroll(h, Scroll::Delta(n));
    }
}

fn menu(h: HWND, at: POINT) {
    use rust_explorer::shared_menu::{Row, show};
    let kept = kept();
    let item = |id, glyph, label, off| Row::Item { id, glyph, label, checked: false, off };
    let first = |id, label, shell| Row::Item { id, glyph: "", label, checked: kept.shell == shell, off: false };
    let rows = vec![
        item(1, "\u{E8C8}", t!("Копировать\tCtrl+C", "Copy\tCtrl+C"), chosen().is_none()),
        item(2, "\u{E77F}", t!("Вставить\tCtrl+V", "Paste\tCtrl+V"), unsafe { IsClipboardFormatAvailable(13) } == 0),
        item(3, "\u{E8B3}", t!("Выделить всё\tCtrl+Shift+A", "Select all\tCtrl+Shift+A"), false),
        Row::Sep,
        item(12, "\u{E721}", t!("Найти…\tCtrl+Shift+F", "Find…\tCtrl+Shift+F"), false),
        Row::Sep,
        item(4, "\u{E756}", t!("Новая вкладка PowerShell", "New PowerShell tab"), false),
        item(5, "\u{E756}", t!("Новая вкладка командной строки", "New Command Prompt tab"), false),
        item(13, "\u{E78B}", t!("Новое окно\tCtrl+Shift+N", "New window\tCtrl+Shift+N"), false),
        item(6, "\u{E7EF}", t!("Новое окно администратора", "New administrator window"), false),
        Row::Sep,
        Row::Sub("\u{E8E9}", t!("Размер текста", "Text size"), vec![item(7, "", t!("Крупнее\tCtrl++", "Larger\tCtrl++"), false), item(8, "", t!("Мельче\tCtrl+-", "Smaller\tCtrl+-"), false), item(9, "", t!("Обычный\tCtrl+0", "Normal\tCtrl+0"), false)]),
        Row::Sub("\u{E7E8}", t!("Начинать с", "Start with"), vec![first(10, "PowerShell", Shell::PowerShell), first(11, t!("Командная строка", "Command Prompt"), Shell::Cmd)]),
    ];
    let points = with(|a| a.points).unwrap_or(SIZE);
    match show(h, &rows, at, None) {
        1 => _ = copy(h),
        2 => paste(h),
        3 => choose_all(h),
        4 => open_tab(h, Shell::PowerShell),
        5 => open_tab(h, Shell::Cmd),
        6 => another(h, with(|a| a.tabs[a.active].shell).unwrap_or(kept.shell), true),
        7 => resize_text(h, points + 1),
        8 => resize_text(h, points - 1),
        9 => resize_text(h, SIZE),
        12 => find::open(h),
        13 => another(h, kept.shell, false),
        10 => keep(|k| k.shell = Shell::PowerShell),
        11 => keep(|k| k.shell = Shell::Cmd),
        _ => {}
    }
}

/// The names of files that were dropped here, as they are typed.
fn dropped(h: HWND, drop: HDROP) {
    let mut all = vec![];
    unsafe {
        for i in 0..DragQueryFileW(drop, u32::MAX, null_mut(), 0) {
            let mut b = vec![0u16; DragQueryFileW(drop, i, null_mut(), 0) as usize + 1];
            DragQueryFileW(drop, i, b.as_mut_ptr(), b.len() as u32);
            all.push(quoted(&from_w(&b)));
        }
        DragFinish(drop);
    }
    paste_text(h, &all.join(" "));
    winrust_common::fg::force(h);
}
fn quoted(path: &str) -> String {
    if path.contains(|c: char| c.is_whitespace() || "&()[]{}^=;!'+,`~$@".contains(c)) { format!("\"{path}\"") } else { path.into() }
}

/// What stands in the title bar: what the program calls itself, but not by the whole path of its file.
fn title(name: Option<String>, shell: Shell) -> String {
    let Some(name) = name.map(|n| n.trim().to_string()).filter(|n| !n.is_empty()) else { return shell.name().into() };
    let end = name.to_ascii_lowercase();
    let (front, path) = name.split_once(": ").filter(|(_, p)| p.contains(":\\")).unwrap_or(("", &name));
    if !(end.ends_with(r"\cmd.exe") || end.ends_with(r"\powershell.exe")) || !Path::new(path).is_absolute() {
        return name;
    }
    if front.is_empty() { shell.name().into() } else { format!("{front}: {}", shell.name()) }
}

unsafe extern "system" fn proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let at = || crate::draw::point(lp);
    if msg == style::msg() {
        style::reload();
        winrust_common::icons::apply(h, ICON_ID.get());
        dress(h);
        find::dress();
        draw(h, true);
        return 0;
    }
    if (msg == WM_THEMECHANGED || msg == WM_SETTINGCHANGE && wp == 0) && style::refresh_windows_look() {
        unsafe { PostMessageW(h, style::msg(), 0, 0) };
    }
    unsafe {
        match msg {
            WM_NEWS => news(h, wp),
            WM_TIMER => match wp {
                T_DRAW => { KillTimer(h, T_DRAW); draw(h, false) }
                T_BLINK => {
                    let on = with(|a| {
                        let blinks = a.tabs[a.active].text.lock().term.cursor_style().blinking;
                        a.blinks = if blinks { a.blinks + 1 } else { 0 };
                        blinks && a.blinks < BLINKS
                    });
                    if on != Some(true) { KillTimer(h, T_BLINK); }
                    draw(h, false);
                }
                T_PULL => {
                    let at = with(|a| a.pointer).unwrap_or_default();
                    go_on_choosing(h, at);
                }
                _ => {}
            },
            WM_PAINT => paint(h),
            WM_ERASEBKGND => return 1,
            WM_SIZE if wp as u32 != SIZE_MINIMIZED => fit(h),
            WM_DPICHANGED => {
                let r = &*(lp as *const RECT);
                with(|a| (a.fonts, a.picture) = (Fonts::new(height(h, a.points)), None));
                SetWindowPos(h, null_mut(), r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
                fit(h);
            }
            WM_GETMINMAXINFO => (*(lp as *mut MINMAXINFO)).ptMinTrackSize = POINT { x: sc(h, 320), y: sc(h, 160) },
            WM_KEYDOWN => key(h, wp, lp, true),
            WM_KEYUP => key(h, wp, lp, false),
            // Alt+F4, Alt+Space and Alt+Tab are those of the window, everything else with Alt is the program's
            WM_SYSKEYDOWN | WM_SYSKEYUP if ![VK_F4, VK_SPACE, VK_TAB].contains(&(wp as u16)) => key(h, wp, lp, msg == WM_SYSKEYDOWN),
            WM_CHAR => type_in(h, keys::character(wp as u16)),
            WM_IME_STARTCOMPOSITION => {
                // what is being put together is shown where it will be
                if let Some(p) = with(|a| {
                    let t = &a.tabs[a.active].text.lock().term;
                    let (p, (x, y), (cw, ch)) = (t.grid().cursor.point, origin(h), a.fonts.cell);
                    POINT { x: x + p.column.0 as i32 * cw, y: y + p.line.0 * ch }
                }) {
                    let ime = ImmGetContext(h);
                    ImmSetCompositionWindow(ime, &COMPOSITIONFORM { dwStyle: CFS_POINT, ptCurrentPos: p, rcArea: std::mem::zeroed() });
                    ImmReleaseContext(h, ime);
                }
                return DefWindowProcW(h, msg, wp, lp);
            }
            WM_SETFOCUS | WM_KILLFOCUS => {
                let here = msg == WM_SETFOCUS;
                with(|a| focus_told(a, here));
                if here { awake(h) } else { KillTimer(h, T_BLINK); }
                draw(h, false);
            }
            WM_LBUTTONDOWN | WM_MBUTTONDOWN | WM_RBUTTONDOWN => {
                let at = at();
                SetFocus(h);
                if at.1 < caption::height(h) {
                    strip::down(h, at, msg);
                    return 0;
                }
                with(|a| a.pointer = at);
                if msg == WM_LBUTTONDOWN && crate::draw::inside(&strip(h), at) {
                    HELD.set(true);
                    with(|a| a.thumb = Some(a.bar.filter(|b| at.1 >= b.top && at.1 < b.bottom).map_or_else(|| a.bar.map_or(0, |b| (b.bottom - b.top) / 2), |b| at.1 - b.top)));
                    SetCapture(h);
                    pull_bar(h, at.1 - with(|a| a.thumb).flatten().unwrap_or(0));
                    return 0;
                }
                let button = match msg { WM_LBUTTONDOWN => 0, WM_MBUTTONDOWN => 1, _ => 2 };
                if report(h, at, Mouse::Down(button)) {
                    with(|a| a.pressed = Some(button));
                    SetCapture(h);
                } else if button == 0 {
                    begin_choice(h, at);
                }
            }
            WM_LBUTTONUP | WM_MBUTTONUP | WM_RBUTTONUP => {
                let at = at();
                if strip::up(h, at, msg) {
                    return 0;
                }
                let button = match msg { WM_LBUTTONUP => 0, WM_MBUTTONUP => 1, _ => 2 };
                let told = with(|a| a.pressed.take_if(|b| *b == button)).flatten().is_some();
                let held = with(|a| (std::mem::take(&mut a.choosing), a.thumb.take().is_some())).unwrap_or_default();
                if told { report(h, at, Mouse::Up(button)); }
                if told || held.0 || held.1 { ReleaseCapture(); }
                KillTimer(h, T_PULL);
                if held.0 {
                    with(|a| { let t = &mut a.tabs[a.active].text.lock().term; t.selection.take_if(|s| s.is_empty()); });
                }
                if held.1 { draw(h, true) }
                if button == 2 && !told {
                    let mut p = POINT { x: at.0, y: at.1 };
                    ClientToScreen(h, &mut p);
                    menu(h, p);
                }
            }
            WM_CONTEXTMENU => {
                // the key for it; the mouse has been seen to
                if lp as i32 == -1 {
                    let (x, y) = origin(h);
                    let mut p = POINT { x, y };
                    ClientToScreen(h, &mut p);
                    menu(h, p);
                }
            }
            WM_MOUSEMOVE => mouse_moved(h, at(), wp & 0x13),
            WM_MOUSELEAVE => {
                strip::left(h);
                if with(|a| a.thumb.is_none()) == Some(true) && HELD.replace(false) { draw(h, false) }
            }
            WM_CAPTURECHANGED => _ = with(|a| (a.strip.pressed, a.choosing, a.thumb, a.pressed) = (None, false, None, None)),
            WM_MOUSEWHEEL => wheel(h, (wp >> 16) as i16 as i32, lp),
            WM_SETCURSOR if lp & 0xFFFF == HTCLIENT as isize => {
                let mut p = POINT { x: 0, y: 0 };
                GetCursorPos(&mut p);
                ScreenToClient(h, &mut p);
                let programs = with(|a| a.tabs[a.active].text.lock().term.mode().intersects(TermMode::MOUSE_MODE)) == Some(true);
                let arrow = programs || crate::draw::inside(&strip(h), (p.x, p.y)) || p.y < caption::height(h);
                SetCursor(LoadCursorW(null_mut(), if arrow { IDC_ARROW } else { IDC_IBEAM }));
                return 1;
            }
            WM_MEASUREITEM | WM_DRAWITEM if rust_explorer::shared_menu::message(h, msg, lp) => return 1,
            WM_DROPFILES => dropped(h, wp as HDROP),
            WM_NAMED => {
                if with(|a| a.tabs[a.active].number == wp) == Some(true) { named(h) } else { caption::repaint(h) }
            }
            WM_COPIED => {
                if let Some(Some(s)) = with(|a| a.tabs.iter().find(|s| s.number == wp)?.copied()) { copy_text(h, &s) }
            }
            WM_RANG => {
                if GetForegroundWindow() != h {
                    FlashWindowEx(&FLASHWINFO { cbSize: size_of::<FLASHWINFO>() as u32, hwnd: h, dwFlags: FLASHW_TRAY | FLASHW_TIMERNOFG, uCount: 1, dwTimeout: 0 });
                }
            }
            WM_ENDED => {
                let at = with(|a| a.tabs.iter().position(|s| s.number == wp).filter(|&i| !a.tabs[i].end(lp as u32))).flatten();
                if let Some(at) = at { close_tab(h, at) }
            }
            WM_CLOSE => {
                let n = with(|a| a.tabs.len()).unwrap_or(1);
                if n < 2 || confirm(h, &winrust_common::tf!("Закрыть вкладки: {}? То, что в них выполняется, завершится.", "Close all {} tabs? What runs in them ends.", n)) {
                    DestroyWindow(h);
                }
            }
            WM_DESTROY => {
                winrust_common::window_memory::save(h, MEMORY);
                PostQuitMessage(0);
            }
            _ => return DefWindowProcW(h, msg, wp, lp),
        }
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shell_and_a_folder_may_be_asked_for() {
        let w = |a: &[&str]| wanted(&a.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        assert_eq!(w(&[]), (None, None));
        assert_eq!(w(&["cmd"]), (Some(Shell::Cmd), None));
        assert_eq!(w(&[r"C:\Windows"]), (None, Some(r"C:\Windows".into())));
        assert_eq!(w(&["PowerShell", r"C:\Windows"]), (Some(Shell::PowerShell), Some(r"C:\Windows".into())));
        assert_eq!(w(&["cmd", r"C:\no such folder"]), (Some(Shell::Cmd), None));
    }
    #[test]
    fn the_title_is_short() {
        let t = |s: &str| title(Some(s.into()), Shell::Cmd);
        assert_eq!((title(None, Shell::PowerShell).as_str(), t(" ").as_str()), ("PowerShell", "Command Prompt"));
        assert_eq!(t(r"C:\WINDOWS\system32\cmd.exe"), "Command Prompt");
        assert_eq!(t(r"Administrator: C:\WINDOWS\system32\cmd.exe"), "Administrator: Command Prompt");
        assert_eq!(t(r"C:\WINDOWS\system32\cmd.exe - ping x"), r"C:\WINDOWS\system32\cmd.exe - ping x");
        assert_eq!(t("vim"), "vim");
    }
    #[test]
    fn names_with_spaces_are_quoted() {
        assert_eq!((quoted(r"C:\a\b.txt").as_str(), quoted(r"C:\a b\c").as_str(), quoted(r"C:\a&b").as_str()), (r"C:\a\b.txt", "\"C:\\a b\\c\"", "\"C:\\a&b\""));
    }
}
