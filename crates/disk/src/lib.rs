//! What takes the space on a drive, as a map: every folder and file is as large as what it holds. It only shows; whatever
//! is to be moved or deleted is done in the file manager, where it can be undone.
//! From WinRust's wiztree (see licenses/winrust), without its need for administrator rights: the folders are walked, which
//! takes seconds. Folders Windows keeps closed are missing, and the window says how much that is.
//! Files with several names (hard links) count once for each.
mod draw;
mod layout;
mod scan;
#[cfg(test)]
mod tests;
mod ui;

use std::ptr::{null, null_mut};
use std::sync::OnceLock;
use windows_sys::Win32::{System::LibraryLoader::GetModuleHandleW, UI::WindowsAndMessaging::*};

pub const CLASS: &str = "SmoothDisk";

/// What the program around it does for the window.
pub struct How {
    pub reveal: fn(&str),
    /// The window that owns the clipboard for it, and the text.
    pub copy: fn(isize, &str),
}
pub(crate) static HOW: OnceLock<How> = OnceLock::new();

pub(crate) fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

/// "D:" and "D:\" are drive D.
pub(crate) fn drive_of(arg: &str) -> Option<char> {
    let mut c = arg.chars();
    let d = c.next().filter(char::is_ascii_alphabetic)?;
    matches!(c.as_str(), ":" | ":\\").then_some(d.to_ascii_uppercase())
}

/// The window, until it closes. `args`: the drive to begin with.
pub fn run(title: &str, args: &[String], how: How) {
    let _ = HOW.set(how);
    let drive = args.iter().find_map(|a| drive_of(a));
    unsafe {
        let class = wide(CLASS);
        let open = FindWindowW(class.as_ptr(), null());
        if !open.is_null() && drive.is_none() {
            if IsIconic(open) != 0 {
                ShowWindow(open, SW_RESTORE);
            }
            winrust_common::fg::force(open);
            return;
        }
        winrust_common::style::menus();
        let inst = GetModuleHandleW(null());
        let wc = WNDCLASSW { lpfnWndProc: Some(ui::proc), hInstance: inst, hCursor: LoadCursorW(null_mut(), IDC_ARROW), lpszClassName: class.as_ptr(), ..std::mem::zeroed() };
        RegisterClassW(&wc);
        let p = winrust_common::place::centered(1180, 760);
        let hwnd = CreateWindowExW(0, class.as_ptr(), wide(title).as_ptr(), WS_OVERLAPPEDWINDOW, p.x, p.y, p.w, p.h, null_mut(), null_mut(), inst, null());
        if hwnd.is_null() {
            return;
        }
        let show = winrust_common::window_memory::restore(hwnd, "smooth-disk");
        ui::dress(hwnd);
        ui::rescan(hwnd, drive.unwrap_or('C'));
        ShowWindow(hwnd, show);
        SetForegroundWindow(hwnd);
        let mut m: MSG = std::mem::zeroed();
        while winrust_common::msg::next(&mut m) {
            TranslateMessage(&m);
            DispatchMessageW(&m);
        }
    }
    std::process::exit(0); // without taking a million names apart first
}
