//! The desktop of Windows with our menu. The icons, their places and the wallpaper stay Explorer's; the bar sends a right
//! click there, and Ctrl+V, to this process. A window nobody sees shows the Desktop folder, so that whatever a menu does
//! works as in any window of ours: copying, its progress, packing, deleting. It ends by itself when nothing is left to do.
#![allow(unsafe_op_in_unsafe_fn)]
use super::*;
use std::time::{Duration, Instant};
use std::cell::Cell;
use windows::core::{GUID, Interface};
use windows::Win32::Foundation::{POINT as Point, PROPERTYKEY};
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance, CoTaskMemFree, IServiceProvider};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::{AccessibleObjectFromWindow, IAccessible};
use windows::Win32::UI::Shell::{FOLDERFLAGS, FVM_ICON, FWF_AUTOARRANGE, FWF_NOICONS, FWF_SNAPTOGRID, IFolderView2, IShellBrowser, IShellItem, IShellItemArray, IShellView, IShellWindows, SID_STopLevelBrowser, SIGDN_DESKTOPABSOLUTEPARSING as SIGDN_ADDRESS, SIGDN_FILESYSPATH, SORTCOLUMN, SORT_ASCENDING, SORT_DESCENDING, SVGIO_ALLVIEW, SVGIO_SELECTION, SVSI_DESELECTOTHERS, SVSI_EDIT, SVSI_ENSUREVISIBLE, SVSI_FOCUSED, SVSI_POSITIONITEM, SVSI_SELECT, SWC_DESKTOP, SWFO_NEEDDISPATCH, ShellWindows};

mod special;

pub(crate) const ARG: &str = "--on-desktop";
const CLASS: &str = "SmoothDeskHost";
const STAYS: Duration = Duration::from_secs(300); // without the bar; with it, for as long as the bar is there
const FRESH: Duration = Duration::from_secs(1800); // how long the entries of other programs are good for
static ON: AtomicBool = AtomicBool::new(false);
thread_local! {
    static LAST: Cell<Option<Instant>> = const { Cell::new(None) };
    static BAR: Cell<HWND> = const { Cell::new(ptr::null_mut()) };
    /// The entries of other programs for the next menu. Asking for them is most of what a menu takes.
    static READY: std::cell::RefCell<Option<(sh::DeskExtras, Instant)>> = const { std::cell::RefCell::new(None) };
    static NEXT: Cell<Option<(WPARAM, LPARAM)>> = const { Cell::new(None) };
    static WARMING: Cell<bool> = const { Cell::new(false) };
    static BUSY: Cell<bool> = const { Cell::new(false) };
    static LATE: Cell<Option<u32>> = const { Cell::new(None) };
}

/// Is this the process behind the desktop?
pub(crate) fn on() -> bool { ON.load(Relaxed) }
pub(crate) fn asked() -> bool { winrust_common::launch::args().nth(1).as_deref() == Some(ARG) }
pub(crate) fn dir() -> PathBuf { sh::desktop_dirs().into_iter().next().unwrap_or_default() }

/// The window behind it, never shown. What it was started for comes first.
pub(crate) unsafe fn start(inst: HINSTANCE) -> HWND {
    ON.store(true, Relaxed);
    let class = w(CLASS);
    RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(proc), hInstance: inst, lpszClassName: class.as_ptr(), ..std::mem::zeroed() });
    let h = CreateWindowExW(WS_EX_TOOLWINDOW, class.as_ptr(), ptr::null(), WS_POPUP | WS_CLIPCHILDREN, 0, 0, 800, 600, 0 as _, 0 as _, inst, ptr::null());
    LAST.set(Some(Instant::now()));
    windows_sys::Win32::UI::Shell::SetWindowSubclass(h, Some(message), 1, 0);
    BAR.set(FindWindowW(w("SmoothShellHost").as_ptr(), ptr::null()));
    SetTimer(h, 0x5D, 3000, Some(tick));
    let a: Vec<i32> = winrust_common::launch::args().skip(2).filter_map(|a| a.parse().ok()).collect();
    if let [what, x, y] = a[..] { PostMessageW(h, asks(), what as usize, ((y as u16 as u32) << 16 | x as u16 as u32) as isize); }
    h
}
fn asks() -> u32 { unsafe { RegisterWindowMessageW(w("SmoothOnDesktop").as_ptr()) } }

unsafe extern "system" fn message(h: HWND, m: u32, wp: WPARAM, lp: LPARAM, _: usize, _: usize) -> LRESULT {
    static ASKS: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    if m == *ASKS.get_or_init(asks) {
        if BUSY.replace(true) {
            if wp == 5 { LATE.set(Some(lp as u32)); return 0; } // the key was let go before the card was there
            // A click elsewhere while the menu is open: it closes, and opens there.
            let mut g = GUITHREADINFO { cbSize: size_of::<GUITHREADINFO>() as u32, ..std::mem::zeroed() };
            if WARMING.get() { NEXT.set(Some((wp, lp))); SetPropW(h, w("SmoothTaken").as_ptr(), 1 as _); } else if GetGUIThreadInfo(windows_sys::Win32::System::Threading::GetCurrentThreadId(), &mut g) != 0 && g.flags & GUI_INMENUMODE != 0 {
                NEXT.set(Some((wp, lp)));
                EndMenu();
            }
            return 0;
        }
        let mut now = Some((wp, lp));
        while let Some((what, p)) = now {
            // The bar waits for this. Without it, it takes the click elsewhere and marks this window.
            if !GetPropW(h, w("SmoothGivenUp").as_ptr()).is_null() { break; }
            SetPropW(h, w("SmoothTaken").as_ptr(), (p as u32 as usize + 1) as _);
            let at = POINT { x: p as u16 as i16 as i32, y: (p >> 16) as u16 as i16 as i32 };
            match what { 0 => prepare(h), 1 => menu(h, Some(at)), 2 => menu(h, None), 3 => paste_here(h, &dir()), 4 => { LATE.set(None); look::release(); if let Some(p) = picked() { look::show(h, &p); } } 5 => look::let_go(p as u32), 6 => { look::release(); look::close(); }, _ => {} }
            if let Some(held) = LATE.take() { look::let_go(held); }
            now = NEXT.take();
            if now.is_none() && READY.with_borrow(Option::is_none) {
                prepare(h);
                now = NEXT.take();
            }
        }
        LAST.set(Some(Instant::now()));
        BUSY.set(false);
        return 0;
    }
    windows_sys::Win32::UI::Shell::DefSubclassProc(h, m, wp, lp)
}

/// Until it is done, the bar waits longer for an answer.
unsafe fn prepare(h: HWND) {
    WARMING.set(true);
    SetPropW(h, w("SmoothWarming").as_ptr(), 1 as _);
    let it = sh::DeskExtras::query(h).map(|x| (x, Instant::now()));
    READY.set(it);
    RemovePropW(h, w("SmoothWarming").as_ptr());
    WARMING.set(false);
}

/// Nothing to do for a while, nothing on the screen: it is over. What was copied stays on the clipboard.
unsafe extern "system" fn tick(h: HWND, _: u32, _: usize, _: u32) {
    if BUSY.get() || jobs::busy() || shown() { return LAST.set(Some(Instant::now())); }
    let bar = BAR.get();
    let over = if bar.is_null() { LAST.get().is_some_and(|t| t.elapsed() > STAYS) } else { IsWindow(bar) == 0 };
    if over || !GetPropW(h, w("SmoothGivenUp").as_ptr()).is_null() {
        let _ = sh::when_free(|| windows::Win32::System::Ole::OleFlushClipboard());
        PostQuitMessage(0);
    }
}
/// The end of this process, at once. In an ordinary one, Windows lets go of what is left of the Shell when no other thread
/// lives any more, and that can wait forever: the window stayed behind and took every click on the desktop.
pub(crate) unsafe fn leave() -> ! {
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, TerminateProcess};
    TerminateProcess(GetCurrentProcess(), 0);
    std::process::abort()
}
unsafe fn shown() -> bool {
    unsafe extern "system" fn each(h: HWND, found: LPARAM) -> i32 {
        let mut pid = 0;
        GetWindowThreadProcessId(h, &mut pid);
        if pid == std::process::id() && IsWindowVisible(h) != 0 { *(found as *mut bool) = true; return 0; }
        1
    }
    let mut found = false;
    EnumWindows(Some(each), &mut found as *mut bool as isize);
    found
}

/// Explorer's view of the desktop.
struct Desk { view: IFolderView2, list: HWND }
unsafe fn desk_view() -> windows::core::Result<Desk> {
    let sw: IShellWindows = CoCreateInstance(&ShellWindows, None, CLSCTX_ALL)?;
    let mut h = 0;
    let d = sw.FindWindowSW(&VARIANT::from(0i32), &VARIANT::default(), SWC_DESKTOP, &mut h, SWFO_NEEDDISPATCH)?;
    let browser: IShellBrowser = d.cast::<IServiceProvider>()?.QueryService(&SID_STopLevelBrowser)?;
    let view = browser.QueryActiveShellView()?;
    let def = view.GetWindow()?;
    let list = FindWindowExW(def.0 as _, ptr::null_mut(), w("SysListView32").as_ptr(), ptr::null());
    Ok(Desk { view: view.cast()?, list: if list.is_null() { def.0 as _ } else { list } })
}
/// The window of the icons, found without asking Explorer.
unsafe fn desk_list() -> Option<HWND> {
    unsafe extern "system" fn each(h: HWND, found: LPARAM) -> i32 {
        let view = FindWindowExW(h, ptr::null_mut(), w("SHELLDLL_DefView").as_ptr(), ptr::null());
        if view.is_null() { return 1; }
        *(found as *mut HWND) = FindWindowExW(view, ptr::null_mut(), w("SysListView32").as_ptr(), ptr::null());
        0
    }
    let mut found: HWND = ptr::null_mut();
    EnumWindows(Some(each), &mut found as *mut HWND as isize);
    (!found.is_null()).then_some(found)
}
impl Desk {
    /// The icon at a point of the screen.
    unsafe fn at(&self, p: POINT) -> Option<i32> {
        let mut a: *mut std::ffi::c_void = ptr::null_mut();
        AccessibleObjectFromWindow(windows::Win32::Foundation::HWND(self.list as _), OBJID_CLIENT as u32, &IAccessible::IID, &mut a).ok()?;
        let i = i32::try_from(&IAccessible::from_raw(a).accHitTest(p.x, p.y).ok()?).ok()?;
        (i > 0 && i <= self.view.ItemCount(SVGIO_ALLVIEW).ok()?).then_some(i - 1)
    }
    unsafe fn pick(&self, i: Option<i32>) {
        let Some(i) = i else { let _ = self.view.SelectItem(-1, SVSI_DESELECTOTHERS.0 as u32); return };
        let id: windows::core::Result<_> = self.view.Item(i);
        let Ok(id) = id else { return };
        let state = self.view.GetSelectionState(id).unwrap_or(0);
        CoTaskMemFree(Some(id as *const _));
        if state & SVSI_SELECT.0 as u32 == 0 { let _ = self.view.SelectItem(i, (SVSI_SELECT.0 | SVSI_DESELECTOTHERS.0 | SVSI_FOCUSED.0) as u32); }
    }
    /// The selected files. None: something among them is no file, like the Recycle Bin.
    unsafe fn selected(&self) -> Option<Vec<PathBuf>> {
        let Ok(items) = self.view.Items::<IShellItemArray>(SVGIO_SELECTION) else { return Some(vec![]) };
        (0..items.GetCount().ok()?).map(|i| path_of(&items.GetItemAt(i).ok()?)).collect()
    }
    unsafe fn find(&self, path: &Path) -> Option<i32> {
        (0..self.view.ItemCount(SVGIO_ALLVIEW).ok()?).find(|&i| self.view.GetItem::<IShellItem>(i).ok().and_then(|s| path_of(&s)).is_some_and(|p| p == path))
    }
    /// Typing its name begins, on the desktop itself.
    unsafe fn rename(&self, i: i32) {
        winrust_common::fg::force(GetAncestor(self.list, GA_ROOT));
        SetForegroundWindow(GetAncestor(self.list, GA_ROOT));
        let _ = self.view.SelectItem(i, (SVSI_SELECT.0 | SVSI_DESELECTOTHERS.0 | SVSI_FOCUSED.0 | SVSI_ENSUREVISIBLE.0 | SVSI_EDIT.0) as u32);
    }
    /// The menu of Windows, for what we have none for.
    unsafe fn windows_menu(&self, at: POINT) {
        SetForegroundWindow(GetAncestor(self.list, GA_ROOT));
        PostMessageW(self.list, WM_CONTEXTMENU, self.list as usize, (at.y << 16 | at.x & 0xFFFF) as isize);
    }
}
unsafe fn path_of(s: &IShellItem) -> Option<PathBuf> {
    let p = s.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
    let path = p.to_string().ok().map(PathBuf::from);
    CoTaskMemFree(Some(p.0 as *const _));
    path
}

/// Run on the installation worker while Explorer still owns the desktop.
pub fn capture_windows_layout() -> bool {
    use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
    unsafe {
        let init = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let captured = match capture_view() {
            Ok(captured) => captured,
            Err(error) => { eprintln!("Desktop layout capture: {error}"); false }
        };
        if init.is_ok() { CoUninitialize(); }
        captured
    }
}

unsafe fn capture_view() -> windows::core::Result<bool> {
    let d = desk_view()?;
    let (mut mode, mut size, mut spacing) = (FVM_ICON, 0, Point::default());
    d.view.GetViewModeAndIconSize(&mut mode, &mut size)?;
    d.view.GetSpacing(&mut spacing)?;
    let (cx, cy) = (spacing.x, spacing.y);
    if !(8..=512).contains(&size) || cx < size || cy < size || cx > 2048 || cy > 2048 { return Ok(false); }
    let mut positions = String::new();
    let user_desktop = dir();
    for i in 0..d.view.ItemCount(SVGIO_ALLVIEW)? {
        let Ok(item) = d.view.GetItem::<IShellItem>(i) else { continue; };
        let name = if let Some(path) = path_of(&item) {
            if path.parent().is_some_and(|p| p == user_desktop) {
                let Some(file_name) = path.file_name() else { continue; };
                crate::exact::show_name(file_name)
            } else {
                crate::exact::show_name(path.as_os_str())
            }
        } else {
            let Ok(raw) = item.GetDisplayName(windows::Win32::UI::Shell::SIGDN_DESKTOPABSOLUTEPARSING) else { continue; };
            let name = raw.to_string();
            CoTaskMemFree(Some(raw.0.cast()));
            let Ok(name) = name else { continue; };
            if name.eq_ignore_ascii_case("::{645FF040-5081-101B-9F08-00AA002F954E}") {
                crate::BIN.to_string()
            } else {
                name
            }
        };
        let Ok(id) = d.view.Item(i) else { continue };
        let pos = d.view.GetItemPosition(id);
        CoTaskMemFree(Some(id as *const _));
        if let Ok(p) = pos {
            let mut point = POINT { x: p.x, y: p.y };
            if ClientToScreen(d.list, &mut point) != 0 {
                positions.push_str(&format!("{}\t{}\t{name}\n", point.x, point.y));
            }
        }
    }
    if positions.is_empty() { return Ok(false); }
    let file = desk::pos_file();
    if let Some(dir) = file.parent() { fs::create_dir_all(dir)?; }
    fs::write(file.with_file_name("windows-grid.txt"), format!("{size} {cx} {cy}"))?;
    fs::write(file.with_file_name("windows-screen-positions.txt"), positions)?;
    Ok(true)
}

/// The selected file, if it is one.
pub(crate) fn picked() -> Option<PathBuf> { unsafe { desk_view().ok()?.selected()?.into_iter().next() } }
/// Where the focused icon is on the screen, with its name beside or under it.
pub(crate) fn spot() -> Option<RECT> {
    unsafe {
        let d = desk_view().ok()?;
        let id = d.view.GetFocusedItem().and_then(|i| d.view.Item(i)).ok()?;
        let q = d.view.GetItemPosition(id);
        CoTaskMemFree(Some(id as *const _));
        let q = q.ok()?;
        let (mut mode, mut size) = (FVM_ICON, 48);
        let _ = d.view.GetViewModeAndIconSize(&mut mode, &mut size);
        let mut p = POINT { x: q.x, y: q.y };
        ClientToScreen(d.list, &mut p);
        Some(RECT { left: p.x - ui::sc(14), top: p.y, right: p.x + size + ui::sc(14), bottom: p.y + size + ui::sc(38) })
    }
}
/// Does the desktop have the keyboard?
pub(crate) unsafe fn in_front() -> bool { desk_list().is_some_and(|l| GetForegroundWindow() == GetAncestor(l, GA_ROOT)) }

/// A right click at `at`, or the menu key.
unsafe fn menu(h: HWND, at: Option<POINT>) {
    let Ok(d) = desk_view() else {
        // Explorer does not answer: the click goes to it as if we were not here.
        let (Some(p), Some(list)) = (at, desk_list()) else { return };
        SetForegroundWindow(GetAncestor(list, GA_ROOT));
        PostMessageW(list, WM_CONTEXTMENU, list as usize, (p.y << 16 | p.x & 0xFFFF) as isize);
        return;
    };
    if let Some(p) = at { d.pick(d.at(p)); }
    let paths = d.selected();
    let at = at.unwrap_or_else(|| {
        let mut p = POINT { x: ui::sc(8), y: ui::sc(8) };
        if paths.as_ref().is_none_or(|p| !p.is_empty()) {
            if let Ok(id) = d.view.GetFocusedItem().and_then(|i| d.view.Item(i)) {
                if let Ok(q) = d.view.GetItemPosition(id) { p = POINT { x: q.x + ui::sc(24), y: q.y + ui::sc(32) }; }
                CoTaskMemFree(Some(id as *const _));
            }
        }
        ClientToScreen(d.list, &mut p);
        p
    });
    let special = if paths.is_none() { d.special() } else { None };
    if paths.is_none() && special.is_none() { return d.windows_menu(at) }
    winrust_common::fg::force(h);
    match (paths, special) {
        (Some(p), _) if p.is_empty() => background(h, &d, at),
        (Some(p), _) => item_menu(h, &dir(), &p, Some(at)),
        (None, Some(icon)) => d.special_menu(h, icon, at),
        (None, None) => {}
    }
    // the desktop has the keyboard again, unless something came up
    if GetForegroundWindow() == h { SetForegroundWindow(GetAncestor(d.list, GA_ROOT)); }
}

const SORTS: [(u32, bool); 4] = [(10, true), (14, false), (4, true), (12, false)]; // of the storage properties: name, date, type, size
const SIZES: [i32; 3] = [96, 48, 32];
const FLAGS: [FOLDERFLAGS; 3] = [FWF_AUTOARRANGE, FWF_SNAPTOGRID, FWF_NOICONS];

unsafe fn background(h: HWND, d: &Desk, at: POINT) {
    let here = dir();
    let extras = READY.take().filter(|(_, t)| t.elapsed() < FRESH).map(|(x, _)| x).or_else(|| sh::DeskExtras::query(h));
    let m = CreatePopupMenu();
    let view = CreatePopupMenu();
    let (mut mode, mut size) = (FVM_ICON, 0);
    let _ = d.view.GetViewModeAndIconSize(&mut mode, &mut size);
    for (i, name) in [viewmode::large_label(), viewmode::medium_label(), viewmode::small_label()].into_iter().enumerate() {
        menu::item(view, 40 + i, "\u{E8A9}", &name, size == SIZES[i]);
    }
    menu::sep(view);
    let flags = d.view.GetCurrentFolderFlags().unwrap_or(0);
    let set = |i: usize| flags & FLAGS[i].0 as u32 != 0;
    menu::item(view, 50, "\u{E80A}", t!("Упорядочить значки автоматически", "Auto arrange icons", pl: "Autorozmieszczanie ikon", de: "Symbole automatisch anordnen", es: "Organizar iconos automáticamente", fr: "Réorganiser automatiquement les icônes"), set(0));
    menu::item(view, 51, "\u{E80A}", t!("Выровнять значки по сетке", "Align icons to grid", pl: "Wyrównaj ikony do siatki", de: "Symbole am Raster ausrichten", es: "Alinear iconos a la cuadrícula", fr: "Aligner les icônes sur la grille"), set(1));
    menu::item(view, 52, "\u{E7B3}", t!("Показать значки рабочего стола", "Show desktop icons", ar: "إظهار رموز سطح المكتب", ja: "デスクトップ アイコンを表示", pt: "Mostrar ícones da área de trabalho", zh: "显示桌面图标", es: "Mostrar íconos del escritorio", de: "Desktopsymbole anzeigen", fr: "Afficher les icônes du bureau", tr: "Masaüstü simgelerini göster", tw: "顯示桌面圖示", uk: "Показувати значки робочого стола", pl: "Pokaż ikony pulpitu"), !set(2));
    menu::submenu(m, "\u{E890}", t!("Просмотр", "View", ar: "عرض", ja: "表示", pt: "Exibir", zh: "查看", es: "Ver", de: "Ansicht", fr: "Affichage", tr: "Görünüm", tw: "檢視", uk: "Перегляд", pl: "Widok"), view);
    let sort = CreatePopupMenu();
    menu::item(sort, 20, "\u{E8D2}", t!("По имени", "Name", ar: "الاسم", ja: "名前", pt: "Nome", zh: "名称", es: "Nombre", fr: "Nom", tr: "Ad", tw: "名稱", uk: "За назвою", de: "Name", pl: "Nazwa"), false);
    menu::item(sort, 21, "\u{E787}", t!("По дате изменения", "Date modified", ar: "تاريخ التعديل", ja: "更新日時", pt: "Data de modificação", zh: "修改日期", es: "Fecha de modificación", de: "Änderungsdatum", fr: "Date de modification", tr: "Değiştirilme tarihi", tw: "修改日期", uk: "За датою зміни", pl: "Data modyfikacji"), false);
    menu::item(sort, 22, "\u{E7C3}", t!("По типу", "Type", ar: "النوع", ja: "種類", pt: "Tipo", zh: "类型", es: "Tipo", de: "Typ", tr: "Tür", tw: "類型", uk: "За типом", pl: "Typ"), false);
    menu::item(sort, 23, "\u{E9D9}", t!("По размеру", "Size", ar: "الحجم", ja: "サイズ", pt: "Tamanho", zh: "大小", es: "Tamaño", de: "Größe", fr: "Taille", tr: "Boyut", tw: "大小", uk: "За розміром", pl: "Rozmiar"), false);
    menu::submenu(m, "\u{E8CB}", t!("Сортировка", "Sort by", ar: "فرز حسب", ja: "並べ替え", pt: "Classificar por", zh: "排序方式", es: "Ordenar por", de: "Sortieren nach", fr: "Trier par", tr: "Sırala", tw: "排序方式", uk: "Сортування", pl: "Sortuj według"), sort);
    menu::item(m, 4, "\u{E72C}", t!("Обновить", "Refresh", ar: "التحديث", ja: "最新の情報に更新", pt: "Atualizar", zh: "刷新", es: "Actualizar", de: "Aktualisieren", fr: "Actualiser", tr: "Yenile", tw: "重新整理", uk: "Оновити", pl: "Odśwież"), false);
    menu::sep(m);
    if sh::can_paste() { menu::item(m, 3, "\u{E77F}", t!("Вставить", "Paste", ar: "لصق", ja: "貼り付け", pt: "Colar", zh: "粘贴", es: "Pegar", de: "Einfügen", fr: "Coller", tr: "Yapıştır", tw: "貼上", uk: "Вставити", pl: "Wklej"), false); } else { menu::item_off(m, 3, "\u{E77F}", t!("Вставить", "Paste", ar: "لصق", ja: "貼り付け", pt: "Colar", zh: "粘贴", es: "Pegar", de: "Einfügen", fr: "Coller", tr: "Yapıştır", tw: "貼上", uk: "Вставити", pl: "Wklej")); }
    if sh::can_paste_link() { menu::item(m, 48, "\u{E71B}", paste_shortcut_label(), false); }
    undo::menu::append(m);
    menu::sep(m);
    if let Some(x) = &extras { x.programs(m); }
    // where that of Windows would be
    let ours = own_console();
    if ours { menu::item(m, 18, "\u{E756}", term_label(), false); }
    let term = CreatePopupMenu();
    menu::item(term, 17, "\u{E756}", t!("Открыть командную строку здесь", "Open cmd here", ar: "فتح cmd هنا", ja: "ここでコマンド プロンプトを開く", pt: "Abrir cmd aqui", zh: "在此处打开命令提示符", es: "Abrir cmd aquí", de: "Eingabeaufforderung hier öffnen", fr: "Ouvrir l’invite de commandes ici", tr: "cmd'yi burada aç", tw: "在此處開啟命令提示字元", uk: "Відкрити командний рядок тут", pl: "Otwórz tutaj cmd"), false);
    menu::item(term, 33, "\u{E7EF}", cmd_admin_label(), false);
    menu::item(term, 34, "\u{E7EF}", ps_admin_label(), false);
    if has_term() && !ours { menu::item(term, 18, "\u{E756}", term_label(), false); }
    if code().is_some() { menu::item(term, 19, "\u{E943}", code_label(), false); }
    menu::submenu(m, "\u{E756}", t!("Терминал", "Terminal", ar: "الوحدة الطرفية", ja: "ターミナル", pt: "Terminal", zh: "在终端中打开", es: "Terminal", de: "Terminal", fr: "Terminal", tr: "Terminal", tw: "在終端機中開啟", uk: "Термінал", pl: "Terminal"), term);
    menu::sep(m);
    let new = CreatePopupMenu();
    let choices = newfile::populate(new);
    menu::submenu(m, "\u{E710}", new_label(), new);
    menu::sep(m);
    // Without Explorer those of Windows lead to a page that changes nothing.
    if winrust_common::permanent::active() || !extras.as_ref().is_some_and(|x| x.screen(m)) {
        menu::item(m, 35, "\u{E7F4}", t!("Параметры экрана", "Display settings", ar: "إعدادات العرض", ja: "ディスプレイ設定", pt: "Configurações de exibição", zh: "显示设置", es: "Configuración de pantalla", de: "Anzeigeeinstellungen", fr: "Paramètres d’affichage", tr: "Ekran ayarları", tw: "顯示設定", uk: "Параметри екрана", pl: "Ustawienia ekranu"), false);
        menu::item(m, 36, "\u{E771}", t!("Персонализация", "Personalize", ar: "إضفاء طابع شخصي", ja: "個人用設定", pt: "Personalizar", zh: "个性化", es: "Personalizar", de: "Anpassen", fr: "Personnaliser", tr: "Kişiselleştir", tw: "個人化", uk: "Персоналізація", pl: "Personalizuj"), false);
    }
    menu::sep(m);
    menu::item(m, 5, "\u{E946}", properties_label(), false);
    menu::item(m, 6, "\u{E712}", more_label(), false);
    let id = menu::track_at(h, m, Some(at));
    if extras.as_ref().is_some_and(|x| x.run(h, id, at)) || choices.run_at(h, id, Some(at)) { return; }
    match id {
        3 => paste_here(h, &here),
        48 => _ = paste_shortcuts(h, &here),
        28 => undo_last(h),
        29 => redo_last(h),
        17 => open_cmd(&here),
        33 | 34 => open_admin(h, &here, id == 34),
        18 => open_term(h, &here),
        19 => open_code(h, std::slice::from_ref(&here)),
        40..=42 => _ = d.view.SetViewModeAndIconSize(FVM_ICON, SIZES[id as usize - 40]),
        50..=52 => {
            let f = FLAGS[id as usize - 50].0 as u32;
            let _ = d.view.SetCurrentFolderFlags(f, flags ^ f);
        }
        20..=23 => {
            let (pid, up) = SORTS[id as usize - 20];
            let key = PROPERTYKEY { fmtid: GUID::from_u128(0xB725F130_47EF_101A_A5F1_02608C9EEBAC), pid };
            let _ = d.view.SetSortColumns(&[SORTCOLUMN { propkey: key, direction: if up { SORT_ASCENDING } else { SORT_DESCENDING } }]);
        }
        4 => if let Ok(v) = d.view.cast::<IShellView>() {
            // A click meanwhile is kept, and its menu comes right after.
            WARMING.set(true);
            let _ = v.Refresh();
            WARMING.set(false);
        },
        35 => winrust_common::settings::open("ms-settings:display"),
        36 => winrust_common::settings::personalize(),
        5 => properties(&here),
        6 => d.windows_menu(at),
        _ => {}
    }
}

/// "Rename" in the menu: one name is typed on the desktop, several in our window for that.
pub(crate) fn rename(h: HWND, paths: &[PathBuf]) {
    unsafe {
        if let ([p], Ok(d)) = (paths, desk_view()) {
            if let Some(i) = d.find(p) { return d.rename(i); }
        }
        select_paths(paths);
    }
    batch_rename::start(h);
}

/// Something new was made: Explorer shows it soon. It goes to where the click was, and its name can be typed.
pub(crate) fn made(name: &str, at: Option<POINT>) {
    let path = dir().join(name);
    unsafe {
        // Else Explorer looks only when it finds the time.
        let what = if path.is_dir() { windows::Win32::UI::Shell::SHCNE_MKDIR } else { windows::Win32::UI::Shell::SHCNE_CREATE };
        let text = w(&path.to_string_lossy());
        windows::Win32::UI::Shell::SHChangeNotify(what, windows::Win32::UI::Shell::SHCNF_PATHW | windows::Win32::UI::Shell::SHCNF_FLUSHNOWAIT, Some(text.as_ptr().cast()), None);
        let Ok(d) = desk_view() else { return };
        for _ in 0..150 {
            if let Some(i) = d.find(&path) {
                if let (Some(mut p), true) = (at, d.view.GetCurrentFolderFlags().is_ok_and(|f| f & FWF_AUTOARRANGE.0 as u32 == 0)) {
                    ScreenToClient(d.list, &mut p);
                    if let Ok(id) = d.view.Item(i) {
                        let _ = d.view.SelectAndPositionItems(1, &(id as *const _), Some(&Point { x: p.x, y: p.y }), SVSI_POSITIONITEM.0 as u32);
                        CoTaskMemFree(Some(id as *const _));
                    }
                }
                return d.rename(i);
            }
            std::thread::sleep(Duration::from_millis(15));
        }
    }
}

/// Folders open in a window of their own.
pub(crate) fn open_folder(p: &Path) {
    let _ = winrust_common::launch::own().arg(p).spawn();
}

#[cfg(test)]
mod tests {
    use super::*;
    /// What the desktop answers while it is refreshed. By hand: its icons blink.
    #[test]
    #[ignore]
    fn the_desktop_answers_after_a_refresh() {
        sh::init();
        unsafe {
            for round in 0..3 {
                let d = desk_view().unwrap();
                let (list, def) = (d.list, GetParent(d.list));
                let t = Instant::now();
                d.view.cast::<IShellView>().unwrap().Refresh().unwrap();
                println!("round {round}: refresh took {:?}", t.elapsed());
                let mut last = String::new();
                while t.elapsed() < Duration::from_millis(1400) {
                    let began = t.elapsed().as_millis();
                    let now = match desk_view() {
                        Err(e) => format!("no view: {e}"),
                        Ok(d) => format!("same window {}, count {:?}, picked {:?}, at {:?}", d.list == list, d.view.ItemCount(SVGIO_ALLVIEW).map_err(|e| e.code()), d.selected().map(|p| p.len()), d.at(POINT { x: 1, y: 1 })),
                    };
                    let now = format!("{now}, seen {} {}", IsWindowVisible(list), IsWindowVisible(def));
                    let took = t.elapsed().as_millis() - began;
                    if now != last || took > 60 { println!("  {began} ms (+{took}): {now}"); }
                    last = now;
                    std::thread::sleep(Duration::from_millis(3));
                }
            }
        }
    }
    /// Only reads, nothing on the desktop changes. Needs a desktop with Explorer: `--ignored`.
    #[test]
    #[ignore]
    fn reads_the_desktop() {
        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED);
            let t = Instant::now();
            let d = desk_view().unwrap();
            println!("view in {:?}, same window {}", t.elapsed(), desk_list() == Some(d.list));
            let n = d.view.ItemCount(SVGIO_ALLVIEW).unwrap();
            let files = (0..n).filter(|&i| d.view.GetItem::<IShellItem>(i).ok().and_then(|s| path_of(&s)).is_some()).count();
            let (mut mode, mut size) = (FVM_ICON, 0);
            d.view.GetViewModeAndIconSize(&mut mode, &mut size).unwrap();
            println!("{n} icons, {files} files, size {size}, flags {:#x}, selected {:?}", d.view.GetCurrentFolderFlags().unwrap(), d.selected().map(|v| v.len()));
            let (mut hit, mut wrong) = (0, 0);
            for i in 0..n {
                let id = d.view.Item(i).unwrap();
                let q = d.view.GetItemPosition(id).unwrap();
                CoTaskMemFree(Some(id as *const _));
                let mut p = POINT { x: q.x + size / 2, y: q.y + size / 2 };
                ClientToScreen(d.list, &mut p);
                if d.at(p) == Some(i) { hit += 1 } else { wrong += 1 }
            }
            println!("hit {hit}, wrong {wrong}, mode {mode:?}, outside {:?}", d.at(POINT { x: -30000, y: -30000 }));
            assert_eq!(wrong, 0);
        }
    }
}
