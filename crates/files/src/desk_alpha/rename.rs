//! The desktop's inline rename box in live layered mode: SysListView32's EDIT control is a child of the layered
//! desktop list and the compositor draws its text itself. The box follows the desktop label's own wrap width and
//! GDI font (the same `wrap_label` / label mask code), wraps the whole name instead of forcing one line, and is
//! centred on the icon; the native EDIT is kept on the same rect so clicks and arrow keys line up with the text.
#![allow(unsafe_op_in_unsafe_fn)]
use super::*;
use super::font::desktop_logfont;
use crate::w;
use std::{cell::{Cell, RefCell}, ptr};

thread_local! {
    /// The EDIT control's font (same face/size as the drawn desktop labels); replaced on the next rename.
    static EDIT_FONT: Cell<isize> = const { Cell::new(0) };
    /// The drawn/client rect of the rename box: the list view may move its EDIT child while typing, so the
    /// compositor draws the box at this fixed rect and puts the native EDIT back on it.
    static BOX: RefCell<Option<RECT>> = const { RefCell::new(None) };
    /// (icon centre x, label top, label wrap width, desktop width) of the item being renamed.
    static ANCHOR: RefCell<Option<(i32, i32, i32, i32)>> = const { RefCell::new(None) };
    static BLINK_ON: Cell<bool> = const { Cell::new(true) };
    static BLINK_TIMER: Cell<bool> = const { Cell::new(false) };
}

pub(super) const BLINK_TIMER_ID: usize = 0x0D57;
const BLINK_MS: u32 = 530;
const EM_LINESCROLL_: u32 = 0x00B6;
const EM_GETLINECOUNT_: u32 = 0x00BA;
const EM_GETFIRSTVISIBLELINE_: u32 = 0x00CE;

pub(super) fn box_rect() -> Option<RECT> { BOX.with_borrow(|b| *b) }
pub(super) fn blink_on() -> bool { BLINK_ON.get() }
pub(super) fn blink_toggle() { BLINK_ON.set(!BLINK_ON.get()); }
pub(crate) fn reset_blink() { BLINK_ON.set(true); }
pub(super) unsafe fn blink_start(list: HWND) {
    if !BLINK_TIMER.replace(true) {
        BLINK_ON.set(true);
        SetTimer(list, BLINK_TIMER_ID, BLINK_MS, None);
    }
}
pub(super) unsafe fn blink_stop(list: HWND) {
    if BLINK_TIMER.replace(false) { KillTimer(list, BLINK_TIMER_ID); }
    // A render can come between LVN_BEGINLABELEDIT and the edit being shown: the place is still needed then.
    if crate::ui::EDIT_ROW.get() < 0 {
        BOX.with_borrow_mut(|b| *b = None);
        ANCHOR.with_borrow_mut(|a| *a = None);
    }
}

unsafe fn box_for(lines: i32, line_h: i32) -> Option<RECT> {
    let (cx, lbl_top, max_lbl_w, cw) = ANCHOR.with_borrow(|a| *a)?;
    let (pad_x, pad_y) = (crate::ui::sc(8).max(6), crate::ui::sc(4).max(2));
    let box_w = (max_lbl_w + pad_x * 2).max(crate::ui::sc(64));
    let box_h = (line_h * lines.max(1) + pad_y * 2).max(crate::ui::sc(24));
    let left = (cx - box_w / 2).clamp(crate::ui::sc(4), (cw - box_w - crate::ui::sc(4)).max(crate::ui::sc(4)));
    let ch = STATE.with_borrow(|s| s.ch) - crate::places::desk_bottom(); // a long name near the bar goes up
    let top = (lbl_top - pad_y).min(ch - box_h).max(crate::ui::sc(2));
    let r = RECT { left, top, right: left + box_w, bottom: top + box_h };
    BOX.with_borrow_mut(|b| *b = Some(r));
    Some(r)
}

/// Recomputes the box for the current text (it grows by a line when the name wraps further) and returns it. `edit` may wrap in
/// other places than the label does: there is room for its lines too. Null while it does not have the text yet.
pub(super) unsafe fn box_for_text(edit: HWND, text: &str) -> Option<RECT> {
    let (_, _, max_lbl_w, _) = ANCHOR.with_borrow(|a| *a)?;
    let layout = super::edit_box::layout_edit_text(text, max_lbl_w)?;
    let own = if edit.is_null() { 0 } else { SendMessageW(edit, EM_GETLINECOUNT_, 0, 0) as i32 };
    box_for((layout.lines.len() as i32).max(own), layout.line_h)
}

/// The text of the name box changed: its size at once, and its first line in sight. The edit scrolls when a line is added, before
/// there is room for it.
pub(crate) unsafe fn fit(edit: HWND) {
    if IsWindow(edit) == 0 || crate::ui::EDIT_ROW.get() < 0 { return; }
    let mut b = vec![0u16; GetWindowTextLengthW(edit).max(0) as usize + 1];
    let n = GetWindowTextW(edit, b.as_mut_ptr(), b.len() as i32).max(0) as usize;
    let Some(er) = box_for_text(edit, &String::from_utf16_lossy(&b[..n])) else { return };
    let was = crate::ui::EDIT_RECT.replace(er);
    if (was.left, was.top, was.right, was.bottom) != (er.left, er.top, er.right, er.bottom) {
        SetWindowPos(edit, ptr::null_mut(), er.left, er.top, er.right - er.left, er.bottom - er.top, SWP_NOZORDER | SWP_NOACTIVATE);
    }
    let first = SendMessageW(edit, EM_GETFIRSTVISIBLELINE_, 0, 0);
    if first > 0 { SendMessageW(edit, EM_LINESCROLL_, 0, -first); }
}

/// The layout as last drawn has `item` elsewhere than the list, or not at all: it is from before a reload, and the box would
/// open on another icon. Both centre axes count, as rows also shift within a column.
fn anchor_is_stale(items: &[ItemLayout], item: usize, live: Option<(i32, i32)>, icon_px: i32) -> bool {
    let Some(it) = items.iter().find(|it| it.idx == item) else { return true };
    live.is_none_or(|(cx, cy)| (it.cx - cx).abs() > 1 || (it.iy + icon_px / 2 - cy).abs() > 1)
}

/// Places the rename EDIT control over the desktop label: full displayed name, centred on the icon, wrapped to the
/// label's own width (like the label), and remembers its rect so the list view cannot shrink or move it while typing.
pub(crate) unsafe fn begin_rename(list: HWND, edit: HWND, item: usize, is_dir: bool, name: &str) {
    let shown = crate::shown_name(name, true);
    // A new folder opens its box at once, before the render its reload asked for.
    let mut at = RECT { left: LVIR_ICON as i32, ..std::mem::zeroed() };
    let live = (SendMessageW(list, LVM_GETITEMRECT, item, &mut at as *mut _ as isize) != 0 && at.right > at.left)
        .then_some(((at.left + at.right) / 2, (at.top + at.bottom) / 2));
    if STATE.with_borrow(|s| anchor_is_stale(&s.items, item, live, s.icon_px)) { super::render::render_core(list, None, None); }
    let (cw, anchor) = STATE.with_borrow(|s| {
        (s.cw.max(1), s.items.iter().find(|it| it.idx == item && !anchor_is_stale(std::slice::from_ref(it), item, live, s.icon_px)).map(|it| (it.cx, it.lbl_top, it.max_lbl_w)))
    });
    let lf = desktop_logfont();
    let hf = CreateFontIndirectW(&lf);
    if hf.is_null() {
        crate::ui::select_rename_stem(edit, is_dir, name);
        return;
    }
    let old = EDIT_FONT.replace(hf as isize);
    SendMessageW(edit, WM_SETFONT, hf as usize, 1);
    if old != 0 && old != hf as isize { DeleteObject(old as HGDIOBJ); }
    let (cx, lbl_top, max_lbl_w) = match anchor {
        Some((cx, top, w)) => (cx, top, w.max(24)),
        None => {
            let mut r = RECT { left: LVIR_ICON as i32, ..std::mem::zeroed() };
            if SendMessageW(list, LVM_GETITEMRECT, item, &mut r as *mut _ as isize) == 0 {
                (cw / 2, crate::ui::sc(40), crate::ui::sc(160))
            } else {
                ((r.left + r.right) / 2, r.bottom + crate::ui::sc(4), crate::ui::sc(160))
            }
        }
    };
    ANCHOR.with_borrow_mut(|a| *a = Some((cx, lbl_top, max_lbl_w, cw)));
    let Some(er) = box_for_text(ptr::null_mut(), &shown) else { return; };
    reset_blink();
    crate::ui::EDIT_ROW.set(item as isize);
    crate::ui::EDIT_RECT.set(er);
    let style = GetWindowLongPtrW(edit, GWL_STYLE);
    SetWindowLongPtrW(edit, GWL_STYLE, style & !(WS_BORDER as isize));
    // The edit leaves 2 px more free on each side: with less room than the label it would wrap a name that fits.
    let pad_x = crate::ui::sc(8).max(6) - 2;
    SendMessageW(edit, 0x00D3, 0x0003, ((pad_x & 0xFFFF) | ((pad_x & 0xFFFF) << 16)) as isize);
    SetWindowPos(edit, ptr::null_mut(), er.left, er.top, er.right - er.left, er.bottom - er.top,
        SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED);
    // Select only the stem of the *displayed* name, after the list view has filled the box: for `a.b.c.R` that is
    // `a.b.c` (last dot only); a name without an extension (or a folder) is selected whole.
    let stem = crate::ui::stem_utf16_len(&shown, is_dir);
    let _ = crate::wm::LABEL_FULL.post(edit as isize, (w(&shown), stem));
    HideCaret(edit);
    // Only its keys are used. Its picture would be white on white: the list's names are white, for the wallpaper.
    SetWindowRgn(edit, CreateRectRgn(0, 0, 0, 0), 0);
}

/// The edit under `pt` of the list, and that point in it: having no picture it gets no mouse of its own.
pub(super) unsafe fn edit_at(list: HWND, pt: POINT) -> Option<(HWND, LPARAM)> {
    if crate::ui::EDIT_ROW.get() < 0 { return None; }
    let r = box_rect().filter(|r| pt.x >= r.left && pt.x < r.right && pt.y >= r.top && pt.y < r.bottom)?;
    let edit = SendMessageW(list, LVM_GETEDITCONTROL, 0, 0) as HWND;
    if edit.is_null() || IsWindowVisible(edit) == 0 { return None; }
    Some((edit, (((pt.y - r.top) << 16) | ((pt.x - r.left) & 0xFFFF)) as isize))
}
/// One blink of the caret: only the box is painted again.
pub(super) unsafe fn blink_tick(list: HWND) {
    blink_toggle();
    let dirty = box_rect().map(|r| RECT { left: r.left - 2, top: r.top - 2, right: r.right + 2, bottom: r.bottom + 2 });
    super::render::render_core(list, dirty, None);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn drawn(idx: usize, cx: i32, iy: i32) -> ItemLayout {
        ItemLayout { idx, name: "n".into(), sys_idx: 0, link: false, thumb_path: None, cx, iy, lbl_top: iy + 51, max_lbl_w: 68, lines: 2,
            tile: RECT { left: cx - 37, top: iy - 4, right: cx + 37, bottom: iy + 70 }, sel: false, drop_lit: false, clip: 0 }
    }

    #[test]
    fn a_place_from_before_the_reload_is_not_used() {
        let items = [drawn(0, 100, 10), drawn(1, 100, 100)];
        assert!(!anchor_is_stale(&items, 1, Some((101, 124)), 48));
        assert!(anchor_is_stale(&items, 1, Some((400, 124)), 48) && anchor_is_stale(&items, 1, Some((100, 34)), 48));
        assert!(anchor_is_stale(&items, 2, Some((100, 34)), 48) && anchor_is_stale(&items, 1, None, 48));
    }

    /// The box of a real list opens at the item, although the layout is an old one, and shows all of the name.
    #[test]
    fn the_box_opens_at_the_new_folder_with_its_whole_name() {
        for old_layout in [true, false] { check_box(old_layout); }
    }

    fn check_box(old_layout: bool) {
        unsafe {
            let inst = windows_sys::Win32::System::LibraryLoader::GetModuleHandleW(ptr::null());
            let icc = INITCOMMONCONTROLSEX { dwSize: std::mem::size_of::<INITCOMMONCONTROLSEX>() as u32, dwICC: ICC_LISTVIEW_CLASSES };
            InitCommonControlsEx(&icc);
            let host = CreateWindowExW(0, w("STATIC").as_ptr(), ptr::null(), WS_POPUP, 0, 0, 800, 600, ptr::null_mut(), ptr::null_mut(), inst, ptr::null());
            let list = CreateWindowExW(0, w("SysListView32").as_ptr(), ptr::null(), WS_CHILD | WS_VISIBLE | LVS_ICON | LVS_EDITLABELS, 0, 0, 800, 600, host, ptr::null_mut(), inst, ptr::null());
            assert!(!list.is_null());
            let il = ImageList_Create(48, 48, ILC_COLOR32, 1, 1);
            SendMessageW(list, LVM_SETIMAGELIST, LVSIL_NORMAL as usize, il);
            let mut name = w("New folder");
            let mut it: LVITEMW = std::mem::zeroed();
            it.mask = LVIF_TEXT;
            it.pszText = name.as_mut_ptr();
            SendMessageW(list, LVM_INSERTITEMW, 0, &it as *const _ as isize);
            SendMessageW(list, LVM_SETITEMPOSITION, 0, (300 << 16) | 360);
            STATE.with_borrow_mut(|s| { s.icon_px = 48; s.cw = 800; s.ch = 600; s.items = Rc::new(vec![drawn(0, 42, 10)]); });
            if !old_layout {
                // the least width the name fits in
                let room = super::super::edit_box::layout_edit_text("New folder", 500).unwrap().widths[0];
                let mut at = RECT { left: LVIR_ICON as i32, ..std::mem::zeroed() };
                SendMessageW(list, LVM_GETITEMRECT, 0, &mut at as *mut _ as isize);
                let mut it = drawn(0, (at.left + at.right) / 2, (at.top + at.bottom) / 2 - 24);
                it.max_lbl_w = room;
                STATE.with_borrow_mut(|s| s.items = Rc::new(vec![it]));
            }
            SetFocus(list);
            let edit = SendMessageW(list, LVM_EDITLABELW, 0, 0) as HWND;
            assert!(!edit.is_null());
            begin_rename(list, edit, 0, true, "New folder");
            SetWindowTextW(edit, w("New folder").as_ptr());
            SendMessageW(edit, EM_SETSEL, 0, 10);
            let (mut er, mut inner, mut at): (RECT, RECT, RECT) = std::mem::zeroed();
            GetWindowRect(edit, &mut er);
            SendMessageW(edit, 0x00B2, 0, &mut inner as *mut _ as isize);
            at.left = LVIR_ICON as i32;
            SendMessageW(list, LVM_GETITEMRECT, 0, &mut at as *mut _ as isize);
            let (lines, first) = (SendMessageW(edit, 0x00BA, 0, 0), SendMessageW(edit, 0x00CE, 0, 0));
            let show = |r: &RECT| (r.left, r.top, r.right, r.bottom);
            let middle = (er.left + er.right) / 2;
            // a long name, letter by letter, with and without places to wrap
            for long in ["My holiday pictures from the summer of last year, all of them", "averyveryverylongnamewithoutanyspaceinitwhichhastobecutsomewhere"] {
                SetWindowTextW(edit, w("").as_ptr());
                for c in long.encode_utf16() {
                    SendMessageW(edit, WM_CHAR, c as usize, 0);
                    fit(edit);
                    let (mut r, mut inner): (RECT, RECT) = std::mem::zeroed();
                    GetClientRect(edit, &mut r);
                    SendMessageW(edit, 0x00B2, 0, &mut inner as *mut _ as isize);
                    let n = SendMessageW(edit, EM_GETLINECOUNT_, 0, 0) as i32;
                    let mut tm: TEXTMETRICW = std::mem::zeroed();
                    let dc = GetDC(edit);
                    let old = SelectObject(dc, SendMessageW(edit, WM_GETFONT, 0, 0) as HGDIOBJ);
                    GetTextMetricsW(dc, &mut tm);
                    SelectObject(dc, old);
                    ReleaseDC(edit, dc);
                    assert_eq!(SendMessageW(edit, EM_GETFIRSTVISIBLELINE_, 0, 0), 0);
                    assert!(inner.bottom - inner.top >= n * tm.tmHeight, "{n} lines of {} in {:?}, box {:?}", tm.tmHeight, show(&inner), show(&r));
                }
                let mut b = [0u16; 128];
                let n = GetWindowTextW(edit, b.as_mut_ptr(), 128) as usize;
                assert_eq!(String::from_utf16_lossy(&b[..n]), long);
                assert!(SendMessageW(edit, EM_GETLINECOUNT_, 0, 0) >= 3 || old_layout);
            }
            blink_stop(list);
            crate::ui::EDIT_ROW.set(-1);
            STATE.with_borrow_mut(|s| s.items_mut().clear());
            DestroyWindow(host);
            ImageList_Destroy(il);
            assert!((middle - (at.left + at.right) / 2).abs() <= 2 && er.top >= at.bottom - 4, "not at the folder: {:?} {:?}", show(&er), show(&at));
            assert_eq!((lines, first), (1, 0), "{:?} {:?}", show(&er), show(&inner));
        }
    }

    /// A name typed key by key on a list that is handled as the desktop's is, far off the screen. Alone, as it is the desktop
    /// for the whole process: `--ignored typed_on_the_desktop`. SMOOTH_NAME_OUT: a folder for pictures of the steps.
    #[test]
    #[ignore]
    fn a_name_typed_on_the_desktop() {
        unsafe extern "system" fn host(h: HWND, m: u32, wp: WPARAM, lp: LPARAM, _: usize, _: usize) -> LRESULT {
            if m == WM_NOTIFY { return crate::handlers::on_notify(h, lp); }
            DefSubclassProc(h, m, wp, lp)
        }
        unsafe fn pump() {
            let mut m: MSG = std::mem::zeroed();
            for _ in 0..500 {
                if PeekMessageW(&mut m, ptr::null_mut(), 0, 0, PM_REMOVE) == 0 { break; }
                DispatchMessageW(&m);
            }
        }
        unsafe {
            let _ = windows::Win32::System::Ole::OleInitialize(None);
            let (mut tok, mut inp): (usize, GdiplusStartupInput) = (0, std::mem::zeroed());
            inp.GdiplusVersion = 1;
            GdiplusStartup(&mut tok, &inp, ptr::null_mut());
            crate::DESKTOP.store(true, std::sync::atomic::Ordering::Relaxed);
            let inst = windows_sys::Win32::System::LibraryLoader::GetModuleHandleW(ptr::null());
            let icc = INITCOMMONCONTROLSEX { dwSize: std::mem::size_of::<INITCOMMONCONTROLSEX>() as u32, dwICC: ICC_LISTVIEW_CLASSES };
            InitCommonControlsEx(&icc);
            let top = CreateWindowExW(WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, w("STATIC").as_ptr(), ptr::null(), WS_POPUP, -30000, -30000, 500, 500, ptr::null_mut(), ptr::null_mut(), inst, ptr::null());
            SetWindowSubclass(top, Some(host), 9, 0);
            let list = CreateWindowExW(0, w("SysListView32").as_ptr(), ptr::null(), WS_CHILD | WS_VISIBLE | crate::desk::LIST_VIEW | LVS_EDITLABELS, 0, 0, 500, 500, top, ptr::null_mut(), inst, ptr::null());
            let il = ImageList_Create(48, 48, ILC_COLOR32, 1, 1);
            SendMessageW(list, LVM_SETIMAGELIST, LVSIL_NORMAL as usize, il);
            SendMessageW(list, LVM_SETICONSPACING, 0, (84 << 16) | 84);
            for msg in [LVM_SETBKCOLOR, LVM_SETTEXTBKCOLOR] { SendMessageW(list, msg, 0, crate::CLR_NONE); }
            SendMessageW(list, LVM_SETTEXTCOLOR, 0, 0x00FF_FFFF);
            let names = ["New folder", "fewagwerafaejiofawoijfefijowa"];
            crate::ST.with_borrow_mut(|st| {
                st.list = list;
                st.dir = r"C:\smooth-nowhere".into();
                st.rows = names.iter().map(|n| crate::Row { display_date: None, name: n.to_string(), dir: true, size: 0, time: 0, icon: 3, thumb: -2, hdr: false, grp: 0 }).collect();
            });
            for (i, n) in names.iter().enumerate() {
                let mut t = w(n);
                let mut it: LVITEMW = std::mem::zeroed();
                it.mask = LVIF_TEXT;
                it.iItem = i as i32;
                it.pszText = t.as_mut_ptr();
                SendMessageW(list, LVM_INSERTITEMW, 0, &it as *const _ as isize);
                SendMessageW(list, LVM_SETITEMPOSITION, i, (40 << 16) | (60 + 200 * i as isize));
            }
            super::super::attach(list);
            ShowWindow(top, SW_SHOWNOACTIVATE);
            pump();
            let shot = |name: &str| {
                pump();
                if let Some(dir) = std::env::var("SMOOTH_NAME_OUT").ok() {
                    let bytes: Vec<u8> = SURFACE.with_borrow(|s| std::slice::from_raw_parts(s.bits, (s.w * s.h) as usize).iter().flat_map(|p| p.to_le_bytes()).collect());
                    std::fs::write(std::path::Path::new(&dir).join(format!("{name}.raw")), bytes).unwrap();
                }
            };
            let select = |i: usize| {
                for (at, on) in [(usize::MAX, 0), (i, LVIS_SELECTED | LVIS_FOCUSED)] {
                    let mut it: LVITEMW = std::mem::zeroed();
                    it.stateMask = LVIS_SELECTED | LVIS_FOCUSED;
                    it.state = on;
                    SendMessageW(list, LVM_SETITEMSTATE, at, &it as *const _ as isize);
                }
                pump();
            };
            let height = || box_rect().map_or(0, |r| r.bottom - r.top);
            // letters of the surface inside the box, in its text colour
            let letters = || SURFACE.with_borrow(|s| {
                let r = box_rect().unwrap();
                let c = crate::ui::pal().text;
                let want = 0xFF00_0000 | (c & 0xFF) << 16 | (c & 0xFF00) | (c >> 16 & 0xFF);
                (r.top..r.bottom).flat_map(|y| (r.left..r.right).map(move |x| (x, y))).filter(|&(x, y)| *s.bits.add((y * s.w + x) as usize) == want).count()
            });
            super::super::request_render(list);
            shot("0-short");
            select(1);
            shot("1-selected");
            let whole = STATE.with_borrow(|s| s.items[1].tile.bottom - s.items[1].tile.top);
            select(0);
            let cut = STATE.with_borrow(|s| s.items[1].tile.bottom - s.items[1].tile.top);
            assert!(whole > cut, "the whole name: {whole}, cut {cut}");

            SetFocus(list);
            let edit = SendMessageW(list, LVM_EDITLABELW, 0, 0) as HWND;
            assert!(!edit.is_null());
            shot("2-renaming");
            let one_line = height();
            for c in "fewagwerafaejiofawoijfefijowa".encode_utf16() { PostMessageW(edit, WM_CHAR, c as usize, 0); pump(); }
            shot("3-typed");
            let (tall, seen) = (height(), letters());
            assert!(tall >= one_line * 2, "grew from {one_line} to {tall}");
            assert!(seen > 60, "letters seen: {seen}");
            for _ in 0..24 { PostMessageW(edit, WM_CHAR, 8, 0); pump(); }
            shot("4-deleted");
            assert_eq!(height(), one_line, "small again");
            assert!(letters() > 10);
            // a click before the first letter
            let r = box_rect().unwrap();
            SendMessageW(list, WM_LBUTTONDOWN, 1, (((r.top + r.bottom) / 2) << 16 | (r.left + 6)) as isize);
            assert_eq!(GetCapture(), edit);
            SendMessageW(edit, WM_LBUTTONUP, 0, 0);
            pump();
            let (mut a, mut b) = (9u32, 9u32);
            SendMessageW(edit, EM_GETSEL, &mut a as *mut u32 as usize, &mut b as *mut u32 as isize);
            assert_eq!((a, b), (0, 0));
            SendMessageW(list, LVM_CANCELEDITLABEL, 0, 0);
            shot("5-cancelled");
            assert!(box_rect().is_none());
            // the long name, all of it deleted: nothing of its highlight is left under the box
            select(1);
            let edit = SendMessageW(list, LVM_EDITLABELW, 1, 0) as HWND;
            shot("6-long");
            PostMessageW(edit, WM_CHAR, 8, 0);
            shot("7-empty");
            let (r, tile) = (box_rect().unwrap(), STATE.with_borrow(|s| s.items[1].tile));
            assert!(tile.bottom > r.bottom + 10);
            let (under, ground) = SURFACE.with_borrow(|s| {
                let at = |x: i32, y: i32| *s.bits.add((y * s.w + x) as usize);
                (at((r.left + r.right) / 2, r.bottom + 6), at(2, 2))
            });
            assert_eq!(under, ground);
            SendMessageW(list, LVM_CANCELEDITLABEL, 0, 0);
            DestroyWindow(top);
        }
    }
}
