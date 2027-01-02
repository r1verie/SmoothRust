//! A bigger picture next to the pointer while it rests on a picture or a video (#139), like QTTabBar.
//! shortcut: a video shows its thumbnail frame, it does not play; playing needs Media Foundation.
#![allow(unsafe_op_in_unsafe_fn)]
use std::{cell::Cell, fs, os::windows::fs::MetadataExt, path::{Path, PathBuf}, ptr, sync::{Arc, Condvar, Mutex, OnceLock, atomic::{AtomicUsize, Ordering::Relaxed}}, time::{Duration, Instant}};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::*,
    System::LibraryLoader::GetModuleHandleW,
    UI::{Controls::*, Input::KeyboardAndMouse::*, Shell::*, WindowsAndMessaging::*},
};

use crate::{look::{self, Fade}, wm::WM_IMAGE};
const SIZE: i32 = 400;

type PreviewJob = (usize, usize, PathBuf);
static LATEST: AtomicUsize = AtomicUsize::new(0);
static PREVIEW_SLOT: OnceLock<Arc<(Mutex<Option<PreviewJob>>, Condvar)>> = OnceLock::new();

fn should_decode(asked: usize, latest: &AtomicUsize) -> bool {
    asked == latest.load(Relaxed)
}

thread_local! {
    static POPUP: Cell<isize> = const { Cell::new(0) };
    static ROW: Cell<isize> = const { Cell::new(-1) }; // the row being previewed
    static ASKED: Cell<usize> = const { Cell::new(0) }; // counts requests: a late picture of an earlier one is dropped
    static FADE: Cell<Option<Fade>> = const { Cell::new(None) };
    static FULL: Cell<(i32, i32)> = const { Cell::new((0, 0)) }; // its size once it has grown
    static LAST: Cell<(i32, i32)> = const { Cell::new((0, 0)) }; // where the pointer was while it was still wanted
    static BMP: Cell<isize> = const { Cell::new(0) };
    static OFF_CACHE: Cell<Option<(Instant, bool)>> = const { Cell::new(None) };
}

/// The marker's presence turns the preview off.
pub fn off_marker() -> PathBuf {
    PathBuf::from(winrust_common::home::roaming().unwrap_or_default()).join(r"rust-explorer\no-hover-preview")
}

pub fn reset_off_cache() { OFF_CACHE.set(None); }

pub(crate) fn is_off() -> bool {
    if let Some((at, off)) = OFF_CACHE.get() && at.elapsed() < Duration::from_secs(2) {
        return off;
    }
    let off = off_marker().exists();
    OFF_CACHE.set(Some((Instant::now(), off)));
    off
}

fn is_media(p: &Path) -> bool {
    super::is_pic(p) || look::is_drawing(p) || p.extension().and_then(|e| e.to_str()).is_some_and(|e| ["mp4", "mkv", "avi", "mov", "wmv", "webm", "m4v", "mpg", "mpeg", "ts"].contains(&e.to_ascii_lowercase().as_str()))
}

/// Only a file that is really here: reading a cloud-only one would download it (#134).
pub(crate) fn local_file(p: &Path) -> bool {
    const REMOTE: u32 = 0x1000 | 0x0004_0000 | 0x0040_0000; // OFFLINE, RECALL_ON_OPEN, RECALL_ON_DATA_ACCESS
    fs::metadata(p).is_ok_and(|m| m.is_file() && m.file_attributes() & REMOTE == 0)
}

/// Top left of a w x h popup at the pointer: below right of it, on the other side where the work area ends.
fn place((x, y): (i32, i32), (w, h): (i32, i32), a: RECT) -> (i32, i32) {
    const GAP: i32 = 20;
    let px = if x + GAP + w <= a.right { x + GAP } else { x - GAP - w };
    let py = if y + GAP + h <= a.bottom { y + GAP } else { y - GAP - h };
    (px.max(a.left), py.max(a.top))
}

pub unsafe fn attach(list: HWND) {
    SetWindowSubclass(list, Some(list_proc), 1, 0);
}

unsafe fn hide() {
    ROW.set(-1);
    let next = ASKED.get().wrapping_add(1);
    ASKED.set(next);
    LATEST.store(next, Relaxed);
    if POPUP.get() != 0 {
        fade(0.0);
    }
}

unsafe fn fade(to: f32) {
    let mut f = FADE.get().unwrap_or_else(Fade::new);
    f.go(to);
    FADE.set(Some(f));
    // Without the animations of Windows it is gone at once, and no frame comes that would take it away (#76).
    if f.gone() { put_away(POPUP.get() as HWND) } else { winrust_common::frames::next(POPUP.get() as HWND, 4) }
}

unsafe fn put_away(popup: HWND) {
    ShowWindow(popup, SW_HIDE);
    let old = BMP.replace(0);
    if old != 0 { DeleteObject(old as _); }
}

unsafe fn row_at(list: HWND) -> isize {
    let mut ht: LVHITTESTINFO = std::mem::zeroed();
    GetCursorPos(&mut ht.pt);
    ScreenToClient(list, &mut ht.pt);
    SendMessageW(list, LVM_HITTEST, 0, &mut ht as *mut _ as isize)
}

unsafe fn follow() {
    let popup = POPUP.get() as HWND;
    if popup.is_null() || IsWindowVisible(popup) == 0 {
        return;
    }
    // On its way out it stays where it was: it goes nowhere the pointer goes.
    let mut c = POINT { x: LAST.get().0, y: LAST.get().1 };
    if ROW.get() >= 0 && GetCursorPos(&mut c) != 0 { LAST.set((c.x, c.y)); }
    let mut mi: MONITORINFO = std::mem::zeroed();
    mi.cbSize = size_of::<MONITORINFO>() as u32;
    GetMonitorInfoW(MonitorFromPoint(c, MONITOR_DEFAULTTONEAREST), &mut mi);
    let (x, y) = place((c.x, c.y), FULL.get(), mi.rcWork);
    let (w, h) = FULL.get();
    let r = look::shrunk(RECT { left: x, top: y, right: x + w, bottom: y + h }, FADE.get().map_or(1.0, |f| f.size()));
    SetWindowPos(popup, HWND_TOPMOST, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOACTIVATE | SWP_NOCOPYBITS);
}

unsafe fn ask(list: HWND) {
    let row = row_at(list);
    if row < 0 || row == ROW.get() || is_off() || look::open() || GetForegroundWindow() != GetAncestor(list, GA_ROOT) {
        return;
    }
    let path = super::ST.with(|c| c.try_borrow().ok().and_then(|st| st.rows.get(row as usize).filter(|r| !r.hdr && !r.dir).map(|r| crate::exact::row_path(&st.dir, &r.name))));
    hide();
    let Some(path) = path.filter(|p| is_media(p)) else { return };
    ROW.set(row);
    let (asked, to) = (ASKED.get(), list as usize);
    let shared = PREVIEW_SLOT.get_or_init(|| {
        let shared = Arc::new((Mutex::new(None::<PreviewJob>), Condvar::new()));
        let worker = Arc::clone(&shared);
        std::thread::spawn(move || {
            let (lock, cvar) = &*worker;
            loop {
                let job = {
                    let Ok(mut slot) = lock.lock() else { return };
                    while slot.is_none() {
                        slot = match cvar.wait(slot) { Ok(g) => g, Err(_) => return };
                    }
                    slot.take()
                };
                let Some((asked, to, path)) = job else { continue };
                if !should_decode(asked, &LATEST) || !local_file(&path) {
                    continue;
                }
                if let Some(bmp) = look::picture(&path, SIZE, &|| should_decode(asked, &LATEST)).map(|p| p.bitmap() as isize).filter(|&b| b != 0) {
                    if !should_decode(asked, &LATEST) || PostMessageW(to as HWND, WM_IMAGE, asked, bmp) == 0 {
                        DeleteObject(bmp as _);
                    }
                }
            }
        });
        shared
    });
    if let Ok(mut slot) = shared.0.lock() {
        *slot = Some((asked, to, path));
        shared.1.notify_one();
    }
}

unsafe fn show(list: HWND, bmp: isize) {
    let mut bm: BITMAP = std::mem::zeroed();
    GetObjectW(bmp as _, size_of::<BITMAP>() as i32, &mut bm as *mut _ as _);
    let inst = GetModuleHandleW(ptr::null());
    if POPUP.get() == 0 {
        let class = super::w("RxPreview");
        let mut wc: WNDCLASSW = std::mem::zeroed();
        wc.lpfnWndProc = Some(popup_proc);
        wc.hInstance = inst;
        wc.lpszClassName = class.as_ptr();
        RegisterClassW(&wc);
        let p = CreateWindowExW(WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT | WS_EX_LAYERED, class.as_ptr(), ptr::null(), WS_POPUP, 0, 0, 1, 1, GetAncestor(list, GA_ROOT), ptr::null_mut(), inst, ptr::null());
        look::rounded(p, true);
        POPUP.set(p as isize);
    }
    let old = BMP.replace(bmp);
    if old != 0 {
        DeleteObject(old as _);
    }
    let popup = POPUP.get() as HWND;
    FULL.set((bm.bmWidth, bm.bmHeight));
    FADE.set(Some(Fade::new()));
    fade(1.0);
    SetLayeredWindowAttributes(popup, 0, (FADE.get().map_or(1.0, |f| f.at()) * 255.0) as u8, LWA_ALPHA);
    ShowWindow(popup, SW_SHOWNOACTIVATE);
    InvalidateRect(popup, ptr::null(), 0);
    follow();
}

unsafe extern "system" fn popup_proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if m == WM_TIMER && wp == 4 {
        let Some(f) = FADE.get() else { return 0 };
        if f.gone() {
            put_away(h);
            return 0;
        }
        SetLayeredWindowAttributes(h, 0, (f.at() * 255.0) as u8, LWA_ALPHA);
        follow();
        InvalidateRect(h, ptr::null(), 0);
        if !f.done() { winrust_common::frames::next(h, 4); }
        return 0;
    }
    if m != WM_PAINT {
        return DefWindowProcW(h, m, wp, lp);
    }
    let mut ps: PAINTSTRUCT = std::mem::zeroed();
    let dc = BeginPaint(h, &mut ps);
    let mut r: RECT = std::mem::zeroed();
    GetClientRect(h, &mut r);
    super::progress::present_buffered(dc, r.right, r.bottom, |dc| {
        crate::ui::fill(dc, r, crate::ui::pal().bg, 0);
        if BMP.get() != 0 { look::draw(dc, BMP.get() as _, r); }
    });
    EndPaint(h, &ps);
    0
}

unsafe extern "system" fn list_proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM, _id: usize, _data: usize) -> LRESULT {
    match m {
        WM_MOUSEMOVE => {
            if ROW.get() >= 0 && row_at(h) != ROW.get() {
                hide();
            }
            follow();
            let mut t = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_HOVER | TME_LEAVE, hwndTrack: h, dwHoverTime: 400 };
            TrackMouseEvent(&mut t);
        }
        // ours alone (TME_HOVER above): the list view selects the row under the pointer on WM_MOUSEHOVER once it has been
        // clicked, so passing it on made every row the pointer rested on the selection (#230)
        WM_MOUSEHOVER => {
            ask(h);
            return 0;
        }
        WM_IMAGE => {
            if wp == ASKED.get() && ROW.get() >= 0 {
                show(h, lp);
            } else {
                DeleteObject(lp as _);
            }
            return 0;
        }
        // anything that moves or replaces the rows under the pointer
        WM_MOUSELEAVE | WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN | WM_MOUSEWHEEL | WM_KEYDOWN | WM_KILLFOCUS | LVM_SETITEMCOUNT => {
            if m == WM_KILLFOCUS && !look::owns_focus(wp as HWND) { look::release(); look::close(); }
            hide();
        }
        WM_KEYUP if wp == VK_SPACE as usize => look::key_up(),
        _ => {}
    }
    let done = DefSubclassProc(h, m, wp, lp);
    if matches!(m, WM_KEYDOWN | WM_CHAR | WM_LBUTTONUP) { look::follow(); }
    done
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn popup_stays_in_the_work_area() {
        let a = RECT { left: 0, top: 0, right: 1000, bottom: 800 };
        assert_eq!(place((100, 100), (400, 300), a), (120, 120));
        assert_eq!(place((900, 700), (400, 300), a), (480, 380)); // flips to the other side of the pointer
        assert_eq!(place((10, 10), (2000, 2000), a), (0, 0));
    }

    #[test]
    fn it_is_gone_at_once_without_animations() {
        use windows_sys::Win32::System::StationsAndDesktops::{CloseDesktop, CreateDesktopW, SetThreadDesktop};
        std::thread::spawn(|| unsafe {
            let d = CreateDesktopW(crate::w("smooth-test-preview").as_ptr(), ptr::null(), ptr::null(), 0, 0x1000_0000, ptr::null());
            assert!(!d.is_null() && SetThreadDesktop(d) != 0);
            let popup = CreateWindowExW(0, crate::w("STATIC").as_ptr(), ptr::null(), WS_POPUP | WS_VISIBLE, 5, 5, 40, 40, ptr::null_mut(), ptr::null_mut(), ptr::null_mut(), ptr::null());
            POPUP.set(popup as isize);
            ROW.set(3);
            BMP.set(CreateBitmap(4, 4, 1, 32, ptr::null()) as isize);
            // Nothing left to fade, as it always is when Windows shows no animations.
            FADE.set(Some(Fade::new()));
            hide();
            assert!(IsWindowVisible(popup) == 0 && BMP.get() == 0 && ROW.get() == -1);
            // On its way out it does not go after the pointer.
            ShowWindow(popup, SW_SHOWNOACTIVATE);
            FULL.set((40, 40));
            LAST.set((100, 100));
            follow();
            assert_eq!(LAST.get(), (100, 100));
            POPUP.set(0);
            DestroyWindow(popup);
            CloseDesktop(d);
        }).join().unwrap();
    }

    #[test]
    fn pictures_and_videos_only() {
        assert!(is_media(Path::new("a.MP4")) && is_media(Path::new("b.jpg")));
        assert!(!is_media(Path::new("c.txt")) && !is_media(Path::new("mp4")));
    }

    #[test]
    fn stale_preview_requests_are_skipped() {
        let latest = AtomicUsize::new(5);
        assert!(should_decode(5, &latest));
        assert!(!should_decode(4, &latest));
        latest.store(6, Relaxed);
        assert!(!should_decode(5, &latest));
        assert!(should_decode(6, &latest));
    }
}
