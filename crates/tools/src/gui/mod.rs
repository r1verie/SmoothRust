//! The few Win32 wrappers every tool here needs: a window, native controls, a list, a tree, dialogs.
//! Rule for callers: never hold a RefCell borrow across a call here that can pump or send messages.
use crate::theme::{self, ui_font};
use std::ptr::{null, null_mut};
pub use windows_sys::Win32::{
    Foundation::*,
    UI::{Controls::*, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};
use windows_sys::Win32::{
    Graphics::Gdi::*,
    System::LibraryLoader::GetModuleHandleW,
    UI::{HiDpi::GetDpiForSystem, Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass}},
};

/// What the message boxes have as their title.
pub static TITLE: std::sync::OnceLock<&str> = std::sync::OnceLock::new();
/// The number of this tool's icon, see winrust_common::icons. It is also what its window is remembered by.
pub static ICON: std::sync::atomic::AtomicU16 = std::sync::atomic::AtomicU16::new(0);

pub fn w(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

pub fn from_w(b: &[u16]) -> String {
    String::from_utf16_lossy(&b[..b.iter().position(|&c| c == 0).unwrap_or(b.len())])
}

/// Logical (96 dpi) pixels to physical.
pub fn px(v: i32) -> i32 {
    v * unsafe { GetDpiForSystem() } as i32 / 96
}

pub fn send(h: HWND, msg: u32, wp: usize, lp: isize) -> isize {
    unsafe { SendMessageW(h, msg, wp, lp) }
}

pub fn text(h: HWND) -> String {
    let n = unsafe { GetWindowTextLengthW(h) } as usize;
    let mut b = vec![0u16; n + 1];
    unsafe { GetWindowTextW(h, b.as_mut_ptr(), b.len() as i32) };
    from_w(&b)
}

pub fn set_text(h: HWND, s: &str) {
    unsafe { SetWindowTextW(h, w(s).as_ptr()) };
}

pub fn msg_box(owner: HWND, s: &str, flags: u32) -> i32 {
    unsafe { MessageBoxW(owner, w(s).as_ptr(), w(TITLE.get().map_or("", |t| t)).as_ptr(), flags) }
}

pub fn info(owner: HWND, s: &str) {
    msg_box(owner, s, MB_ICONINFORMATION);
}

pub fn confirm(owner: HWND, s: &str) -> bool {
    msg_box(owner, s, MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2) == IDYES
}

pub fn os_error(owner: HWND, what: &str, code: u32) {
    info(owner, &format!("{what}: {}", std::io::Error::from_raw_os_error(code as i32)));
}

pub fn font(face: &str, pt: i32) -> HFONT {
    unsafe { CreateFontW(-px(pt * 96 / 72), 0, 0, 0, 400, 0, 0, 0, DEFAULT_CHARSET as u32, 0, 0, CLEARTYPE_QUALITY as u32, 0, w(face).as_ptr()) }
}

pub type Proc = unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT;

/// A top-level window of `width` x `height` logical pixels; controls are made in WM_CREATE.
pub fn window(class: &str, title: &str, width: i32, height: i32, proc: Proc, style: u32, ex: u32) -> HWND {
    unsafe {
        let icc = INITCOMMONCONTROLSEX { dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32, dwICC: ICC_LISTVIEW_CLASSES | ICC_TREEVIEW_CLASSES | ICC_BAR_CLASSES };
        InitCommonControlsEx(&icc);
        let class = w(class);
        let wc = WNDCLASSW {
            lpfnWndProc: Some(proc),
            hInstance: GetModuleHandleW(null()),
            lpszClassName: class.as_ptr(),
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            hbrBackground: (COLOR_BTNFACE + 1) as usize as HBRUSH,
            ..std::mem::zeroed()
        };
        RegisterClassW(&wc);
        let p = winrust_common::place::centered(px(width), px(height));
        let h = CreateWindowExW(ex, class.as_ptr(), w(title).as_ptr(), style, p.x, p.y, p.w, p.h, null_mut(), null_mut(), wc.hInstance, null());
        assert!(!h.is_null(), "window was not created");
        apply_icon(h);
        h
    }
}

/// The tool's icon in the current look (at creation and when the look changes).
pub fn apply_icon(h: HWND) {
    winrust_common::icons::apply(h, ICON.load(std::sync::atomic::Ordering::Relaxed));
}

/// Added to the virtual key of a Ctrl+Shift shortcut in `keys`.
pub const SHIFT: u16 = 0x100;

const CLOSING_ID: usize = 0xC105;

unsafe extern "system" fn closing_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM, _: usize, name: usize) -> LRESULT {
    if msg == WM_DESTROY {
        winrust_common::window_memory::save(h, &memory(name));
        unsafe { RemoveWindowSubclass(h, Some(closing_proc), CLOSING_ID) };
    }
    unsafe { DefSubclassProc(h, msg, wp, lp) }
}
fn memory(icon: usize) -> String {
    format!("smooth-tool-{icon}")
}

/// Shows the window and pumps messages. `keys`: (Ctrl held, virtual key, command id) sent to the window as WM_COMMAND.
pub fn run(main: HWND, keys: &[(bool, u16, usize)]) {
    theme::attach(main);
    // it opens with the size and place it closed with
    let icon = ICON.load(std::sync::atomic::Ordering::Relaxed) as usize;
    unsafe { SetWindowSubclass(main, Some(closing_proc), CLOSING_ID, icon) };
    let show = winrust_common::window_memory::restore(main, &memory(icon));
    unsafe {
        ShowWindow(main, show);
        SetForegroundWindow(main);
        let mut m: MSG = std::mem::zeroed();
        while winrust_common::msg::next(&mut m) {
            let ctrl = GetKeyState(VK_CONTROL as i32) < 0 && GetKeyState(VK_MENU as i32) >= 0; // AltGr is Ctrl+Alt: it types letters
            if m.message == WM_KEYDOWN && GetAncestor(m.hwnd, GA_ROOT) == main {
                // Ctrl+Shift+letter or Tab is a shortcut of its own; a digit or a sign needs Shift in some layouts
                let shift = ctrl && GetKeyState(VK_SHIFT as i32) < 0 && (m.wParam == VK_TAB as usize || (0x41..=0x5A).contains(&m.wParam));
                let key = m.wParam | if shift { SHIFT as usize } else { 0 };
                if let Some(k) = keys.iter().find(|k| k.0 == ctrl && k.1 as usize == key) {
                    send(main, WM_COMMAND, k.2, 0);
                    continue;
                }
            }
            if m.message == WM_KEYDOWN && m.wParam == VK_TAB as usize && !ctrl && focus::next_control(main, m.hwnd) {
                continue;
            }
            TranslateMessage(&m);
            DispatchMessageW(&m);
        }
    }
}

pub fn ctl(parent: HWND, class: &str, label: &str, style: u32, ex: u32, id: usize) -> HWND {
    unsafe {
        let h = CreateWindowExW(ex, w(class).as_ptr(), w(label).as_ptr(), WS_CHILD | WS_VISIBLE | style, 0, 0, 0, 0, parent, id as HMENU, GetModuleHandleW(null()), null());
        send(h, WM_SETFONT, ui_font() as usize, 1);
        h
    }
}

pub fn place(h: HWND, x: i32, y: i32, cx: i32, cy: i32) {
    unsafe { MoveWindow(h, x, y, cx.max(0), cy.max(0), 1) };
}

pub fn client(h: HWND) -> (i32, i32) {
    let mut r: RECT = unsafe { std::mem::zeroed() };
    unsafe { GetClientRect(h, &mut r) };
    (r.right, r.bottom)
}

pub type Item<'a> = (usize, &'a str); // command id and label; id 0 = separator

/// The menus of a tool: they are never shown themselves, `show_menu` takes their rows. A row has its label as Windows keeps it.
pub fn menu(items: &[(&str, &[Item])]) -> HMENU {
    unsafe {
        let bar = CreateMenu();
        for (title, sub) in items {
            let m = CreatePopupMenu();
            for &(id, label) in *sub {
                AppendMenuW(m, if id == 0 { MF_SEPARATOR } else { MF_STRING }, id, w(label).as_ptr());
            }
            AppendMenuW(bar, MF_POPUP, m as usize, w(title).as_ptr());
        }
        bar
    }
}

/// The label of a command, and whether it is checked.
pub fn command_row(menu: HMENU, id: usize) -> (String, bool) {
    let mut b = [0u16; 200];
    unsafe {
        GetMenuStringW(menu, id as u32, b.as_mut_ptr(), b.len() as i32, MF_BYCOMMAND);
        (from_w(&b), GetMenuState(menu, id as u32, MF_BYCOMMAND) & MF_CHECKED != 0)
    }
}

/// The commands of a menu in their order, 0 for a line between them.
pub fn commands_of(menu: HMENU) -> Vec<usize> {
    unsafe { (0..GetMenuItemCount(menu)).map(|i| GetMenuItemID(menu, i) as usize).collect() }
}

/// Our menu with these commands of `menu`, 0 = a line. At a point of the screen or under a button. Returns the chosen command, or 0.
pub fn show_menu(h: HWND, menu: HMENU, ids: &[usize], at: POINT, button: Option<RECT>) -> usize {
    use rust_explorer::shared_menu::{Row, show};
    let labels: Vec<(usize, String, bool)> = ids.iter().map(|&id| {
        let (label, on) = if id == 0 { Default::default() } else { command_row(menu, id) };
        (id, label, on)
    }).collect();
    let rows: Vec<Row> = labels.iter().map(|(id, label, on)| match id {
        0 => Row::Sep,
        id => Row::Item { id: *id, glyph: "", label, checked: *on, off: false },
    }).collect();
    show(h, &rows, at, button).max(0) as usize
}


mod controls;
mod dialogs;
mod focus;
pub use controls::*;
pub use dialogs::*;
pub use focus::keep_focus;

pub const MAIN: u32 = WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN;

/// How theme paints a push button.
pub const KIND_TAB: usize = 1;
pub const KIND_FLAT: usize = 2; // with "wr-active" it is the chosen one of several
pub const KIND_FLAT_STRIP: usize = 3; // flat, on the darker tab strip
pub const KIND_ACCENT: usize = 4;

/// For WM_GETMINMAXINFO: the window gets no smaller than that, in logical pixels.
pub fn no_smaller(lp: LPARAM, width: i32, height: i32) {
    unsafe { (*(lp as *mut MINMAXINFO)).ptMinTrackSize = POINT { x: px(width), y: px(height) } };
}

/// How wide the text of a control is, in its own font.
pub fn text_width(h: HWND) -> i32 {
    let s = w(&text(h));
    let mut size = SIZE { cx: 0, cy: 0 };
    unsafe {
        let dc = GetDC(h);
        let old = SelectObject(dc, send(h, WM_GETFONT, 0, 0) as HGDIOBJ);
        GetTextExtentPoint32W(dc, s.as_ptr(), s.len() as i32 - 1, &mut size);
        SelectObject(dc, old);
        ReleaseDC(h, dc);
    }
    size.cx
}

/// The title bar of the window is ours, over a strip of tabs or right above the rest. It is part of the client area: caption::height.
pub fn own_title(h: HWND, tabs: bool) {
    unsafe { SetPropW(h, w(if tabs { "wr-strip" } else { "wr-title" }).as_ptr(), 1 as HANDLE) };
}

pub fn set_active(button: HWND, on: bool) {
    unsafe {
        SetPropW(button, w("wr-active").as_ptr(), on as usize as HANDLE);
        InvalidateRect(button, null(), 0);
    }
}

pub fn set_kind(button: HWND, kind: usize) {
    unsafe { SetPropW(button, w("wr-kind").as_ptr(), kind as HANDLE) };
}
