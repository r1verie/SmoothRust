#![allow(unsafe_op_in_unsafe_fn)]
use super::*;
use super::WM_MOUSELEAVE;
use windows_sys::Win32::{UI::Input::KeyboardAndMouse::{TRACKMOUSEEVENT, TME_LEAVE, TrackMouseEvent}};

/// The list row under the pointer (-1: none), kept by the list's subclass.
pub fn row_hot() -> isize { ROWHOT.get() }

/// Paints the column headers right away, all of them: the arrow leaves one and comes to another in the same moment.
pub(crate) fn header_now(list: HWND) {
    unsafe {
        let hdr = SendMessageW(list, LVM_GETHEADER, 0, 0) as HWND;
        if !hdr.is_null() { RedrawWindow(hdr, ptr::null(), ptr::null_mut(), RDW_INVALIDATE | RDW_UPDATENOW); }
    }
}

/// Repaints one row (hover moved on or off it).
pub(crate) unsafe fn redraw_row(list: HWND, i: isize) {
    if i < 0 { return; }
    let mut r = RECT { left: LVIR_BOUNDS as i32, ..std::mem::zeroed() };
    if SendMessageW(list, LVM_GETITEMRECT, i as usize, &mut r as *mut _ as isize) != 0 {
        let mut cr: RECT = std::mem::zeroed();
        GetClientRect(list, &mut cr);
        InvalidateRect(list, &rc(0, r.top, cr.right, r.bottom), 0);
    }
}

/// The wheel during a margin drag: the box stays anchored to the row it started at and takes the rows scrolled past.
unsafe fn wheel_in_drag(h: HWND, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let first = || {
        let mut r = RECT { left: LVIR_BOUNDS as i32, ..std::mem::zeroed() };
        (SendMessageW(h, LVM_GETITEMRECT, 0, &mut r as *mut _ as isize) != 0).then_some(r.top)
    };
    let before = first();
    let result = DefSubclassProc(h, WM_MOUSEWHEEL, wp, lp);
    if let (Some(from), Some(to)) = (before, first()) {
        let cur = MARQUEE.with_borrow_mut(|m| m.as_mut().map(|m| { m.start.y += to - from; m.cur }));
        if let Some(pt) = cur { move_margin_drag(h, pt); }
        InvalidateRect(h, ptr::null(), 0); // the scroll moved the box's old picture along
    }
    result
}

/// Column header, drawn by hand: bar colour, white / dim title, a sort arrow on the sorted column. The header reports its
/// custom draw to its parent, the list, so the hook sits on the list.
pub(crate) unsafe extern "system" fn list_sub(h: HWND, m: u32, wp: WPARAM, lp: LPARAM, _id: usize, _data: usize) -> LRESULT {
    if m == WM_PAINT && viewmode::compact_icon() { crate::listing::small_columns(h); } // a new size reset them some messages ago
    if matches!(m, LVM_SETITEMCOUNT | WM_NCHITTEST) && ST.with(|c| c.try_borrow().is_ok_and(|s| s.main_list == h || s.glist == h)) {
        if m == LVM_SETITEMCOUNT {
            smooth_scroll::cancel(h);
            reset_empty_click();
            if marquee_active(h) { finish_margin_drag(h, true, None); }
        }
        let result = DefSubclassProc(h, m, wp, lp);
        if m == LVM_SETITEMCOUNT {
            crate::listing::small_columns(h); // a new row count resets them
            if SendMessageW(h, LVM_GETVIEW, 0, 0) == LV_VIEW_DETAILS as isize { fit_browser_columns(h); } // the new row count may have added or removed the scrollbar
        } else if result == HTCLIENT as isize {
            // Margins do not belong to a row: they pass through to the window, which starts the margin drag or opens
            // the folder menu. The grouped icon view keeps the right margin only.
            let mut pt = POINT { x: lp as i16 as i32, y: ((lp >> 16) & 0xFFFF) as i16 as i32 };
            ScreenToClient(h, &mut pt);
            let mut cr: RECT = std::mem::zeroed();
            GetClientRect(h, &mut cr);
            if custom_rows(h) {
                if !point_on_row(h, cr, pt) { return HTTRANSPARENT as isize; }
            } else if grid_view(h) {
                if !point_on_grid(h, cr, pt) { return HTTRANSPARENT as isize; }
            } else if pt.x >= grid_right(cr.right) { return HTTRANSPARENT as isize; }
        }
        return result;
    }
    if m == WM_PAINT && list_draw::coming(h) { InvalidateRect(h, ptr::null(), 0); }
    if m == WM_PAINT && (slide::paint(h) || list_draw::fade_paint(h)) { return 0; }
    if m == WM_TIMER && wp == slide::TIMER { slide::tick(h); return 0; }
    if m == WM_SIZE { slide::cancel(h); }
    if m == WM_DESTROY { list_draw::fade_over(); }
    // The list paints the row under the pointer by itself, where that row will be. What is under it is asked at the end.
    if matches!(m, WM_MOUSEMOVE | WM_MOUSEHOVER) && slide::moving(h) && !marquee_active(h) { return 0; }
    if m == WM_TIMER && wp == smooth_scroll::SMOOTH_TIMER { smooth_scroll::on_timer(h); return 0; }
    // keys that only go to another row: arrows, pages, both ends, and the first letters of a name
    if m == WM_CHAR && wp > 32 && wp != 127 && !desk() && !searching() && GetFocus() == h && crate::finding::typing_filters()
        && !crate::this_pc(&crate::cur_dir()) && !crate::in_zip()
        && windows_sys::Win32::UI::Input::KeyboardAndMouse::GetKeyState(17) >= 0 {
        crate::search_focus();
        let edit = ST.with_borrow(|st| st.edit);
        if GetFocus() == edit {
            crate::finding::begin_filter();
            SendMessageW(edit, m, wp, lp);
            return 0;
        }
    }
    let goes = m == WM_CHAR && wp > 32 || m == WM_KEYDOWN && (0x21..=0x28).contains(&wp);
    if matches!(m, WM_DESTROY | WM_VSCROLL | WM_LBUTTONDOWN) || m == WM_KEYDOWN && (0x08..=0x7B).contains(&wp) && !(0x10..=0x12).contains(&wp) && !(0x30..=0x5A).contains(&wp) && !goes { smooth_scroll::cancel(h); }
    if m == WM_MOUSEWHEEL && marquee_active(h) { smooth_scroll::cancel(h); return wheel_in_drag(h, wp, lp); }
    if m == WM_MOUSEWHEEL && smooth_scroll::on_wheel(h, wp) { return 0; }
    if (m == WM_MOUSEMOVE || m == WM_LBUTTONUP || m == WM_CAPTURECHANGED) && marquee_active(h) {
        let pt = POINT { x: lp as i16 as i32, y: ((lp >> 16) & 0xFFFF) as i16 as i32 };
        match m {
            WM_MOUSEMOVE => { move_margin_drag(h, pt); }
            WM_LBUTTONUP => { empty_click(h, pt); finish_margin_drag(h, true, Some(pt)); }
            _ => { finish_margin_drag(h, false, None); }
        }
        return 0;
    }
    if m == WM_ERASEBKGND && NAV_DRAG.get().is_some() {
        return 1; // LVS_EX_DOUBLEBUFFER paints the full background; skipping erase eliminates resize flicker
    }
    if m == WM_STYLECHANGING && wp == GWL_STYLE as usize && NAV_DRAG.get().is_some() {
        (*(lp as *mut STYLESTRUCT)).styleNew &= !WS_HSCROLL;
    }
    if m == WM_CTLCOLOREDIT {
        let dc = wp as HDC;
        SetTextColor(dc, pal().text);
        SetBkColor(dc, pill());
        if BRUSH.get() == 0 { BRUSH.set(CreateSolidBrush(pill()) as isize); }
        return BRUSH.get();
    }
    if matches!(m, WM_LBUTTONDOWN | WM_LBUTTONDBLCLK) && checks::press(h, POINT { x: lp as i16 as i32, y: ((lp >> 16) & 0xFFFF) as i16 as i32 }) { return 0; }
    if m == WM_LBUTTONDOWN || m == WM_LBUTTONDBLCLK || m == WM_LBUTTONUP {
        // grouped icon view: a date heading (chevron, name or the rest of its band) folds its group on one click
        let (x, y) = ((lp & 0xFFFF) as i16 as i32, ((lp >> 16) & 0xFFFF) as i16 as i32);
        if ST.with(|c| c.try_borrow().is_ok_and(|st| st.grouped_icons && st.glist == h)) {
            if let Some(b) = heading_at(h, x, y) {
                if m == WM_LBUTTONDOWN { SetFocus(h); toggle_icon_group(h, b); }
                return 0; // the second press of a double click must not fold it back
            }
        }
        // touch double-taps in margins/gaps can still reach SysListView32; ignore if outside every card (#1292)
        if m == WM_LBUTTONDBLCLK {
            let mut cr: RECT = std::mem::zeroed();
            GetClientRect(h, &mut cr);
            let pt = POINT { x, y };
            let grouped = ST.with(|c| c.try_borrow().is_ok_and(|st| st.grouped_icons && st.glist == h));
            let miss = if custom_rows(h) {
                !point_on_row(h, cr, pt)
            } else if grid_view(h) {
                !point_on_grid(h, cr, pt)
            } else if grouped {
                let mut ht: LVHITTESTINFO = std::mem::zeroed();
                ht.pt = pt;
                SendMessageW(h, LVM_HITTEST, 0, &mut ht as *mut _ as isize) < 0
            } else {
                false
            };
            if miss {
                if grouped && should_empty_dblclick_go_up(desk(), is_touch(), crate::actions::single_click(), false, false) {
                    PostMessageW(GetParent(h), WM_NAV, 4, 0);
                }
                return 0;
            }
            // A second click on an already selected label can arm inline rename
            // instead of sending LVN_ITEMACTIVATE. Consume only plain folder opens.
            use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VK_CONTROL, VK_SHIFT, VK_MENU};
            if !desk() && !crate::actions::single_click()
                && [VK_CONTROL, VK_SHIFT, VK_MENU].iter().all(|&k| GetKeyState(k as i32) >= 0)
            {
                let mut hit: LVHITTESTINFO = std::mem::zeroed();
                hit.pt = pt;
                let row = SendMessageW(h, LVM_HITTEST, 0, &mut hit as *mut _ as isize);
                if row >= 0 && SendMessageW(h, LVM_GETITEMSTATE, row as usize, LVIS_SELECTED as isize) != 0
                    && ST.with(|c| c.try_borrow().is_ok_and(|st| st.rows.get(row as usize).is_some_and(|r| r.dir && !r.hdr)))
                {
                    SendMessageW(h, LVM_CANCELEDITLABEL, 0, 0);
                    crate::actions::open_row(GetParent(h), row as i32, 0);
                    return 0;
                }
            }
        }
    }
    if m == WM_TIMER && wp == list_draw::ROW_TIMER {
        list_draw::row_tick(h);
        return 0;
    }
    if m == WM_MOUSEMOVE {
        // hover row for list_draw
        let mut ht: LVHITTESTINFO = std::mem::zeroed();
        let (mx, my) = ((lp & 0xFFFF) as i16 as i32, ((lp >> 16) & 0xFFFF) as i16 as i32);
        let pt = POINT { x: mx, y: my };
        ht.pt = pt;
        let mut i = SendMessageW(h, LVM_HITTEST, 0, &mut ht as *mut _ as isize);
        if custom_rows(h) {
            let mut cr: RECT = std::mem::zeroed();
            GetClientRect(h, &mut cr);
            if !point_on_row(h, cr, pt) { i = -1; } // the space around the cards is margin, not a row
        }
        let old = ROWHOT.replace(i);
        let mut moved = old != i;
        if moved {
            redraw_row(h, old);
            redraw_row(h, i);
        }
        // date heading under the pointer in the grouped icon view (same soft highlight as the details headings)
        let hb = if ST.with(|c| c.try_borrow().is_ok_and(|st| st.grouped_icons && st.glist == h)) { heading_at(h, mx, my).map_or(-1, |b| b as isize) } else { -1 };
        if HDRHOT.replace(hb) != hb {
            moved = true;
            InvalidateRect(h, ptr::null(), 0);
        }
        if moved {
            let mut tme = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: h, dwHoverTime: 0 };
            TrackMouseEvent(&mut tme);
        }
    } else if m == WM_MOUSELEAVE {
        redraw_row(h, ROWHOT.replace(-1));
        if HDRHOT.replace(-1) != -1 { InvalidateRect(h, ptr::null(), 0); }
    } else if m == WM_SETFOCUS || m == WM_KILLFOCUS {
        InvalidateRect(h, ptr::null(), 0); // the selection is accent-coloured only while the list has the focus
    }
    if m == WM_NOTIFY {
        let nm = &*(lp as *const NMCUSTOMDRAW);
        if matches!(nm.hdr.code, TTN_SHOW | TTN_POP) { return name_notice(h, wp, lp); }
        let hdr = SendMessageW(h, LVM_GETHEADER, 0, 0) as HWND;
        if nm.hdr.hwndFrom == hdr && nm.hdr.code == NM_CUSTOMDRAW {
            return match nm.dwDrawStage {
                CDDS_PREPAINT => {
                    fill_rect_solid(nm.hdc, &nm.rc, pal().bg); // the bar behind the columns too
                    (CDRF_NOTIFYITEMDRAW | CDRF_NOTIFYPOSTPAINT) as isize
                }
                CDDS_POSTPAINT => { // the theme has painted its own colour right of the last column
                    let mut r: RECT = std::mem::zeroed();
                    GetClientRect(hdr, &mut r);
                    r.left = widths_now(h).iter().sum();
                    fill_rect_solid(nm.hdc, &r, pal().bg);
                    // and the strip above the first row
                    let whole = RECT { left: 0, top: r.bottom - under_header(), ..r };
                    fill_rect_solid(nm.hdc, &whole, SendMessageW(h, LVM_GETBKCOLOR, 0, 0) as u32);
                    CDRF_DODEFAULT as isize
                }
                CDDS_ITEMPREPAINT => {
                    let (dc, mut r, i) = (nm.hdc, nm.rc, nm.dwItemSpec);
                    fill_rect_solid(dc, &r, pal().bg);
                    r.bottom -= under_header();
                    let mut client = RECT::default();
                    GetClientRect(h, &mut client);
                    if r.right < client.right && r.right > r.left {
                        fill(dc, rc(r.right - 1, r.top, r.right, r.bottom), pal().line, 0);
                    }
                    let mut buf = [0u16; 128];
                    let mut it: HDITEMW = std::mem::zeroed();
                    it.mask = HDI_TEXT;
                    it.pszText = buf.as_mut_ptr();
                    it.cchTextMax = 128;
                    SendMessageW(hdr, HDM_GETITEMW, i, &mut it as *mut _ as isize);
                    let drives = ST.with(|s| s.try_borrow().is_ok_and(|s| this_pc(&s.dir))) && !searching();
                    let sorted = !drives && SORT_COL.load(Relaxed) == i;
                    let f = kept_font(12, 400, ui_face()) as HFONT;
                    let of = SelectObject(dc, f);
                    SetBkMode(dc, TRANSPARENT as i32);
                    if sorted {
                        // as in Explorer: a small chevron at the top, in the middle of the column
                        SelectObject(dc, kept_font(10, 400, winrust_common::style::icon_face()) as HFONT);
                        text(dc, if SORT_ASC.load(Relaxed) { "\u{E70E}" } else { "\u{E70D}" }, rc(r.left, r.top, r.right, r.top + sc(9)), mix(pal().dim, pal().text, 0.5), DT_CENTER);
                        SelectObject(dc, f);
                    }
                    let all = if i == 0 { checks::all_box(r) } else { None };
                    if let Some(b) = all { checks::draw(dc, b, checks::all_marked(h)); }
                    let left = all.map_or(r.left + if i == 0 { icon_x() } else { sc(CELL_LEFT) }, |b| b.right + sc(8));
                    text(dc, &wstr(buf.as_ptr()), rc(left, r.top + sc(4), r.right - if i == 3 { size_inset() } else { sc(HEADER_RIGHT) }, r.bottom), if sorted { pal().text } else { pal().dim }, DT_LEFT);
                    SelectObject(dc, of);
                    CDRF_SKIPDEFAULT as isize
                }
                _ => 0,
            };
        }
    }
    if m == WM_LBUTTONDOWN {
        if let Some(res) = range_sel::on_lbutton_down(h, wp, lp) { return res; }
    }
    // Windows slides the columns of the "List" view by itself, and for 200 ms with every turn of the wheel nothing else in
    // the window gets its turn. A list that cannot be seen is moved at once.
    if (goes || matches!(m, WM_MOUSEWHEEL | WM_MOUSEHWHEEL | WM_HSCROLL | LVM_SCROLL | LVM_ENSUREVISIBLE)) && EDIT_ROW.get() < 0 && !desk()
        && IsWindowVisible(h) != 0 && SendMessageW(h, LVM_GETVIEW, 0, 0) == LV_VIEW_LIST as isize
    {
        DefWindowProcW(h, WM_SETREDRAW, 0, 0);
        let taken = if m == WM_KEYDOWN { range_sel::on_key_down(h, wp, lp) } else { None };
        let result = taken.unwrap_or_else(|| DefSubclassProc(h, m, wp, lp));
        DefWindowProcW(h, WM_SETREDRAW, 1, 0);
        RedrawWindow(h, ptr::null(), ptr::null_mut(), RDW_INVALIDATE | RDW_FRAME | RDW_NOERASE);
        return result;
    }
    if goes && EDIT_ROW.get() < 0 {
        if let (row_h, Some(_)) = smooth_scroll::scroll_metrics(h) {
            return slide::around(h, row_h, || {
                let taken = if m == WM_KEYDOWN { range_sel::on_key_down(h, wp, lp) } else { None };
                taken.unwrap_or_else(|| DefSubclassProc(h, m, wp, lp))
            });
        }
    }
    if m == WM_KEYDOWN {
        if let Some(res) = range_sel::on_key_down(h, wp, lp) { return res; }
    }
    DefSubclassProc(h, m, wp, lp)
}
