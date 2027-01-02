//! While somebody points at the small picture of a window, the whole window is shown above all others, where it is or where it
//! would come back to. It is a live picture as well: the window itself stays where it is, minimised or under the others.
//! Windows has something like it, but not for those who have switched its own off.
use crate::{goals, win};
use smooth_compose::genie::Genie;
use smooth_compose::{Coming, Path, Thumbs};
use smooth_core::rect;
use std::time::Duration;
use windows::core::w;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::*;

pub struct Peek {
    pub window: isize,
    show: isize,
    thumbs: Thumbs,
}
impl Peek {
    /// `under`: the lowest of our windows with the small pictures, which stay above it.
    pub fn new(window: isize, under: isize, time: Duration) -> Option<Peek> {
        let f = goals::frame_of(window, Genie::size(under, window)?).filter(|f| f.right > f.left && f.bottom > f.top)?;
        let (w, h) = (f.right - f.left, f.bottom - f.top);
        let source = HWND(window as _);
        unsafe {
            let style = WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TOPMOST | WS_EX_TRANSPARENT | WS_EX_LAYERED;
            let show = CreateWindowExW(style, w!("STATIC"), w!(""), WS_POPUP, f.left, f.top, w, h, None, None, None, None).ok()?;
            let mut p = Peek { window, show: show.0 as isize, thumbs: Thumbs::new(show.0 as isize) };
            SetLayeredWindowAttributes(show, COLORREF(0), 255, LWA_ALPHA).ok()?;
            // Not a program in full screen, and it appears by itself.
            let _ = SetPropW(show, w!("NonRudeHWND"), Some(HANDLE(1 as _)));
            let on = windows::core::BOOL(1);
            let _ = DwmSetWindowAttribute(show, DWMWA_TRANSITIONS_FORCEDISABLED, &on as *const _ as _, 4);
            let mut place = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
            let _ = GetWindowPlacement(source, &mut place);
            let whole = IsZoomed(source).as_bool() || IsIconic(source).as_bool() && place.flags.contains(WPF_RESTORETOMAXIMIZED);
            let radius = if whole { 0.0 } else { 8.0 * GetDpiForWindow(source).max(96) as f32 / 96.0 };
            p.thumbs.show(&[(window, rect(0.0, 0.0, w as f32, h as f32))], radius, Coming { time, ..Default::default() }, &Path::default());
            SetWindowPos(show, Some(HWND(under as _)), 0, 0, 0, 0, SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW).ok()?;
            Some(p)
        }
    }
    /// It fades. Drop it after that time.
    pub fn leave(&mut self, time: Duration) {
        self.thumbs.leave(time, None);
    }
}
impl Drop for Peek {
    fn drop(&mut self) {
        self.thumbs.clear();
        win::destroy(self.show);
    }
}
