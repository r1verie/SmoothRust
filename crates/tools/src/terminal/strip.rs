//! The tabs, in the title bar. With one there is only its name and the button for more.
use super::{Shell, close_others, close_tab, kept, open_tab, sc, show_tab, title, with};
use crate::draw::{Font, fill, inside, round, text, track_leave, width};
use crate::gui::*;
use windows_sys::Win32::Graphics::Gdi::*;
use winrust_common::{caption, style, t};

/// The widest a tab gets, at 100 %.
const WIDE: i32 = 200;
const PLUS: i32 = 30;
/// Always left free, to move the window by.
const FREE: i32 = 40;
/// Narrower ones have no button to close them, unless they are the one that is shown.
const ROOMY: i32 = 76;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum At {
    Tab(usize),
    Close(usize),
    Plus,
}

#[derive(Default)]
pub struct State {
    hot: Option<At>,
    /// How wide the name is, when it is the only one.
    alone: i32,
    pub pressed: Option<(At, u32)>,
}

/// Where all of it is.
struct Layout {
    left: i32,
    top: i32,
    bottom: i32,
    /// Of each tab.
    wide: i32,
    n: usize,
    active: usize,
    plus: i32,
    close: i32,
    roomy: i32,
}

fn layout(h: HWND, n: usize, active: usize, alone: i32) -> Layout {
    let r = caption::room(h);
    let free = r.right - r.left - sc(h, PLUS + FREE);
    // one alone is as wide as its name, with the button for more next to it
    let most = if n == 1 { alone } else { sc(h, WIDE) };
    Layout { left: r.left, top: r.top, bottom: r.bottom, wide: most.min(free / n as i32).max(sc(h, 12)), n, active, plus: sc(h, PLUS), close: sc(h, 24), roomy: sc(h, ROOMY) }
}

impl Layout {
    fn tab(&self, i: usize) -> RECT {
        let left = self.left + i as i32 * self.wide;
        RECT { left, top: self.top, right: left + self.wide, bottom: self.bottom }
    }
    fn plus(&self) -> RECT {
        let left = self.left + self.n as i32 * self.wide;
        RECT { left, top: self.top, right: left + self.plus, bottom: self.bottom }
    }
    fn close(&self, i: usize) -> Option<RECT> {
        let r = self.tab(i);
        (self.n > 1 && (self.wide >= self.roomy || i == self.active && self.wide > 2 * self.close)).then_some(RECT { left: r.right - self.close, ..r })
    }
    fn at(&self, p: (i32, i32)) -> Option<At> {
        if inside(&self.plus(), p) {
            return Some(At::Plus);
        }
        let i = (0..self.n).find(|&i| inside(&self.tab(i), p))?;
        Some(if self.close(i).is_some_and(|c| inside(&c, p)) { At::Close(i) } else { At::Tab(i) })
    }
}

fn at(h: HWND, p: (i32, i32)) -> Option<At> {
    with(|a| layout(h, a.tabs.len(), a.active, a.strip.alone).at(p)).flatten()
}

/// One tab alone is the title, which moves the window.
pub fn takes(h: HWND, x: i32, y: i32) -> bool {
    let n = with(|a| a.tabs.len()).unwrap_or(1);
    match at(h, (x, y)) {
        Some(At::Plus) => true,
        Some(_) => n > 1,
        None => false,
    }
}

fn font(h: HWND, face: &str, size: i32) -> Font {
    Font(unsafe { CreateFontW(-sc(h, size), 0, 0, 0, 400, 0, 0, 0, DEFAULT_CHARSET as u32, 0, 0, if face == "Segoe UI" { CLEARTYPE_QUALITY } else { ANTIALIASED_QUALITY } as u32, 0, w(face).as_ptr()) })
}

/// A sign without coloured edges, like those of the buttons next to it.
pub fn sign(dc: HDC, s: &str, mut r: RECT, colour: u32, f: &Font) {
    unsafe {
        let old = SelectObject(dc, f.0);
        SetBkMode(dc, TRANSPARENT as i32);
        SetTextColor(dc, colour);
        DrawTextW(dc, w(s).as_ptr(), -1, &mut r, DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_NOCLIP);
        SelectObject(dc, old);
    }
}

pub fn paint(h: HWND, dc: HDC, room: RECT, ink: u32) {
    let Some((names, active, hot)) = with(|a| {
        let names: Vec<_> = a.tabs.iter().enumerate().map(|(i, s)| (title(s.name(), s.shell), i != a.active && s.has_news())).collect();
        (names, a.active, a.strip.hot)
    }) else { return };
    let (plain, signs, dot) = (font(h, "Segoe UI", 12), font(h, crate::draw::ICONS, 9), font(h, "Segoe UI Symbol", 8));
    let alone = width(dc, &names[0].0, &plain) + sc(h, 12);
    with(|a| a.strip.alone = alone);
    let (l, p) = (layout(h, names.len(), active, alone), style::pal());
    let card = |r: &RECT, much: f32| round(dc, r, sc(h, 10), style::mix(p.bg, p.text, much), None);
    let middle = DT_VCENTER | DT_SINGLELINE;
    for (i, (name, news)) in names.iter().enumerate() {
        let r = l.tab(i);
        let over = matches!(hot, Some(At::Tab(j) | At::Close(j)) if i == j);
        if l.n > 1 && (i == active || over) {
            card(&RECT { left: r.left + sc(h, 1), top: r.top + sc(h, 3), right: r.right - sc(h, 1), bottom: r.bottom - sc(h, 3) }, if i == active { 0.1 } else { 0.05 });
        } else if l.n > 1 && i + 1 < l.n && i + 1 != active {
            let x = r.right;
            fill(dc, &RECT { left: x - 1, top: r.top + sc(h, 10), right: x, bottom: r.bottom - sc(h, 10) }, style::mix(p.bg, p.text, 0.14));
        }
        let close = l.close(i);
        let mut t = RECT { left: r.left + if l.n > 1 { sc(h, 10) } else { 0 }, right: close.map_or(r.right - sc(h, 6), |c| c.left), ..r };
        if *news {
            let d = sc(h, 7);
            sign(dc, "\u{25CF}", RECT { right: t.left + d, ..t }, p.accent, &dot);
            t.left += d + sc(h, 6);
        }
        text(dc, name, t, if i == active { ink } else { style::mix(p.bg, ink, 0.7) }, &plain, middle | DT_END_ELLIPSIS);
        if let Some(c) = close.filter(|_| i == active || over) {
            if hot == Some(At::Close(i)) {
                let (s, x, y) = (sc(h, 9), (c.left + c.right) / 2, (c.top + c.bottom) / 2);
                card(&RECT { left: x - s, top: y - s, right: x + s, bottom: y + s }, 0.2);
            }
            sign(dc, "\u{E8BB}", c, ink, &font(h, crate::draw::ICONS, 8));
        }
    }
    let mut plus = l.plus();
    plus.right = plus.right.min(room.right);
    if hot == Some(At::Plus) {
        card(&RECT { left: plus.left + sc(h, 2), top: plus.top + sc(h, 3), right: plus.right - sc(h, 2), bottom: plus.bottom - sc(h, 3) }, 0.1);
    }
    sign(dc, "\u{E710}", plus, ink, &signs);
}

/// Returns whether the pointer is the strip's.
pub fn moved(h: HWND, p: (i32, i32)) -> bool {
    let held = with(|a| a.strip.pressed).flatten();
    if let Some((At::Tab(from), WM_LBUTTONDOWN)) = held {
        // the one that is held goes to where the pointer is
        let moved = with(|a| {
            let l = layout(h, a.tabs.len(), a.active, a.strip.alone);
            let to = ((p.0 - l.left) / l.wide).clamp(0, l.n as i32 - 1) as usize;
            if to == from { return false }
            let s = a.tabs.remove(from);
            a.tabs.insert(to, s);
            (a.active, a.strip.pressed) = (to, Some((At::Tab(to), WM_LBUTTONDOWN)));
            a.strip.hot = Some(At::Tab(to));
            true
        });
        if moved == Some(true) { caption::repaint(h) }
        return true;
    }
    let now = if takes(h, p.0, p.1) { at(h, p) } else { None };
    if with(|a| std::mem::replace(&mut a.strip.hot, now)) != Some(now) {
        caption::repaint(h);
        if now.is_some() { track_leave(h) }
    }
    now.is_some() || held.is_some()
}

pub fn left(h: HWND) {
    if with(|a| a.strip.hot.take().is_some()) == Some(true) { caption::repaint(h) }
}

pub fn down(h: HWND, p: (i32, i32), msg: u32) {
    let Some(at) = at(h, p) else { return };
    if let (At::Tab(i), WM_LBUTTONDOWN) = (at, msg) { show_tab(h, i) }
    with(|a| a.strip.pressed = Some((at, msg)));
    unsafe { SetCapture(h) };
}

/// Returns whether the button went down on the strip.
pub fn up(h: HWND, p: (i32, i32), msg: u32) -> bool {
    let Some((was, button)) = with(|a| a.strip.pressed).flatten() else { return false };
    let down = match msg { WM_LBUTTONUP => WM_LBUTTONDOWN, WM_MBUTTONUP => WM_MBUTTONDOWN, _ => WM_RBUTTONDOWN };
    if button != down {
        return true;
    }
    with(|a| a.strip.pressed = None);
    unsafe { ReleaseCapture() };
    if at(h, p) != Some(was) {
        return true;
    }
    match (was, msg) {
        (At::Plus, WM_LBUTTONUP) => open_tab(h, kept().shell),
        (At::Close(i), WM_LBUTTONUP) | (At::Tab(i) | At::Close(i), WM_MBUTTONUP) => close_tab(h, i),
        (_, WM_RBUTTONUP) => menu(h, p, match was { At::Tab(i) | At::Close(i) => Some(i), At::Plus => None }),
        _ => {}
    }
    true
}

fn menu(h: HWND, p: (i32, i32), tab: Option<usize>) {
    use rust_explorer::shared_menu::{Row, show};
    let item = |id, glyph, label| Row::Item { id, glyph, label, checked: false, off: false };
    let mut rows = vec![
        item(1, "\u{E756}", t!("Новая вкладка PowerShell", "New PowerShell tab")),
        item(2, "\u{E756}", t!("Новая вкладка командной строки", "New Command Prompt tab")),
    ];
    if tab.is_some() {
        rows.extend([Row::Sep, item(3, "\u{E8BB}", t!("Закрыть вкладку\tCtrl+Shift+W", "Close tab\tCtrl+Shift+W")), item(4, "", t!("Закрыть другие", "Close the others"))]);
    }
    let mut at = POINT { x: p.0, y: p.1 };
    unsafe { ClientToScreen(h, &mut at) };
    // by its number: a program may end, and its tab with it, while the menu is open
    let number = with(|a| tab.and_then(|i| a.tabs.get(i)).map(|s| s.number)).flatten();
    let chosen = show(h, &rows, at, None);
    let tab = with(|a| a.tabs.iter().position(|s| Some(s.number) == number)).flatten();
    match (chosen, tab) {
        (1, _) => open_tab(h, Shell::PowerShell),
        (2, _) => open_tab(h, Shell::Cmd),
        (3, Some(i)) => close_tab(h, i),
        (4, Some(i)) => close_others(h, i),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn of(n: usize, active: usize, wide: i32) -> Layout {
        Layout { left: 30, top: 0, bottom: 32, wide, n, active, plus: 30, close: 24, roomy: 76 }
    }
    #[test]
    fn every_point_is_what_is_seen_there() {
        let l = of(3, 0, 100);
        assert_eq!((l.at((35, 5)), l.at((129, 5)), l.at((130, 5))), (Some(At::Tab(0)), Some(At::Close(0)), Some(At::Tab(1))));
        assert_eq!((l.at((335, 5)), l.at((361, 5)), l.at((10, 5)), l.at((35, 40))), (Some(At::Plus), None, None, None));
    }
    #[test]
    fn narrow_and_lonely_ones_are_not_closed_by_accident() {
        let l = of(9, 1, 60);
        assert!(l.close(0).is_none() && l.close(1).is_some());
        assert!(of(9, 1, 40).close(1).is_none() && of(1, 0, 200).close(0).is_none());
    }
}
