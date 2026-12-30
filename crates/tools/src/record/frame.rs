//! The frame around what is recorded, which is not in the picture, and the window that hears when Windows ends.
use super::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;

pub(super) const OVER: u32 = WM_APP + 1; // the file is written
const RED: COLORREF = 0x003B_3BE8;

/// A thin border outside of `r`. There is none around a whole screen: it has no room for it.
pub(super) struct Frame(HWND);

impl Frame {
    pub(super) unsafe fn around(r: Rt) -> Frame {
        let screen = pick::screen_of(r);
        if screen == r {
            return Frame(null_mut());
        }
        let b = 2.max(pick::px(r, 2));
        let (w, h) = (r.2 - r.0 + 2 * b, r.3 - r.1 + 2 * b);
        let ex = WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED | WS_EX_TRANSPARENT;
        let ring = CreateWindowExW(ex, class("SmoothRecordFrame", Some(DefWindowProcW), CreateSolidBrush(RED), null_mut()).as_ptr(), null(), WS_POPUP, r.0 - b, r.1 - b, w, h, null_mut(), null_mut(), GetModuleHandleW(null()), null());
        if !ring.is_null() {
            let (all, hole) = (CreateRectRgn(0, 0, w, h), CreateRectRgn(b, b, w - b, h - b));
            CombineRgn(all, all, hole, RGN_DIFF);
            DeleteObject(hole);
            SetWindowRgn(ring, all, 0); // the window owns the region from here on
            SetLayeredWindowAttributes(ring, 0, 255, LWA_ALPHA);
            SetWindowDisplayAffinity(ring, WDA_EXCLUDEFROMCAPTURE);
            ShowWindow(ring, SW_SHOWNOACTIVATE);
        }
        Frame(ring)
    }
}

impl Drop for Frame {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { DestroyWindow(self.0) };
        }
    }
}

/// Makes a window class and returns its name. Each is asked for once in the life of this process.
pub(super) unsafe fn class(name: &str, answer: WNDPROC, brush: HBRUSH, cursor: HCURSOR) -> Vec<u16> {
    let name = wide(name);
    let mut wc: WNDCLASSW = zeroed();
    wc.hInstance = GetModuleHandleW(null());
    wc.lpfnWndProc = answer;
    wc.hbrBackground = brush;
    wc.hCursor = cursor;
    wc.lpszClassName = name.as_ptr();
    RegisterClassW(&wc);
    name
}

/// Never seen.
pub(super) unsafe fn host() -> HWND {
    let name = class("SmoothRecord", Some(answer), null_mut(), null_mut());
    CreateWindowExW(WS_EX_TOOLWINDOW, name.as_ptr(), null(), WS_POPUP, 0, 0, 0, 0, null_mut(), null_mut(), GetModuleHandleW(null()), null())
}

unsafe extern "system" fn answer(hw: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        OVER => PostQuitMessage(0),
        WM_ENDSESSION if wp != 0 => {
            // signing out: Windows waits only for this answer, so the file has to be written before it
            STOP.store(true, Relaxed);
            let mut m: MSG = zeroed();
            for _ in 0..80 {
                if PeekMessageW(&mut m, hw, OVER, OVER, PM_REMOVE) != 0 {
                    break;
                }
                thread::sleep(Duration::from_millis(50));
            }
        }
        _ => return DefWindowProcW(hw, msg, wp, lp),
    }
    0
}
