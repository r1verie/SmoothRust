//! Motion: button hover fades. All off when Windows' "animation effects" is off.
use crate::gui::*;
use std::cell::RefCell;
use std::collections::HashMap;
use std::time::Instant;
use windows_sys::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};

const HOVER_MS: f32 = 140.0;

thread_local! {
    static HOVER: RefCell<HashMap<isize, (f32, f32, Instant)>> = RefCell::new(HashMap::new()); // level, target, last step
}

/// The shared switch (windows' "animation effects"), cache included.
pub fn enabled() -> bool {
    winrust_common::motion::enabled()
}

/// Colour between two COLORREFs.
pub fn mix(a: u32, b: u32, t: f32) -> u32 {
    let t = t.clamp(0.0, 1.0);
    (0..3).fold(0, |c, i| {
        let (x, y) = (((a >> (8 * i)) & 255) as f32, ((b >> (8 * i)) & 255) as f32);
        c | (((x + (y - x) * t).round() as u32) << (8 * i))
    })
}

const STEPS: usize = 0xA11;
const T_HOVER: usize = 0xA12;

/// Steps come with the screen's frames as plain WM_TIMERs, which these windows and controls know nothing of.
fn frame(h: HWND, id: usize) {
    unsafe {
        SetWindowSubclass(h, Some(step_proc), STEPS, 0); // asked again it only stays
        winrust_common::frames::next(h, id);
    }
}

unsafe extern "system" fn step_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM, _: usize, _: usize) -> LRESULT {
    match (msg, wp) {
        (WM_TIMER, T_HOVER) => hover_step(h),
        _ => {
            if msg == WM_NCDESTROY {
                unsafe { RemoveWindowSubclass(h, Some(step_proc), STEPS) };
            }
            return unsafe { DefSubclassProc(h, msg, wp, lp) };
        }
    }
    0
}

fn hover_step(h: HWND) {
    let done = HOVER.with_borrow_mut(|m| {
        let Some(v) = m.get_mut(&(h as isize)) else { return true };
        let d = v.2.elapsed().as_secs_f32() * 1000.0 / HOVER_MS;
        v.2 = Instant::now();
        v.0 = if v.1 > v.0 { (v.0 + d).min(v.1) } else { (v.0 - d).max(v.1) };
        v.0 == v.1
    });
    unsafe { windows_sys::Win32::Graphics::Gdi::InvalidateRect(h, std::ptr::null(), 0) };
    if !done {
        frame(h, T_HOVER);
    }
}

/// The hover level 0..1 of a control, moving towards `hot`.
pub fn hover(h: HWND, hot: bool) -> f32 {
    let target = if hot { 1.0 } else { 0.0 };
    if !enabled() {
        return target;
    }
    let (level, start) = HOVER.with_borrow_mut(|m| {
        let v = m.entry(h as isize).or_insert((0.0, 0.0, Instant::now()));
        let start = v.1 != target;
        if start {
            v.1 = target;
            v.2 = Instant::now();
        }
        (v.0, start)
    });
    if start {
        frame(h, T_HOVER);
    }
    level
}
