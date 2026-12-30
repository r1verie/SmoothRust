//! Paints every window in the style picked in the bar's menu (common::style), live. One subclass per top-level window,
//! so the tools themselves know nothing about colours. Message boxes and file dialogs are Windows' own and stay so.
use crate::gui::*;
use std::cell::Cell;
use std::ptr::{null, null_mut};
use windows_sys::Win32::{
    Graphics::{Dwm::DwmSetWindowAttribute, Gdi::*},
    System::Threading::GetCurrentThreadId,
    UI::Shell::{DefSubclassProc, SetWindowSubclass},
};
use winrust_common::{caption, style::{self, pal}};

thread_local! {
    static BG: Cell<(u32, isize)> = const { Cell::new((0, 0)) };
    static FONT: Cell<isize> = const { Cell::new(0) };
}

/// The interface face of the current style (for hand-painted text drawn with draw::Font).
pub fn ui_face() -> &'static str {
    style::sans_face()
}

/// The interface font of the current style.
pub fn ui_font() -> HFONT {
    FONT.with(|f| {
        if f.get() == 0 {
            f.set(font(ui_face(), 9) as isize);
        }
        f.get() as HFONT
    })
}

/// One brush for the colour in use. Menus keep the handle, so it is replaced only when the colour changes:
/// the old one is not deleted (a handful per style switch), another window may still paint with it.
fn brush() -> HBRUSH {
    let colour = pal().bg;
    let (made_for, brush) = BG.get();
    if brush != 0 && made_for == colour {
        return brush as HBRUSH;
    }
    let brush = unsafe { CreateSolidBrush(colour) };
    BG.set((colour, brush as isize));
    brush
}

/// Whether a tab this wide has its closing cross: a narrow one would be little else, so there only the current one has it.
pub fn tab_cross(width: i32, active: bool) -> bool {
    active || width >= px(70)
}

/// The darker band behind notepad's tabs; the title bar takes it too.
pub fn strip() -> u32 {
    let p = pal();
    crate::anim::mix(p.bg, 0, if style::style().light() { 0.06 } else { 0.3 })
}

pub(super) fn fill(dc: HDC, r: &RECT, colour: u32) {
    unsafe {
        let b = CreateSolidBrush(colour);
        FillRect(dc, r, b);
        DeleteObject(b);
    }
}

pub(super) fn label(dc: HDC, s: &str, r: RECT, colour: u32, format: u32) {
    unsafe {
        SetBkMode(dc, TRANSPARENT as i32);
        winrust_common::dwrite::draw_text(dc, s, r, colour, format | DT_SINGLELINE | DT_VCENTER);
    }
}

/// Call once the controls exist.
pub fn attach(main: HWND) {
    unsafe { SetWindowSubclass(main, Some(window_proc), 1, 0) };
    apply(main);
}

/// RichEdit takes its colours through messages of its own.
pub fn colour(edit: HWND) {
    send(edit, crate::richedit::EM_SETBKGNDCOLOR, 0, pal().bg as isize);
    text_colour(edit, pal().text);
}

/// Recolours the text of a RichEdit; that alone does not make it "modified".
pub fn text_colour(edit: HWND, colour: u32) {
    use crate::richedit::*;
    let mut f: CHARFORMATW = unsafe { std::mem::zeroed() };
    f.cbSize = size_of::<CHARFORMATW>() as u32;
    f.dwMask = CFM_COLOR;
    f.crTextColor = colour;
    let dirty = send(edit, EM_GETMODIFY, 0, 0);
    for scope in [SCF_DEFAULT, SCF_ALL] {
        send(edit, EM_SETCHARFORMAT, scope as usize, &f as *const _ as isize);
    }
    send(edit, EM_SETMODIFY, dirty as usize, 0);
}

unsafe extern "system" fn style_child(h: HWND, _: LPARAM) -> i32 {
    let mut name = [0u16; 64];
    unsafe { GetClassNameW(h, name.as_mut_ptr(), 64) };
    let class = from_w(&name).to_ascii_lowercase();
    let theme = match (class.as_str(), style::style().light()) {
        ("edit" | "combobox", false) => "DarkMode_CFD",
        (_, false) => "DarkMode_Explorer",
        _ => "Explorer",
    };
    // a box of several lines has a scroll bar, which stays white in DarkMode_CFD
    let many = class == "edit" && unsafe { GetWindowLongW(h, GWL_STYLE) } & ES_MULTILINE != 0;
    let theme = if many && theme == "DarkMode_CFD" { "DarkMode_Explorer" } else { theme };
    unsafe { SetWindowTheme(h, w(theme).as_ptr(), null()) };
    if many || class == "listbox" {
        unsafe { SetWindowSubclass(h, Some(edge_proc), 2, 0) };
    }
    let p = pal();
    match class.as_str() {
        "richedit50w" => colour(h),
        "syslistview32" => {
            send(h, LVM_SETBKCOLOR, 0, p.bg as isize);
            send(h, LVM_SETTEXTBKCOLOR, 0, p.bg as isize);
            send(h, LVM_SETTEXTCOLOR, 0, p.text as isize);
            unsafe { SetWindowSubclass(h, Some(header_proc), 2, 0) };
        }
        "systreeview32" => {
            send(h, TVM_SETBKCOLOR, 0, p.bg as isize);
            send(h, TVM_SETTEXTCOLOR, 0, p.text as isize);
        }
        _ => {}
    }
    1
}

struct Fonts {
    old: isize,
    new: isize,
}

unsafe extern "system" fn swap_font(h: HWND, lp: LPARAM) -> i32 {
    let f = unsafe { &*(lp as *const Fonts) };
    if send(h, WM_GETFONT, 0, 0) == f.old {
        send(h, WM_SETFONT, f.new as usize, 1);
    }
    1
}

/// (Re)colours the window, its title bar, menu and controls.
fn apply(main: HWND) {
    let p = pal();
    let dark = !style::style().light() as i32;
    unsafe {
        // 20 dark title bar, 35 caption colour, 36 caption text (the last two are Windows 11 only, ignored elsewhere)
        let bar = if has_strip(main) { strip() } else { p.bg };
        for (attr, value) in [(20, dark as u32), (35, bar), (36, p.text)] {
            DwmSetWindowAttribute(main, attr, (&value as *const u32).cast(), 4);
        }
        if has_strip(main) || has(main, "wr-title") {
            caption::dress(main, bar, p.text);
            style::menus();
        }
        EnumChildWindows(main, Some(style_child), 0);
        RedrawWindow(main, null(), null_mut(), RDW_INVALIDATE | RDW_ERASE | RDW_ALLCHILDREN | RDW_FRAME);
    }
}

/// The main window, with the strip of tabs under a title bar of ours.
fn has_strip(h: HWND) -> bool {
    has(h, "wr-strip")
}

fn has(h: HWND, prop: &str) -> bool {
    !unsafe { GetPropW(h, w(prop).as_ptr()) }.is_null()
}

fn restyle(main: HWND) {
    style::reload();
    let old = FONT.get();
    if old != 0 {
        FONT.set(0);
        let f = Fonts { old, new: ui_font() as isize };
        unsafe {
            EnumChildWindows(main, Some(swap_font), &f as *const Fonts as isize);
            DeleteObject(old as HFONT);
        }
    }
    apply(main);
    crate::gui::apply_icon(main);
}

unsafe extern "system" fn post_restyle(h: HWND, _: LPARAM) -> i32 {
    unsafe { PostMessageW(h, style::msg(), 0, 0) };
    1
}

mod paint;
use paint::{draw_button, edge_proc, header_proc};

unsafe extern "system" fn window_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM, _: usize, _: usize) -> LRESULT {
    if msg == style::msg() {
        restyle(h);
        return 0;
    }
    // Windows' light or dark mode changed: only the first window asked sees it, so that one tells the rest, itself too
    if (msg == WM_THEMECHANGED || (msg == WM_SETTINGCHANGE && wp == 0)) && style::refresh_windows_look() {
        unsafe { EnumThreadWindows(GetCurrentThreadId(), Some(post_restyle), 0) };
    }
    unsafe {
        match msg {
            WM_ERASEBKGND if has_strip(h) => return 1, // it paints all of itself
            WM_ERASEBKGND => {
                let mut r: RECT = std::mem::zeroed();
                GetClientRect(h, &mut r);
                r.top = caption::height(h); // that paints itself
                FillRect(wp as HDC, &r, brush());
                return 1;
            }
            WM_CTLCOLOREDIT | WM_CTLCOLORSTATIC | WM_CTLCOLORLISTBOX | WM_CTLCOLORBTN => {
                SetTextColor(wp as HDC, pal().text);
                SetBkColor(wp as HDC, pal().bg);
                return brush() as LRESULT;
            }
            WM_MEASUREITEM | WM_DRAWITEM if rust_explorer::shared_menu::message(h, msg, lp) => return 1,
            WM_NOTIFY if (*(lp as *const NMHDR)).code == NM_CUSTOMDRAW => {
                if let Some(r) = draw_button(&*(lp as *const NMCUSTOMDRAW)) {
                    return r;
                }
            }
            _ => {}
        }
        DefSubclassProc(h, msg, wp, lp)
    }
}
