//! Smooth Desktop in place of Explorer, as the shell of Windows. Whoever is at the top of it holds a named object for as
//! long as it lasts (`smooth_platform::shell`).
use std::sync::OnceLock;

/// Is there no Explorer in this session, for good? That does not change while a program of ours runs.
pub fn active() -> bool {
    static IS: OnceLock<bool> = OnceLock::new();
    *IS.get_or_init(|| {
        use windows_sys::Win32::{Foundation::CloseHandle, System::Threading::OpenMutexW};
        let name: Vec<u16> = MARK.encode_utf16().chain([0]).collect();
        let h = unsafe { OpenMutexW(0x0010_0000 /* SYNCHRONIZE */, 0, name.as_ptr()) };
        if h.is_null() {
            return false;
        }
        unsafe { CloseHandle(h) };
        true
    })
}
pub const MARK: &str = r"Local\SmoothDesktopShell";
/// Whoever is at the top waits for this, to undo it all and bring Explorer back.
pub const BACK: &str = r"Local\SmoothDesktopBack";
/// Asks for that. False if there is nobody to ask.
pub fn go_back() -> bool {
    use windows_sys::Win32::{Foundation::CloseHandle, System::Threading::{OpenEventW, SetEvent}};
    let name: Vec<u16> = BACK.encode_utf16().chain([0]).collect();
    unsafe {
        let h = OpenEventW(0x0002 /* EVENT_MODIFY_STATE */, 0, name.as_ptr());
        !h.is_null() && { let ok = SetEvent(h) != 0; CloseHandle(h); ok }
    }
}
