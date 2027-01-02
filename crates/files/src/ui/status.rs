#![allow(unsafe_op_in_unsafe_fn)]
use super::*;
use winrust_common::{tf};

/// Repaints the strip left of the list. The main window draws it, with a piece of the header when the list shows details,
/// so a list that changes its view leaves the old piece there.
pub(crate) unsafe fn margin_dirty(list: HWND) {
    let parent = GetParent(list);
    let mut r: RECT = std::mem::zeroed();
    if parent.is_null() || GetClientRect(list, &mut r) == 0 { return; }
    MapWindowPoints(list, parent, &mut r as *mut RECT as *mut POINT, 2);
    InvalidateRect(parent, &rc(r.left - sc(LIST_MARGIN), r.top, r.left, r.bottom), 0);
}

/// Item and selection counts, along the bottom edge.
pub unsafe fn paint_status(h: HWND) {
    let mut ps: PAINTSTRUCT = std::mem::zeroed();
    let dc = BeginPaint(h, &mut ps);
    let cr = crate::split::client(h);
    if let Some(g) = crate::split::gap() {
        fill(dc, g, pal().bg, 0);
        let mid = (g.left + g.right) / 2;
        fill(dc, rc(mid, g.top, mid + 1, g.bottom), pal().line, 0);
    }
    // The window paints the left margin. The list and its header paint the right one, before the scrollbar.
    let (top, bottom) = (bar_height(h) + chrome_height(cr.right), cr.bottom - sc(STATUS_H));
    let nav = NAVWND.get() as HWND;
    let mut nw = if cr.right > sc(760) { sc(clamp_nav_w(nav_w_vis().round() as i32, cr.right, SCALE.get())) } else { 0 };
    if !nav.is_null() {
        let mut nr: RECT = std::mem::zeroed();
        if GetWindowRect(nav, &mut nr) != 0 {
            let mut p = POINT { x: nr.right, y: 0 };
            ScreenToClient(h, &mut p);
            nw = p.x.max(0);
        }
    }
    if bottom > top {
        let right = nw + sc(LIST_MARGIN);
        fill(dc, rc(nw, top, right, bottom), listbg(), 0);
        let list = ST.with(|c| c.try_borrow().ok().map_or(ptr::null_mut(), |s| s.list));
        let hdr: HWND = if list.is_null() { ptr::null_mut() } else { SendMessageW(list, LVM_GETHEADER, 0, 0) as HWND };
        let mut hr: RECT = std::mem::zeroed();
        if !hdr.is_null() && IsWindowVisible(hdr) != 0 && GetClientRect(hdr, &mut hr) != 0 && hr.bottom > 0 {
            let hg = rc(nw, top, right, (top + hr.bottom).min(bottom));
            fill(dc, hg, pal().bg, 0);
            winrust_common::style::backdrop(dc, hg, sc(100) as f32 / 100.0);
        }
        // the drag box of a margin drag also covers the margin strip between the pane and the list
        if let Some(mr) = marquee_rect_for(list) {
            let mut m = mr;
            MapWindowPoints(list, h, &mut m as *mut RECT as *mut POINT, 2);
            draw_marquee(dc, rc(nw, top, right, bottom), m);
        }
    }

    let strip = rc(0, cr.bottom - sc(STATUS_H), cr.right, cr.bottom);
    let bg = CreateSolidBrush(pal().bg);
    FillRect(dc, &strip, bg);
    DeleteObject(bg);
    winrust_common::style::backdrop(dc, strip, sc(100) as f32 / 100.0);
    fill(dc, rc(0, strip.top, cr.right, strip.top + 1), pal().line, 0); // hairline above the status line
    let snap = ST.with(|c| {
        c.try_borrow().ok().map(|s| {
            // selected count and the total size of the selected files
            let (mut n, mut bytes) = (0usize, 0u64);
            for i in crate::listing::picked_rows(s.list) {
                let Some(r) = s.rows.get(i) else { break };
                if r.hdr { continue; }
                n += 1;
                if r.size != SIZE_UNKNOWN { bytes += r.size; } // folders count once their size is known
            }
            let total = s.rows.iter().filter(|r| !r.hdr).count() + s.hidden.iter().map(Vec::len).sum::<usize>();
            (total, n, bytes)
        })
    });
    if let Some((n, sel, bytes)) = snap {
        let selected = |s: usize| tf!("выбрано: {}", "{} selected", ar: "تم تحديد {}", ja: "{} 個選択", pt: "{} selecionado(s)", zh: "已选择 {} 项", es: "{} seleccionados", de: "{} ausgewählt", fr: "{} élément(s) sélectionné(s)", tr: "{} seçili", tw: "已選取 {} 個項目", uk: "вибрано: {}", pl: "zaznaczono: {}", s);
        let left = match (sel, bytes) {
            (0, _) => items_text(n),
            (s, 0) => format!("{}  \u{00B7}  {}", items_text(n), selected(s)),
            (s, b) => format!("{}  \u{00B7}  {}  \u{00B7}  {}", items_text(n), selected(s), size_text(b)),
        };
        let left = crate::jobs::status_text().unwrap_or(left); // a copy, packing or unpacking in progress
        let f = font(12, 400, ui_face()) as HFONT;
        let of = SelectObject(dc, f);
        SetBkMode(dc, TRANSPARENT as i32);
        text(dc, &left, rc(strip.left + sc(14), strip.top, strip.right - sc(14), strip.bottom), pal().dim, DT_LEFT);
        SelectObject(dc, of);
        DeleteObject(f);
    }
    EndPaint(h, &ps);
}

pub unsafe fn status_dirty(h: HWND) {
    let cr = crate::split::client(h);
    let strip = rc(0, cr.bottom - sc(STATUS_H), cr.right, cr.bottom);
    InvalidateRect(h, &strip, 0);
    if checks::on() { // the box over the list tells whether all are selected
        let hdr = ST.with(|c| c.try_borrow().map_or(ptr::null_mut(), |st| put(st.list, LVM_GETHEADER, 0, 0) as HWND));
        if !hdr.is_null() { InvalidateRect(hdr, ptr::null(), 0); }
    }
}
