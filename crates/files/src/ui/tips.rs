#![allow(unsafe_op_in_unsafe_fn)]
use super::*;

// ---------- toolbar tooltips ----------

pub(crate) const TIP_TIMER: usize = 5;
pub(crate) const TIP_DELAY: u32 = 450; // how long the pointer rests on a button before its tooltip shows
pub(crate) const TIP_GAP: i32 = 6;

/// Tooltip text of a toolbar element ("" = none), so every button says what it does.
pub(crate) fn tip_text(k: i32) -> &'static str {
    match k {
        BACK => t!("Назад", "Back", ar: "رجوع", ja: "戻る", pt: "Voltar", zh: "后退", es: "Atrás", de: "Zurück", fr: "Précédent", tr: "Geri", tw: "上一頁", uk: "Назад", pl: "Wstecz"),
        FWD => t!("Вперёд", "Forward", ar: "إلى الأمام", ja: "進む", pt: "Avançar", zh: "前进", es: "Adelante", de: "Vorwärts", fr: "Suivant", tr: "İleri", tw: "下一頁", uk: "Уперед", pl: "Dalej"),
        UP => t!("Вверх", "Up", ar: "إلى الأعلى", ja: "上へ", pt: "Acima", zh: "向上一级", es: "Subir", de: "Nach oben", fr: "Monter", tr: "Yukarı", tw: "上一層", uk: "Угору", pl: "W górę"),
        RELOAD => t!("Обновить", "Refresh", ar: "التحديث", ja: "最新の情報に更新", pt: "Atualizar", zh: "刷新", es: "Actualizar", de: "Aktualisieren", fr: "Actualiser", tr: "Yenile", tw: "重新整理", uk: "Оновити", pl: "Odśwież"),
        NEW => new_label(),
        SEARCH => t!("Поиск", "Search", ar: "البحث", ja: "検索", pt: "Pesquisar", zh: "搜索", es: "Buscar", de: "Suchen", fr: "Rechercher", tr: "Ara", tw: "搜尋", uk: "Пошук", pl: "Szukaj"),
        VIEW => viewmode::title(),
        MORE => t!("Меню папки", "Folder menu", ja: "フォルダー メニュー", pt: "Menu da pasta", zh: "文件夹菜单", es: "Menú de carpeta", de: "Ordner-Menü", fr: "Menu du dossier", tr: "Klasör menüsü", tw: "資料夾功能表", uk: "Меню теки", ar: "قائمة المجلد", pl: "Menu folderu"),
        SCOPE => t!("Область поиска (нажмите для смены)", "Search scope (click to switch)", ja: "検索範囲（クリックして切替）", pt: "Escopo da pesquisa (clique para alternar)", zh: "搜索范围（点击切换）", es: "Ámbito de búsqueda (clic para cambiar)", de: "Suchbereich (Klick zum Wechseln)", fr: "Portée de recherche (cliquer pour changer)", tr: "Arama kapsamı (değiştirmek için tıklayın)", tw: "搜尋範圍（按一下即可切換）", ko: "검색 범위 (클릭하여 전환)", uk: "Область пошуку (натисніть для зміни)", ar: "نطاق البحث (انقر للتبديل)", pl: "Zakres wyszukiwania (kliknij, aby zmienić)"),
        SIDE => t!("Панель сведений", "Details pane", ja: "詳細ウィンドウ", pt: "Painel de detalhes", zh: "详细信息窗格", es: "Panel de detalles", de: "Detailbereich", fr: "Volet Détails", tr: "Ayrıntılar bölmesi", tw: "詳細資料窗格", ko: "세부 정보 창", uk: "Панель відомостей", ar: "جزء التفاصيل", pl: "Okienko szczegółów"),
        TABS_PREV => t!("Предыдущие вкладки", "Previous tabs", ar: "علامات التبويب السابقة", ja: "前のタブ", pt: "Guias anteriores", zh: "前面的标签页", cs: "Předchozí karty", es: "Pestañas anteriores", de: "Vorherige Tabs", fr: "Onglets précédents", tr: "Önceki sekmeler", tw: "較早的分頁", ko: "이전 탭", uk: "Попередні вкладки", pl: "Poprzednie karty"),
        TABS_NEXT => t!("Следующие вкладки", "Next tabs", ar: "علامات التبويب التالية", ja: "次のタブ", pt: "Próximas guias", zh: "后面的标签页", cs: "Další karty", es: "Pestañas siguientes", de: "Nächste Tabs", fr: "Onglets suivants", tr: "Sonraki sekmeler", tw: "後續的分頁", ko: "다음 탭", uk: "Наступні вкладки", pl: "Następne karty"),
        PLUS => t!("Новая вкладка", "New tab", ja: "新しいタブ", pt: "Nova guia", zh: "新建标签页", es: "Nueva pestaña", de: "Neuer Tab", fr: "Nouvel onglet", tr: "Yeni sekme", tw: "新增分頁", uk: "Нова вкладка", ar: "علامة تبويب جديدة", pl: "Nowa karta"),
        k if (CMD..CMD_END).contains(&k) => [
            t!("Вырезать", "Cut", ar: "قص", ja: "切り取り", pt: "Recortar", zh: "剪切", es: "Cortar", de: "Ausschneiden", fr: "Couper", tw: "剪下", uk: "Вирізати", pl: "Wytnij"),
            t!("Копировать", "Copy", ar: "نسخ", ja: "コピー", pt: "Copiar", zh: "复制", es: "Copiar", de: "Kopieren", fr: "Copier", tr: "Kopyala", tw: "複製", uk: "Копіювати", pl: "Kopiuj"),
            t!("Вставить", "Paste", ar: "لصق", ja: "貼り付け", pt: "Colar", zh: "粘贴", es: "Pegar", de: "Einfügen", fr: "Coller", tr: "Yapıştır", tw: "貼上", uk: "Вставити", pl: "Wklej"),
            t!("Переименовать", "Rename", ar: "إعادة تسمية", ja: "名前の変更", pt: "Renomear", zh: "重命名", es: "Cambiar nombre", de: "Umbenennen", fr: "Renommer", tr: "Yeniden adlandır", tw: "重新命名", ko: "이름 바꾸기", uk: "Перейменувати", pl: "Zmień nazwę"),
            t!("Удалить", "Delete", ar: "حذف", ja: "削除", pt: "Excluir", zh: "删除", es: "Eliminar", de: "Löschen", fr: "Supprimer", tr: "Sil", tw: "刪除", uk: "Видалити", pl: "Usuń"),
            ps_label(),
            ps_admin_label(),
        ][(k - CMD) as usize],
        _ => "",
    }
}

/// The tooltip of element `k`: a tab says which folder it is, its name is often cut or the same as another tab's.
pub(crate) fn tip_of(k: i32) -> String {
    let dir = usize::try_from(k - TAB).ok().filter(|_| k < CLOSE).and_then(|i| ST.with(|c| c.try_borrow().ok().and_then(|st| st.tabs.get(i).map(|t| t.dir.clone()))));
    dir.map_or_else(|| tip_text(k).to_owned(), |d| if d.is_absolute() { d.display().to_string() } else { String::new() }) // This PC and a phone have no path
}

/// The box of toolbar element `k` in the chrome's client coordinates.
pub(crate) fn key_rect(l: &Layout, k: i32) -> Option<RECT> {
    match k {
        BACK => Some(l.back), FWD => Some(l.fwd), UP => Some(l.up), RELOAD => Some(l.reload), NEW => Some(l.new),
        SEARCH => Some(l.search), VIEW => Some(l.view), SIDE => Some(l.side), MORE => Some(l.more),
        TABS_PREV => (l.tabs_prev.right > l.tabs_prev.left).then_some(l.tabs_prev),
        TABS_NEXT => (l.tabs_next.right > l.tabs_next.left).then_some(l.tabs_next),
        PLUS => (l.plus.right > l.plus.left).then_some(l.plus),
        SCOPE => { let r = SCOPE_RECT.get(); (r.right > r.left).then_some(r) }
        k if (CMD..CMD_END).contains(&k) => l.cmds.get((k - CMD) as usize).copied(),
        k if (TAB..CLOSE).contains(&k) => l.tabs.get((k - TAB) as usize).copied().filter(|r| r.right > r.left),
        _ => None,
    }
}

/// Top-left of a `w` x `h` tooltip centered under the screen rect `anchor`, inside `area` (the monitor's work area).
/// Below the button; above it when there is no room below.
pub(crate) fn tip_pos(anchor: RECT, (tw, th): (i32, i32), area: RECT, gap: i32) -> (i32, i32) {
    let x = (anchor.left + (anchor.right - anchor.left - tw) / 2).min(area.right - tw).max(area.left);
    let y = if anchor.bottom + gap + th <= area.bottom { anchor.bottom + gap } else { (anchor.top - gap - th).max(area.top) };
    (x, y)
}

/// The window of the tooltip. Its picture is put there whole, with an edge of its own: a window cut out by Windows has jagged corners.
unsafe fn tip_window(hwnd: HWND) -> HWND {
    let mut tw = TIPWND.get() as HWND;
    if tw.is_null() || IsWindow(tw) == 0 { // it goes with the window it was made for
        let inst = GetModuleHandleW(ptr::null());
        let class = w("RxTip");
        let wc = WNDCLASSW { lpfnWndProc: Some(DefWindowProcW), hInstance: inst, lpszClassName: class.as_ptr(), ..std::mem::zeroed() };
        RegisterClassW(&wc);
        tw = CreateWindowExW(WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT | WS_EX_LAYERED, class.as_ptr(), ptr::null(), WS_POPUP, 0, 0, 1, 1, GetAncestor(hwnd, GA_ROOT), ptr::null_mut(), inst, ptr::null());
        TIPWND.set(tw as isize);
    }
    tw
}

/// The font of the text in `TIPTEXT`. The name of an icon is larger and half bold, as it stands on the wallpaper among other
/// names; `font` makes nothing bolder than normal.
unsafe fn face() -> isize {
    if !TIPNAME.get() { return font(12, 400, ui_face()); }
    CreateFontW(-sc(13), 0, 0, 0, 600, 0, 0, 0, 1, 0, 0, 5, 0, w(ui_face()).as_ptr()) as isize
}

/// How large the tooltip with `text` is, in the font it is painted with. `widest`: where its lines are broken, if they are.
unsafe fn tip_size(tw: HWND, text: &str, widest: Option<i32>) -> (i32, i32) {
    let dc = GetDC(tw);
    let f = face() as HFONT;
    let of = SelectObject(dc, f);
    let mut tr = rc(0, 0, widest.unwrap_or(0), 0);
    DrawTextW(dc, w(text).as_ptr(), -1, &mut tr, DT_CALCRECT | DT_NOPREFIX | if widest.is_some() { DT_WORDBREAK | DT_EDITCONTROL } else { DT_SINGLELINE });
    SelectObject(dc, of);
    DeleteObject(f);
    ReleaseDC(tw, dc);
    (tr.right + sc(20), tr.bottom + sc(10))
}

/// The tip follows the current style, so its label stays readable in dark and light themes.
unsafe fn tip_picture(tw: HWND, at: POINT, size: (i32, i32)) {
    let (tip_w, tip_h) = size;
    menu::ghost::canvas(tip_w, tip_h, |dc, bits| {
        fill(dc, rc(0, 0, tip_w, tip_h), pal().bg, 0);
        let f = face() as HFONT;
        let of = SelectObject(dc, f);
        SetBkMode(dc, TRANSPARENT as i32);
        SetTextColor(dc, pal().text);
        let mut tr = rc(sc(10), sc(5), tip_w - sc(9), tip_h - sc(5));
        TIPTEXT.with_borrow(|s| { DrawTextW(dc, w(s).as_ptr(), -1, &mut tr, DT_LEFT | DT_NOPREFIX | DT_WORDBREAK | DT_EDITCONTROL); });
        SelectObject(dc, of);
        DeleteObject(f);
        GdiFlush();
        let line = pal().line;
        let line = (line & 255) << 16 | line & 0xFF00 | line >> 16 & 255;
        menu::ghost::cut(bits, tip_w, if winrust_common::style::style().square() { 0.0 } else { sc(6) as f32 }, Some(line));
        menu::ghost::put(tw, dc, at, size, 255);
    });
}

pub(crate) unsafe fn hide_tip(hwnd: HWND) {
    KillTimer(hwnd, TIP_TIMER);
    let tw = TIPWND.get() as HWND;
    if !tw.is_null() && IsWindowVisible(tw) != 0 { ShowWindow(tw, SW_HIDE); }
}

/// Shows the tooltip of toolbar element `k` right under its button.
pub(crate) unsafe fn show_tip(hwnd: HWND, k: i32) {
    let text = tip_of(k);
    if text.is_empty() { return; }
    let mut cr: RECT = std::mem::zeroed();
    GetClientRect(hwnd, &mut cr);
    let l = layout(cr.right, ST.with(|c| c.try_borrow().map_or(1, |s| s.tabs.len())));
    let Some(r) = key_rect(&l, k) else { return };
    let tw = tip_window(hwnd);
    if tw.is_null() { return; }
    let (t_w, t_h) = { TIPNAME.set(false); tip_size(tw, &text, None) };
    let mut at = POINT { x: r.left, y: r.top };
    ClientToScreen(hwnd, &mut at);
    let bw = r.right - r.left;
    let anchor = rc(at.x, at.y, at.x + bw, at.y + (r.bottom - r.top));
    let mut mi: MONITORINFO = std::mem::zeroed();
    mi.cbSize = size_of::<MONITORINFO>() as u32;
    let area = if GetMonitorInfoW(MonitorFromPoint(POINT { x: at.x + bw / 2, y: at.y }, MONITOR_DEFAULTTONEAREST), &mut mi) != 0 {
        mi.rcWork
    } else {
        rc(0, 0, GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN))
    };
    let (x, y) = tip_pos(anchor, (t_w, t_h), area, sc(TIP_GAP));
    TIPTEXT.replace(text);
    tip_picture(tw, POINT { x, y }, (t_w, t_h));
    SetWindowPos(tw, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOACTIVATE | SWP_SHOWWINDOW | SWP_NOMOVE | SWP_NOSIZE);
}

/// Where the whole name of an icon stands: over the cut one, which is in the middle of `over`, and inside `area`.
pub(crate) fn name_pos(over: RECT, (tw, th): (i32, i32), area: RECT) -> (i32, i32) {
    let x = ((over.left + over.right - tw) / 2).min(area.right - tw).max(area.left);
    (x, over.top.min(area.bottom - th).max(area.top))
}

/// The list shows a name that is cut whole, in a box of Windows: always light, its text grey. Windows still says when and
/// where; what is seen is our tooltip, and its own box goes off the screen before it shows (made invisible, it fades itself
/// in again). Call it once the list has put the box in its place. The desktop has no such box: `desk_alpha::hover`. True: the box is to stay where it is now.
pub(crate) unsafe fn name_tip(list: HWND, nm: &NMHDR) -> bool {
    let theirs = SendMessageW(list, LVM_GETTOOLTIPS, 0, 0) as HWND;
    if theirs.is_null() || nm.hwndFrom != theirs { return false; }
    if nm.code == TTN_POP { hide_name(); }
    if nm.code != TTN_SHOW { return false; }
    let mut buf = vec![0u16; 2048];
    let n = GetWindowTextW(theirs, buf.as_mut_ptr(), buf.len() as i32);
    let text = String::from_utf16_lossy(&buf[..n.max(0) as usize]);
    let mut over = rc(0, 0, 0, 0);
    GetWindowRect(theirs, &mut over);
    if text.is_empty() || !show_name(list, over, text) { return false; }
    SetWindowPos(theirs, ptr::null_mut(), -32000, -32000, 0, 0, SWP_NOACTIVATE | SWP_NOSIZE | SWP_NOZORDER);
    true
}

/// Shows the whole name `text` of an icon of `list`, whose cut name is at `over` on the screen.
pub(crate) unsafe fn show_name(list: HWND, over: RECT, text: String) -> bool {
    let tw = tip_window(list);
    if tw.is_null() { return false; }
    TIPNAME.set(true);
    let size = tip_size(tw, &text, Some(sc(300)));
    let mut mi: MONITORINFO = std::mem::zeroed();
    mi.cbSize = size_of::<MONITORINFO>() as u32;
    GetMonitorInfoW(MonitorFromRect(&over, MONITOR_DEFAULTTONEAREST), &mut mi);
    let (x, y) = name_pos(over, size, mi.rcWork);
    TIPTEXT.replace(text);
    tip_picture(tw, POINT { x, y }, size);
    // Its owner stays where it is: the desktop would be put in order anew with every name, and the fences on it flicker.
    SetWindowPos(tw, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOACTIVATE | SWP_SHOWWINDOW | SWP_NOMOVE | SWP_NOSIZE | SWP_NOOWNERZORDER);
    true
}

pub(crate) unsafe fn hide_name() {
    let tw = TIPWND.get() as HWND;
    if !TIPNAME.get() || tw.is_null() || IsWindowVisible(tw) == 0 { return; }
    SetWindowPos(tw, ptr::null_mut(), 0, 0, 0, 0, SWP_NOACTIVATE | SWP_HIDEWINDOW | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOOWNERZORDER);
}

/// A notice of the box with the whole name, in the window procedure of a list.
pub(crate) unsafe fn name_notice(list: HWND, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let result = windows_sys::Win32::UI::Shell::DefSubclassProc(list, WM_NOTIFY, wp, lp); // the list puts the box over the name
    if name_tip(list, &*(lp as *const NMHDR)) { 1 } else { result }
}

/// Floating hint that follows the pointer while a dragged tab is outside the tab bar.
pub(crate) unsafe fn show_drag_hint(hwnd: HWND, x: i32, y: i32, text: &str) {
    let tw = tip_window(hwnd);
    if tw.is_null() { return; }
    let fresh = TIPNAME.replace(false) | TIPTEXT.with_borrow(|s| s.as_str() != text);
    if fresh {
        let size = tip_size(tw, text, None);
        TIPSIZE.set(size);
        TIPTEXT.replace(text.to_owned());
        let mut r = rc(0, 0, 0, 0);
        GetWindowRect(tw, &mut r);
        tip_picture(tw, POINT { x: r.left, y: r.top }, size);
    }
    let (t_w, t_h) = TIPSIZE.get();
    let mut pt = POINT { x, y };
    ClientToScreen(hwnd, &mut pt);
    let mut mi: MONITORINFO = std::mem::zeroed();
    mi.cbSize = size_of::<MONITORINFO>() as u32;
    let area = if GetMonitorInfoW(MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST), &mut mi) != 0 {
        mi.rcWork
    } else {
        rc(0, 0, GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN))
    };
    let px = (pt.x + sc(16)).clamp(area.left, (area.right - t_w).max(area.left));
    let py = if pt.y + sc(18) + t_h <= area.bottom { pt.y + sc(18) } else { (pt.y - t_h - sc(12)).max(area.top) };
    SetWindowPos(tw, HWND_TOPMOST, px, py, t_w, t_h, SWP_NOACTIVATE | SWP_SHOWWINDOW);
}

/// Hides the toolbar tooltip now (the window went inactive while the pointer still rested on a button).
pub unsafe fn dismiss_tip() {
    let tab = ST.with(|c| c.try_borrow().map_or(ptr::null_mut(), |s| s.tab));
    if !tab.is_null() { hide_tip(tab); }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::UI::Shell::SetWindowSubclass;

    unsafe fn rc_of(h: HWND) -> (i32, i32, i32, i32) {
        let mut r = rc(0, 0, 0, 0);
        GetWindowRect(h, &mut r);
        (r.left, r.top, r.right, r.bottom)
    }

    #[test]
    fn the_whole_name_stands_over_the_cut_one_and_on_the_screen() {
        let area = rc(0, 0, 1000, 800);
        assert_eq!(name_pos(rc(100, 200, 180, 230), (120, 40), area), (80, 200));
        assert_eq!(name_pos(rc(0, 200, 80, 230), (120, 40), area), (0, 200));
        assert_eq!(name_pos(rc(940, 780, 1000, 800), (120, 40), area), (880, 760));
    }

    /// On a desktop nobody sees: what the box of a window's list does when it shows itself.
    #[test]
    fn a_cut_name_of_a_window_is_shown_in_our_tooltip() {
        on_hidden_desktop(|| unsafe {
            let root = CreateWindowExW(0, w("Static").as_ptr(), ptr::null(), WS_POPUP | WS_VISIBLE, 0, 0, 600, 400, ptr::null_mut(), ptr::null_mut(), ptr::null_mut(), ptr::null());
            let list = CreateWindowExW(0, w("SysListView32").as_ptr(), ptr::null(), WS_CHILD | WS_VISIBLE | LVS_ICON | LVS_SHAREIMAGELISTS, 0, 0, 600, 400, root, ptr::null_mut(), ptr::null_mut(), ptr::null());
            SetWindowSubclass(list, Some(list_sub), 1, 0);
            let name = w("Host profile with a name that is much too long for an icon - Airbnb.html");
            let theirs = SendMessageW(list, LVM_GETTOOLTIPS, 0, 0) as HWND;
            // Without a mouse it is told to show itself, and what the name is.
            let mut tool: TTTOOLINFOW = std::mem::zeroed();
            tool.cbSize = size_of::<TTTOOLINFOW>() as u32;
            assert!(SendMessageW(theirs, TTM_ENUMTOOLSW, 0, &mut tool as *mut _ as isize) != 0);
            tool.uFlags |= TTF_TRACK | TTF_ABSOLUTE;
            tool.lpszText = name.as_ptr() as *mut u16;
            SendMessageW(theirs, TTM_SETTOOLINFOW, 0, &tool as *const _ as isize);
            SendMessageW(theirs, TTM_TRACKPOSITION, 0, (20 << 16 | 30) as isize);
            let mut first = None;
            for _ in 0..2 { // the second time the box comes from off the screen
                SendMessageW(theirs, TTM_TRACKACTIVATE, 1, &tool as *const _ as isize);
                let ours = TIPWND.get() as HWND;
                assert!(!ours.is_null() && IsWindowVisible(ours) != 0);
                assert!(TIPTEXT.with_borrow(|t| t.contains("Airbnb.html")));
                let began = std::time::Instant::now();
                while began.elapsed().as_millis() < 400 { // theirs stays unseen, also once it has had the time to put itself right
                    let mut m: MSG = std::mem::zeroed();
                    while PeekMessageW(&mut m, ptr::null_mut(), 0, 0, PM_REMOVE) != 0 { DispatchMessageW(&m); }
                    let at = rc_of(theirs);
                    assert!(at.2 < -9000 && at.3 < -9000, "theirs is at {at:?}");
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
                let at = rc_of(ours);
                assert_eq!(*first.get_or_insert(at), at);
                SendMessageW(theirs, TTM_TRACKACTIVATE, 0, &tool as *const _ as isize);
                assert_eq!(IsWindowVisible(ours), 0);
            }
            DestroyWindow(root);
        });
    }
}

/// Runs a test on a desktop that nobody sees.
#[cfg(test)]
pub(crate) fn on_hidden_desktop(run: impl FnOnce() + Send + 'static) {
    #[link(name = "user32")]
    unsafe extern "system" {
        fn CreateDesktopW(name: *const u16, a: *const u16, b: *const u8, flags: u32, access: u32, s: *const u8) -> HWND;
        fn SetThreadDesktop(d: HWND) -> i32;
    }
    static TURN: std::sync::Mutex<u32> = std::sync::Mutex::new(0); // one at a time, each on its own
    let mut turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
    *turn += 1;
    let name = format!("rx-tip-{}-{turn}", std::process::id());
    std::thread::spawn(move || {
        unsafe {
            let desk = CreateDesktopW(w(&name).as_ptr(), ptr::null(), ptr::null(), 0, 0x1000_0000, ptr::null());
            assert!(!desk.is_null() && SetThreadDesktop(desk) != 0);
        }
        run();
    }).join().unwrap();
}
