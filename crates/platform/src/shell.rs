//! What Explorer does for everybody as the shell of Windows, for the time when we are the shell and there is no Explorer.
//! Whether that is so is told by a named object that the process at the top holds (`shell/src/wrapper.rs`): it is seen by
//! everything in this session, and gone the moment that process is, whatever way it ends.
use crate::keys::Key;
use crate::Post;
use std::sync::atomic::{AtomicIsize, Ordering::Relaxed};
use std::sync::OnceLock;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromRect, MONITORINFO, MONITOR_DEFAULTTONEAREST};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32};
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// The file manager and the task manager look for the same name (`winrust_common::permanent`).
pub const MARK: &str = r"Local\SmoothDesktopShell";
static HELD: AtomicIsize = AtomicIsize::new(0);

/// Looked up anew: only for what lives for a moment, or watches.
pub fn there() -> bool {
    unsafe { OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, false, &HSTRING::from(MARK)).map(|m| CloseHandle(m)).is_ok() }
}
/// Are we the shell of this session? That does not change while a program of ours runs.
pub fn active() -> bool {
    static IS: OnceLock<bool> = OnceLock::new();
    *IS.get_or_init(there)
}
/// From now on we are. False if somebody already is.
pub fn claim() -> bool {
    unsafe {
        let Ok(m) = CreateMutexW(None, false, &HSTRING::from(MARK)) else { return false };
        if GetLastError() == ERROR_ALREADY_EXISTS {
            let _ = CloseHandle(m);
            return false;
        }
        HELD.store(m.0 as isize, Relaxed);
        true
    }
}
pub fn release() {
    let m = HELD.swap(0, Relaxed);
    if m != 0 {
        let _ = unsafe { CloseHandle(HANDLE(m as _)) };
    }
}

/// The welcome screen waits for this.
pub fn ready() {
    unsafe {
        for name in [w!("ShellDesktopSwitchEvent"), w!(r"Local\ShellDesktopSwitchEvent")] {
            if let Ok(e) = OpenEventW(EVENT_MODIFY_STATE, false, name) {
                let _ = SetEvent(e);
                let _ = CloseHandle(e);
            }
        }
    }
}
/// Without Explorer a minimised window would stay as a little title bar over the desktop.
pub fn hide_minimised() {
    let mut m = MINIMIZEDMETRICS { cbSize: size_of::<MINIMIZEDMETRICS>() as u32, iArrange: MINIMIZEDMETRICS_ARRANGE(ARW_HIDE), ..Default::default() };
    let _ = unsafe { SystemParametersInfoW(SPI_SETMINIMIZEDMETRICS, m.cbSize, Some(&mut m as *mut _ as _), Default::default()) };
}
/// What maximised windows may cover of the monitor this lies on. Waits for the other programs to hear of it, and all of
/// them lay themselves out again, the desktop with its icons too: so not if it is like that already.
pub fn work_area(r: RECT) {
    let mut m = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    if unsafe { GetMonitorInfoW(MonitorFromRect(&r, MONITOR_DEFAULTTONEAREST), &mut m) }.as_bool() && m.rcWork == r {
        return;
    }
    let mut now = r;
    let _ = unsafe { SystemParametersInfoW(SPI_SETWORKAREA, 0, Some(&mut now as *mut _ as _), SPIF_SENDCHANGE) };
}

/// The keys with Win that Explorer would answer. Those somebody else has already stay theirs.
const KEYS: [(VIRTUAL_KEY, bool); 9] =
    [(VK_E, false), (VK_D, false), (VK_M, false), (VK_R, false), (VK_S, true), (VK_LEFT, false), (VK_RIGHT, false), (VK_UP, false), (VK_DOWN, false)];
pub fn hotkeys(post: Post<Key>) {
    crate::util::thread("hotkeys", move || unsafe {
        let mut left: Vec<usize> = (0..KEYS.len()).collect();
        let take = |left: &mut Vec<usize>| {
            left.retain(|&i| {
                let (key, shift) = KEYS[i];
                let with = MOD_WIN | if shift { MOD_SHIFT } else { MOD_NOREPEAT };
                RegisterHotKey(None, i as i32 + 1, with, key.0 as u32).is_err()
            })
        };
        take(&mut left);
        // At sign-in whoever had them last may not have let go yet: once more, and that is all.
        let again = if left.is_empty() { 0 } else { SetTimer(None, 0, 10_000, None) };
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).as_bool() {
            match m.message {
                WM_HOTKEY => {
                    if let Some((key, shift)) = m.wParam.0.checked_sub(1).and_then(|i| KEYS.get(i)) {
                        post(Key::Native(key.0, *shift));
                    }
                }
                WM_TIMER if again != 0 => {
                    let _ = KillTimer(None, again);
                    take(&mut left);
                }
                _ => {}
            }
        }
    });
}

/// The window that runs a command. Waits until it is closed.
pub fn run_dialog() -> bool {
    type Dialog = unsafe extern "system" fn(HWND, HICON, PCWSTR, PCWSTR, PCWSTR, u32);
    unsafe {
        let Ok(lib) = LoadLibraryExW(w!("shell32.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32) else { return false };
        // Known by its number only, and that for thirty years.
        let Some(f) = GetProcAddress(lib, PCSTR(61 as _)) else { return false };
        let show: Dialog = std::mem::transmute(f);
        // Our threads are of another kind, in which its button to look for a file hangs for ever.
        windows::Win32::System::Com::CoUninitialize();
        let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED);
        // It belongs to nobody, so it does not come forward by itself.
        let me = GetCurrentThreadId();
        let front = std::thread::spawn(move || {
            for _ in 0..50 {
                std::thread::sleep(std::time::Duration::from_millis(20));
                let mut found = HWND::default();
                unsafe extern "system" fn first(h: HWND, l: LPARAM) -> BOOL {
                    unsafe {
                        if IsWindowVisible(h).as_bool() {
                            *(l.0 as *mut HWND) = h;
                            return false.into();
                        }
                    }
                    true.into()
                }
                let _ = EnumThreadWindows(me, Some(first), LPARAM(&mut found as *mut _ as isize));
                if !found.is_invalid() {
                    return crate::util::foreground(found);
                }
            }
        });
        show(HWND::default(), HICON::default(), PCWSTR::null(), PCWSTR::null(), PCWSTR::null(), 0);
        let _ = front.join();
        true
    }
}

/// The drive that has just come, from a `WM_DEVICECHANGE`.
pub fn new_drive(w: WPARAM, l: LPARAM) -> Option<char> {
    const ARRIVED: usize = 0x8000;
    const VOLUME: u32 = 2;
    if w.0 != ARRIVED || l.0 == 0 {
        return None;
    }
    // DEV_BROADCAST_VOLUME: its size, what kind of thing it is, nothing, and a bit for each letter.
    let d = unsafe { std::slice::from_raw_parts(l.0 as *const u32, 2) };
    if d[1] != VOLUME || d[0] < 16 {
        return None;
    }
    letter(unsafe { *(l.0 as *const u32).add(3) })
}
fn letter(mask: u32) -> Option<char> {
    (0..26).find(|i| mask & 1 << i != 0).map(|i| (b'A' + i as u8) as char)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_new_drive_has_a_letter() {
        let volume = [18u32, 2, 0, 1 << 4, 0];
        let at = |w: usize, v: &[u32]| new_drive(WPARAM(w), LPARAM(v.as_ptr() as isize));
        assert_eq!(at(0x8000, &volume), Some('E'));
        assert_eq!(at(0x8004, &volume), None, "it went");
        assert_eq!(at(0x8000, &[18, 5, 0, 16, 0]), None, "no drive");
        assert_eq!((new_drive(WPARAM(0x8000), LPARAM(0)), letter(0)), (None, None));
    }
    #[test]
    fn nobody_is_the_shell_beside_explorer() {
        // This may run on a computer in permanent mode.
        // What stands in for Explorer there, for the apps of the Store, has a window of the same name.
        let owner = unsafe { FindWindowW(w!("Progman"), w!("Program Manager")) }.ok().and_then(|h| crate::util::process_path(crate::wins::pid(h)));
        let explorer = owner.is_some_and(|p| p.to_lowercase().ends_with(r"\explorer.exe"));
        assert!(!(there() && explorer));
    }
}
