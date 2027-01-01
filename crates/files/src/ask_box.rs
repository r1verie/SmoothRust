//! Our own questions and notices, looking like the window of a running copy: the same colours, font and buttons. In place
//! of the white boxes of Windows. The keyboard works as there: Tab and the arrows, Space, Enter, Esc, the first letter.
#![allow(unsafe_op_in_unsafe_fn)]
use crate::*;
use std::cell::Cell;
use windows_sys::Win32::{
    Graphics::Gdi::*,
    System::{Diagnostics::Debug::MessageBeep, LibraryLoader::GetModuleHandleW, Threading::GetCurrentThreadId},
    UI::{HiDpi::GetDpiForWindow, Input::KeyboardAndMouse::*},
};

const CLASS: &str = "RxAskBox";
const LEAVE: u32 = 0x02A3; // WM_MOUSELEAVE
const WIDTH: i32 = 484; // the inside of the window of a running copy

pub(crate) struct Ask<'a> {
    pub title: &'a str,
    pub heading: &'a str,
    /// A paragraph each; one that begins with a path is shortened in its middle.
    pub lines: &'a [String],
    pub check: Option<&'a str>,
    /// From the left; the first is in the accent colour.
    pub buttons: &'a [&'a str],
    /// The one Enter presses at first.
    pub first: usize,
}

struct Boxed<'a> {
    ask: &'a Ask<'a>,
    fonts: [HFONT; 2],
    lay: Lay,
    checked: Cell<bool>,
    hot: Cell<Option<usize>>, // the buttons, then the checkbox
    at: Cell<usize>, // where the keyboard is
    ring: Cell<bool>, // and whether that is shown
    down: Cell<Option<usize>>,
    tracking: Cell<bool>,
    done: Cell<Option<Option<usize>>>,
}
struct Lay { heading: RECT, lines: Vec<RECT>, check: RECT, buttons: Vec<RECT>, height: i32 }

fn is_path(s: &str) -> bool { s.trim_start_matches("→ ").get(1..3) == Some(":\\") || s.trim_start_matches("→ ").starts_with("\\\\") }

unsafe fn size(dc: HDC, s: &str, width: i32, flags: u32) -> (i32, i32) {
    let mut r = RECT { left: 0, top: 0, right: width, bottom: 0 };
    // a blank line is as high as any other, and Windows crashes over a text of no length that has no end either
    DrawTextW(dc, w(if s.is_empty() { " " } else { s }).as_ptr(), -1, &mut r, flags | DT_NOPREFIX | DT_CALCRECT);
    (r.right, r.bottom)
}
const WRAP: u32 = DT_WORDBREAK | DT_EDITCONTROL; // also inside a word too long for a line

unsafe fn lay(a: &Ask, fonts: [HFONT; 2]) -> Lay {
    let sc = ui::sc;
    let dc = GetDC(ptr::null_mut());
    let old = SelectObject(dc, fonts[0] as _);
    let (pad, right) = (sc(24), sc(WIDTH) - sc(24));
    let mut y = sc(14);
    let mut row = |h: i32, gap: i32| { let r = RECT { left: pad, top: y, right, bottom: y + h }; y += h + gap; r };
    let heading = row(size(dc, a.heading, right - pad, WRAP).1, sc(10));
    SelectObject(dc, fonts[1] as _);
    let lines = a.lines.iter().map(|l| row(if is_path(l) { sc(20) } else { size(dc, l, right - pad, WRAP).1.min(sc(320)) }, sc(2))).collect();
    let check = a.check.map_or(RECT::default(), |c| {
        row(0, sc(12));
        let mut r = row(sc(22), 0);
        r.right = r.right.min(r.left + sc(26) + size(dc, c, right, DT_SINGLELINE).0 + sc(4));
        r
    });
    row(0, sc(18));
    let line = row(sc(32), sc(14));
    let mut x = right;
    let mut buttons: Vec<RECT> = a.buttons.iter().rev().map(|b| {
        let r = RECT { left: x - sc(92).max(size(dc, b, right, DT_SINGLELINE).0 + sc(32)), right: x, ..line };
        x = r.left - sc(8);
        r
    }).collect();
    buttons.reverse();
    SelectObject(dc, old);
    ReleaseDC(ptr::null_mut(), dc);
    Lay { heading, lines, check, buttons, height: y }
}

impl Boxed<'_> {
    fn stops(&self) -> usize { self.ask.buttons.len() + self.ask.check.is_some() as usize }
    fn hit(&self, lp: LPARAM) -> Option<usize> {
        let (x, y) = (lp as i16 as i32, (lp >> 16) as i16 as i32);
        let inside = |r: &RECT| x >= r.left && x < r.right && y >= r.top && y < r.bottom;
        self.lay.buttons.iter().position(inside).or_else(|| inside(&self.lay.check).then_some(self.ask.buttons.len()))
    }
    fn press(&self, i: usize) {
        if i < self.ask.buttons.len() { self.done.set(Some(Some(i))); } else { self.checked.set(!self.checked.get()); }
    }
    unsafe fn draw(&self, dc: HDC, rc: RECT) {
        use winrust_common::style::{mix, on_accent};
        let (p, sc) = (ui::pal(), ui::sc);
        ui::fill(dc, rc, p.bg, 0);
        SetBkMode(dc, TRANSPARENT as i32);
        let write = |s: &str, mut r: RECT, c: u32, flags: u32| {
            SetTextColor(dc, c);
            DrawTextW(dc, w(s).as_ptr(), -1, &mut r, flags | DT_NOPREFIX);
        };
        let old = SelectObject(dc, self.fonts[0] as _);
        write(self.ask.heading, self.lay.heading, p.text, WRAP);
        SelectObject(dc, self.fonts[1] as _);
        for (l, r) in self.ask.lines.iter().zip(&self.lay.lines) {
            write(l, *r, p.dim, if is_path(l) { DT_SINGLELINE | DT_VCENTER | DT_PATH_ELLIPSIS } else { WRAP | DT_END_ELLIPSIS });
        }
        let ring = |r: RECT, rad: i32| if self.ring.get() {
            let out = |d: i32| RECT { left: r.left - d, top: r.top - d, right: r.right + d, bottom: r.bottom + d };
            ui::fill(dc, out(sc(3)), mix(p.bg, p.text, 0.75), rad + sc(6));
            ui::fill(dc, out(sc(3) - sc(1).max(1)), p.bg, rad + sc(4));
        };
        if let Some(label) = self.ask.check {
            let (r, i) = (self.lay.check, self.ask.buttons.len());
            let top = (r.top + r.bottom - sc(16)) / 2;
            let b = RECT { left: r.left, top, right: r.left + sc(16), bottom: top + sc(16) };
            if self.at.get() == i { ring(b, sc(8)); }
            let hot = self.hot.get() == Some(i);
            if self.checked.get() {
                ui::fill(dc, b, if hot { mix(p.accent, p.text, 0.15) } else { p.accent }, sc(8));
                let f = ui::font(11, 400, winrust_common::style::icon_face()) as HFONT;
                let was = SelectObject(dc, f as _);
                write("\u{E73E}", b, on_accent(), DT_CENTER | DT_VCENTER | DT_SINGLELINE);
                SelectObject(dc, was);
                DeleteObject(f as _);
            } else {
                ui::fill(dc, b, mix(p.bg, p.text, if hot { 0.55 } else { 0.4 }), sc(8));
                let e = sc(1).max(1);
                ui::fill(dc, RECT { left: b.left + e, top: b.top + e, right: b.right - e, bottom: b.bottom - e }, mix(p.bg, p.text, if hot { 0.10 } else { 0.04 }), sc(6));
            }
            write(label, RECT { left: r.left + sc(26), right: rc.right, ..r }, p.text, DT_SINGLELINE | DT_VCENTER);
        }
        for (i, (label, r)) in self.ask.buttons.iter().zip(&self.lay.buttons).enumerate() {
            if self.at.get() == i { ring(*r, sc(16)); }
            progress::draw_button(dc, *r, label, i == 0, self.hot.get() == Some(i));
        }
        SelectObject(dc, old);
    }
    unsafe fn key(&self, vk: u16, held: bool) {
        let (n, at) = (self.stops(), self.at.get());
        let to = |i: usize| { self.at.set(i % n); self.ring.set(true); };
        match vk {
            VK_ESCAPE => self.done.set(Some(None)),
            VK_RETURN | VK_SPACE if held => {} // from the key that opened this window: no answer
            VK_RETURN => self.done.set(Some(Some(if at < self.ask.buttons.len() { at } else { self.ask.first }))),
            VK_SPACE => self.press(at),
            VK_TAB if GetKeyState(VK_SHIFT as i32) < 0 => to(at + n - 1),
            VK_LEFT | VK_UP => to(at + n - 1),
            VK_TAB | VK_RIGHT | VK_DOWN => to(at + 1),
            _ => if let Some(c) = char::from_u32(vk as u32).filter(|c| c.is_ascii_alphanumeric()) {
                let mut with = (0..self.ask.buttons.len()).filter(|&i| self.ask.buttons[i].to_uppercase().starts_with(c));
                if let (Some(i), None) = (with.next(), with.next()) { self.press(i); }
            },
        }
    }
}

unsafe extern "system" fn proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let b = GetWindowLongPtrW(h, GWLP_USERDATA) as *const Boxed;
    if b.is_null() { return DefWindowProcW(h, m, wp, lp); }
    let b = &*b;
    let mut again = true;
    match m {
        WM_PAINT => {
            let mut ps: PAINTSTRUCT = std::mem::zeroed();
            let dc = BeginPaint(h, &mut ps);
            let mut rc = RECT::default();
            GetClientRect(h, &mut rc);
            progress::present_buffered(dc, rc.right, rc.bottom, |dc| b.draw(dc, rc));
            EndPaint(h, &ps);
            again = false;
        }
        WM_ERASEBKGND => return 1,
        WM_MOUSEMOVE => {
            if !b.tracking.replace(true) {
                TrackMouseEvent(&mut TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: h, dwHoverTime: 0 });
            }
            let hit = b.hit(lp);
            again = b.hot.replace(hit) != hit;
        }
        LEAVE => { b.tracking.set(false); b.hot.set(None); }
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => { b.down.set(b.hit(lp)); again = false; }
        WM_LBUTTONUP => if let Some(i) = b.down.take().filter(|&i| b.hit(lp) == Some(i)) { b.press(i); },
        WM_KEYDOWN => b.key(wp as u16, lp & (1 << 30) != 0),
        WM_CLOSE => b.done.set(Some(None)),
        _ => return DefWindowProcW(h, m, wp, lp),
    }
    if again { InvalidateRect(h, ptr::null(), 0); }
    0
}

/// Shows the box and waits: (the button, None when it was closed; the checkbox). `h` takes no clicks meanwhile.
pub(crate) fn show(h: HWND, ask: &Ask) -> (Option<usize>, bool) {
    unsafe {
        let root = if h.is_null() { h } else { GetAncestor(h, GA_ROOT) };
        // The sizes are kept for each thread, and a question may come from a worker.
        if !root.is_null() && GetWindowThreadProcessId(root, ptr::null_mut()) != GetCurrentThreadId() { ui::set_dpi(GetDpiForWindow(root)); }
        let owner = if root.is_null() || desk() || IsWindowVisible(root) == 0 { ptr::null_mut() } else { root };
        let fonts = [ui::font(17, 400, ui::ui_face()) as HFONT, ui::font(13, 400, ui::ui_face()) as HFONT];
        let lay = lay(ask, fonts);
        let (inst, class) = (GetModuleHandleW(ptr::null()), w(CLASS));
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(proc), hInstance: inst, lpszClassName: class.as_ptr(), hCursor: LoadCursorW(0 as _, IDC_ARROW), hIcon: LoadIconW(inst, 120 as _), ..std::mem::zeroed() });
        let (style, ex) = (WS_POPUP | WS_CAPTION | WS_SYSMENU, if owner.is_null() { WS_EX_TOPMOST } else { 0 });
        let mut r = RECT { left: 0, top: 0, right: ui::sc(WIDTH), bottom: lay.height };
        AdjustWindowRectEx(&mut r, style, 0, ex);
        let (ww, wh) = (r.right - r.left, r.bottom - r.top);
        let (x, y) = appchooser::centred(owner, ww, wh);
        let b = Boxed { ask, fonts, lay, checked: Cell::new(false), hot: Cell::new(None), at: Cell::new(ask.first), ring: Cell::new(ask.first != 0), down: Cell::new(None), tracking: Cell::new(false), done: Cell::new(None) };
        let win = CreateWindowExW(ex, class.as_ptr(), w(ask.title).as_ptr(), style, x, y, ww, wh, owner, ptr::null_mut(), inst, ptr::null());
        if !win.is_null() {
            SetWindowLongPtrW(win, GWLP_USERDATA, &b as *const Boxed as isize);
            ui::dark_title(win);
            let was = !owner.is_null() && IsWindowEnabled(owner) != 0;
            if was { EnableWindow(owner, 0); }
            ui::show_painted(win, || _ = ShowWindow(win, SW_SHOW));
            if owner.is_null() { winrust_common::fg::force(win); }
            SetForegroundWindow(win);
            SetFocus(win);
            let mut msg: MSG = std::mem::zeroed();
            while b.done.get().is_none() {
                if !winrust_common::msg::next(&mut msg) { PostQuitMessage(msg.wParam as i32); break; }
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            if was { EnableWindow(owner, 1); } // before the window goes: or another program's window comes to the front
            SetWindowLongPtrW(win, GWLP_USERDATA, 0);
            DestroyWindow(win);
            if was { SetForegroundWindow(owner); }
        }
        for f in fonts { DeleteObject(f as _); }
        (b.done.get().flatten(), b.checked.get())
    }
}

pub(crate) fn cancel_label() -> &'static str {
    t!("Отмена", "Cancel", ar: "إلغاء الأمر", ja: "キャンセル", pt: "Cancelar", zh: "取消", cs: "Zrušit", es: "Cancelar", de: "Abbrechen", fr: "Annuler", tr: "İptal", tw: "取消", ko: "취소", uk: "Скасувати", pl: "Anuluj")
}

/// In place of `MessageBoxW`: the same flags and answers. The first line of the text is the heading.
pub(crate) fn message(h: HWND, text: &str, title: &str, flags: u32) -> i32 {
    let yes = t!("Да", "Yes", ar: "نعم", ja: "はい", pt: "Sim", zh: "是", cs: "Ano", es: "Sí", de: "Ja", fr: "Oui", tr: "Evet", tw: "是", ko: "예", uk: "Так", pl: "Tak");
    let no = t!("Нет", "No", ar: "لا", ja: "いいえ", pt: "Não", zh: "否", cs: "Ne", es: "No", de: "Nein", fr: "Non", tr: "Hayır", tw: "否", ko: "아니요", uk: "Ні", pl: "Nie");
    let retry = t!("Повторить", "Retry", ar: "إعادة المحاولة", ja: "再試行", pt: "Tentar de novo", zh: "重试", cs: "Zkusit znovu", es: "Reintentar", de: "Wiederholen", fr: "Réessayer", tr: "Yeniden dene", tw: "重試", ko: "다시 시도", uk: "Повторити", pl: "Ponów");
    let (buttons, ids, closed): (Vec<&str>, &[i32], i32) = match flags & 0xF {
        MB_YESNO => (vec![yes, no], &[IDYES, IDNO], IDNO),
        MB_RETRYCANCEL => (vec![retry, cancel_label()], &[IDRETRY, IDCANCEL], IDCANCEL),
        _ => (vec!["OK"], &[IDOK], IDOK),
    };
    // What went wrong keeps the sound it had.
    if flags & 0xF0 != 0 { unsafe { MessageBeep(flags & 0xF0) }; }
    let lines: Vec<String> = text.lines().map(str::to_owned).collect();
    // A name in the title bar is no title for the text: then the text speaks for itself.
    let ours = title == "SmoothRust";
    let (heading, lines) = if ours { (lines.first().cloned().unwrap_or_default(), lines.get(1..).unwrap_or_default().to_vec()) } else { (title.to_owned(), lines) };
    let first = (flags & MB_DEFBUTTON2 != 0 && buttons.len() > 1) as usize;
    let (picked, _) = show(h, &Ask { title: if ours { title } else { "SmoothRust" }, heading: &heading, lines: &lines, check: None, buttons: &buttons, first });
    picked.map_or(closed, |i| ids[i])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everything_fits_and_nothing_overlaps() {
        unsafe {
            let fonts = [ui::font(17, 400, "Segoe UI") as HFONT, ui::font(13, 400, "Segoe UI") as HFONT];
            let long = "C:\\".to_string() + &"folder\\".repeat(60);
            let ask = Ask { title: "", heading: "File already exists", lines: &["x".repeat(900), long], check: Some("All"), buttons: &["Replace", "Skip", "Cancel"], first: 0 };
            let l = lay(&ask, fonts);
            assert!(l.heading.bottom < l.lines[0].top && l.lines[0].bottom <= l.lines[1].top && l.lines[1].bottom < l.check.top && l.check.bottom < l.buttons[0].top);
            assert!(l.lines[0].bottom - l.lines[0].top > ui::sc(60), "a word that is too long goes on in the next line");
            assert!(l.buttons.windows(2).all(|b| b[0].right < b[1].left) && l.buttons[2].right == ui::sc(WIDTH - 24) && l.buttons[2].bottom < l.height);
            for f in fonts { DeleteObject(f as _); }
        }
        assert!(is_path("→ C:\\a") && is_path("\\\\pc\\share") && !is_path("Name: a"));
    }

    #[test]
    fn a_blank_line_is_a_gap() {
        unsafe {
            let fonts = [ui::font(17, 400, "Segoe UI") as HFONT, ui::font(13, 400, "Segoe UI") as HFONT];
            let lines = ["a", "", "b"].map(str::to_string);
            let l = lay(&Ask { title: "", heading: "", lines: &lines, check: None, buttons: &["OK"], first: 0 }, fonts);
            assert!(l.lines[1].bottom > l.lines[1].top && l.lines[1].bottom <= l.lines[2].top);
            for f in fonts { DeleteObject(f as _); }
        }
    }

    /// To look at it: `--ignored`, with 1 to 3 in ASK_BOX.
    #[test]
    #[ignore]
    fn shows_a_box() {
        ui::init_scale();
        let lines = [r"C:\Users\Public\Desktop\EFI.zip".to_string(), r"→ C:\Users\Public\Downloads\a folder with quite a long name in it\and one more of them\EFI.zip".to_string()];
        match env::var("ASK_BOX").as_deref() {
            Ok("1") => _ = show(ptr::null_mut(), &Ask { title: "SmoothRust", heading: "File already exists", lines: &lines, check: Some("Apply to all remaining conflicts"), buttons: &["Replace", "Skip", "Cancel"], first: 1 }),
            Ok("2") => _ = message(ptr::null_mut(), "Are you sure you want to permanently delete \"EFI.zip\"?", "Delete File", MB_YESNO | MB_DEFBUTTON2),
            _ => _ = message(ptr::null_mut(), "Could not delete: C:\\a\\b.txt: Access is denied. (os error 5)", "SmoothRust", MB_OK),
        }
    }
}
