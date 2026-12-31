//! The short menu for the icons on the desktop that are no files: This PC, the Recycle Bin, Network and the Control Panel.
use super::*;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Icon {
    ThisPc,
    Bin,
    Network,
    ControlPanel,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub(super) enum Do {
    Open = 1,
    Manage,
    MapDrive,
    Empty,
    Rename,
    Properties,
    More,
}
use Do::*;
const ALL: [Do; 7] = [Open, Manage, MapDrive, Empty, Rename, Properties, More];

impl Icon {
    pub(super) fn of(address: &str) -> Option<Icon> {
        if is_this_pc_address(address) { return Some(Icon::ThisPc) }
        [(BIN, Icon::Bin), (NETWORK, Icon::Network), (CONTROL_PANEL, Icon::ControlPanel)].into_iter().find(|(a, _)| a.eq_ignore_ascii_case(address)).map(|(_, i)| i)
    }
    fn address(self) -> &'static str {
        match self { Icon::ThisPc => THIS_PC_NS, Icon::Bin => BIN, Icon::Network => NETWORK, Icon::ControlPanel => CONTROL_PANEL }
    }
    /// What its menu has, in groups.
    fn entries(self) -> &'static [&'static [Do]] {
        match self {
            Icon::ThisPc => &[&[Open], &[Manage, MapDrive], &[Rename], &[Properties, More]],
            Icon::Bin => &[&[Open], &[Empty], &[Rename], &[Properties, More]],
            Icon::Network => &[&[Open], &[MapDrive], &[Rename], &[Properties, More]],
            Icon::ControlPanel => &[&[Open], &[Rename], &[More]],
        }
    }
}

fn look(what: Do) -> (&'static str, &'static str) {
    match what {
        Open => ("\u{E8E5}", open_label()),
        Manage => ("\u{E90F}", t!("Управление", "Manage", pl: "Zarządzaj", de: "Verwalten", es: "Administrar", fr: "Gérer")),
        MapDrive => ("\u{E8CE}", t!("Подключить сетевой диск…", "Map network drive…", pl: "Mapuj dysk sieciowy…", de: "Netzlaufwerk verbinden…", es: "Conectar a unidad de red…", fr: "Connecter un lecteur réseau…")),
        Empty => ("\u{E74D}", t!("Очистить корзину", "Empty Recycle Bin", pl: "Opróżnij Kosz", de: "Papierkorb leeren", es: "Vaciar Papelera de reciclaje", fr: "Vider la Corbeille")),
        Rename => ("\u{E8AC}", rename_label()),
        Properties => ("\u{E946}", properties_label()),
        More => ("\u{E712}", more_label()),
    }
}

/// Is anything in the Recycle Bin? When Windows does not say, it may be.
fn bin_has_something() -> bool {
    use windows_sys::Win32::UI::Shell::{SHQUERYRBINFO, SHQueryRecycleBinW};
    let mut q = SHQUERYRBINFO { cbSize: size_of::<SHQUERYRBINFO>() as u32, i64Size: 0, i64NumItems: 0 };
    unsafe { SHQueryRecycleBinW(ptr::null(), &mut q) < 0 || q.i64NumItems > 0 }
}

/// Shows the menu and says what was chosen.
pub(super) unsafe fn ask(h: HWND, icon: Icon, at: POINT) -> Option<Do> {
    let m = CreatePopupMenu();
    for (i, group) in icon.entries().iter().enumerate() {
        if i > 0 { menu::sep(m); }
        for &what in *group {
            let (glyph, label) = look(what);
            if what == Empty && !bin_has_something() { menu::item_off(m, what as usize, glyph, label); } else { menu::item(m, what as usize, glyph, label, false); }
        }
    }
    let id = menu::track_at(h, m, Some(at));
    ALL.into_iter().find(|d| *d as i32 == id)
}

/// A command of the icon itself, by its name for Windows; none is what a double click does.
unsafe fn command(icon: Icon, verb: Option<&str>) {
    let (f, v) = (w(icon.address()), verb.map(w));
    let mut sei: SHELLEXECUTEINFOW = std::mem::zeroed();
    sei.cbSize = size_of::<SHELLEXECUTEINFOW>() as u32;
    sei.fMask = 0x0C; // SEE_MASK_INVOKEIDLIST
    sei.lpVerb = v.as_ref().map_or(ptr::null(), |v| v.as_ptr());
    sei.lpFile = f.as_ptr();
    sei.nShow = SW_SHOW;
    ShellExecuteExW(&mut sei);
}

impl Desk {
    /// The one special icon that is selected.
    pub(super) unsafe fn special(&self) -> Option<Icon> {
        let items = self.view.Items::<IShellItemArray>(SVGIO_SELECTION).ok()?;
        if items.GetCount().ok()? != 1 { return None }
        Icon::of(&address_of(&items.GetItemAt(0).ok()?)?)
    }
    /// Its menu, and what is chosen in it.
    pub(super) unsafe fn special_menu(&self, h: HWND, icon: Icon, at: POINT) {
        match ask(h, icon, at) {
            Some(Open) => command(icon, None),
            Some(Manage) => command(icon, Some("Manage")),
            Some(MapDrive) => _ = std::thread::spawn(|| map_drive_dialog(ptr::null_mut())),
            // Windows asks first.
            Some(Empty) => _ = std::thread::spawn(|| windows_sys::Win32::UI::Shell::SHEmptyRecycleBinW(ptr::null_mut(), ptr::null(), 0)),
            Some(Rename) => if let Ok(i) = self.view.GetSelectedItem(-1) { self.rename(i) },
            Some(Properties) => properties(&PathBuf::from(icon.address())),
            Some(More) => match sh::show(h, &[PathBuf::from(icon.address())], &[], Some(at), false) {
                Ok(sh::MenuChoice::Custom(MENU_PROPERTIES)) => properties(&PathBuf::from(icon.address())),
                Ok(_) => {}
                Err(_) => self.windows_menu(at),
            },
            None => {}
        }
    }
}
unsafe fn address_of(s: &IShellItem) -> Option<String> {
    let p = s.GetDisplayName(SIGDN_ADDRESS).ok()?;
    let address = p.to_string().ok();
    CoTaskMemFree(Some(p.0 as *const _));
    address
}

#[cfg(test)]
mod tests {
    use super::*;
    const ICONS: [Icon; 4] = [Icon::ThisPc, Icon::Bin, Icon::Network, Icon::ControlPanel];

    #[test]
    fn every_icon_has_its_menu() {
        for i in ICONS {
            assert_eq!(Icon::of(i.address()), Some(i));
            assert_eq!(Icon::of(&i.address().to_lowercase()), Some(i));
            let all = i.entries().concat();
            assert!(all.first() == Some(&Open) && all.last() == Some(&More));
            assert_eq!(all.contains(&Empty), i == Icon::Bin, "only the bin is emptied");
            assert!(all.iter().all(|d| !look(*d).1.is_empty() && ALL.contains(d)));
        }
        for other in [r"C:\Users", r"C:\Users\me\Desktop\a.txt", "::{00000000-0000-0000-0000-000000000000}", ""] { assert_eq!(Icon::of(other), None, "{other}"); }
    }

    /// Asks the desktop that runs, by hand: which of its icons are known.
    #[test]
    #[ignore]
    fn special_icons_are_known_on_the_desktop() {
        sh::init();
        unsafe {
            let d = desk_view().unwrap();
            let all = (0..d.view.ItemCount(SVGIO_ALLVIEW).unwrap()).filter_map(|i| d.view.GetItem::<IShellItem>(i).ok()).collect::<Vec<_>>();
            let no_files = all.iter().filter(|i| path_of(i).is_none()).count();
            let known = all.iter().filter_map(|i| Icon::of(&address_of(i)?)).collect::<Vec<_>>();
            println!("of {}, {no_files} are no files: {known:?}", all.len());
            assert_eq!(known.len(), no_files);
        }
    }

    /// Shows both menus on the screen for a moment each. By hand.
    #[test]
    #[ignore]
    fn special_menus_are_shown() {
        sh::init();
        unsafe {
            let name = w("SmoothSpecialMenuTest");
            let class = WNDCLASSW { lpfnWndProc: Some(draws), lpszClassName: name.as_ptr(), ..std::mem::zeroed() };
            RegisterClassW(&class);
            let h = CreateWindowExW(WS_EX_TOOLWINDOW, name.as_ptr(), ptr::null(), WS_POPUP, 0, 0, 0, 0, ptr::null_mut(), ptr::null_mut(), ptr::null_mut(), ptr::null());
            assert!(!h.is_null());
            for i in [Icon::ThisPc, Icon::Bin] {
                SetTimer(h, 7, 1500, Some(end));
                assert_eq!(ask(h, i, POINT { x: 700, y: 300 }), None);
                KillTimer(h, 7);
            }
        }
    }
    unsafe extern "system" fn draws(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        if matches!(m, WM_MEASUREITEM | WM_DRAWITEM) && menu::message(h, m, lp) { 1 } else { DefWindowProcW(h, m, wp, lp) }
    }
    unsafe extern "system" fn end(_: HWND, _: u32, _: usize, _: u32) { EndMenu(); }
}
