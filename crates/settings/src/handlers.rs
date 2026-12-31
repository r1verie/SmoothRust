//! The window's message handlers
//! (one function per arm of `proc`; shares the parent's items through `super::*`).
#![allow(unsafe_op_in_unsafe_fn)] // the arms sat inside an unsafe block

use super::*;

pub(super) unsafe fn on_mousemove(hwnd: HWND, lp: LPARAM) -> LRESULT {
        let (x, y) = ((lp & 0xFFFF) as i16 as i32, (lp >> 16) as i16 as i32);
        let mut rc: RECT = std::mem::zeroed();
        GetClientRect(hwnd, &mut rc);
        if let Some((dial, v)) = APP.with_borrow(|a| a.drag.as_ref().map(|d| (d.dial, slider_value(x, d.l, d.r)))) {
            dial.set(v);
            stale();
            InvalidateRect(hwnd, null(), 0);
            return 0;
        }
        if APP.with_borrow_mut(|a| {
            chrome::drag_thumb(a, rc.right, rc.bottom, y);
            a.thumb.is_some()
        }) {
            fx::FX.with_borrow_mut(|f| f.jump());
            InvalidateRect(hwnd, null(), 0);
            return 0;
        }
        if APP.with_borrow(|a| a.arr.is_some()) {
            APP.with_borrow_mut(|a| {
                let Some(bx) = arr_box(a, rc.right) else { return };
                let (px, py) = arr_map(&a.layout, bx).desk(x, y);
                if let Some(d) = a.arr.as_mut() {
                    d.cur = (px - d.grab.0, py - d.grab.1);
                    let m = a.layout[d.idx];
                    d.moved |= (d.cur.0 - m.x).abs() + (d.cur.1 - m.y).abs() > 60;
                }
            });
            InvalidateRect(hwnd, null(), 0);
        }
        let mut te = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hwnd, dwHoverTime: 0 };
        TrackMouseEvent(&mut te);
        let over = APP.with_borrow_mut(|a| {
            let it = pick_item(a, rc.right, rc.bottom, x, y);
            let pk = a.pick.as_mut()?;
            let old = pk.hover;
            pk.hover = it.or(old);
            Some(old != pk.hover)
        });
        if over.is_some() {
            if over == Some(true) {
                InvalidateRect(hwnd, null(), 0);
            }
            return 0; // rows under an open list do not light up
        }
        let (changed, nav_changed, on_back) = APP.with_borrow_mut(|a| {
            let p = |v: i32| v * a.dpi / 96;
            let nav = if x < p(SIDE) { sidebar::at(a, x, y, rc.bottom) } else { None };
            let now = if x < p(SIDE) || (chrome::on_track(a, rc.right, x, y) && view_max(a, rc.right, rc.bottom) > 0) {
                None
            } else if a.home {
                overview::at(a, rc.right, x, y).map(|p| p.0)
            } else if a.page == SECURITY_PAGE && security::is_home() {
                security::card_at(rc.right, a.dpi, a.scroll, x, y)
            } else {
                a.pages.get(a.page).and_then(|pg| row_at_scrolled(a, rc.right, x, y).filter(|&i| !matches!(pg.rows[i], Row::Info(..) | Row::Header(_) | Row::Arrange(_) | Row::State(..) | Row::Preview(_) | Row::Walls(..) | Row::Detail(menu::Detail::Info(..)))))
            };
            let changed = std::mem::replace(&mut a.hover, now) != now;
            if changed {
                a.keyed = None;
            }
            let nav_changed = std::mem::replace(&mut a.nav_hover, nav) != nav;
            (changed, nav_changed, show_back(a) && PtInRect(&back_rect(rc.right, a.dpi), POINT { x, y }) != 0)
        });
        let back = fx::FX.with_borrow_mut(|f| std::mem::replace(&mut f.back_hover, on_back) != on_back);
        let tile = wall::gallery::hover(APP.with_borrow(|a| wall::gallery::at(a, rc.right, x, y).map(|p| p.path.clone())));
        if changed || back || tile {
            InvalidateRect(hwnd, null(), 0);
        } else if nav_changed {
            draw::invalidate_sidebar(hwnd, rc);
        }
        0
}

pub(super) unsafe fn on_lbuttondown(hwnd: HWND, lp: LPARAM) -> LRESULT {
        let mut rc: RECT = std::mem::zeroed();
        GetClientRect(hwnd, &mut rc);
        // an open list takes the click: an item is chosen, anywhere else only closes it
        let (x, y) = ((lp & 0xFFFF) as i16 as i32, (lp >> 16) as i16 as i32);
            let search = GetDlgItem(hwnd, APP_SEARCH);
            if !search.is_null() {
                let r = search_rect(rc.right, APP.with_borrow(|a| a.dpi)).0;
                if PtInRect(&r, POINT { x, y }) != 0 {
                    APP.with_borrow_mut(|a| a.armed = None);
                    SetFocus(search);
                    return 0;
                }
            }
        if let Some(picked) = APP.with_borrow_mut(|a| {
            let it = pick_item(a, rc.right, rc.bottom, x, y);
            let pk = a.pick.take();
            if pk.is_some() { a.armed = None; } // a click in or around an open list disarms
            pk.map(|pk| it.map(|i| (pk.op, i)))
        }) {
            if let Some((op, i)) = picked {
                choose(hwnd, op, i);
            }
            InvalidateRect(hwnd, null(), 0);
            return 0;
        }
        let on_bar = APP.with_borrow(|a| (a.pending > 0 || a.prompt.is_some() || a.msg.is_some()) && PtInRect(&bar(rc.right, rc.bottom, a.dpi).0, POINT { x, y }) != 0);
        // a finished Wi-Fi message goes with the next click; a prompt, a running connection or a pairing keeps its own
        APP.with_borrow_mut(|a| {
            if a.prompt.is_none() && a.connecting.is_none() && !bt::pin_shown() && a.msg.take().is_some() {
                KillTimer(hwnd, MSG_TIMER);
            }
        });
        if on_bar {
            InvalidateRect(hwnd, null(), 0); // the row under the bar is not what was clicked
            return 0;
        }
        let act = click(x, y, rc.right, rc.bottom);
        // anything that is not a command row (a header, the sidebar, a blank margin) disarms a pending delete
        if !matches!(&act, Some(Act::Cmd(_))) {
            APP.with_borrow_mut(|a| a.armed = None);
        }
        match act {
            Some(Act::Do(Op::Radio)) => {
                wifi::set_radio(!RADIO.get().is_some_and(|r| r.0));
                SetTimer(hwnd, 2, 1500, None);
            }
            Some(Act::Do(Op::Hidden)) => open_prompt(hwnd, Prompt::Ssid),
            Some(Act::Do(op)) => display_or_mute(hwnd, op),
            Some(Act::Pick(op, row, at)) => open_pick(hwnd, op, row, at),
            Some(Act::Slide(dial, x)) => {
                let (l, r) = track(rc.right, APP.with_borrow(|a| a.dpi));
                start_drag(hwnd, dial, l, r, x);
            }
            Some(Act::Track(y)) => {
                if APP.with_borrow_mut(|a| chrome::press_track(a, rc.right, rc.bottom, y) && a.thumb.is_some()) {
                    SetCapture(hwnd);
                }
            }
            Some(Act::Part(i, part, r)) => overview::press(hwnd, i, part, r, x),
            Some(Act::Nav(n)) => match n {
                sidebar::Nav::Logo => {
                    go_home(hwnd);
                }
                sidebar::Nav::Search => sidebar::focus_search(hwnd),
                sidebar::Nav::Item(i) => sidebar::open(hwnd, i),
                sidebar::Nav::User => goto(hwnd, PAGE_KEYS.len() - 1),
            },
            Some(Act::Cmd(cmd)) => {
                let label = APP.with_borrow(|a| row_at_scrolled(a, rc.right, (lp & 0xFFFF) as i16 as i32, (lp >> 16) as i16 as i32).and_then(|i| match a.pages.get(a.page)?.rows.get(i)? {
                    Row::Item(l, ..) => Some(l.clone()),
                    Row::Hint(inner, _) => match inner.as_ref() { Row::Item(l, ..) => Some(l.clone()), _ => None },
                    _ => None,
                }));
                run_cmd(hwnd, &label.unwrap_or_default(), cmd);
            }
            Some(Act::Arr(x, y)) => {
                let started = APP.with_borrow_mut(|a| {
                    let bx = arr_box(a, rc.right)?;
                    let (px, py) = arr_map(&a.layout, bx).desk(x, y);
                    let i = a.layout.iter().position(|m| px >= m.x && px < m.x + m.w && py >= m.y && py < m.y + m.h)?;
                    let m = a.layout[i];
                    a.arr = Some(ArrDrag { idx: i, grab: (px - m.x, py - m.y), cur: (m.x, m.y), moved: false });
                    Some(())
                });
                if started.is_some() {
                    SetCapture(hwnd);
                }
            }
            Some(Act::Flip(k, n, v)) => {
                if sys::set_hkcu_dword(k, n, v) {
                    if k == PERSONALIZE {
                        sys::announce_theme();
                    } else if k == ext::INET {
                        ext::proxy_changed();
                    } else if k == winrust_common::deskicons::SETTINGS_KEY {
                        deskicon_rows::changed();
                    }
                }
            }
            Some(Act::Menu(clsid, on)) => {
                menu::set(&clsid, on);
                refresh_page(hwnd);
            }
            Some(Act::MenuToggle(clsid)) => {
                menu::toggle_open(&clsid);
                refresh_page(hwnd);
                if menu::is_open(&clsid) {
                    let mut rc: RECT = std::mem::zeroed();
                    GetClientRect(hwnd, &mut rc);
                    APP.with_borrow_mut(|a| {
                        let ch = rc.bottom * 96 / a.dpi.max(1);
                        if let Some(pg) = a.pages.get(a.page) {
                            a.scroll = reveal_open_menu(&pg.rows, a.scroll, ch);
                        }
                    });
                    InvalidateRect(hwnd, null(), 0);
                }
            }
            Some(Act::SecCard(i)) => {
                if security::click_card(hwnd, i) {
                    renew(hwnd);
                }
            }
            Some(Act::Home) => go_home(hwnd),
            Some(Act::Wifi(n)) => wifi_click(hwnd, n),
            Some(Act::Adapter(name)) => {
                EXPANDED.with_borrow_mut(|e| *e = if e.as_deref() == Some(name.as_str()) { None } else { Some(name) });
                refresh_page(hwnd);
            }
            None => {}
        }
        InvalidateRect(hwnd, null(), 0);
        0
}

pub(super) unsafe fn on_keydown(hwnd: HWND, wp: WPARAM) -> LRESULT {
        match wp as u16 {
            k if APP.with_borrow(|a| a.pick.is_some()) && pick_keys::press(hwnd, k) => {}
            VK_K if GetKeyState(VK_CONTROL as i32) < 0 => sidebar::focus_search(hwnd),
            VK_F if !APP.with_borrow(|a| !a.home && a.page == APPS_PAGE) && GetKeyState(VK_CONTROL as i32) < 0 => sidebar::focus_search(hwnd),
            VK_F if GetKeyState(VK_CONTROL as i32) < 0 && APP.with_borrow(|a| a.page == APPS_PAGE) => {
                let search = GetDlgItem(hwnd, APP_SEARCH);
                SetFocus(search);
                SendMessageW(search, EM_SETSEL, 0, -1);
            }
            VK_ESCAPE if APP.with_borrow(|a| !a.home && a.page == APPS_PAGE && !a.app_query.is_empty()) => {
                let search = GetDlgItem(hwnd, APP_SEARCH);
                SetWindowTextW(search, wide("").as_ptr());
                SetFocus(search);
            }
            VK_BACK if APP.with_borrow(|a| !a.home && a.prompt.is_none()) => go_home(hwnd),
            VK_ESCAPE => {
                if APP.with_borrow(|a| a.pending > 0) { finish_confirm(hwnd, false); }
                else if APP.with_borrow(|a| a.prompt.is_some()) { close_prompt(hwnd); InvalidateRect(hwnd, null(), 0); }
                else if APP.with_borrow(|a| !a.home) { go_home(hwnd); } else { DestroyWindow(hwnd); }
            }
            VK_RETURN if APP.with_borrow(|a| a.pending > 0) => finish_confirm(hwnd, true),
            k @ (VK_TAB | VK_RETURN | VK_SPACE | VK_LEFT | VK_RIGHT) => _ = keys::press(hwnd, k),
            k @ (VK_UP | VK_DOWN) => {
                let to = APP.with_borrow(|a| if a.home { a.page } else { step_page(a.page, a.pages.len(), k == VK_UP) });
                goto(hwnd, to);
                InvalidateRect(hwnd, null(), 0);
            }
            // a page without a working wheel: Page Up / Page Down scroll it, Home / End go to its ends
            k @ (VK_PRIOR | VK_NEXT | VK_HOME | VK_END) if APP.with_borrow(|a| a.pick.is_none() && a.prompt.is_none()) => {
                let mut rc: RECT = std::mem::zeroed();
                GetClientRect(hwnd, &mut rc);
                let page = if matches!(k, VK_HOME | VK_END) { 1 << 24 } else { chrome::page_height(rc.bottom, APP.with_borrow(|a| a.dpi)) };
                clamp_scroll(hwnd, if matches!(k, VK_PRIOR | VK_HOME) { -page } else { page });
                InvalidateRect(hwnd, null(), 0);
            }
            _ => {}
        }
        0
}

fn step_page(cur: usize, len: usize, up: bool) -> usize {
    if up { cur.saturating_sub(1) } else { (cur + 1).min(len.saturating_sub(1)) }
}

#[cfg(test)]
#[test]
fn arrow_keys_stop_at_the_ends() {
    assert_eq!((step_page(0, 7, false), step_page(6, 7, false)), (1, 6));
    assert_eq!((step_page(3, 7, true), step_page(0, 7, true)), (2, 0));
}
