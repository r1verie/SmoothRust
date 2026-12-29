//! The right-click menu of the text: the commands of the Edit menu that have something to do now.
use super::state::{BAR, main_h};
use crate::{gui::*, richedit::*};
use windows_sys::Win32::Graphics::Gdi::ClientToScreen;

/// Command ids of the Edit menu; 0 = separator.
fn commands(undo: bool, selected: bool, paste: bool) -> Vec<usize> {
    let mut ids = Vec::new();
    if undo {
        ids.extend([11, 0]);
    }
    if selected {
        ids.extend([21, 22]);
    }
    if paste {
        ids.push(23);
    }
    if selected {
        ids.push(24);
    }
    if selected || paste {
        ids.push(0);
    }
    ids.push(8);
    ids
}

/// `lp`: the screen point, or -1 from the keyboard (the caret then).
pub(super) fn open(e: HWND, lp: LPARAM) {
    let (x, y) = crate::draw::point(lp);
    let mut pt = POINT { x, y };
    let mut sel: CHARRANGE = unsafe { std::mem::zeroed() };
    send(e, EM_EXGETSEL, 0, &mut sel as *mut _ as isize);
    let can = |msg| send(e, msg, 0, 0) != 0;
    if lp as i32 == -1 {
        unsafe {
            GetCaretPos(&mut pt);
            ClientToScreen(e, &mut pt);
        }
    }
    let cmd = show_menu(main_h(), BAR.get() as HMENU, &commands(can(EM_CANUNDO), sel.cpMin != sel.cpMax, can(EM_CANPASTE)), pt, None);
    if cmd != 0 {
        super::actions::command(cmd);
    }
}

#[cfg(test)]
mod tests {
    use super::commands;

    #[test]
    fn the_menu_offers_only_what_can_be_done() {
        assert_eq!(commands(false, false, false), [8]);
        assert_eq!(commands(false, false, true), [23, 0, 8]);
        assert_eq!(commands(true, true, false), [11, 0, 21, 22, 24, 0, 8]);
        assert_eq!(commands(true, true, true), [11, 0, 21, 22, 23, 24, 0, 8]);
    }
}
