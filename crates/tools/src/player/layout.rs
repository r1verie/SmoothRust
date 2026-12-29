use super::delete::delete_current;
use super::media::{arm, open_row, pick, step, toggle};
use super::menus;
use super::state::*;
use crate::{draw, gui::*, theme};
use windows_sys::Win32::Graphics::Gdi::*;
use winrust_common::{caption, style};

pub(super) fn fullscreen(h: HWND, on: bool) {
    use windows_sys::Win32::Graphics::Gdi::*;
    if on == FULL.get().is_some() {
        return;
    }
    unsafe {
        let style = GetWindowLongPtrW(h, GWL_STYLE);
        if on {
            let mut r: RECT = std::mem::zeroed();
            GetWindowRect(h, &mut r);
            let mut m: MONITORINFO = std::mem::zeroed();
            m.cbSize = size_of::<MONITORINFO>() as u32;
            GetMonitorInfoW(MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST), &mut m);
            FULL.set(Some(r));
            SetWindowLongPtrW(h, GWL_STYLE, style & !(WS_OVERLAPPEDWINDOW as isize));
            let s = m.rcMonitor;
            SetWindowPos(h, HWND_TOP, s.left, s.top, s.right - s.left, s.bottom - s.top, SWP_FRAMECHANGED);
        } else if let Some(r) = FULL.take() {
            SetWindowLongPtrW(h, GWL_STYLE, style | WS_OVERLAPPEDWINDOW as isize);
            SetWindowPos(h, std::ptr::null_mut(), r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_FRAMECHANGED | SWP_NOZORDER);
        }
    }
    CONTROLS.set(false);
    layout(h);
    arm(h);
}

/// The lower part in full screen: over the picture, which stays as it is.
pub(super) fn show_controls(h: HWND, on: bool) {
    if FULL.get().is_some() && CONTROLS.replace(on) != on {
        layout(h);
    }
}

/// The lower part of a window of this size: the line to seek on, and the buttons.
pub(super) fn controls(g: &mut Geom, cx: i32, cy: i32) {
    let pad = px(14);
    let row_h = px(52);
    let row_top = cy - pad - row_h;
    let row_mid = row_top + row_h / 2;
    let seek_top = row_top - px(6) - px(26);
    let wide = cx >= px(700); // else without the bin, the word "Open" and the line of the volume
    g.seek = r(pad, seek_top, cx - pad, seek_top + px(26));
    g.open_btn = r(pad, row_mid - px(19), pad + px(if wide { 118 } else { 38 }), row_mid + px(19));
    // the transport sits in the middle of the window
    let mid = cx / 2;
    g.play_btn = r(mid - px(24), row_mid - px(24), mid + px(24), row_mid + px(24));
    g.prev_btn = r(g.play_btn.left - px(8) - px(38), row_mid - px(19), g.play_btn.left - px(8), row_mid + px(19));
    g.next_btn = r(g.play_btn.right + px(8), row_mid - px(19), g.play_btn.right + px(8) + px(38), row_mid + px(19));
    // right end: trash, volume, then time
    g.time = r(cx - pad - px(106), row_top, cx - pad, row_top + row_h);
    let vol_right = g.time.left - px(if wide { 10 } else { 0 });
    if wide {
        g.vol = r(vol_right - px(72), row_mid - px(12), vol_right, row_mid + px(12));
    }
    let icon_right = if wide { g.vol.left - px(6) } else { vol_right };
    g.vol_icon = r(icon_right - px(26), row_mid - px(14), icon_right, row_mid + px(14));
    if wide {
        g.trash_btn = r(g.vol_icon.left - px(8) - px(28), row_mid - px(14), g.vol_icon.left - px(8), row_mid + px(14));
    }
}

pub(super) fn layout(h: HWND) {
    let screen = SCREEN_HWND.get() as HWND;
    if screen.is_null() {
        return;
    }
    let (cx, cy) = client(h);
    let full = FULL.get().is_some();
    let has_subs = !SUBS.with_borrow(Vec::is_empty);
    let list_shown = LIST_SHOWN.get() && !full;
    let sq = style::style().square();
    let pad = px(14);
    let mut g = EMPTY_GEOM;
    g.full = full;
    g.list_shown = list_shown;
    g.controls = !full || CONTROLS.get();
    if g.controls {
        controls(&mut g, cx, cy);
    }
    if full {
        let subs_h = if has_subs { px(110) } else { 0 };
        // the picture keeps its size; the controls push only the subtitles up
        let below = if g.controls { g.seek.top - px(10) } else { cy };
        g.screen = r(0, 0, cx, cy - subs_h);
        g.subs = r(0, below - subs_h, cx, below);
    } else {
        let top = caption::height(h);
        let bar_h = top + px(38);
        g.bar = r(0, top, cx, bar_h);
        unsafe {
            let dc = GetDC(h);
            let f = draw::Font::new(theme::ui_face(), 9, 400);
            let mut x = px(8);
            let (my, mh) = (top + px(6), px(26));
            for i in 0..g.menu.len() {
                let tw = TITLES.with_borrow(|v| v.get(i).map(|s| draw::width(dc, s, &f)).unwrap_or(0));
                let w = tw + px(24);
                g.menu[i] = r(x, my, x + w, my + mh);
                x += w + px(2);
            }
            ReleaseDC(h, dc);
        }
        let content_bottom = g.seek.top - px(8);
        let content_top = bar_h + px(4);
        let screen_right = if list_shown { cx - pad - px(264) - px(12) } else { cx - pad };
        let subs_h = if has_subs { px(56) } else { 0 };
        let screen_bottom = content_bottom - subs_h;
        g.screen = r(pad, content_top, screen_right.max(pad + px(80)), screen_bottom.max(content_top + px(60)));
        g.subs = r(pad, g.screen.bottom, screen_right.max(pad + px(80)), g.screen.bottom + subs_h);
        g.playlist = r(cx - pad - px(264), content_top, cx - pad, content_bottom);
    }
    if list_shown {
        let top = g.playlist.top + px(45);
        g.visible = (((g.playlist.bottom - px(6) - top) / px(32)).max(0)) as usize;
        let count = LIST.with_borrow(Vec::len);
        let cur = CURRENT.get();
        let vis = g.visible;
        UI.with_borrow_mut(|u| {
            if let Some(i) = cur {
                if i < u.scroll {
                    u.scroll = i;
                } else if vis > 0 && i >= u.scroll + vis {
                    u.scroll = i + 1 - vis;
                }
            }
            u.scroll = u.scroll.min(count.saturating_sub(vis));
        });
    }
    GEOM.with_borrow_mut(|x| *x = g);
    place(screen, g.screen.left, g.screen.top, g.screen.right - g.screen.left, g.screen.bottom - g.screen.top);
    // rounded picture corners on the modern styles (the screen window itself is clipped to the region)
    let rad = if g.full || sq { 0 } else { px(16) };
    unsafe {
        let rgn = if g.full && g.controls {
            CreateRectRgn(0, 0, cx, g.subs.top) // below it is ours
        } else if rad > 0 && g.screen.right > g.screen.left && g.screen.bottom > g.screen.top {
            CreateRoundRectRgn(0, 0, g.screen.right - g.screen.left + 1, g.screen.bottom - g.screen.top + 1, rad, rad)
        } else {
            std::ptr::null_mut()
        };
        SetWindowRgn(screen, rgn, 1);
    }
    if let Some(p) = player() {
        p.repaint();
    }
    redraw(h);
    redraw(screen);
}

pub(super) fn hit(g: &Geom, x: i32, y: i32) -> Part {
    if g.full && !g.controls {
        return Part::None;
    }
    let pt = (x, y);
    if y < g.bar.bottom {
        for i in 0..g.menu.len() {
            if draw::inside(&g.menu[i], pt) {
                return Part::Menu(i);
            }
        }
    }
    if draw::inside(&g.play_btn, pt) {
        return Part::Play;
    }
    if draw::inside(&g.prev_btn, pt) {
        return Part::Prev;
    }
    if draw::inside(&g.next_btn, pt) {
        return Part::Next;
    }
    if draw::inside(&g.open_btn, pt) {
        return Part::Open;
    }
    if draw::inside(&g.seek, pt) {
        return Part::Seek;
    }
    if draw::inside(&g.vol, pt) {
        return Part::Volume;
    }
    if draw::inside(&g.vol_icon, pt) {
        return Part::Speaker;
    }
    if draw::inside(&g.trash_btn, pt) && current_file().is_some() {
        return Part::Trash;
    }
    if g.list_shown && draw::inside(&g.playlist, pt) {
        let top = g.playlist.top + px(45);
        if y >= top {
            let idx = ((y - top) / px(32)) as usize;
            if idx < g.visible {
                let i = UI.with_borrow(|u| u.scroll) + idx;
                if i < LIST.with_borrow(Vec::len) {
                    return Part::Row(i);
                }
            }
        }
    }
    Part::None
}

pub(super) fn activate(h: HWND, part: Part) {
    match part {
        Part::Menu(i) => menus::open(h, i),
        Part::Open => pick(h),
        Part::Prev => step(h, -1),
        Part::Play => toggle(h),
        Part::Next => step(h, 1),
        Part::Speaker => {
            mute();
            redraw(h);
        }
        Part::Trash => delete_current(h),
        Part::Row(i) => open_row(h, i),
        _ => {}
    }
}

