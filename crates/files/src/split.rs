#![allow(unsafe_op_in_unsafe_fn)]
//! Two folders side by side in one window. The second one is a file manager of its own, as every window here is a process of
//! its own, whose window lies inside this one: the half. It has its own tabs, address and folder, and leaves with its last tab.
use crate::*;
use std::cell::Cell;
use ui::{pal, sc};
use windows_sys::Win32::Graphics::Gdi::{CreateSolidBrush, DeleteObject};

const FLAG: &str = "--half=";
/// Between the halves (DIP). It can be dragged.
const GAP: i32 = 7;
/// Neither half gets narrower than that (DIP), as long as there is room for both.
const LEAST: i32 = 260;

/// `WM_HALF`, wp: what it is about.
const HELLO: usize = 1; // half -> window: here I am, lp = me
const GIVE: usize = 2; // window -> half: give me your tabs and go
const GIVEN: usize = 3; // half -> window: those were all, lp = the one in front
const LEAVE: usize = 4; // half -> window: let me go
const WHOLE: usize = 5; // half -> window: the whole screen, or back

thread_local! {
    /// This window, whether it is a half or not.
    static ME: Cell<isize> = const { Cell::new(0) };
    /// The window this one is a half of.
    static HOST: Cell<isize> = const { Cell::new(0) };
    /// The half in this window.
    static HALF: Cell<isize> = const { Cell::new(0) };
    /// How much of the window is ours.
    static SHARE: Cell<f32> = const { Cell::new(0.5) };
    /// The space between is held, that far from its left edge.
    static HELD: Cell<Option<i32>> = const { Cell::new(None) };
    /// The keyboard was in the half when the window was left.
    static THERE: Cell<bool> = const { Cell::new(false) };
    /// Shows where the dragged tab would go.
    static SHADE: Cell<isize> = const { Cell::new(0) };
}

/// The window this process is to be a half of, from the command line.
pub(crate) fn asked() -> Option<HWND> {
    let h = winrust_common::launch::args().find_map(|a| a.strip_prefix(FLAG)?.parse::<isize>().ok())?;
    HOST.set(h);
    Some(h as HWND)
}
pub(crate) fn is_flag(arg: &str) -> bool { arg.starts_with(FLAG) }
pub(crate) fn begin(h: HWND) { ME.set(h as isize); }
pub(crate) fn is_half() -> bool { HOST.get() != 0 }
/// Another folder is beside this one: then even an only tab can be closed.
pub(crate) fn on() -> bool { is_half() || HALF.get() != 0 }

/// The file manager around `h`. A half ends there, although there is a window around it.
pub(crate) fn root(h: HWND) -> HWND {
    let me = if crate::desk() { crate::desk::under::inside() } else { ME.get() as HWND };
    unsafe { if !me.is_null() && (h == me || IsChild(me, h) != 0) { me } else { GetAncestor(h, GA_ROOT) } }
}

/// How wide this folder is in a window of `cw`.
fn ours(cw: i32) -> i32 { if HALF.get() == 0 { cw } else { part(cw, sc(GAP), sc(LEAST), SHARE.get()) } }
fn part(cw: i32, gap: i32, least: i32, share: f32) -> i32 {
    let room = (cw - gap).max(0);
    let least = least.min(room / 2);
    ((room as f32 * share).round() as i32).clamp(least, room - least)
}
/// The part of the client area of `h` that is for this folder.
pub(crate) unsafe fn client(h: HWND) -> RECT {
    let mut r: RECT = std::mem::zeroed();
    GetClientRect(h, &mut r);
    if h as isize == ME.get() { r.right = ours(r.right); }
    r
}
/// Puts the half where it belongs; what is left for this folder.
pub(crate) unsafe fn lay(cw: i32, ch: i32) -> i32 {
    let (half, left) = (HALF.get() as HWND, ours(cw));
    if !half.is_null() {
        let (x, top) = (left + sc(GAP), ui::bar_height(ME.get() as HWND));
        SetWindowPos(half, ptr::null_mut(), x, top, cw - x, (ch - top).max(0), SWP_NOZORDER | SWP_NOACTIVATE);
    }
    left
}
unsafe fn lay_again() {
    let h = ME.get() as HWND;
    let mut r: RECT = std::mem::zeroed();
    GetClientRect(h, &mut r);
    ui::layout_children(r.right, r.bottom);
    InvalidateRect(h, ptr::null(), 0);
}
/// The space between the halves, in the client area.
pub(crate) unsafe fn gap() -> Option<RECT> {
    if HALF.get() == 0 { return None; }
    let h = ME.get() as HWND;
    let mut r: RECT = std::mem::zeroed();
    GetClientRect(h, &mut r);
    let left = ours(r.right);
    Some(RECT { left, top: ui::bar_height(h), right: left + sc(GAP), bottom: r.bottom })
}

/// On which side of this window a tab would open that is let go at this point of the screen. None: it would not.
pub(crate) unsafe fn side(at: POINT) -> Option<bool> {
    let h = ME.get() as HWND;
    if on() || h.is_null() { return None; }
    let (mut p, mut r) = (at, std::mem::zeroed::<RECT>());
    ScreenToClient(h, &mut p);
    GetClientRect(h, &mut r);
    let top = ui::bar_height(h) + ui::chrome_height(r.right);
    (p.x >= 0 && p.x < r.right && p.y >= top && p.y < r.bottom).then_some(p.x >= r.right / 2)
}
/// Shades that side. None: nothing any more.
pub(crate) unsafe fn shade(right: Option<bool>) {
    let old = SHADE.get() as HWND;
    let Some(right) = right else {
        if !old.is_null() { DestroyWindow(old); SHADE.set(0); }
        return;
    };
    let h = ME.get() as HWND;
    let (mut r, mut p): (RECT, POINT) = std::mem::zeroed();
    GetClientRect(h, &mut r);
    let (top, mid) = (ui::bar_height(h) + ui::chrome_height(r.right), r.right / 2);
    (p.x, p.y) = (if right { mid } else { 0 }, top);
    ClientToScreen(h, &mut p);
    let shade = if old.is_null() {
        let (inst, class) = (GetModuleHandleW(ptr::null()), w("RxShade"));
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(DefWindowProcW), hInstance: inst, lpszClassName: class.as_ptr(), ..std::mem::zeroed() });
        let s = CreateWindowExW(WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, class.as_ptr(), ptr::null(), WS_POPUP, 0, 0, 0, 0, h, ptr::null_mut(), inst, ptr::null());
        let before = SetClassLongPtrW(s, GCLP_HBRBACKGROUND, CreateSolidBrush(pal().accent) as isize);
        if before != 0 { DeleteObject(before as _); }
        SetLayeredWindowAttributes(s, 0, 56, LWA_ALPHA);
        SHADE.set(s as isize);
        s
    } else { old };
    SetWindowPos(shade, HWND_TOP, p.x, p.y, r.right - mid, r.bottom - top, SWP_NOACTIVATE | SWP_SHOWWINDOW);
}

/// Opens tab `i` beside the others. `right`: over there; otherwise it stays here, and the one that was in front goes there.
pub(crate) fn open(h: HWND, i: usize, right: bool) {
    if on() { return; }
    let (tabs, active) = ST.with_borrow(|st| (st.tabs.iter().map(|t| t.dir.clone()).collect::<Vec<_>>(), st.active));
    let Some(there) = goes(tabs.len(), active, i, right) else { return };
    let flags = [format!("{FLAG}{}", h as isize), "--new-window".into(), startup::FORWARDED.into()];
    let mut cmd = winrust_common::launch::own();
    if !tabs[there].as_os_str().is_empty() { cmd.arg(&tabs[there]); }
    if let Err(e) = cmd.args(flags).spawn() { return no_window(h, &e); }
    if tabs.len() > 1 {
        tab_take(h, there);
        if !right { tab_select(h, i - (there < i) as usize); }
    }
}
/// Which tab goes to the other side when `i` of `n` is dropped.
fn goes(n: usize, active: usize, i: usize, right: bool) -> Option<usize> {
    if i >= n { return None; }
    Some(if right || n == 1 { i } else if active != i { active } else if i + 1 < n { i + 1 } else { i - 1 })
}

/// The half is there, but has nothing to show yet.
pub(crate) fn hello(me: HWND) {
    unsafe { if PostMessageW(HOST.get() as HWND, wm::WM_HALF, HELLO, me as isize) == 0 { DestroyWindow(me); } }
}

/// The last tab of this side is closed: what is on the other side takes the whole window. False: there is none.
pub(crate) fn close_last() -> bool {
    let half = HALF.get() as HWND;
    !half.is_null() && unsafe { PostMessageW(half, wm::WM_HALF, GIVE, 0) != 0 }
}
/// The half is about to close. True: it does so later, on its own, as this window needs the room back first.
pub(crate) fn leaving(h: HWND) -> bool {
    let host = HOST.get() as HWND;
    unsafe { !host.is_null() && GetAncestor(h, GA_PARENT) == host && PostMessageW(host, wm::WM_HALF, LEAVE, 0) != 0 }
}
/// Lets the half go: it may still have files to copy, and does that without a window.
pub(crate) unsafe fn let_go() {
    let half = HALF.replace(0) as HWND;
    if half.is_null() || IsWindow(half) == 0 { return; }
    let keys = keys_in(half);
    ShowWindow(half, SW_HIDE);
    SetParent(half, ptr::null_mut());
    SetWindowLongW(half, GWL_STYLE, (WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN) as i32);
    PostMessageW(half, WM_CLOSE, 0, 0);
    if keys { SetFocus(ST.with_borrow(|st| st.list)); }
}
pub(crate) fn fullscreen(h: HWND) {
    unsafe { if is_half() { PostMessageW(HOST.get() as HWND, wm::WM_HALF, WHOLE, 0); } else { toggle_fullscreen(h); } }
}
/// To the front, with the keyboard in this folder.
pub(crate) unsafe fn front(h: HWND) {
    if is_half() { SetFocus(h); return; }
    if IsIconic(h) != 0 { ShowWindow(h, SW_RESTORE); }
    winrust_common::fg::force(h);
}

pub(crate) unsafe fn on_message(h: HWND, wp: WPARAM, lp: LPARAM) {
    match wp {
        HELLO if HALF.get() == 0 && !is_half() => {
            HALF.set(lp);
            lay_again();
            ShowWindow(lp as HWND, SW_SHOWNA);
            if GetForegroundWindow() == h { SetFocus(lp as HWND); }
        }
        // Two were asked for at once.
        HELLO => { PostMessageW(lp as HWND, WM_CLOSE, 0, 0); }
        GIVE => {
            let host = HOST.get() as HWND;
            let (dirs, active) = ST.with_borrow(|st| (st.tabs.iter().map(|t| t.dir.clone()).collect::<Vec<_>>(), st.active));
            for (i, d) in dirs.iter().enumerate() {
                if !ui::send_tab_move(host, i + 1, d) { return; } // nothing gets lost: both stay
            }
            PostMessageW(host, wm::WM_HALF, GIVEN, active as isize);
        }
        GIVEN => {
            let_go();
            lay_again();
            tab_take(h, 0);
            tab_select(h, lp as usize);
        }
        LEAVE => { let_go(); lay_again(); }
        WHOLE => toggle_fullscreen(h),
        _ => {}
    }
}

unsafe fn keys_in(w: HWND) -> bool {
    let f = GetFocus();
    !w.is_null() && !f.is_null() && (f == w || IsChild(w, f) != 0)
}
/// What concerns both halves, before anything else is done with it. True: nothing is left to do.
pub(crate) unsafe fn before(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> bool {
    let half = HALF.get() as HWND;
    match m {
        WM_PARENTNOTIFY if matches!((wp & 0xFFFF) as u32, WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN) && on() => {
            // Windows gives the keyboard to a window, and does not know of its halves.
            let mut p: POINT = std::mem::zeroed();
            GetCursorPos(&mut p);
            let at = WindowFromPoint(p);
            let there = !half.is_null() && (at == half || IsChild(half, at) != 0);
            if !there && (keys_in(half) || !keys_in(h)) { SetFocus(ST.with_borrow(|st| st.list)); }
        }
        _ if half.is_null() => {}
        WM_ACTIVATE if (wp & 0xFFFF) as u32 == WA_INACTIVE => THERE.set(keys_in(half)),
        WM_SETFOCUS if THERE.take() => { SetFocus(half); return true; }
        // Windows tells such things only to the window around.
        WM_SETTINGCHANGE | WM_THEMECHANGED | WM_SYSCOLORCHANGE | 0x0219 => {
            let mut r = 0;
            SendMessageTimeoutW(half, m, wp, 0, SMTO_ABORTIFHUNG, 200, &mut r);
        }
        0xC000.. => { PostMessageW(half, m, wp, lp); }
        WM_SETCURSOR if wp as HWND == h && (lp & 0xFFFF) as u32 == HTCLIENT => {
            let mut p: POINT = std::mem::zeroed();
            GetCursorPos(&mut p);
            ScreenToClient(h, &mut p);
            if gap().is_some_and(|g| p.x >= g.left && p.x < g.right && p.y >= g.top) { SetCursor(LoadCursorW(ptr::null_mut(), IDC_SIZEWE)); return true; }
        }
        WM_LBUTTONDOWN => {
            let (x, y) = (lp as i16 as i32, (lp >> 16) as i16 as i32);
            if let Some(g) = gap().filter(|g| x >= g.left && x < g.right && y >= g.top) {
                HELD.set(Some(x - g.left));
                SetCapture(h);
                return true;
            }
        }
        WM_MOUSEMOVE => if let Some(from) = HELD.get() {
            let mut r: RECT = std::mem::zeroed();
            GetClientRect(h, &mut r);
            let share = (lp as i16 as i32 - from) as f32 / (r.right - sc(GAP)).max(1) as f32;
            if SHARE.replace(share) != share { lay_again(); }
            return true;
        },
        WM_LBUTTONUP | WM_CAPTURECHANGED => if HELD.take().is_some() {
            if m == WM_LBUTTONUP { ReleaseCapture(); }
            return true;
        },
        // It ended without a word.
        WM_TIMER if IsWindow(half) == 0 => { HALF.set(0); lay_again(); }
        _ => {}
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn both_halves_keep_room() {
        assert_eq!(part(1007, 7, 260, 0.5), 500);
        assert_eq!(part(1007, 7, 260, 0.0), 260);
        assert_eq!(part(1007, 7, 260, 2.0), 740);
        assert_eq!(part(207, 7, 260, 0.9), 100, "no room for both: half each");
        assert_eq!(part(3, 7, 260, 0.5), 0);
    }
    #[test]
    fn a_dropped_tab_is_on_the_side_it_was_dropped() {
        assert_eq!(goes(3, 0, 1, true), Some(1));
        assert_eq!(goes(3, 0, 1, false), Some(0), "it stays here, the one in front moves over");
        assert_eq!(goes(3, 1, 1, false), Some(2));
        assert_eq!(goes(3, 2, 2, false), Some(1));
        assert_eq!((goes(1, 0, 0, true), goes(1, 0, 0, false)), (Some(0), Some(0)), "an only tab is shown twice");
        assert_eq!(goes(1, 0, 1, true), None);
    }
}
