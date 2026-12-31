use crate::{app::*, data::*, model::*, ui::*};
use super::{NAV_W, NAV_W_OPEN, ROW_H, agg_text, agg_value, draw_vbar};

fn has_icon(page: Page, row: &Row) -> bool {
    row.icon_path.is_some() || page == Page::Processes || (page == Page::Users && row.depth > 0)
}

/// Where the text of the first column starts, from the left edge of its cell: after the arrow of a group and the icon.
pub fn name_x(g: &G, page: Page, row: &Row) -> i32 {
    let arrow = if matches!(page, Page::Processes | Page::Users) { g.px(18.0) } else { 0 };
    let icon = if has_icon(page, row) { g.px(16.0) + g.px(8.0) } else { 0 };
    g.px(8.0) + g.px(4.0) + row.depth as i32 * g.px(22.0) + arrow + icon
}

impl App {
    // ---------------- боковая панель ----------------
    pub fn draw_nav(&self, g: &G, ui: &Ui, lay: &Lay) {
        let th = g.th;
        if !g.shown(lay.nav) {
            return;
        }
        g.fill(lay.nav, th.nav);
        let lit = motion::glow("menu", ui.hit == Hit::NavToggle, lay.nav_toggle);
        if lit > 0.0 {
            g.soft(lay.nav_toggle.inset(g.px(4.0)), g.px(12.0), th.nav.lerp(th.sel, lit));
        }
        g.glyph(lay.nav_toggle, '\u{E700}', th.text, false);
        // one highlight glides after the pointer, and the marker to the page that was chosen
        let pill = |r: &R| R::new(r.l + g.px(4.0), r.t + g.px(2.0), r.r - g.px(4.0), r.b - g.px(1.0));
        let over = lay.nav_items.iter().enumerate().find(|(i, _)| ui.hit == Hit::Nav(*i)).map(|(_, r)| pill(r));
        if let (Some((top, lit)), Some(first)) = (motion::follow("pages", over.map(|r| r.t as f32), lay.nav), lay.nav_items.first().map(pill)) {
            g.soft_at(first, top, top + first.h() as f32, g.px(12.0), th.nav.lerp(th.sel, lit * 0.6));
        }
        if let Some(at) = NAV.iter().position(|n| n.0 == ui.page).and_then(|i| lay.nav_items.get(i)).map(pill) {
            let (top, bottom) = motion::marker("page marker", at.t as f32, at.b as f32, lay.nav);
            g.soft_at(at, top, bottom, g.px(12.0), th.sel);
        }
        // the names fade in while the bar gets wider
        let (narrow, wide) = (g.px(NAV_W), g.px(NAV_W_OPEN));
        let open = ((lay.nav.w() - narrow) as f32 / (wide - narrow).max(1) as f32).clamp(0.0, 1.0);
        for (i, r) in lay.nav_items.iter().enumerate() {
            let (page, icon, label) = NAV[i];
            let r = &R { t: pill(r).t, b: pill(r).b, ..*r }; // in the middle of its highlight
            let sel = motion::glow(("page", i), page == ui.page, lay.nav_items[i]);
            g.glyph(R::new(r.l, r.t, r.l + narrow, r.b), icon, th.text.lerp(th.accent, sel), false);
            if open > 0.02 {
                let from = g.px(8.0 * (1.0 - open as f64));
                g.with_clip(lay.nav, || g.text(R::new(r.l + narrow - from, r.t, r.l + wide - g.px(8.0), r.b), label, Font::Ui, th.nav.lerp(th.text, open)));
            }
        }
    }

    // ---------------- шапка страницы ----------------
    pub fn draw_band(&self, g: &G, ui: &Ui, d: &Data, lay: &Lay) {
        let th = g.th;
        if !g.shown(lay.band) {
            return;
        }
        g.fill(lay.band, th.bg);
        g.text(lay.title, page_title(ui.page), Font::Title, th.text);
        if ui.page_has_search() {
            g.soft(lay.search, g.px(12.0), th.panel);
            g.glyph(R::new(lay.search.r - g.px(32.0), lay.search.t, lay.search.r - g.px(4.0), lay.search.b), '\u{E721}', th.dim, true);
        }
        for (r, btn, label, glyph) in &lay.buttons {
            let enabled = self.btn_enabled(ui, d, *btn);
            let hov = enabled && ui.hit == Hit::Button(*btn);
            let lit = motion::glow(("button", *btn as usize), hov, *r);
            if lit > 0.0 {
                g.soft(*r, g.px(12.0), th.bg.lerp(th.sel, lit));
            }
            let c = if enabled { th.text } else { th.dim.lerp(th.bg, 0.35) };
            // Centre the visible glyph and caption together at each DPI.
            let caption = !label.is_empty() && r.w() > g.px(ICON_BTN_W);
            let icon = g.small_icon_width(*glyph);
            let gap = g.px(8.0);
            let text = if caption { g.text_w(label, Font::Ui) } else { 0 };
            let x = r.l + (r.w() - icon - gap - text) / 2;
            let gr = if caption { R::new(x, r.t, x + icon, r.b) } else { *r };
            g.glyph(gr, *glyph, if enabled && *btn == Btn::Efficiency { Rgb(48, 209, 88) } else { c }, true);
            if caption {
                let left = gr.r + gap;
                let dy = g.px(1.0);
                g.text(R::new(left, r.t - dy, left + text + 1, r.b - dy), label, Font::Ui, c);
            }
        }
        g.hline(lay.band.l, lay.band.r, lay.band.b - 1, th.border);
    }

    // ---------------- таблица ----------------
    pub fn draw_table(&self, g: &G, ui: &Ui, d: &Data, lay: &Lay) {
        let th = g.th;
        let page = ui.page;
        let cols = columns(page);
        let xs = &lay.col_x;
        let area = lay.rows_area;

        // шапка
        let sort = ui.sort_of(page);
        for (i, &n) in lay.cols.iter().enumerate() {
            let c = &cols[n];
            let cell = R::new(xs[i], lay.header.t, xs[i + 1], lay.header.b);
            if !g.shown(cell) {
                continue;
            }
            let fill = c.metric.map(|m| heat(&th, agg_value(d, m), 100.0));
            let hov = ui.hit == Hit::Header(i);
            let back = match fill {
                Some(f) if sort.0 != n => if hov { f.lerp(th.text, 0.06) } else { f },
                _ if hov || sort.0 == n => if th.dark { th.heat1.lerp(th.bg, 0.45).lerp(fill.unwrap_or(th.bg), 0.5) } else { th.hover },
                _ => th.bg,
            };
            g.fill(cell, back);
            let dim = th.dim.readable_on(back, th.text);
            let inner = cell.inset(g.px(8.0));
            if let Some(m) = c.metric {
                let val = agg_text(d, m);
                if page == Page::Processes {
                    let top = R::new(inner.l, cell.t + g.px(8.0), inner.r, cell.t + g.px(32.0));
                    g.text_right(top, &val, Font::Big, th.text);
                    g.text_right(R::new(inner.l, cell.t + g.px(32.0), inner.r, cell.b - g.px(4.0)), c.title, Font::Small, dim);
                } else {
                    g.text_right(inner, c.title, Font::Semibold, th.text);
                }
            } else if c.align == Align::Right {
                g.text_right(R::new(inner.l, cell.t, inner.r, cell.b - if page == Page::Processes { g.px(4.0) } else { 0 }), c.title, if page == Page::Processes { Font::Small } else { Font::Semibold }, if page == Page::Processes { dim } else { th.text });
            } else {
                let lr = R::new(inner.l + if i == 0 { g.px(12.0) } else { 0 }, if page == Page::Processes { cell.b - g.px(28.0) } else { cell.t }, inner.r, cell.b - if page == Page::Processes { g.px(2.0) } else { 0 });
                g.text(lr, c.title, if page == Page::Processes { Font::Small } else { Font::Semibold }, if page == Page::Processes { dim } else { th.text });
            }
            if sort.0 == n {
                let ch = if sort.1 { '\u{E70D}' } else { '\u{E70E}' }; // стрелка вниз/вверх
                let ar = R::new(cell.l + (cell.w() - g.px(16.0)) / 2, cell.t + g.px(0.0), cell.l + (cell.w() + g.px(16.0)) / 2, cell.t + g.px(12.0));
                if c.metric.is_some() {
                    g.glyph(ar, ch, th.text, true);
                } else {
                    g.glyph(R::new(cell.r - g.px(24.0), cell.t, cell.r - g.px(4.0), cell.t + g.px(14.0)), ch, dim, true);
                }
            }
            if i > 0 {
                g.vline(cell.l, lay.header.t, lay.header.b, th.border);
            }
        }
        g.hline(lay.header.l, lay.header.r, lay.header.b - 1, th.border);
        // граница, под которой курсор (или которую тянут): тонкая линия акцентом
        if let Hit::ColResize(i) = ui.hit {
            if i < lay.col_x.len() {
                g.vline(lay.col_x[i] - 1, lay.header.t, lay.header.b, th.accent);
            }
        }
        // where the dragged column would land
        if let Some(x) = self.drop_line(ui, lay) {
            g.fill(R::new(x - g.px(2.0), lay.header.t, x + g.px(1.0), lay.header.b), th.accent);
        }

        // строки
        let row_h = g.px(ROW_H);
        g.clip(area);
        for i in looks::rows_shown(ui, area, row_h) {
            let (row, y) = (&ui.rows[i], area.t + i as i32 * row_h - ui.scroll as i32);
            if !g.shown(R::new(area.l, y, area.r, y + row_h)) {
                continue;
            }
            if row.header {
                // a section heading: the name over the whole row, no cells
                g.fill(R::new(area.l, y, area.r, y + row_h), th.bg);
                g.text(R::new(xs[0] + g.px(12.0), y, area.r, y + row_h), row.cells.first().map_or("", String::as_str), Font::Semibold, th.dim.lerp(th.text, 0.45));
                continue;
            }
            let selected = ui.sel.as_deref() == Some(row.key.as_str());
            let hovered = matches!(ui.hit, Hit::Row(j) | Hit::Chevron(j) if j == i);
            let place = R::new(area.l, y, area.r, y + row_h);
            let picked = motion::glow(("picked", &row.key), selected, place);
            let lit = motion::glow(("row", &row.key), hovered, place);
            let base = th.bg.lerp(th.hover, lit).lerp(th.sel, picked);
            g.fill(R::new(area.l, y, xs[lay.cols.len()].min(area.r), y + row_h), base);
            // a row that was only moved shows through beside the scroll bar: nothing but its last cell is touched
            let under = !g.shown(R::new(area.l, y, area.r - super::bar_w(|v| g.px(v)), y + row_h));
            for (i, &ci) in lay.cols.iter().enumerate().skip(if under { lay.cols.len().saturating_sub(1) } else { 0 }) {
                let c = &cols[ci];
                let cell = R::new(xs[i], y, xs[i + 1], y + row_h);
                if !g.shown(cell) {
                    continue;
                }
                let mut tc = th.text;
                if let Some(Some((v, scale))) = row.heat.get(ci) {
                    let h = heat(&th, *v, *scale);
                    let back = h.lerp(th.text, (0.04 * lit).max(0.07 * picked));
                    g.fill(cell, back);
                    if *v < 0.05 {
                        tc = th.dim.readable_on(back, th.text);
                    }
                }
                let text = row.cells.get(ci).map(String::as_str).unwrap_or("");
                let inner = R::new(cell.l + g.px(8.0), cell.t, cell.r - g.px(8.0), cell.b);
                if ci == 0 {
                    let mut x = inner.l + g.px(4.0) + row.depth as i32 * g.px(22.0);
                    if matches!(page, Page::Processes | Page::Users) {
                        if row.expandable {
                            g.glyph(R::new(x - g.px(4.0), y, x + g.px(14.0), y + row_h), if row.expanded { '\u{E70D}' } else { '\u{E76C}' }, th.dim, true);
                        }
                        x += g.px(18.0);
                    }
                    if has_icon(page, row) {
                        let sz = g.px(16.0);
                        let ico = row.icon_path.as_deref().and_then(|p| d.res.get(p)).map_or(0, |r| r.icon);
                        g.icon(if ico != 0 { ico } else { d.res.generic_icon }, x, y + (row_h - sz) / 2, sz);
                    }
                    g.text(R::new(cell.l + name_x(g, page, row), y, inner.r, y + row_h), text, Font::Ui, th.text);
                } else if page == Page::Processes && ci == cols.len() - 1 && row.sev > 0 {
                    let col = match row.sev {
                        3 => th.bad,
                        2 => th.warn,
                        _ => th.dim,
                    };
                    g.text(inner, text, Font::Ui, col.readable_on(base, th.text));
                } else if c.align == Align::Right {
                    g.text_right(inner, text, Font::Ui, tc);
                } else {
                    g.text(inner, text, Font::Ui, tc);
                }
            }
            for i in 1..if under { 0 } else { lay.cols.len() } {
                if cols[lay.cols[i]].metric.is_some() || cols[lay.cols[i - 1]].metric.is_some() {
                    g.vline(xs[i], y, y + row_h, th.border);
                }
            }
        }
        g.unclip();

        if ui.rows.is_empty() {
            let ticks = if page == Page::Startup { u32::from(d.startup.is_some()) } else { d.ticks }; // it has a reading of its own
            let msg = empty_table_msg(page, ticks, &ui.search);
            g.text_center(R::new(area.l, area.t + g.px(30.0), area.r, area.t + g.px(70.0)), msg, Font::Ui, th.dim);
        }

        // полоса прокрутки
        draw_vbar(g, lay.vbar, ui.rows.len() as f64 * row_h as f64, ui.scroll, ui.drag.is_some() || ui.hit == Hit::VBar);
    }

    // ---------------- «Что тормозит» ----------------
}

fn empty_table_msg(page: Page, ticks: u32, search: &str) -> &'static str {
    if !search.is_empty() {
        t!("Ничего не найдено", "Nothing found", ja: "見つかりません", pt: "Nada encontrado", zh: "未找到任何内容", es: "No se encontró nada", de: "Nichts gefunden", fr: "Aucun résultat", tr: "Bir şey bulunamadı", tw: "找不到任何項目", ko: "검색 결과가 없습니다", uk: "Нічого не знайдено", ar: "لم يتم العثور على شيء", pl: "Nic nie znaleziono")
    } else if ticks == 0 && matches!(page, Page::Processes | Page::Users | Page::Details | Page::Services | Page::Startup) {
        t!("Загрузка…", "Loading…", ja: "読み込み中…", pt: "Carregando…", zh: "加载中…", cs: "Načítání…", es: "Cargando…", de: "Wird geladen…", fr: "Chargement…", tr: "Yükleniyor…", tw: "載入中…", ko: "불러오는 중…", uk: "Завантаження…", ar: "جارٍ التحميل…", pl: "Ładowanie…")
    } else {
        t!("Нет данных", "No data", ar: "لا توجد بيانات", ja: "データなし", pt: "Sem dados", zh: "无数据", es: "Sin datos", de: "Keine Daten", fr: "Aucune donnée", tr: "Veri yok", tw: "無資料", uk: "Немає даних", pl: "Brak danych")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_table_msg_shows_loading_only_before_first_tick_on_live_pages() {
        for page in [Page::Processes, Page::Users, Page::Details, Page::Services, Page::Startup] {
            assert_eq!(empty_table_msg(page, 0, ""), "Загрузка…");
            assert_eq!(empty_table_msg(page, 1, ""), "Нет данных");
            assert_eq!(empty_table_msg(page, 0, "abc"), "Ничего не найдено");
            assert_eq!(empty_table_msg(page, 1, "abc"), "Ничего не найдено");
        }
        for page in [Page::History, Page::Rules, Page::Boost] {
            assert_eq!(empty_table_msg(page, 0, ""), "Нет данных");
            assert_eq!(empty_table_msg(page, 1, ""), "Нет данных");
            assert_eq!(empty_table_msg(page, 0, "abc"), "Ничего не найдено");
        }
    }

    #[test]
    fn initial_frame_before_first_tick_builds_every_page_safely() {
        let d = Data::new(crate::store::Settings::default());
        assert_eq!(d.ticks, 0);
        let expanded = std::collections::HashSet::new();
        for page in [Page::Processes, Page::Users, Page::Details, Page::Services] {
            let ctx = BuildCtx { page, search: "", expanded: &expanded, sort: default_sort(page) };
            assert!(build_rows(&d, &ctx).is_empty(), "{page:?}");
        }
        let boost = BuildCtx { page: Page::Boost, search: "", expanded: &expanded, sort: default_sort(Page::Boost) };
        assert!(!build_rows(&d, &boost).is_empty());
        for page in [Page::Startup, Page::History, Page::Rules] {
            let ctx = BuildCtx { page, search: "", expanded: &expanded, sort: default_sort(page) };
            let _ = build_rows(&d, &ctx);
        }
        let items = crate::draw::perf_items(&d);
        assert!(items.len() >= 2);
        assert!(!d.hints().is_empty());
    }
}
