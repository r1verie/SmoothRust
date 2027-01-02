//! What Windows and other programs add to a right click on the desktop (the graphics card, Git, a terminal, "Personalize"),
//! for our own menu there. What ours has itself is left out.
use super::{clip::selection_ui, menu_util::{WINDOWS_TERMINAL, CMIC_MASK_ASYNCOK, MenuMessages, MenuMessagesGuard, command_verb, invoke_shell_verb}};
use windows::{core::*, Win32::{Foundation::*, UI::{Shell::*, WindowsAndMessaging::*}}};

const FIRST: u32 = 0x2000; // clear of the numbers in our menu
const LAST: u32 = 0x7FFF;

pub(crate) struct DeskExtras {
    cm: IContextMenu,
    menu: HMENU,
    apps: Vec<App>,
    _messages: MenuMessagesGuard, // their submenus are filled when they open
}
impl Drop for DeskExtras {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyMenu(self.menu);
            for a in &self.apps { let _ = windows::Win32::Graphics::Gdi::DeleteObject(a.icon.into()); }
        }
    }
}

/// The programs of graphics cards hide their entry from everyone but Explorer. They are apps like any other, so ours
/// starts them itself.
struct App { id: &'static str, name: String, icon: windows::Win32::Graphics::Gdi::HBITMAP }
const AMD: &str = "CNEventWindowClass";
const NVIDIA: &str = "NVIDIACorp.NVIDIAControlPanel_56jybvy8sckqj!NVIDIACorp.NVIDIAControlPanel";
const APP: u32 = 0x1F00; // their numbers

fn app(id: &'static str) -> Option<App> {
    unsafe {
        let it: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(format!("shell:AppsFolder\\{id}")), None).ok()?;
        let name = it.GetDisplayName(SIGDN_NORMALDISPLAY).ok()?;
        let text = name.to_string().ok();
        windows::Win32::System::Com::CoTaskMemFree(Some(name.0 as _));
        let px = crate::ui::sc(16);
        let icon = it.cast::<IShellItemImageFactory>().and_then(|f| f.GetImage(SIZE { cx: px, cy: px }, SIIGBF_ICONONLY)).unwrap_or_default();
        Some(App { id, name: text?, icon })
    }
}

impl DeskExtras {
    pub(crate) fn query(h: *mut std::ffi::c_void) -> Option<Self> {
        // What comes from app packages (the terminal) is only there the second time a program asks.
        static ASKED: std::sync::Once = std::sync::Once::new();
        ASKED.call_once(|| _ = Self::ask(h));
        let mut it = Self::ask(h)?;
        it.apps = [AMD, NVIDIA].into_iter().filter_map(app).collect();
        Some(it)
    }
    fn ask(h: *mut std::ffi::c_void) -> Option<Self> {
        unsafe {
            let cm: IContextMenu = selection_ui(HWND(h), &[], true).ok()?;
            let it = Self { cm, menu: CreatePopupMenu().ok()?, apps: vec![], _messages: MenuMessagesGuard::set(None) };
            let _ = it.cm.QueryContextMenu(it.menu, 0, FIRST, LAST, CMF_NORMAL);
            Some(it)
        }
    }
    fn verb(&self, id: u32) -> String { command_verb(&self.cm, (id - FIRST + 1) as i32).unwrap_or_default() }
    unsafe fn info(&self, pos: u32, label: &mut [u16]) -> Option<MENUITEMINFOW> {
        let mut mi = MENUITEMINFOW {
            cbSize: size_of::<MENUITEMINFOW>() as u32, fMask: MIIM_FTYPE | MIIM_ID | MIIM_DATA | MIIM_STATE | MIIM_SUBMENU | MIIM_STRING | MIIM_BITMAP | MIIM_CHECKMARKS,
            dwTypeData: PWSTR(label.as_mut_ptr()), cch: label.len() as u32, ..Default::default()
        };
        unsafe { GetMenuItemInfoW(self.menu, pos, true, &mut mi) }.ok()?;
        Some(mi)
    }
    /// Is it in our own menu already?
    unsafe fn known(&self, mi: &MENUITEMINFOW) -> bool {
        if (FIRST..=LAST).contains(&mi.wID) && self.verb(mi.wID) == "new" { return true; }
        if crate::menus::own_console() && (FIRST..=LAST).contains(&mi.wID) && self.verb(mi.wID).eq_ignore_ascii_case(WINDOWS_TERMINAL) { return true; }
        if mi.hSubMenu.is_invalid() { return (FIRST..=LAST).contains(&mi.wID) && matches!(self.verb(mi.wID).as_str(), "paste" | "pastelink" | "undo" | "redo" | "refresh" | "properties" | "arrange" | "view"); }
        // "New" has no name of its own that every language shares: its first entry has
        let n = unsafe { GetMenuItemCount(Some(mi.hSubMenu)) }.max(0);
        (0..n).any(|i| { let id = unsafe { GetMenuItemID(mi.hSubMenu, i) }; (FIRST..=LAST).contains(&id) && matches!(self.verb(id).as_str(), "newfolder" | "newlink") })
    }
    /// The entries of other programs, in the groups they came in, at the end of `m`; those for the screen stay for `screen`.
    pub(crate) unsafe fn programs(&self, m: windows_sys::Win32::UI::WindowsAndMessaging::HMENU) { unsafe {
        self.app(m, AMD);
        self.take(m, |v| !matches!(v, "display" | "personalize"));
        if self.apps.iter().any(|a| a.id == NVIDIA) { crate::menu::sep(m); }
        self.app(m, NVIDIA);
    } }
    /// "Display settings" and "Personalize". False: Windows has none.
    pub(crate) unsafe fn screen(&self, m: windows_sys::Win32::UI::WindowsAndMessaging::HMENU) -> bool { unsafe { self.take(m, |_| true) } }

    unsafe fn app(&self, m: windows_sys::Win32::UI::WindowsAndMessaging::HMENU, id: &str) {
        let Some(i) = self.apps.iter().position(|a| a.id == id) else { return };
        unsafe { crate::menu::item_icon(m, APP as usize + i, &self.apps[i].name, self.apps[i].icon.0) };
    }
    unsafe fn take(&self, m: windows_sys::Win32::UI::WindowsAndMessaging::HMENU, want: impl Fn(&str) -> bool) -> bool {
        unsafe {
            let (mut any, mut gap, mut pos) = (false, false, 0);
            while (pos as i32) < GetMenuItemCount(Some(self.menu)) {
                let mut label = [0u16; 260];
                let Some(mi) = self.info(pos, &mut label) else { pos += 1; continue };
                if mi.fType.contains(MFT_SEPARATOR) { gap = any; pos += 1; continue; }
                let sub = !mi.hSubMenu.is_invalid();
                if self.known(&mi) { pos += 1; continue; }
                if !want(&if (FIRST..=LAST).contains(&mi.wID) { self.verb(mi.wID) } else { String::new() }) { pos += 1; continue; }
                let _ = RemoveMenu(self.menu, pos, MF_BYPOSITION); // a submenu lives on
                if std::mem::take(&mut gap) { crate::menu::sep(m); }
                any |= InsertMenuItemW(HMENU(m), GetMenuItemCount(Some(HMENU(m))) as u32, true, &mi).is_ok();
                if sub {
                    let msg = self.cm.cast::<IContextMenu3>().ok().map(MenuMessages::Themed).or_else(|| self.cm.cast::<IContextMenu2>().ok().map(MenuMessages::Native));
                    std::mem::forget(MenuMessagesGuard::set(msg)); // ends with ours
                }
            }
            crate::menu::restyle(m);
            any
        }
    }
    /// Does it, if `id` is one of theirs.
    pub(crate) fn run(&self, h: *mut std::ffi::c_void, id: i32, at: windows_sys::Win32::Foundation::POINT) -> bool {
        if let Some(a) = usize::try_from(id - APP as i32).ok().and_then(|i| self.apps.get(i)) {
            let started = unsafe { ShellExecuteW(Some(HWND(h)), w!("open"), &HSTRING::from(format!("shell:AppsFolder\\{}", a.id)), None, None, SW_SHOWNORMAL) };
            if started.0 as isize <= 32 { winrust_common::apps::activate(a.id); }
            return true;
        }
        if !(FIRST as i32..=LAST as i32).contains(&id) { return false; }
        let _ = unsafe { invoke_shell_verb(&self.cm, HWND(h), id - FIRST as i32 + 1, POINT { x: at.x, y: at.y }, CMIC_MASK_ASYNCOK, None) };
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// What this PC has there: `--ignored --nocapture`.
    #[test]
    #[ignore]
    fn lists_the_entries_of_this_desktop() {
        super::super::init();
        for _ in 0..2 {
            let t = std::time::Instant::now();
            let x = DeskExtras::query(std::ptr::null_mut()).unwrap();
            println!("asked in {:?}", t.elapsed());
            unsafe {
                let m = CreatePopupMenu().unwrap();
                x.programs(m.0);
                println!("--");
                assert!(x.screen(m.0));
                for i in 0..GetMenuItemCount(Some(m)) as u32 {
                    let mut b = [0u16; 100];
                    let n = GetMenuStringW(m, i, Some(&mut b), MF_BYPOSITION);
                    println!("{:x} {}", GetMenuItemID(m, i as i32), String::from_utf16_lossy(&b[..n as usize]));
                }
                let _ = DestroyMenu(m);
            }
        }
    }
}
