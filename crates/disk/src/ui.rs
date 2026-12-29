use crate::draw::{Canvas, Fonts, draw};
use crate::layout::{APP, App, OTHER, Spot};
use crate::scan::{ScanReq, ScanResult, post_or_drop};
use crate::{HOW, wide};
use std::{cell::RefCell, mem::zeroed, ptr::{null, null_mut}};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::*,
    Storage::FileSystem::{GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives},
    UI::{Controls::WM_MOUSELEAVE, HiDpi::GetDpiForWindow, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};
use winrust_common::caption;
use winrust_common::mft::*;

const WM_DONE: u32 = WM_APP + 1; // lparam = Box<ScanResult>, wparam = the scan it answers
/// Removable and fixed ones: those that can be read through in a moment and are the computer's own.
const KINDS: [u32; 2] = [2, 3];

pub(crate) fn drives() -> Vec<char> {
    let mask = unsafe { GetLogicalDrives() };
    ('A'..='Z').filter(|c| mask & (1 << (*c as u8 - b'A')) != 0 && KINDS.contains(&unsafe { GetDriveTypeW(wide(&format!("{c}:\\")).as_ptr()) })).collect()
}

fn used(drive: char) -> u64 {
    let (mut all, mut free) = (0u64, 0u64);
    let ok = unsafe { GetDiskFreeSpaceExW(wide(&format!("{drive}:\\")).as_ptr(), null_mut(), &mut all, &mut free) };
    if ok == 0 { 0 } else { all.saturating_sub(free) }
}

/// What is in use and in no file we saw. Little is always missing (the drive's own lists), which is not worth a word.
pub(crate) fn unseen(used: u64, seen: u64) -> u64 {
    let n = used.saturating_sub(seen);
    if n > used / 100 && n > 1 << 30 { n } else { 0 }
}

fn post_done(req: ScanReq, r: ScanResult) {
    post_or_drop(r, |ptr| unsafe { PostMessageW(req.hwnd as HWND, WM_DONE, req.id, ptr as isize) != 0 });
}

pub(crate) fn rescan(hwnd: HWND, drive: char) {
    let (n, old) = APP.with_borrow_mut(|a| {
        a.history.clear();
        a.navigate(ROOT, 0);
        (a.drive, a.drives, a.unseen) = (drive, drives(), 0);
        a.status = format!("Reading drive {drive}: \u{2026}");
        a.scan += 1;
        (a.scan, a.tree.take())
    });
    std::thread::spawn(move || drop(old)); // a million names take a moment
    unsafe { InvalidateRect(hwnd, null(), 0) };
    crate::scan::start(ScanReq { id: n, hwnd: hwnd as isize, drive }, post_done);
}

/// The title bar and the icon in the colours of now.
pub(crate) fn dress(hwnd: HWND) {
    let p = winrust_common::style::pal();
    caption::dress(hwnd, p.bg, p.text);
    winrust_common::icons::apply(hwnd, 3);
}

thread_local! {
    static CANVAS: RefCell<Option<Canvas>> = const { RefCell::new(None) };
    static FONTS: RefCell<Option<Fonts>> = const { RefCell::new(None) };
}

unsafe fn paint(hwnd: HWND) {
    unsafe {
        let mut ps: PAINTSTRUCT = zeroed();
        let dc = BeginPaint(hwnd, &mut ps);
        let mut rc: RECT = zeroed();
        GetClientRect(hwnd, &mut rc);
        let top = caption::height(hwnd);
        CANVAS.with_borrow_mut(|c| FONTS.with_borrow_mut(|f| APP.with_borrow_mut(|a| {
            if c.as_ref().is_none_or(|c| (c.w, c.h) != (rc.right.max(1), rc.bottom.max(1))) {
                *c = Canvas::new(rc.right, rc.bottom);
            }
            if f.as_ref().is_none_or(|f| !f.fits(a.dpi)) {
                *f = Some(Fonts::new(a.dpi));
            }
            if let (Some(c), Some(f)) = (c, f) {
                draw(c, a, f, top);
                // the title bar paints itself
                BitBlt(dc, 0, top, rc.right, rc.bottom - top, c.dc, 0, top, SRCCOPY);
            }
        })));
        EndPaint(hwnd, &ps);
    }
}

fn repaint(hwnd: HWND) {
    unsafe { InvalidateRect(hwnd, null(), 0) };
}

fn at(lp: LPARAM) -> (i32, i32) {
    ((lp & 0xFFFF) as i16 as i32, (lp >> 16) as i16 as i32)
}

fn point(hwnd: HWND, spot: Option<Spot>) {
    if APP.with_borrow_mut(|a| std::mem::replace(&mut a.hot, spot) != spot) {
        repaint(hwnd);
    }
}

fn up(hwnd: HWND) {
    APP.with_borrow_mut(App::back);
    repaint(hwnd);
}

/// The path of a cell and whether it is a folder. Not for the one that stands for all smaller ones.
fn path_at(a: &App, n: usize) -> Option<(String, bool)> {
    let id = a.cells.get(n)?.1;
    let t = a.tree.as_ref().filter(|_| id != OTHER)?;
    Some((path_of(&t.recs, id, a.drive).0, t.recs[&id].dir))
}

fn press(hwnd: HWND, spot: Spot) {
    match spot {
        Spot::Back => up(hwnd),
        Spot::Again => rescan(hwnd, APP.with_borrow(|a| a.drive)),
        Spot::Drive(d) => rescan(hwnd, d),
        Spot::Cell(n) => {
            let file = APP.with_borrow_mut(|a| {
                let id = a.cells.get(n)?.1;
                match path_at(a, n) {
                    Some((path, false)) => return Some(path),
                    _ => a.enter(id),
                }
                None
            });
            if let Some(p) = file {
                (HOW.get().unwrap().reveal)(&p);
            }
            repaint(hwnd);
        }
    }
}

fn menu(hwnd: HWND, n: usize) {
    use rust_explorer::shared_menu::{Row, show};
    let Some((path, dir)) = APP.with_borrow(|a| path_at(a, n)) else { return };
    let item = |id, glyph, label| Row::Item { id, glyph, label, checked: false, off: false };
    let mut rows = vec![item(2, "\u{E838}", "Show in Files"), item(3, "\u{E8C8}", "Copy path")];
    if dir {
        rows.insert(0, item(1, "\u{E8A9}", "Look inside"));
    }
    let mut p = POINT { x: 0, y: 0 };
    unsafe { GetCursorPos(&mut p) };
    match show(hwnd, &rows, p, None) {
        1 => press(hwnd, Spot::Cell(n)),
        2 => (HOW.get().unwrap().reveal)(&path),
        3 => (HOW.get().unwrap().copy)(hwnd as isize, &path),
        _ => {}
    }
}

fn next_drive(a: &App) -> Option<char> {
    let n = a.drives.iter().position(|&c| c == a.drive).map_or(0, |n| (n + 1) % a.drives.len());
    a.drives.get(n).copied().filter(|&d| d != a.drive)
}

pub(crate) unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        if msg == winrust_common::style::msg() {
            winrust_common::style::reload(); // the bar has other colours now
            dress(hwnd);
            repaint(hwnd);
            return 0;
        }
        match msg {
            WM_CREATE => {
                APP.with_borrow_mut(|a| a.dpi = GetDpiForWindow(hwnd).max(96) as i32);
                0
            }
            WM_DPICHANGED => {
                APP.with_borrow_mut(|a| a.dpi = (wp & 0xFFFF) as i32);
                let r = &*(lp as *const RECT);
                SetWindowPos(hwnd, null_mut(), r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
                repaint(hwnd);
                0
            }
            WM_GETMINMAXINFO => {
                let k = APP.with_borrow(|a| a.dpi);
                (*(lp as *mut MINMAXINFO)).ptMinTrackSize = POINT { x: 560 * k / 96, y: 380 * k / 96 };
                0
            }
            WM_SIZE => {
                repaint(hwnd);
                0
            }
            WM_PAINT => {
                paint(hwnd);
                0
            }
            WM_ERASEBKGND => 1,
            WM_MEASUREITEM | WM_DRAWITEM if rust_explorer::shared_menu::message(hwnd, msg, lp) => 1,
            WM_DONE => {
                let r = *Box::from_raw(lp as *mut ScanResult);
                if wp != APP.with_borrow(|a| a.scan) {
                    std::thread::spawn(move || drop(r));
                    return 0;
                }
                APP.with_borrow_mut(|a| match r {
                    Ok((t, _)) => {
                        a.unseen = unseen(used(a.drive), t.tot.get(&ROOT).copied().unwrap_or(0));
                        a.status.clear();
                        a.tree = Some(t);
                    }
                    Err(e) => a.status = e,
                });
                repaint(hwnd);
                0
            }
            WM_MOUSEMOVE => {
                let (x, y) = at(lp);
                point(hwnd, APP.with_borrow(|a| a.hit(x, y)));
                let mut t = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hwnd, dwHoverTime: 0 };
                TrackMouseEvent(&mut t);
                0
            }
            WM_MOUSELEAVE => {
                point(hwnd, None);
                0
            }
            WM_LBUTTONDOWN => {
                let (x, y) = at(lp);
                if let Some(s) = APP.with_borrow(|a| a.hit(x, y)) {
                    press(hwnd, s);
                }
                0
            }
            WM_RBUTTONUP => {
                let (x, y) = at(lp);
                if let Some(Spot::Cell(n)) = APP.with_borrow(|a| a.hit(x, y)) {
                    menu(hwnd, n);
                }
                0
            }
            WM_XBUTTONDOWN if wp >> 16 & 0xFFFF == 1 => {
                up(hwnd);
                1
            }
            WM_KEYDOWN | WM_SYSKEYDOWN => {
                let first = lp & (1 << 30) == 0;
                match wp as u16 {
                    VK_ESCAPE if first => drop(DestroyWindow(hwnd)),
                    VK_BACK => up(hwnd),
                    VK_LEFT if msg == WM_SYSKEYDOWN => up(hwnd),
                    VK_F5 if first => press(hwnd, Spot::Again),
                    VK_TAB if first && msg == WM_KEYDOWN => {
                        if let Some(d) = APP.with_borrow(next_drive) {
                            rescan(hwnd, d);
                        }
                    }
                    _ => return DefWindowProcW(hwnd, msg, wp, lp), // Alt+F4, Alt+Space
                }
                0
            }
            WM_DESTROY => {
                winrust_common::window_memory::save(hwnd, "smooth-disk");
                PostQuitMessage(0);
                0
            }
            _ => DefWindowProcW(hwnd, msg, wp, lp),
        }
    }
}
