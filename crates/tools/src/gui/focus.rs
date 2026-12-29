//! The keyboard in a window of controls.
use std::{cell::Cell, ptr::null_mut};
use windows_sys::Win32::{
    Foundation::*,
    UI::{Input::KeyboardAndMouse::*, Shell::*, WindowsAndMessaging::*},
};

thread_local!(static FOCUS: Cell<isize> = const { Cell::new(0) }); // the control that had the keyboard when the window lost it

/// For a window of controls: the keyboard goes back to the control that had it, not to the frame, and Tab moves on.
pub fn keep_focus(main: HWND) {
    unsafe { SetWindowSubclass(main, Some(focus_proc), FOCUS_ID, 0) };
}

const FOCUS_ID: usize = 2; // 1 is the theme's

unsafe extern "system" fn focus_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM, _: usize, _: usize) -> LRESULT {
    unsafe {
        match msg {
            WM_ACTIVATE if wp & 0xffff == 0 => {
                let focus = GetFocus();
                if IsChild(h, focus) != 0 {
                    FOCUS.set(focus as isize);
                }
            }
            WM_SETFOCUS => {
                let last = FOCUS.get() as HWND;
                SetFocus(if IsChild(h, last) != 0 && IsWindowVisible(last) != 0 { last } else { GetNextDlgTabItem(h, null_mut(), 0) });
                return 0;
            }
            _ => {}
        }
        DefSubclassProc(h, msg, wp, lp)
    }
}

/// Tab in `control`, for a window with `keep_focus`: false = not ours.
pub fn next_control(main: HWND, control: HWND) -> bool {
    unsafe {
        if GetParent(control) != main || GetWindowSubclass(main, Some(focus_proc), FOCUS_ID, null_mut()) == 0 {
            return false;
        }
        SetFocus(GetNextDlgTabItem(main, control, (GetKeyState(VK_SHIFT as i32) < 0) as i32));
        true
    }
}
