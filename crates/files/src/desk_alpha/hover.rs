//! The whole name of an icon whose name is cut, once the mouse has rested on it for a moment. The box that a list of Windows
//! has for it is always light, with thin grey text.
#![allow(unsafe_op_in_unsafe_fn)]
use super::*;
use super::font::{desktop_logfont, wrap_label};
use crate::ui;

pub(super) const TIMER: usize = 0x0D58;
const REST_MS: u32 = 400;

/// The mouse came to another icon, or (`icon` false) to none.
pub(super) unsafe fn begin(list: HWND, icon: bool) {
    over(list);
    if icon { SetTimer(list, TIMER, REST_MS, None); }
}

/// No name is to be seen now, nor to come: the mouse left, or something else is being done.
pub(super) unsafe fn over(list: HWND) {
    KillTimer(list, TIMER);
    ui::hide_name();
}

/// Whether the desktop shows less of `name` than all of it.
unsafe fn is_cut(name: &str, max_w: i32, lines: u8) -> bool {
    let dc = CreateCompatibleDC(ptr::null_mut());
    let font = CreateFontIndirectW(&desktop_logfont());
    let old = SelectObject(dc, font as HGDIOBJ);
    let measure = |s: &str| {
        let u: Vec<u16> = s.encode_utf16().collect();
        let mut size: SIZE = std::mem::zeroed();
        GetTextExtentPoint32W(dc, u.as_ptr(), u.len() as i32, &mut size);
        size.cx
    };
    let cut = wrap_label(name, max_w.max(24), usize::MAX, &measure).len() > lines as usize;
    SelectObject(dc, old);
    DeleteObject(font as HGDIOBJ);
    DeleteDC(dc);
    cut
}

pub(super) unsafe fn show(list: HWND) {
    KillTimer(list, TIMER);
    if ui::EDIT_ROW.get() >= 0 || !GetCapture().is_null() { return; } // a name is being written, or icons are on their way
    let Some(it) = STATE.with_borrow(|s| if s.marquee.is_some() || s.drag_ghost.is_some() { None } else { s.items.iter().find(|it| it.idx as isize == s.hot).cloned() }) else { return };
    if !is_cut(&it.name, it.max_lbl_w, it.lines) { return; }
    let mut at = POINT { x: it.cx - it.max_lbl_w / 2, y: it.lbl_top - ui::sc(5) }; // its first line stands on that of the cut name
    ClientToScreen(list, &mut at);
    ui::show_name(list, RECT { left: at.x, top: at.y, right: at.x + it.max_lbl_w, bottom: at.y + ui::sc(40) }, it.name);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Hands out messages for at most `ms`. Not the pictures: painting takes the icons from the rows of the desktop, and there are
    /// none here.
    unsafe fn pump(list: HWND, ms: u128, until: impl Fn() -> bool) -> bool {
        let began = std::time::Instant::now();
        while began.elapsed().as_millis() < ms {
            let mut m: MSG = std::mem::zeroed();
            ValidateRect(list, ptr::null());
            if PeekMessageW(&mut m, ptr::null_mut(), 0, 0, PM_REMOVE) == 0 { std::thread::sleep(std::time::Duration::from_millis(5)); }
            // Windows knows of no mouse here, and says at once that it left
            else if m.hwnd != list || !matches!(m.message, WM_MOUSELEAVE | WM_PAINT) { DispatchMessageW(&m); }
            if until() { return true; }
        }
        false
    }

    /// The list of the desktop itself, from the mouse that comes to an icon to the name that is seen.
    #[test]
    fn a_cut_name_on_the_desktop_is_shown_whole() {
        ui::on_hidden_desktop(|| unsafe {
            ui::set_dpi(96);
            let host = CreateWindowExW(0, w("Static").as_ptr(), ptr::null(), WS_POPUP | WS_VISIBLE, 0, 0, 600, 400, ptr::null_mut(), ptr::null_mut(), ptr::null_mut(), ptr::null());
            let list = CreateWindowExW(0, w("SysListView32").as_ptr(), ptr::null(), WS_CHILD | WS_VISIBLE | crate::desk::LIST_VIEW, 0, 0, 600, 400, host, ptr::null_mut(), ptr::null_mut(), ptr::null());
            let _quiet = SuppressPostGuard::new();
            attach(list);
            assert_eq!(SendMessageW(list, LVM_GETTOOLTIPS, 0, 0), 0, "the box of Windows is gone");
            let item = |idx: usize, name: &str, lines: u8| {
                let (cx, iy) = (100 + idx as i32 * 120, 50);
                ItemLayout { idx, name: name.into(), sys_idx: -1, link: false, thumb_path: None, cx, iy, lbl_top: iy + 53, max_lbl_w: 66, lines,
                    tile: RECT { left: cx - 37, top: iy - 6, right: cx + 37, bottom: iy + 90 }, sel: false, drop_lit: false, clip: 0 }
            };
            let long = "Host profile . Airbnb.html";
            let set = || STATE.with_borrow_mut(|s| { s.icon_px = 48; s.items = Rc::new(vec![item(0, long, 2), item(1, "App", 2), item(2, long, u8::MAX)]); });
            let name = || { let t = ui::TIPWND.get() as HWND; (!t.is_null() && IsWindowVisible(t) != 0).then(|| ui::TIPTEXT.with_borrow(|t| t.clone())) };
            let to = |x: i32| { set(); SendMessageW(list, WM_MOUSEMOVE, 0, (70 << 16 | x) as isize); set(); };
            let shows = |ms| pump(list, ms, || name().is_some());

            to(100);
            assert!(name().is_none(), "not before the mouse rests");
            assert!(shows(2000) && name().as_deref() == Some(long));
            let mut r: RECT = std::mem::zeroed();
            GetWindowRect(ui::TIPWND.get() as HWND, &mut r);
            assert!(r.left < 100 && r.right > 100 && (r.top - (103 - ui::sc(5))).abs() <= 1, "over the name: {},{} to {},{}", r.left, r.top, r.right, r.bottom);

            to(220);
            assert!(name().is_none(), "it goes with the mouse");
            assert!(!shows(700), "a name that fits is not repeated");
            to(340);
            assert!(!shows(700), "nor one that is shown whole already");

            // (not with the right button: the list waits for it to come up again)
            for (m, wp) in [(WM_MOUSELEAVE, 0), (WM_KILLFOCUS, 0), (WM_MOUSEWHEEL, 0), (WM_MBUTTONDOWN, 0)] {
                to(10);
                to(100);
                assert!(shows(2000));
                SendMessageW(list, m, wp, 0);
                assert!(name().is_none(), "gone after {m:#x}");
            }
            DestroyWindow(host);
        });
    }
}
