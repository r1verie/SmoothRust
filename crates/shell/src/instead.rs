//! Ctrl+Alt+Del and other programs start the Task Manager of Windows by its file. While we run, Windows is told to
//! start our helper in its place, which asks the bar for ours. That is a setting for the whole computer, so the
//! helper makes it, with the rights it has, and it names only the helper's own file, which no one else can change.
//! It ends with the bar, and at the latest when Windows restarts. Without the bar the helper opens that of Windows.
use crate::win;
use smooth_platform::{keys::Key, util};
use windows::core::w;
use windows::Win32::Foundation::*;
use windows::Win32::System::Registry::HKEY_LOCAL_MACHINE;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Input::KeyboardAndMouse::{SendInput, INPUT, INPUT_MOUSE};
use windows::Win32::UI::WindowsAndMessaging::*;

pub const FLAG: &str = "--taskmgr";
const OPTIONS: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Image File Execution Options";
const PROGRAM: &str = "taskmgr.exe";
const WISH: windows::core::PCWSTR = w!("SmoothTasks");
const CHANGED: windows::core::PCWSTR = w!(r"Local\SmoothTasksChanged");

/// The bar says whether it wants this. The helper listens.
pub fn wish(host: isize, on: bool) {
    static EVENT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    let event = *EVENT.get_or_init(|| unsafe { CreateEventW(None, false, false, CHANGED) }.map_or(0, |e| e.0 as usize));
    unsafe {
        let _ = SetPropW(util::hwnd(host), WISH, Some(HANDLE((1 + on as usize) as _)));
        if event != 0 {
            let _ = SetEvent(HANDLE(event as _));
        }
    }
}
fn wished(host: HWND) -> bool {
    unsafe { GetPropW(host, WISH) }.0 as usize == 2
}

fn key() -> String {
    format!(r"{OPTIONS}\{PROGRAM}")
}
fn line() -> Option<String> {
    Some(format!("\"{}\" {FLAG}", std::env::current_exe().ok()?.display()))
}
/// Of any copy of ours. Somebody else's is left alone.
fn ours(line: &str) -> bool {
    line.ends_with(&format!("\" {FLAG}"))
}
/// In permanent mode the place is taken for good (`permanent.rs`), and not by the helper.
fn fixed(line: &str) -> bool {
    line.to_lowercase().contains(r"\smooth-shell.exe")
}
fn take() {
    let set = util::reg_text(HKEY_LOCAL_MACHINE, &key(), "Debugger");
    if let Some(line) = line().filter(|_| set.as_deref().is_none_or(|l| ours(l) && !fixed(l))) {
        let _ = util::reg_volatile(HKEY_LOCAL_MACHINE, OPTIONS, PROGRAM).and_then(|_| util::reg_set_text(HKEY_LOCAL_MACHINE, &key(), "Debugger", &line));
    }
}
pub fn give() {
    if util::reg_text(HKEY_LOCAL_MACHINE, &key(), "Debugger").is_some_and(|l| ours(&l) && !fixed(&l)) {
        util::reg_delete(HKEY_LOCAL_MACHINE, &key(), "Debugger");
    }
}

/// In the helper: until the bar has ended, whatever way it does.
pub fn keep(host: HWND, bar: HANDLE) {
    unsafe {
        loop {
            // The bar makes it when it is ready.
            let event = OpenEventW(SYNCHRONIZATION_SYNCHRONIZE, false, CHANGED).ok();
            loop {
                if wished(host) { take() } else { give() }
                let done = match event {
                    Some(e) => WaitForMultipleObjects(&[bar, e], false, INFINITE),
                    None => WaitForSingleObject(bar, 2000),
                };
                if done == WAIT_OBJECT_0 || done == WAIT_FAILED {
                    return give();
                }
                if event.is_none() {
                    break;
                }
            }
        }
    }
}

/// Started by Windows in place of its Task Manager: `taskmgr.exe` and what it was to be told.
pub fn asked(args: &[String]) {
    let rest = args.get(1..).unwrap_or_default().join(" ");
    // There is no other one then, whatever the bar is doing.
    if smooth_platform::shell::there() && crate::intercept::ours(crate::parts::TASKS) {
        return;
    }
    let bar = win::running().filter(|h| wished(*h) && !unsafe { IsHungAppWindow(*h) }.as_bool());
    // The settings of Windows ask for its page about startup.
    if let Some(h) = bar.filter(|_| !rest.to_lowercase().contains("/startup")) {
        unsafe {
            let nothing = [INPUT { r#type: INPUT_MOUSE, ..Default::default() }];
            SendInput(&nothing, size_of::<INPUT>() as i32);
            let _ = AllowSetForegroundWindow(smooth_platform::wins::pid(h));
        }
        if win::press(h, Key::Tasks) {
            return;
        }
    }
    rtaskmgr_win32::real_taskmgr(&rest, true);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_our_own_is_taken_back() {
        assert!(ours(&line().unwrap()) && !fixed(&line().unwrap()));
        assert!(fixed(r#""C:\Program Files\Smooth\smooth-shell.exe" --taskmgr"#));
        assert!(!ours(r#""C:\Tools\procexp64.exe""#));
        assert!(!ours(r#""C:\Tools\other.exe" --taskmgr /x"#));
    }
}
