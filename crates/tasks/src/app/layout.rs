use std::ptr::null;
use winapi::shared::minwindef::HRGN;
use winapi::shared::windef::{HDC, HWND};
use winapi::um::wingdi::*;
use super::*;

/// Asks for the paint that found the state in use.
pub const REPAINT_TIMER: usize = 78;
pub const TOAST_TIMER: usize = 79;

/// Where the rows of a table were painted, and in how large a window.
#[derive(Clone, Copy, PartialEq)]
pub struct Drawn {
    scroll: i32,
    area: R,
    size: (i32, i32),
}

/// Everything within `part`, `by` further down: the picture `dc`, and what of it has to be painted anyway (`dirty`).
unsafe fn shift(dc: HDC, dirty: HRGN, part: R, by: i32) {
    unsafe {
        let (from, to, h) = (part.t + (-by).max(0), part.t + by.max(0), part.h() - by.abs());
        BitBlt(dc, part.l, to, part.w(), h, dc, part.l, from, SRCCOPY);
        let (all, moved) = (CreateRectRgn(part.l, part.t, part.r, part.b), CreateRectRgn(0, 0, 0, 0));
        CombineRgn(moved, dirty, all, RGN_AND);
        OffsetRgn(moved, 0, by);
        CombineRgn(moved, moved, all, RGN_AND);
        CombineRgn(dirty, dirty, moved, RGN_OR);
        DeleteObject(all as _);
        DeleteObject(moved as _);
        add(dirty, if by < 0 { R::new(part.l, part.b + by, part.r, part.b) } else { R::new(part.l, part.t, part.r, part.t + by) });
    }
}
unsafe fn add(dirty: HRGN, r: R) {
    unsafe {
        let one = CreateRectRgn(r.l, r.t, r.r, r.b);
        CombineRgn(dirty, dirty, one, RGN_OR);
        DeleteObject(one as _);
    }
}

/// A button of the header without its label: only the icon, the label is its tooltip.
pub const ICON_BTN_W: f64 = 32.0;

/// The header's buttons lose their labels from the left until together they fit in `room`, so that they never reach the search.
fn fit_buttons(widths: &mut [i32], icon: i32, room: i32) {
    for i in 0..widths.len() {
        if widths.iter().sum::<i32>() <= room {
            return;
        }
        widths[i] = widths[i].min(icon);
    }
}

impl App {
    // ================= раскладка =================
    pub fn compute_layout(&self, g: &G, ui: &Ui, d: &Data, w: i32, h: i32) -> Lay {
        let s = g.s;
        let px = |v: f64| (v * s).round() as i32;
        let nav_w = motion::slide("nav width", px(if ui.nav_open { NAV_W_OPEN } else { NAV_W }) as f32, R::new(0, 0, w, h)).round() as i32;
        let nav = R::new(0, 0, nav_w, h);
        let nav_toggle = R::new(0, px(6.0), px(NAV_W), px(6.0 + 44.0));
        let nav_items: Vec<R> = (0..NAV.len()).map(|i| R::new(0, px(56.0 + i as f64 * 39.0), nav_w, px(56.0 + i as f64 * 39.0 + 39.0))).collect();
        let band = R::new(nav_w, 0, w, px(BAND_H));
        let title = R::new(band.l + px(20.0), 0, band.l + px(320.0), band.b);
        // кнопки справа налево
        let mut buttons = vec![];
        let mut right = band.r - px(12.0);
        // like Windows' own: with Explorer selected on "Processes" the button restarts it instead of taking the desktop away
        let restart = ui.page == Page::Processes && ui.sel.as_ref().and_then(|k| ui.rows.iter().find(|r| &r.key == k)).is_some_and(crate::restart::offered);
        let mut all = page_buttons(ui.page);
        if let Some(b) = all.iter_mut().find(|b| restart && b.0 == Btn::EndTask) {
            *b = (Btn::Restart, crate::restart::label(), '\u{E72C}');
        }
        let mut widths: Vec<i32> = all.iter().map(|b| if b.1.is_empty() { px(ICON_BTN_W) } else { g.text_w(b.1, Font::Ui) + px(48.0) }).collect();
        let search_l = title.l + (g.text_w(page_title(ui.page), Font::Title) + px(20.0)).max(px(190.0));
        let cue_w = g.text_w(search_placeholder(), Font::Ui);
        let need_search = search_min_w(cue_w, s);
        if ui.page_has_search() {
            let room = right - search_l - need_search - px(12.0) - px(4.0) * all.len() as i32;
            fit_buttons(&mut widths, px(ICON_BTN_W), room);
        }
        for ((btn, label, glyph), bw) in all.into_iter().zip(widths).rev() {
            let r = R::new(right - bw, px(10.0), right, px(10.0 + 32.0));
            buttons.push((r, btn, label, glyph));
            right -= bw + px(4.0);
        }
        buttons.reverse();
        let btn_left = buttons.first().map_or(band.r, |b| b.0.l);
        let sw = px(SEARCH_MAX_LOGICAL).max(need_search).min((btn_left - px(12.0) - search_l).max(px(SEARCH_MIN_LOGICAL)));
        let sx = ((band.l + btn_left) / 2 - sw / 2 + px(60.0)).min(btn_left - px(12.0) - sw).max(search_l);
        let search = R::new(sx, px(10.0), sx + sw, px(10.0 + 32.0));
        let search_cue = search_cue_for_width(sw, cue_w, s, lang!());
        let body = R::new(nav_w, band.b, w, h);
        let mut lay = Lay {
            client: R::new(0, 0, w, h),
            nav,
            nav_toggle,
            nav_items,
            band,
            title,
            search,
            search_cue,
            buttons,
            body,
            header: R::new(0, 0, 0, 0),
            rows_area: R::new(0, 0, 0, 0),
            cols: vec![],
            col_x: vec![],
            vbar: R::new(0, 0, 0, 0),
            perf_list: R::new(0, 0, 0, 0),
            perf_items: vec![],
            perf_main: R::new(0, 0, 0, 0),
            perf_content_h: 0.0,
            perf_last_bottom: 0,
            setting_cards: vec![],
            run_panel: R::new(0, 0, 0, 0),
            run_input: R::new(0, 0, 0, 0),
            run_ok: R::new(0, 0, 0, 0),
            run_cancel: R::new(0, 0, 0, 0),
            run_browse: R::new(0, 0, 0, 0),
        };
        if ui.has_table() {
            let cols = columns(ui.page);
            let hh = px(if ui.page == Page::Processes { 56.0 } else { 36.0 });
            lay.header = R::new(body.l, body.t, body.r, body.t + hh);
            lay.rows_area = R::new(body.l, body.t + hh, body.r, body.b);
            lay.cols = order::shown(&order::whole(d.cfg.cols.get(&(ui.page as usize)), cols.len()));
            let fixed: f64 = lay.cols.iter().map(|&i| col_width(&d.cfg, ui.page, i, cols[i].w)).sum();
            let rest = (body.w() as f64 - fixed * s).max(px(140.0) as f64);
            let mut x = body.l;
            lay.col_x.push(x);
            for &i in &lay.cols {
                let w = col_width(&d.cfg, ui.page, i, cols[i].w);
                x += if cols[i].w == 0.0 { rest as i32 } else { px(w) };
                lay.col_x.push(x);
            }
            lay.vbar = lay.rows_area;
        }
        match ui.page {
            Page::Performance => {
                // «Сводка графиков»: список ресурсов убран, график занимает всю страницу
                if d.cfg.summary {
                    lay.perf_list = R::new(body.l, body.t, body.l, body.b);
                    lay.perf_main = R::new(body.l + px(16.0), body.t + px(8.0), body.r - px(16.0), body.b - px(8.0));
                } else {
                    let list_w = px(268.0).min((body.w() / 3).max(px(200.0)));
                    lay.perf_list = R::new(body.l, body.t, body.l + list_w, body.b);
                    let n = perf_kinds(d).len().max(1) as i32;
                    let item_h = px(76.0).min((body.h() - px(16.0)) / n); // при множестве устройств пункты сжимаются
                    lay.perf_items = (0..n).map(|i| R::new(lay.perf_list.l + px(6.0), body.t + px(8.0) + i * item_h, lay.perf_list.r - px(6.0), body.t + px(8.0) + (i + 1) * item_h)).collect();
                    lay.perf_main = R::new(lay.perf_list.r + px(24.0), body.t + px(16.0), body.r - px(24.0), body.b - px(12.0));
                    lay.vbar = R::new(lay.perf_list.r + px(1.0), lay.perf_main.t, body.r, lay.perf_main.b);
                    let pl = perf_layout(lay.perf_main, s, perf_metrics(d, ui.perf_sel));
                    lay.perf_content_h = pl.content_h as f64;
                    lay.perf_last_bottom = pl.last_bottom;
                }
            }
            Page::Settings => {
                let ids = [SettingId::Theme, SettingId::Tray, SettingId::Autostart, SettingId::Etw, SettingId::GpuTemp, SettingId::AskEnd];
                let cw = (body.w() - px(40.0)).min(px(900.0));
                let top = body.t + px(16.0) - ui.scroll as i32;
                lay.setting_cards = ids.iter().enumerate().map(|(i, id)| (R::new(body.l + px(20.0), top + i as i32 * px(60.0), body.l + px(20.0) + cw, top + (i as i32 + 1) * px(60.0)), *id)).collect();
            }
            _ => {}
        }
        // окно «Запустить новую задачу» — по центру рабочей области
        // it is still seen for a moment after it is closed
        {
            let w = px(470.0).min(body.w() - px(40.0));
            let h = px(194.0);
            let x = body.l + (body.w() - w) / 2;
            let y = body.t + ((body.h() - h) / 2 - px(40.0)).max(px(16.0));
            let pad = px(22.0);
            lay.run_panel = R::new(x, y, x + w, y + h);
            lay.run_input = R::new(x + pad, y + px(74.0), x + w - pad, y + px(74.0) + px(38.0));
            let (bw, bb) = (px(100.0), y + h - pad);
            let bt = bb - px(36.0);
            lay.run_browse = R::new(x + pad, bt, x + pad + px(116.0), bb);
            lay.run_ok = R::new(x + w - pad - bw, bt, x + w - pad, bb);
            lay.run_cancel = R::new(lay.run_ok.l - px(8.0) - bw, bt, lay.run_ok.l - px(8.0), bb);
        }
        lay
    }

    pub(super) fn scroll_area_h(&self, ui: &Ui, lay: &Lay) -> f64 {
        match ui.page {
            Page::Performance => lay.perf_main.h() as f64,
            _ if ui.has_table() => lay.rows_area.h() as f64,
            _ => lay.body.h() as f64,
        }
    }

    pub(super) fn content_height(&self, g: &G, ui: &Ui, lay: &Lay, d: &Data) -> f64 {
        match ui.page {
            Page::Performance => lay.perf_content_h,
            Page::Settings => {
                let Some(last) = lay.setting_cards.last().map(|c| c.0) else { return 0.0 };
                let hints: i32 = d.hints().iter().map(|h| crate::draw::hint_h(g, h, last.w())).sum();
                (last.b - lay.body.t + hints + g.px(crate::draw::HINTS_TOP + 20.0)) as f64 + ui.scroll
            }
            _ => ui.rows.len() as f64 * g.px(ROW_H) as f64,
        }
    }

    // ================= рисование =================
    pub fn paint(&self, hwnd: HWND) {
        let (Ok(d), Ok(mut ui)) = (self.data.try_borrow(), self.ui.try_borrow_mut()) else {
            // the state is in use further up the stack: left invalid, the window would get WM_PAINT again at once, in a loop
            unsafe {
                ValidateRect(hwnd, null());
                SetTimer(hwnd, REPAINT_TIMER, 15, None);
            }
            return;
        };
        unsafe {
            // what has to be painted; while the wheel turns, all rows are shown anew, though few of them are drawn
            let dirty = CreateRectRgn(0, 0, 0, 0);
            let turning = ui.wheel.is_some();
            let rows = ui.lay.as_ref().filter(|_| turning && ui.has_table()).map(|l| l.rows_area);
            if turning && rows.is_none() {
                if let Some(l) = &ui.lay {
                    sys::invalidate(hwnd, &l.body);
                }
            }
            GetUpdateRgn(hwnd, dirty, 0);
            if let Some(r) = rows {
                sys::invalidate(hwnd, &r);
            }
            let mut ps: PAINTSTRUCT = std::mem::zeroed();
            let hdc = BeginPaint(hwnd, &mut ps);
            let mut rc = std::mem::zeroed();
            GetClientRect(hwnd, &mut rc);
            // the page begins below the title bar, which paints itself
            let bar = self.bar();
            winapi::um::wingdi::SetViewportOrgEx(hdc, 0, bar, std::ptr::null_mut());
            (ps.rcPaint.top, ps.rcPaint.bottom) = (ps.rcPaint.top - bar, ps.rcPaint.bottom - bar);
            let (w, h) = (rc.right, rc.bottom - bar);
            if w > 0 && h > 0 {
                thread_local!(static FRAME: winrust_common::backbuf::BackBuffer = const { winrust_common::backbuf::BackBuffer::new() });
                let mem: winapi::shared::windef::HDC = FRAME.with(|f| f.get(hdc.cast(), w, h)).cast();
                let g = G { dc: mem, seen: mem, s: self.scale, th: ui.th, fonts: &self.fonts };
                OffsetRgn(dirty, 0, -bar);
                {
                    let ui = &mut *ui;
                    // the scroll bar asks for the next frame; the rows follow with it
                    let page = rows.map(|r| R::new(r.r - bar_w(|v| g.px(v)), r.t, r.r, r.b)).or(ui.lay.as_ref().map(|l| l.body)).unwrap_or(R::new(0, 0, w, h));
                    motion::Wheel::step(&mut ui.wheel, &mut ui.scroll, page);
                }
                let lay = self.compute_layout(&g, &ui, &d, w, h);
                // прокрутка не должна выходить за содержимое
                let area_h = self.scroll_area_h(&ui, &lay);
                let max_scroll = (self.content_height(&g, &ui, &lay, &d) - area_h).max(0.0);
                ui.max_scroll = max_scroll;
                if ui.scroll > max_scroll || ui.scroll < 0.0 {
                    ui.scroll = ui.scroll.clamp(0.0, max_scroll);
                }
                ui.lay = Some(lay);
                let was_hit = ui.hit;
                // the wheel and the refresh move rows under a pointer that stands still
                if ui.hover_list && ui.drag.is_none() && ui.col_drag.is_none() && ui.head_drag.is_none() {
                    ui.hit = self.hit_test(&ui, ui.mouse.0, ui.mouse.1);
                }
                let ui = &*ui;
                let Some(lay) = &ui.lay else { unreachable!() };
                let page_in = R::new(lay.nav.r, lay.band.b, w, h);
                let come = motion::fresh("page", ui.page as usize, page_in);
                let now = (ui.has_table() && ui.tip.is_none() && !ui.run && come >= 1.0).then_some(Drawn { scroll: ui.scroll as i32, area: lay.rows_area, size: (w, h) });
                let was = self.drawn.replace(now);
                // the rows that stay in sight are moved, and only the others drawn
                let by = match (was, now, rows) {
                    (Some(a), Some(b), Some(r)) if a.area == b.area && a.size == b.size && r == b.area => Some(a.scroll - b.scroll).filter(|by| by.abs() < r.h()),
                    _ => None,
                };
                if let (Some(by), Some(r)) = (by, rows) {
                    if by != 0 {
                        shift(mem, dirty, r, by);
                    }
                    add(dirty, R::new(r.r - bar_w(|v| g.px(v)), r.t, r.r, r.b));
                    if ui.hit != was_hit {
                        for hit in [was_hit, ui.hit] {
                            if let Hit::Row(i) | Hit::Chevron(i) = hit {
                                let (row_h, top) = (g.px(ROW_H), r.t - ui.scroll as i32);
                                add(dirty, R::new(r.l, (top + i as i32 * row_h).max(r.t), r.r, (top + (i as i32 + 1) * row_h).min(r.b)));
                            }
                        }
                    }
                } else if let Some(r) = rows {
                    add(dirty, r);
                }
                if ui.toast.is_some() {
                    add(dirty, crate::draw::toast_area(self.scale, lay.client));
                }
                // nothing outside of it is touched, so the picture always is what the window shows
                let kept = SaveDC(mem);
                SelectClipRgn(mem, dirty);
                SetMetaRgn(mem);
                g.fill(R::new(0, 0, w, h), ui.th.bg);
                match ui.page {
                    Page::Performance => self.draw_performance(&g, ui, &d, lay),
                    Page::Settings => self.draw_settings(&g, ui, &d, lay),
                    _ => self.draw_table(&g, ui, &d, lay),
                }
                // another page comes in: from a little below, and out of the background
                let whole = page_in;
                if come < 1.0 {
                    let down = (g.px(10.0) as f32 * (1.0 - come)).round() as i32;
                    winapi::um::wingdi::BitBlt(mem, whole.l, whole.t + down, whole.w(), whole.h() - down, mem, whole.l, whole.t, winapi::um::wingdi::SRCCOPY);
                    g.fill(R::new(whole.l, whole.t, whole.r, whole.t + down), ui.th.bg);
                    g.veil(whole, ui.th.bg, 1.0 - come);
                }
                self.draw_band(&g, ui, &d, lay);
                self.draw_nav(&g, ui, lay);
                self.draw_overlay(&g, ui, lay.client);
                self.draw_run_dialog(&g, ui, lay);
                // while only highlights move, or the rows, there is nothing new to keep
                let full = ps.rcPaint.left <= 0 && ps.rcPaint.top <= 0 && ps.rcPaint.right >= w && ps.rcPaint.bottom >= h;
                if by.is_some() {
                    self.painted.borrow_mut().clear();
                } else if full || rows.is_some() || self.fresh.get() != (false, d.ticks) {
                    self.keep_looks(&g, ui, &d);
                    self.fresh.set((false, d.ticks));
                }
                RestoreDC(mem, kept);
                winapi::um::wingdi::BitBlt(hdc, 0, 0, w, h, mem, 0, 0, winapi::um::wingdi::SRCCOPY);
                if let Some(path) = layout_log_path() {
                    // только для автотестов: где лежат кнопки, шапка и первая строка (физические пиксели клиентской области)
                    let mut t = format!("scale={}\nrow0={:?}\nheader={:?}\n", self.scale, (lay.rows_area.l, lay.rows_area.t, lay.rows_area.r, lay.rows_area.b), (lay.header.l, lay.header.t, lay.header.r, lay.header.b));
                    for (r, b, _, _) in &lay.buttons {
                        t += &format!("{:?}={},{},{},{}\n", b, r.l, r.t, r.r, r.b);
                    }
                    for (i, r) in lay.nav_items.iter().enumerate() {
                        t += &format!("nav{i}={},{},{},{}\n", r.l, r.t, r.r, r.b);
                    }
                    t += &format!("toggle={},{},{},{}\ncols={:?}\n", lay.nav_toggle.l, lay.nav_toggle.t, lay.nav_toggle.r, lay.nav_toggle.b, lay.col_x);
                    t += &format!("run={},{},{},{}\nrunok={},{},{},{}\n", lay.run_panel.l, lay.run_panel.t, lay.run_panel.r, lay.run_panel.b, lay.run_ok.l, lay.run_ok.t, lay.run_ok.r, lay.run_ok.b);
                    if ui.page == Page::Performance {
                        t += &format!(
                            "perf_main={},{},{},{}\nperf_vbar={},{},{},{}\nperf_content_h={:.0}\nperf_scroll={:.0}\nperf_max_scroll={:.0}\nperf_last_bottom={}\n",
                            lay.perf_main.l, lay.perf_main.t, lay.perf_main.r, lay.perf_main.b,
                            lay.vbar.l, lay.vbar.t, lay.vbar.r, lay.vbar.b,
                            lay.perf_content_h, ui.scroll, max_scroll, lay.perf_last_bottom
                        );
                    }
                    let _ = std::fs::write(path, t);
                }
            }
            EndPaint(hwnd, &ps);
            DeleteObject(dirty as _);
        }
        motion::painted(hwnd);
        drop(ui);
        self.place_search();
        self.place_run_input();
    }

    /// The height of the title bar at the top of the client area.
    pub(super) fn bar(&self) -> i32 {
        self.win.handle.hwnd().map_or(0, |h| winrust_common::caption::height(h.cast()))
    }

    /// Ставит поле поиска в шапку (оно настоящее, а рамка вокруг нарисована).
    pub fn place_search(&self) {
        let ui = self.ui.borrow();
        let Some(lay) = &ui.lay else { return };
        let show = ui.page_has_search() && !ui.run; // окно «Запустить новую задачу» убирает поиск
        let s = self.scale;
        let r = lay.search;
        if self.search_rect.get() != r || self.search.visible() != show {
            self.search_rect.set(r);
            let px = |v: f64| (v * s).round() as i32;
            if let Some(h) = self.search.handle.hwnd() {
                let tall = unsafe { winrust_common::caret::line_height(h as _) };
                sys::place(h, 1.0, (r.l + px(10.0), r.t + self.bar() + (r.h() - tall) / 2), ((r.w() - px(44.0)).max(px(40.0)), tall));
            }
            self.search.set_visible(show);
        }
        if self.search_cue.get() != lay.search_cue {
            self.search_cue.set(lay.search_cue);
            self.search.set_placeholder_text(Some(lay.search_cue));
        }
    }

    pub fn invalidate(&self) {
        self.fresh.set((true, self.fresh.get().1));
        if let Some(h) = self.win.handle.hwnd() {
            unsafe { InvalidateRect(h, null(), 0) };
        }
    }

    // ================= окно «Запустить новую задачу» =================

}

#[cfg(test)]
mod tests {
    use super::fit_buttons;

    #[test]
    fn labels_go_from_the_left_until_the_buttons_fit() {
        let fit = |room| {
            let mut w = [200, 130, 190, 36];
            fit_buttons(&mut w, 36, room);
            w
        };
        assert_eq!(fit(556), [200, 130, 190, 36], "all fit");
        assert_eq!(fit(555), [36, 130, 190, 36]);
        assert_eq!(fit(300), [36, 36, 190, 36]);
        assert_eq!(fit(0), [36; 4], "never narrower than the icons");
    }
}
