//! The title bar of our windows, painted by ourselves: that of Windows has buttons of 46x29, newer programs 46x32.
//! It is the top of the client area, `height` tall: what is in the window begins below it. Moving, sizing, the window
//! menu, snap layouts, the shadow and the round corners are still those of Windows.
use std::cell::RefCell;
use std::collections::HashMap;
use std::ptr::{null, null_mut};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::*,
    UI::{HiDpi::*, Input::KeyboardAndMouse::*, Shell::*, WindowsAndMessaging::*},
};

/// The line at the top and the buttons, at 100 %.
const LINE: i32 = 1;
const BUTTON: (i32, i32) = (46, 32);
const ID: usize = 0x5344;

#[derive(Clone, Copy, Default)]
struct Look {
    bg: u32,
    text: u32,
    active: bool,
    hot: u32,
    pressed: u32,
}
/// What a window puts in its title bar instead of its name, such as tabs.
#[derive(Clone, Copy)]
pub struct Guest {
    /// Draws it in this room, with this colour for what is written.
    pub paint: fn(HWND, HDC, RECT, u32),
    /// Is there something at this point that the mouse can use? It gets the messages for it then, as elsewhere in the window.
    pub takes: fn(HWND, i32, i32) -> bool,
}
thread_local! { static GUESTS: RefCell<HashMap<isize, Guest>> = RefCell::new(HashMap::new()); }
fn guest(h: HWND) -> Option<Guest> {
    GUESTS.with_borrow(|g| g.get(&(h as isize)).copied())
}
pub fn invite(h: HWND, guest: Guest) {
    GUESTS.with_borrow_mut(|g| g.insert(h as isize, guest));
}
/// The guest has changed.
pub fn repaint(h: HWND) {
    unsafe { paint(h) };
}
/// The room for a guest: from the icon to the buttons.
pub fn room(h: HWND) -> RECT {
    unsafe {
        let mut cr: RECT = std::mem::zeroed();
        GetClientRect(h, &mut cr);
        let bottom = height(h);
        RECT { left: px(h, 31), top: bottom - px(h, BUTTON.1), right: buttons(h, cr.right)[0].1.left - px(h, 8), bottom }
    }
}

thread_local! { static LOOKS: RefCell<HashMap<isize, Look>> = RefCell::new(HashMap::new()); }

fn look(h: HWND) -> Look {
    LOOKS.with_borrow(|l| l.get(&(h as isize)).copied().unwrap_or_default())
}
/// Changes the look, and paints it when something is different.
fn change(h: HWND, f: impl FnOnce(&mut Look)) {
    let differs = LOOKS.with_borrow_mut(|l| {
        let it = l.entry(h as isize).or_default();
        let old = *it;
        f(it);
        (old.bg, old.text, old.active, old.hot, old.pressed) != (it.bg, it.text, it.active, it.hot, it.pressed)
    });
    if differs {
        unsafe { paint(h) };
    }
}

/// Takes over the title bar of `h`, or changes its colours (COLORREF).
pub fn dress(h: HWND, bg: u32, text: u32) {
    unsafe {
        let mut data = 0usize;
        if GetWindowSubclass(h, Some(proc), ID, &mut data) == 0 {
            LOOKS.with_borrow_mut(|l| l.insert(h as isize, Look { active: GetForegroundWindow() == h, ..Default::default() }));
            SetWindowSubclass(h, Some(proc), ID, 0);
            SetWindowPos(h, null_mut(), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED);
        }
    }
    change(h, |l| (l.bg, l.text) = (bg, text));
}

unsafe fn px(h: HWND, v: i32) -> i32 {
    unsafe { (v * GetDpiForWindow(h).max(96) as i32 + 48) / 96 }
}
/// The thickness of the edge that sizes the window. A maximized window has it outside the screen.
unsafe fn edge(h: HWND) -> i32 {
    unsafe {
        let dpi = GetDpiForWindow(h).max(96);
        GetSystemMetricsForDpi(SM_CXSIZEFRAME, dpi) + GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi)
    }
}
/// How much of the client area the title bar takes, from its top. 0: this window has none of ours.
pub fn height(h: HWND) -> i32 {
    unsafe {
        let mut data = 0usize;
        if GetWindowSubclass(h, Some(proc), ID, &mut data) == 0 || !ours(h) {
            return 0;
        }
        px(h, BUTTON.1) + if IsZoomed(h) != 0 { 0 } else { px(h, LINE) }
    }
}
/// Not in full screen, where the window has no title bar, and not as an icon.
unsafe fn ours(h: HWND) -> bool {
    unsafe { GetWindowLongW(h, GWL_STYLE) as u32 & WS_CAPTION == WS_CAPTION }
}
/// The buttons in the client area, from the left.
unsafe fn buttons(h: HWND, width: i32) -> [(u32, RECT); 3] {
    unsafe {
        let (bottom, w, tall, right) = (height(h), px(h, BUTTON.0), px(h, BUTTON.1), width);
        [HTMINBUTTON, HTMAXBUTTON, HTCLOSE].map(|hit| {
            let i = match hit { HTMINBUTTON => 3, HTMAXBUTTON => 2, _ => 1 };
            (hit, RECT { left: right - i * w, top: bottom - tall, right: right - (i - 1) * w, bottom })
        })
    }
}

fn mix(a: u32, b: u32, t: f32) -> u32 {
    let part = |s: u32| {
        let (x, y) = ((a >> s & 255) as f32, (b >> s & 255) as f32);
        ((x + (y - x) * t).round() as u32) << s
    };
    part(0) | part(8) | part(16)
}

unsafe fn font(name: &str, size: i32, quality: u32) -> HFONT {
    let name: Vec<u16> = name.encode_utf16().chain([0]).collect();
    unsafe { CreateFontW(-size, 0, 0, 0, 400, 0, 0, 0, DEFAULT_CHARSET as u32, 0, 0, quality, 0, name.as_ptr()) }
}
unsafe fn icon(h: HWND) -> HICON {
    unsafe {
        for which in [ICON_SMALL, ICON_SMALL2, ICON_BIG] {
            let i = SendMessageW(h, WM_GETICON, which as usize, 0);
            if i != 0 {
                return i as HICON;
            }
        }
        GetClassLongPtrW(h, GCLP_HICONSM) as HICON
    }
}

unsafe fn paint(h: HWND) {
    unsafe {
        if !ours(h) || IsWindowVisible(h) == 0 {
            return;
        }
        let mut cr: RECT = std::mem::zeroed();
        GetClientRect(h, &mut cr);
        let (w, tall) = (cr.right, height(h));
        if w <= 0 || tall <= 0 || IsIconic(h) != 0 {
            return;
        }
        let l = look(h);
        let dc = GetDC(h);
        let mem = CreateCompatibleDC(dc);
        let mut info: BITMAPINFO = std::mem::zeroed();
        info.bmiHeader = BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -tall, biPlanes: 1, biBitCount: 32, ..std::mem::zeroed() };
        let mut bits = null_mut();
        let bmp = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
        if !bmp.is_null() {
            let old = SelectObject(mem, bmp as HGDIOBJ);
            let fill = |r: &RECT, c: u32| {
                SetBkColor(mem, c);
                ExtTextOutW(mem, 0, 0, ETO_OPAQUE, r, null(), 0, null());
            };
            fill(&RECT { left: 0, top: 0, right: w, bottom: tall }, l.bg);
            SetBkMode(mem, TRANSPARENT as i32);
            let ink = if l.active { l.text } else { mix(l.bg, l.text, 0.55) };
            let all = buttons(h, w);
            let f = font("Segoe Fluent Icons", px(h, 10), ANTIALIASED_QUALITY as u32);
            let before = SelectObject(mem, f as HGDIOBJ);
            // Windows 10 has the same signs under another name
            let mut face = [0u16; 32];
            let n = GetTextFaceW(mem, 32, face.as_mut_ptr()).max(1) as usize;
            let f = if String::from_utf16_lossy(&face[..n - 1]) == "Segoe Fluent Icons" { f } else {
                let other = font("Segoe MDL2 Assets", px(h, 10), ANTIALIASED_QUALITY as u32);
                SelectObject(mem, other as HGDIOBJ);
                DeleteObject(f as HGDIOBJ);
                other
            };
            for (hit, r) in all {
                let (r, hot, down) = (r, l.hot == hit, l.hot == hit && l.pressed == hit);
                let mut c = ink;
                if hot && hit == HTCLOSE {
                    fill(&r, mix(0x001C_2BC4, l.bg, if down { 0.15 } else { 0.0 }));
                    c = 0x00FF_FFFF;
                } else if hot {
                    fill(&r, mix(l.bg, l.text, if down { 0.07 } else { 0.105 }));
                    c = l.text;
                }
                SetTextColor(mem, c);
                let sign = [match hit { HTMINBUTTON => 0xE921u16, HTMAXBUTTON if IsZoomed(h) != 0 => 0xE923, HTMAXBUTTON => 0xE922, _ => 0xE8BB }];
                let mut r = r;
                DrawTextW(mem, sign.as_ptr(), 1, &mut r, DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
            }
            SelectObject(mem, before);
            DeleteObject(f as HGDIOBJ);
            let size = px(h, 16);
            let mid = tall - px(h, BUTTON.1) / 2;
            let (ic, mut x) = (icon(h), px(h, 9));
            if !ic.is_null() {
                DrawIconEx(mem, x, mid - size / 2, ic, size, size, 0, null_mut(), DI_NORMAL);
                x += size + px(h, 6);
            }
            let mut text = [0u16; 512];
            let n = if guest(h).is_some() { 0 } else { GetWindowTextW(h, text.as_mut_ptr(), 512) };
            let f = font("Segoe UI", px(h, 12), CLEARTYPE_QUALITY as u32);
            let before = SelectObject(mem, f as HGDIOBJ);
            SetTextColor(mem, ink);
            let mut r = RECT { left: x, top: mid - px(h, 12), right: all[0].1.left - px(h, 8), bottom: mid + px(h, 12) };
            DrawTextW(mem, text.as_ptr(), n, &mut r, DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS);
            SelectObject(mem, before);
            DeleteObject(f as HGDIOBJ);
            if let Some(g) = guest(h) {
                (g.paint)(h, mem, room(h), ink);
            }
            BitBlt(dc, 0, 0, w, tall, mem, 0, 0, SRCCOPY);
            SelectObject(mem, old);
            DeleteObject(bmp as HGDIOBJ);
        }
        DeleteDC(mem);
        ReleaseDC(h, dc);
    }
}

unsafe fn hit(h: HWND, l: LPARAM, given: LRESULT) -> LRESULT {
    unsafe {
        let mut p = POINT { x: (l & 0xFFFF) as i16 as i32, y: (l >> 16 & 0xFFFF) as i16 as i32 };
        ScreenToClient(h, &mut p);
        let mut cr: RECT = std::mem::zeroed();
        GetClientRect(h, &mut cr);
        if p.y >= height(h) || p.x < 0 || p.x >= cr.right {
            return given; // what is below, and the edges
        }
        let on = buttons(h, cr.right).into_iter().find(|(_, r)| p.x >= r.left && p.x < r.right).map(|b| b.0);
        let takes = guest(h).is_some_and(|g| (g.takes)(h, p.x, p.y));
        // over the buttons only a narrow part of the top sizes the window
        if IsZoomed(h) == 0 && p.y < if on.is_some() || takes { px(h, 3) } else { edge(h) } {
            return HTTOP as LRESULT;
        }
        match on {
            Some(b) => b as LRESULT,
            None if takes => HTCLIENT as LRESULT,
            None if p.x < px(h, 28) => HTSYSMENU as LRESULT,
            None => HTCAPTION as LRESULT,
        }
    }
}
fn button(w: WPARAM) -> bool {
    matches!(w as u32, HTMINBUTTON | HTMAXBUTTON | HTCLOSE)
}

unsafe extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM, _: usize, _: usize) -> LRESULT {
    unsafe {
        if m == WM_NCDESTROY {
            LOOKS.with_borrow_mut(|l| l.remove(&(h as isize)));
            GUESTS.with_borrow_mut(|g| g.remove(&(h as isize)));
            RemoveWindowSubclass(h, Some(proc), ID);
            return DefSubclassProc(h, m, w, l);
        }
        if !ours(h) {
            return DefSubclassProc(h, m, w, l);
        }
        match m {
            WM_NCCALCSIZE if w != 0 && IsIconic(h) == 0 => {
                let r = &mut (*(l as *mut NCCALCSIZE_PARAMS)).rgrc[0];
                let top = r.top;
                let done = DefSubclassProc(h, m, w, l);
                // maximized, the edge is outside the screen
                r.top = top + if IsZoomed(h) != 0 { edge(h) } else { 0 };
                done
            }
            WM_PAINT => {
                let mut r: RECT = std::mem::zeroed();
                let bar = GetUpdateRect(h, &mut r, 0) != 0 && r.top < height(h);
                let done = DefSubclassProc(h, m, w, l);
                if bar {
                    paint(h);
                }
                done
            }
            WM_SIZE => {
                // all of it now, while the edge is still being moved: painted later, the buttons would trail behind
                paint(h);
                let done = DefSubclassProc(h, m, w, l);
                if w as u32 != SIZE_MINIMIZED && IsWindowVisible(h) != 0 {
                    RedrawWindow(h, null(), null_mut(), RDW_UPDATENOW | RDW_ALLCHILDREN);
                }
                done
            }
            WM_NCACTIVATE => {
                let done = DefSubclassProc(h, m, w, -1);
                change(h, |l| l.active = w != 0);
                done
            }
            WM_SETTEXT | WM_SETICON => {
                // it would paint its title bar over ours
                let style = GetWindowLongW(h, GWL_STYLE);
                let seen = style as u32 & WS_VISIBLE != 0;
                if seen { SetWindowLongW(h, GWL_STYLE, (style as u32 & !WS_VISIBLE) as i32); }
                let done = DefSubclassProc(h, m, w, l);
                if seen {
                    SetWindowLongW(h, GWL_STYLE, style);
                    paint(h);
                }
                done
            }
            WM_NCHITTEST => hit(h, l, DefSubclassProc(h, m, w, l)),
            WM_NCMOUSEMOVE => {
                let mut t = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE | TME_NONCLIENT, hwndTrack: h, dwHoverTime: 0 };
                TrackMouseEvent(&mut t);
                let held = GetKeyState(VK_LBUTTON as i32) < 0;
                change(h, |l| {
                    l.hot = if button(w) { w as u32 } else { 0 };
                    if !held { l.pressed = 0; }
                });
                DefSubclassProc(h, m, w, l)
            }
            WM_NCMOUSELEAVE => {
                change(h, |l| (l.hot, l.pressed) = (0, 0));
                DefSubclassProc(h, m, w, l)
            }
            WM_NCLBUTTONDOWN | WM_NCLBUTTONDBLCLK if button(w) => {
                change(h, |l| (l.hot, l.pressed) = (w as u32, w as u32));
                0
            }
            WM_NCLBUTTONUP if button(w) => {
                let meant = look(h).pressed == w as u32;
                change(h, |l| (l.hot, l.pressed) = (0, 0));
                if meant {
                    let what = match w as u32 {
                        HTMINBUTTON => SC_MINIMIZE,
                        HTMAXBUTTON if IsZoomed(h) != 0 => SC_RESTORE,
                        HTMAXBUTTON => SC_MAXIMIZE,
                        _ => SC_CLOSE,
                    };
                    PostMessageW(h, WM_SYSCOMMAND, what as usize, l);
                }
                0
            }
            _ => DefSubclassProc(h, m, w, l),
        }
    }
}
