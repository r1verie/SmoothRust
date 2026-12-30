//! Windows' own driver calls. Their library brings the one of the new controls along, so it is loaded when it is needed
//! and not with every window of ours.
use crate::gui::{HWND, w};
use windows_sys::{core::BOOL, Win32::{
    Devices::DeviceAndDriverInstallation::{HDEVINFO, SP_DEVINFO_DATA},
    System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW},
}};

type OfWindow = unsafe extern "system" fn(HWND, HDEVINFO, *const SP_DEVINFO_DATA, u32, *mut BOOL) -> BOOL;
type OfSet = unsafe extern "system" fn(HDEVINFO, *const SP_DEVINFO_DATA, HWND, u32, *mut BOOL) -> BOOL;

/// Does it to the device. false: GetLastError says why.
pub(super) fn call(what: super::Driver, h: HWND, set: HDEVINFO, d: &SP_DEVINFO_DATA, reboot: &mut BOOL) -> bool {
    use super::Driver::*;
    let name = match what {
        Update => c"DiShowUpdateDevice",
        Rollback => c"DiRollbackDriver",
        Uninstall => c"DiUninstallDevice",
    };
    unsafe {
        let library = LoadLibraryExW(w("newdev.dll").as_ptr(), std::ptr::null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32);
        if library.is_null() {
            return false;
        }
        let Some(f) = GetProcAddress(library, name.as_ptr().cast()) else { return false };
        // the order of the first arguments is not the same in all of them
        match what {
            Rollback => std::mem::transmute::<unsafe extern "system" fn() -> isize, OfSet>(f)(set, d, h, 0, reboot) != 0,
            _ => std::mem::transmute::<unsafe extern "system" fn() -> isize, OfWindow>(f)(h, set, d, 0, reboot) != 0,
        }
    }
}
