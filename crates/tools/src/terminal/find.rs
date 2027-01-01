//! Looking for words in everything that is kept of a tab: a small field in the upper right corner. All that is found is
//! coloured; the one that is shown now is chosen as with the mouse, so that it can be copied.
use super::{caption, sc, shortcut, with};
use crate::draw::{Font, inside, round, text, track_leave};
use crate::gui::*;
use alacritty_terminal::{
    Term,
    event::EventListener,
    grid::{Dimensions, Scroll},
    index::{Column, Direction, Line, Point, Side},
    selection::{Selection, SelectionType},
    term::search::{Match, RegexIter, RegexSearch},
};
use std::cell::RefCell;
use std::ops::RangeInclusive;
use std::ptr::{null, null_mut};
use windows_sys::Win32::{
    Graphics::Gdi::*,
    System::LibraryLoader::GetModuleHandleW,
    UI::{Controls::{EM_SETSEL, EM_SETCUEBANNER}, Shell::*},
};
use winrust_common::{style, t};

const CLASS: &str = "SmoothTerminalFind";
/// At 100 %.
const WIDE: i32 = 330;
const TALL: i32 = 38;
const BUTTON: i32 = 28;
/// More are not counted.
const MOST: usize = 9999;

struct Find {
    panel: HWND,
    edit: HWND,
    /// What is looked for, ready to be looked for.
    what: Option<RegexSearch>,
    /// Which one is shown, from 1, and how many there are.
    at: (usize, usize),
    hot: Option<usize>,
    font: Font,
    back: HBRUSH,
}
impl Drop for Find {
    fn drop(&mut self) {
        unsafe { DeleteObject(self.back) };
    }
}
thread_local!(static FIND: RefCell<Option<Find>> = const { RefCell::new(None) });
fn own<R>(f: impl FnOnce(&mut Find) -> R) -> Option<R> {
    FIND.with(|s| s.try_borrow_mut().ok()?.as_mut().map(f))
}

/// The words as they are, large or small: no sign in them means anything else.
fn ready(words: &str) -> Option<RegexSearch> {
    let mut s = String::new();
    for c in words.chars().flat_map(char::to_lowercase) {
        if c.is_ascii_punctuation() { s.push('\\') }
        s.push(c);
    }
    if s.is_empty() { None } else { RegexSearch::new(&s).ok() }
}

/// All of them, from the oldest line to the newest.
fn all<T: EventListener>(t: &Term<T>, what: &mut RegexSearch) -> Vec<Match> {
    let (from, to) = (Point::new(t.topmost_line(), Column(0)), Point::new(t.bottommost_line(), t.last_column()));
    RegexIter::new(from, to, Direction::Right, t, what).take(MOST).collect()
}

#[derive(Clone, Copy, PartialEq)]
pub enum Go {
    /// The one that is shown if it still fits, or else one above.
    Stay,
    Older,
    Newer,
}

/// The next one from `from`, round and round. Without it, the newest.
fn pick(all: &[Match], from: Option<Point>, go: Go) -> Option<usize> {
    let last = all.len().checked_sub(1)?;
    let Some(from) = from else { return Some(last) };
    let older = |same: bool| all.iter().rposition(|m| *m.start() < from || same && *m.start() == from);
    Some(match go {
        Go::Stay => older(true).unwrap_or(last),
        Go::Older => older(false).unwrap_or(last),
        Go::Newer => all.iter().position(|m| *m.start() > from).unwrap_or(0),
    })
}

/// Choose it and have it in the window, in the middle if the text has to move.
fn show<T: EventListener>(t: &mut Term<T>, m: &Match) {
    let mut s = Selection::new(SelectionType::Simple, *m.start(), Side::Left);
    s.update(*m.end(), Side::Right);
    t.selection = Some(s);
    let (rows, back) = (t.screen_lines() as i32, t.grid().display_offset() as i32);
    let row = m.start().line.0 + back;
    // not under the field, which covers the first lines
    if !(3..rows).contains(&row) && !(row >= 0 && back == t.history_size() as i32 && row < rows) {
        t.scroll_display(Scroll::Delta(rows / 2 - m.start().line.0 - back));
    }
}

fn go(h: HWND, how: Go) {
    let at = own(|f| {
        let Some(what) = &mut f.what else { return (0, 0) };
        with(|a| {
            let t = &mut a.tabs[a.active].text.lock().term;
            let all = all(t, what);
            let from = t.selection.as_ref().and_then(|s| s.to_range(t)).map(|r| r.start);
            let i = pick(&all, from, how);
            match i {
                Some(i) => show(t, &all[i]),
                None => t.selection = None,
            }
            (i.map_or(0, |i| i + 1), all.len())
        }).unwrap_or_default()
    });
    own(|f| {
        f.at = at.unwrap_or_default();
        unsafe { InvalidateRect(f.panel, null(), 0) };
    });
    super::draw(h, false);
}

/// Those that are in the window now.
pub fn seen<T: EventListener>(t: &Term<T>) -> Vec<RangeInclusive<Point>> {
    own(|f| f.what.as_mut().map(|what| visible(t, what))).flatten().unwrap_or_default()
}
fn visible<T: EventListener>(t: &Term<T>, what: &mut RegexSearch) -> Vec<Match> {
    let top = Line(-(t.grid().display_offset() as i32));
    // one may have begun in a line above that goes on in this one
    let from = t.line_search_left(Point::new(top, Column(0))).max(Point::new((top - 50i32).max(t.topmost_line()), Column(0)));
    let to = Point::new(top + t.screen_lines() as i32 - 1i32, t.last_column());
    RegexIter::new(from, to, Direction::Right, t, what).filter(|m| m.end().line >= top).collect()
}

pub fn open(h: HWND) {
    let words = super::chosen().filter(|s| !s.contains('\n') && s.chars().count() < 100);
    if FIND.with_borrow(Option::is_none) {
        make(h);
    }
    let Some(edit) = own(|f| f.edit) else { return };
    if let Some(s) = words { set_text(edit, s.trim()) }
    unsafe { SetFocus(edit) };
    send(edit, EM_SETSEL, 0, -1);
    renew(h);
}
pub fn close(h: HWND) {
    if let Some(f) = FIND.take() {
        unsafe {
            SetFocus(h);
            DestroyWindow(f.panel);
        }
        super::draw(h, false);
    }
}
/// The words or the text are others now.
pub fn renew(h: HWND) {
    let Some(edit) = own(|f| f.edit) else { return };
    let what = ready(&crate::gui::text(edit));
    own(|f| f.what = what);
    go(h, Go::Stay);
}

fn fonts(h: HWND) -> Font {
    Font(unsafe { CreateFontW(-sc(h, 13), 0, 0, 0, 400, 0, 0, 0, DEFAULT_CHARSET as u32, 0, 0, CLEARTYPE_QUALITY as u32, 0, w("Segoe UI").as_ptr()) })
}
fn card() -> u32 {
    let p = style::pal();
    style::mix(p.bg, p.text, 0.09)
}

fn make(h: HWND) {
    unsafe {
        let class = w(CLASS);
        let wc = WNDCLASSW { lpfnWndProc: Some(proc), hInstance: GetModuleHandleW(null()), lpszClassName: class.as_ptr(), hCursor: LoadCursorW(null_mut(), IDC_ARROW), ..std::mem::zeroed() };
        RegisterClassW(&wc);
        let panel = CreateWindowExW(0, class.as_ptr(), null(), WS_CHILD | WS_CLIPCHILDREN | WS_CLIPSIBLINGS, 0, 0, 10, 10, h, null_mut(), wc.hInstance, null());
        let edit = CreateWindowExW(0, w("EDIT").as_ptr(), null(), WS_CHILD | WS_VISIBLE | ES_AUTOHSCROLL as u32, 0, 0, 10, 10, panel, null_mut(), wc.hInstance, null());
        if panel.is_null() || edit.is_null() {
            return;
        }
        SetWindowSubclass(edit, Some(typed), 1, h as usize);
        FIND.set(Some(Find { panel, edit, what: None, at: (0, 0), hot: None, font: fonts(h), back: CreateSolidBrush(card()) }));
        send(edit, EM_SETCUEBANNER, 1, w(t!("Найти", "Find")).as_ptr() as isize);
        place(h);
        ShowWindow(panel, SW_SHOWNA);
    }
}
/// The colours are others now.
pub fn dress() {
    own(|f| unsafe {
        DeleteObject(std::mem::replace(&mut f.back, CreateSolidBrush(card())));
        InvalidateRect(f.panel, null(), 1);
        InvalidateRect(f.edit, null(), 1);
    });
}
/// In its corner, also when the window or the scale is another.
pub fn place(h: HWND) {
    let Some((panel, edit, font, old)) = own(|f| {
        let old = std::mem::replace(&mut f.font, fonts(h));
        (f.panel, f.edit, f.font.0 as usize, old)
    }) else { return };
    send(edit, WM_SETFONT, font, 1);
    drop(old);
    let (cx, _) = client(h);
    let (wide, tall) = (sc(h, WIDE).min(cx - sc(h, 24)), sc(h, TALL));
    let line = sc(h, 19);
    unsafe {
        SetWindowPos(panel, null_mut(), cx - wide - sc(h, 14), caption::height(h) + sc(h, 2), wide, tall, SWP_NOZORDER | SWP_NOACTIVATE);
        SetWindowPos(edit, null_mut(), sc(h, 12), (tall - line) / 2, wide - sc(h, 12 + 78 + 8) - 3 * sc(h, BUTTON), line, SWP_NOZORDER | SWP_NOACTIVATE);
        InvalidateRect(panel, null(), 0);
    }
}

/// Up, down and the cross.
fn buttons(panel: HWND) -> [RECT; 3] {
    let ((cx, cy), one) = (client(panel), sc(panel, BUTTON));
    let left = cx - 3 * one - sc(panel, 5);
    [0, 1, 2].map(|i| RECT { left: left + i * one, top: sc(panel, 5), right: left + (i + 1) * one, bottom: cy - sc(panel, 5) })
}

fn paint(panel: HWND) {
    crate::draw::paint(panel, |dc, r| {
        let p = style::pal();
        crate::draw::fill(dc, &r, p.bg);
        round(dc, &r, sc(panel, 14), card(), Some(style::mix(p.bg, p.text, 0.2)));
        own(|f| {
            let all = buttons(panel);
            let middle = DT_VCENTER | DT_SINGLELINE;
            let label = match f.at {
                _ if f.what.is_none() => String::new(),
                (_, 0) => t!("Нет", "No results").into(),
                (i, MOST) => format!("{i}/{MOST}+"),
                (i, n) => format!("{i}/{n}"),
            };
            text(dc, &label, RECT { left: all[0].left - sc(panel, 80), top: r.top, right: all[0].left - sc(panel, 5), bottom: r.bottom }, p.dim, &f.font, DT_RIGHT | middle);
            let signs = Font(unsafe { CreateFontW(-sc(panel, 10), 0, 0, 0, 400, 0, 0, 0, DEFAULT_CHARSET as u32, 0, 0, ANTIALIASED_QUALITY as u32, 0, w(crate::draw::ICONS).as_ptr()) });
            for (i, (b, sign)) in all.iter().zip(["\u{E70E}", "\u{E70D}", "\u{E711}"]).enumerate() {
                if f.hot == Some(i) { round(dc, b, sc(panel, 8), style::mix(card(), p.text, 0.13), None) }
                super::strip::sign(dc, sign, *b, p.text, &signs);
            }
        });
    });
}

unsafe extern "system" fn proc(panel: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        let h = GetParent(panel);
        let on = || buttons(panel).iter().position(|b| inside(b, crate::draw::point(lp)));
        match msg {
            WM_PAINT => paint(panel),
            WM_ERASEBKGND => return 1,
            WM_CTLCOLOREDIT => {
                SetTextColor(wp as HDC, style::pal().text);
                SetBkColor(wp as HDC, card());
                return own(|f| f.back as LRESULT).unwrap_or(0);
            }
            WM_COMMAND if wp >> 16 == EN_CHANGE as usize => renew(h),
            WM_MOUSEMOVE => {
                let hot = on();
                if own(|f| std::mem::replace(&mut f.hot, hot)) != Some(hot) {
                    InvalidateRect(panel, null(), 0);
                    track_leave(panel);
                }
            }
            WM_MOUSELEAVE => {
                own(|f| f.hot = None);
                InvalidateRect(panel, null(), 0);
            }
            WM_LBUTTONDOWN => match on() {
                Some(0) => go(h, Go::Older),
                Some(1) => go(h, Go::Newer),
                Some(_) => close(h),
                None => _ = own(|f| f.edit).map(|e| SetFocus(e)),
            },
            WM_MOUSEWHEEL => return SendMessageW(h, msg, wp, lp),
            _ => return DefWindowProcW(panel, msg, wp, lp),
        }
    }
    0
}

/// The keys of the field. `h`: the window.
unsafe extern "system" fn typed(edit: HWND, msg: u32, wp: WPARAM, lp: LPARAM, _: usize, h: usize) -> LRESULT {
    unsafe {
        let h = h as HWND;
        let down = |k: u16| GetKeyState(k as i32) < 0;
        match (msg, wp as u16) {
            (WM_KEYDOWN, VK_RETURN) => go(h, if down(VK_SHIFT) { Go::Newer } else { Go::Older }),
            (WM_KEYDOWN, VK_UP) => go(h, Go::Older),
            (WM_KEYDOWN, VK_DOWN) => go(h, Go::Newer),
            (WM_KEYDOWN, VK_ESCAPE) => close(h),
            // those for the tabs work here too
            (WM_KEYDOWN, VK_TAB | 0x54 | 0x57 | 0x4E) if down(VK_CONTROL) && (down(VK_SHIFT) || wp as u16 == VK_TAB) => _ = shortcut(h, wp as u16),
            (WM_KEYDOWN, 0x46) if down(VK_CONTROL) => _ = send(edit, EM_SETSEL, 0, -1),
            // their characters would only make it beep
            (WM_CHAR, 9 | 13 | 27 | 6 | 20 | 23 | 14) => {}
            (WM_MOUSEWHEEL, _) => return SendMessageW(h, msg, wp, lp),
            _ => return DefSubclassProc(edit, msg, wp, lp),
        }
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::Size;
    use alacritty_terminal::{event::VoidListener, term::Config, vte::ansi::{Processor, StdSyncHandler}};

    fn of(text: &str, size: Size) -> Term<VoidListener> {
        let mut t = Term::new(Config::default(), &size, VoidListener);
        Processor::<StdSyncHandler>::new().advance(&mut t, text.as_bytes());
        t
    }
    fn found(t: &Term<VoidListener>, words: &str) -> Vec<(i32, usize, usize)> {
        all(t, &mut ready(words).unwrap()).iter().map(|m| (m.start().line.0, m.start().column.0, m.end().column.0)).collect()
    }

    #[test]
    fn words_are_found_as_they_are_written() {
        let t = of("Error one\r\nno\r\n(a.c) ERROR\r\nabc", Size(20, 4));
        assert_eq!(found(&t, "error"), [(0, 0, 4), (2, 6, 10)]);
        assert_eq!(found(&t, "ErRor"), found(&t, "error"));
        assert_eq!(found(&t, "(a.c)"), [(2, 0, 4)]);
        assert_eq!(found(&t, "a.c"), [(2, 1, 3)]);
        assert!(found(&t, "nothing").is_empty() && ready("").is_none());
    }
    #[test]
    fn lines_that_went_by_and_long_ones_are_searched() {
        let t = of("first\r\na\r\nb\r\nc\r\nd\r\n12345678word", Size(10, 3));
        assert!(t.history_size() > 0);
        assert_eq!(found(&t, "first").len(), 1);
        assert_eq!(found(&t, "word").len(), 1);
        assert_eq!(visible(&t, &mut ready("word").unwrap()).len(), 1);
        assert!(visible(&t, &mut ready("first").unwrap()).is_empty());
    }
    #[test]
    fn it_goes_round() {
        let t = of("x\r\nx\r\nx", Size(5, 3));
        let m = all(&t, &mut ready("x").unwrap());
        let at = |l| Some(Point::new(Line(l), Column(0)));
        assert_eq!((pick(&m, None, Go::Stay), pick(&m, at(1), Go::Stay), pick(&m, at(1), Go::Older)), (Some(2), Some(1), Some(0)));
        assert_eq!((pick(&m, at(0), Go::Older), pick(&m, at(2), Go::Newer), pick(&[], None, Go::Newer)), (Some(2), Some(0), None));
    }
    #[test]
    fn what_is_shown_is_in_the_window() {
        let text: String = (0..100).map(|i| format!("line {i}\r\n")).collect();
        let mut t = of(&text, Size(20, 10));
        for words in ["line 0", "line 3", "line 50", "line 99"] {
            let m = all(&t, &mut ready(words).unwrap())[0].clone();
            show(&mut t, &m);
            let row = m.start().line.0 + t.grid().display_offset() as i32;
            assert!((0..10).contains(&row), "{words}: {row}");
            assert_eq!(t.selection_to_string().as_deref(), Some(words));
        }
    }
}
