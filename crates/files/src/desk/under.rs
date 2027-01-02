//! Room for the windows of others right above the desktop (#77).
//!
//! Without Explorer the desktop that Windows knows is an empty window of `ShellAppRuntime`. Windows keeps it below all
//! others and nobody else can take its place, so ours stands right above it. What a program puts at the very bottom, or
//! right above the desktop Windows names (PecoFence, Rainmeter), then ends up between the two, where nobody sees it.
//!
//! We go below such a window. If it comes back under us, its program looks for its place again and again: then our desktop
//! moves into the one of Windows, as its child, and nothing can get between them any more.
use crate::*;
use std::cell::{Cell, RefCell};
use windows_sys::Win32::Graphics::{Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute}, Gdi::MapWindowPoints};

thread_local! {
    /// Our desktop, once it is inside the one of Windows.
    static INSIDE: Cell<isize> = const { Cell::new(0) };
    /// The windows we have gone below already.
    static BEFORE: RefCell<Vec<isize>> = const { RefCell::new(Vec::new()) };
    static REFUSED: Cell<bool> = const { Cell::new(false) };
}

/// Our desktop, if it is a child of the one of Windows; null while it is a window of its own.
pub(crate) fn inside() -> HWND { INSIDE.get() as HWND }

unsafe fn class(h: HWND) -> String {
    let mut c = [0u16; 32];
    let n = GetClassNameW(h, c.as_mut_ptr(), c.len() as i32);
    String::from_utf16_lossy(&c[..n.max(0) as usize])
}
unsafe fn pid(h: HWND) -> u32 {
    let mut p = 0;
    GetWindowThreadProcessId(h, &mut p);
    p
}
/// Is there anything of it to be seen?
unsafe fn shows(h: HWND) -> bool {
    let (mut r, mut cloaked) = (RECT::default(), 0u32);
    IsWindowVisible(h) != 0 && IsIconic(h) == 0 && GetWindowRect(h, &mut r) != 0 && r.right > r.left && r.bottom > r.top
        && (DwmGetWindowAttribute(h, DWMWA_CLOAKED as u32, (&raw mut cloaked).cast(), 4) < 0 || cloaked == 0)
}
/// The first window of another program that shows between `h` and the desktop of Windows.
unsafe fn between(h: HWND, shell: HWND, ours: [u32; 2]) -> Option<HWND> {
    let mut w = GetWindow(h, GW_HWNDNEXT);
    for _ in 0..500 {
        if w.is_null() || w == shell { return None; }
        if shows(w) && !ours.contains(&pid(w)) { return Some(w); }
        w = GetWindow(w, GW_HWNDNEXT);
    }
    None
}

/// Now and then. As a rule the desktop of Windows is right below us, and that is all there is to look at.
pub unsafe fn check(h: HWND) {
    let shell = GetShellWindow();
    if !inside().is_null() || shell.is_null() || shell == h || GetWindow(h, GW_HWNDNEXT) == shell || class(shell) != "Progman" { return; }
    look(h, shell, [pid(h), pid(shell)]);
}
unsafe fn look(h: HWND, shell: HWND, ours: [u32; 2]) {
    let Some(w) = between(h, shell, ours) else { return };
    if BEFORE.with_borrow(|b| b.contains(&(w as isize))) {
        // Below it and above it in turns, it would only flicker.
        if REFUSED.get() || enter(h, shell) { return; }
        REFUSED.set(true);
        return;
    }
    BEFORE.with_borrow_mut(|b| {
        b.retain(|w| IsWindow(*w as HWND) != 0);
        b.push(w as isize);
    });
    SetWindowPos(h, HWND_BOTTOM, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
}

unsafe fn enter(h: HWND, shell: HWND) -> bool {
    let style = GetWindowLongW(h, GWL_STYLE);
    SetWindowLongW(h, GWL_STYLE, (style as u32 & !WS_POPUP | WS_CHILD | WS_CLIPSIBLINGS) as i32);
    SetParent(h, shell);
    if GetAncestor(h, GA_PARENT) != shell {
        SetWindowLongW(h, GWL_STYLE, style);
        return false;
    }
    INSIDE.set(h as isize);
    cover(h);
    listen();
    stand_in(shell);
    true
}

/// The desktop over all screens, wherever it is.
pub unsafe fn cover(h: HWND) {
    let (x, y, cx, cy) = virt();
    let mut p = POINT { x, y };
    if !inside().is_null() { MapWindowPoints(ptr::null_mut(), GetParent(h), &mut p, 1); }
    SetWindowPos(h, HWND_BOTTOM, p.x, p.y, cx, cy, SWP_NOACTIVATE); // WM_SIZE lays out
}

/// Only windows of their own are told about new screens and settings, and are found by those who look for a desktop.
/// This one, which is never seen, passes it all on.
unsafe fn listen() {
    // The desktop has a class of this name already, with its own procedure: another module, another class.
    let (inst, class) = (GetModuleHandleW(w("shell32.dll").as_ptr()), w("Progman"));
    RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(ear), hInstance: inst, lpszClassName: class.as_ptr(), ..std::mem::zeroed() });
    CreateWindowExW(WS_EX_TOOLWINDOW, class.as_ptr(), w("rs-desktop").as_ptr(), WS_POPUP, 0, 0, 0, 0, ptr::null_mut(), ptr::null_mut(), inst, ptr::null());
}
fn passed_on(m: u32) -> bool {
    m >= 0xC000 // registered by name
        || matches!(m, WM_SETTINGCHANGE | WM_DISPLAYCHANGE | WM_DPICHANGED | WM_THEMECHANGED | WM_SYSCOLORCHANGE | WM_FONTCHANGE | super::SPAWN_WORKERW)
}
unsafe extern "system" fn ear(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if passed_on(m) && !inside().is_null() { return SendMessageW(inside(), m, wp, lp); }
    DefWindowProcW(h, m, wp, lp)
}

/// "Show desktop icons", as Explorer's desktop is told by others.
pub(super) const TOGGLE_ICONS: usize = 0x7402;

/// Those who hide the icons of the desktop to show their own look for its view right inside the desktop of Windows.
unsafe fn stand_in(shell: HWND) {
    if !cfg!(test) { tell_hidden(icons_hidden()); }
    CreateWindowExW(0, w("SHELLDLL_DefView").as_ptr(), ptr::null(), WS_CHILD, 0, 0, 0, 0, shell, ptr::null_mut(), GetModuleHandleW(ptr::null()), ptr::null());
}
/// Windows keeps for all programs whether the icons are hidden. It is asked there, so it has to be right.
pub(crate) fn tell_hidden(hidden: bool) {
    const HIDE_ICONS: i32 = 1 << 12;
    if inside().is_null() { return; }
    let mut s: SHELLSTATEW = unsafe { std::mem::zeroed() };
    unsafe {
        SHGetSetSettings((&raw mut s).cast(), SSF_HIDEICONS, 0);
        if (s._bitfield1 & HIDE_ICONS != 0) == hidden { return; }
        s._bitfield1 ^= HIDE_ICONS;
        SHGetSetSettings((&raw mut s).cast(), SSF_HIDEICONS, 1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::System::StationsAndDesktops::{CloseDesktop, CreateDesktopW, SetThreadDesktop};

    #[test]
    fn a_window_of_others_is_never_under_the_desktop_for_long() {
        #[link(name = "user32", kind = "raw-dylib")]
        unsafe extern "system" { fn SetShellWindow(h: HWND) -> i32; }
        // A desktop of its own that is never shown, with a shell window of its own.
        std::thread::spawn(|| unsafe {
            let d = CreateDesktopW(w("smooth-test-under").as_ptr(), ptr::null(), ptr::null(), 0, 0x1000_0000, ptr::null());
            assert!(!d.is_null() && SetThreadDesktop(d) != 0);
            let inst = GetModuleHandleW(ptr::null());
            RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(DefWindowProcW), hInstance: inst, lpszClassName: w("Progman").as_ptr(), ..std::mem::zeroed() });
            RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(super::super::defview_proc), hInstance: inst, lpszClassName: w("SHELLDLL_DefView").as_ptr(), ..std::mem::zeroed() });
            let make = |class: &str| CreateWindowExW(WS_EX_TOOLWINDOW, w(class).as_ptr(), ptr::null(), WS_POPUP | WS_VISIBLE, 0, 0, 90, 90, ptr::null_mut(), ptr::null_mut(), inst, ptr::null());
            let shell = make("Progman");
            assert!(SetShellWindow(shell) != 0 && GetShellWindow() == shell);
            let (desk, fence) = (make("Progman"), make("STATIC"));
            let down = |h| SetWindowPos(h, HWND_BOTTOM, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
            down(desk);
            assert!(GetWindow(desk, GW_HWNDNEXT) == shell && between(desk, shell, [0; 2]).is_none());
            // Right above the desktop of Windows, so under ours.
            down(fence);
            assert_eq!(between(desk, shell, [0; 2]), Some(fence));
            assert_eq!(between(desk, shell, [pid(desk); 2]), None); // our own windows may be there
            look(desk, shell, [0; 2]);
            assert!(GetWindow(desk, GW_HWNDNEXT) == shell && GetWindow(fence, GW_HWNDNEXT) == desk && inside().is_null());
            // It insists.
            down(fence);
            look(desk, shell, [0; 2]);
            assert!(inside() == desk && GetParent(desk) == shell && GetWindow(fence, GW_HWNDNEXT) == shell);
            assert!(split_root_is(desk, desk));
            let (mut r, all) = (RECT::default(), virt());
            GetWindowRect(desk, &mut r);
            assert_eq!((r.left, r.top, r.right - r.left, r.bottom - r.top), all);
            let ear = FindWindowW(w("Progman").as_ptr(), w("rs-desktop").as_ptr());
            assert!(!ear.is_null() && IsWindowVisible(ear) == 0);
            assert!(!FindWindowExW(shell, ptr::null_mut(), w("SHELLDLL_DefView").as_ptr(), ptr::null()).is_null());
            INSIDE.set(0);
            for h in [ear, fence, desk, shell] { DestroyWindow(h); }
            CloseDesktop(d);
        }).join().unwrap();
    }
    unsafe fn split_root_is(h: HWND, root: HWND) -> bool {
        DESKTOP.store(true, Relaxed);
        let ok = split::root(h) == root;
        DESKTOP.store(false, Relaxed);
        ok
    }
    #[test]
    fn what_only_a_window_of_its_own_hears_is_passed_on() {
        assert!([WM_DISPLAYCHANGE, WM_SETTINGCHANGE, WM_DPICHANGED, crate::desk::SPAWN_WORKERW, 0xC123].into_iter().all(passed_on));
        assert!(![WM_CLOSE, WM_DESTROY, WM_PAINT, WM_TIMER, WM_COMMAND, WM_CREATE].into_iter().any(passed_on));
    }
}
