//! The ways back to Explorer that work at any moment in permanent mode. They live in the process at the top (`wrapper.rs`),
//! which has no window and does next to nothing, so they are there when the bar or the desktop stand still.
use smooth_core::i18n::own;
use smooth_platform::util;
use std::sync::Mutex;
use std::time::Duration;
use windows::core::{w, HSTRING};
use windows::Win32::Foundation::*;
use windows::Win32::System::StationsAndDesktops::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::HiDpi::{SetThreadDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// How the keys below are called.
pub const KEYS: &str = "Ctrl + Alt + Shift + E";

/// Taken for good by whoever goes back to Explorer. Nothing is started after that.
static LEAVING: Mutex<bool> = Mutex::new(false);

/// Does this unless somebody is going back already; then this thread has nothing more to do, ever.
pub fn unless_leaving<T>(what: impl FnOnce() -> T) -> T {
    let gone = LEAVING.lock().unwrap_or_else(|e| e.into_inner());
    if *gone {
        drop(gone);
        loop {
            std::thread::sleep(Duration::from_secs(3600));
        }
    }
    what()
}
/// From now on somebody is. Only the first one returns.
pub fn leaving() {
    let mut gone = LEAVING.lock().unwrap_or_else(|e| e.into_inner());
    if *gone {
        drop(gone);
        return unless_leaving(|| ());
    }
    *gone = true;
}

/// Waits for the keys, and for programs of ours that ask for the way back (`winrust_common::permanent::go_back`).
pub fn listen(back: fn()) {
    util::thread("way back", move || unsafe {
        let asked = CreateEventW(None, false, false, &HSTRING::from(winrust_common::permanent::BACK)).ok();
        let take = || RegisterHotKey(None, 1, MOD_CONTROL | MOD_ALT | MOD_SHIFT | MOD_NOREPEAT, VK_E.0 as u32).is_ok();
        let mut ours = take();
        if !ours {
            crate::wrapper::note("the keys for the way back belong to another program for now");
        }
        loop {
            let r = MsgWaitForMultipleObjects(Some(asked.as_slice()), false, if ours { INFINITE } else { 10_000 }, QS_ALLINPUT);
            if asked.is_some() && r == WAIT_OBJECT_0 {
                back();
            }
            let mut m = MSG::default();
            while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                if m.message == WM_HOTKEY {
                    back();
                }
            }
            if r == WAIT_FAILED {
                std::thread::sleep(Duration::from_secs(1));
            }
            ours = ours || take();
        }
    });
}

/// How often it is looked whether the bar and the desktop still answer.
pub const LOOK: Duration = Duration::from_secs(5);
/// So many times in a row they did not. Counted, not timed: the computer may have slept in between.
const SILENT: u32 = 4;
#[derive(Default)]
pub struct Pulse(u32);
impl Pulse {
    /// `None`: there is nothing to ask right now. True once it has been silent for too long.
    pub fn frozen(&mut self, answers: Option<bool>) -> bool {
        self.0 = if answers == Some(false) { self.0 + 1 } else { 0 };
        let frozen = self.0 >= SILENT;
        if frozen {
            self.0 = 0;
        }
        frozen
    }
}
/// Does the window answer? `None` if it belongs to somebody else, or is not there.
pub fn answers(h: windows::core::Result<HWND>, pid: u32) -> Option<bool> {
    let h = h.ok().filter(|h| smooth_platform::wins::pid(*h) == pid)?;
    Some(unsafe { SendMessageTimeoutW(h, WM_NULL, WPARAM(0), LPARAM(0), SMTO_ABORTIFHUNG, 1000, None) }.0 != 0)
}
/// Windows shows a desktop of its own while it asks for a permission or is locked. A program that waits for the answer may
/// stand still for as long.
pub fn asks_or_locked() -> bool {
    unsafe {
        match OpenInputDesktop(DESKTOP_CONTROL_FLAGS(0), false, DESKTOP_READOBJECTS) {
            Ok(d) => {
                let _ = CloseDesktop(d);
                false
            }
            Err(_) => true,
        }
    }
}

/// With only the most necessary running, we are not wanted.
pub fn safe_mode() -> bool {
    unsafe { GetSystemMetrics(SM_CLEANBOOT) != 0 }
}

/// The first time we are the shell, somebody has to say that all is well. This window belongs to Windows, so it can be
/// seen also where ours cannot. Whoever closes it can still say so in the settings.
pub fn question(back: fn()) {
    util::thread("question", move || {
        let _ = unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
        let text = format!("{} {KEYS}.", own("Without an answer, Windows Explorer comes back at your next sign-in. To get it back at any moment, press"));
        let back_too = own("Bring Windows Explorer back\nSmoothRust Shell is turned off");
        let answer = rust_explorer::question(smooth_core::APP, own("Keep Smooth Desktop as the desktop of Windows?"), &text, &[own("Keep it"), back_too, own("Decide later")]);
        match answer {
            Ok(Some(0)) => {
                crate::permanent::keep();
                crate::wrapper::note("kept");
            }
            Ok(Some(1)) => back(),
            Ok(_) => crate::wrapper::note("to be kept or not is left open"),
            Err(e) => crate::wrapper::note(&format!("no question: {e}")),
        }
    });
}

/// The window of the desktop.
pub fn desktop() -> windows::core::Result<HWND> {
    unsafe { FindWindowW(w!("Progman"), w!("rs-desktop")) }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn frozen_only_when_silent_many_times_in_a_row() {
        let mut p = Pulse::default();
        for _ in 0..3 {
            assert!(!p.frozen(Some(false)));
        }
        assert!(!p.frozen(Some(true)));
        for _ in 0..3 {
            assert!(!p.frozen(Some(false)));
        }
        assert!(!p.frozen(None), "it is just being replaced");
        assert_eq!((0..5).map(|_| p.frozen(Some(false))).collect::<Vec<_>>(), [false, false, false, true, false]);
    }
    #[test]
    fn a_window_of_somebody_else_is_not_asked() {
        assert!(!safe_mode());
        assert_eq!(answers(desktop(), 0), None);
    }
}
