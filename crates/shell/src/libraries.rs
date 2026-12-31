//! The libraries of Windows come from Windows alone. Tools that change games leave files such as `version.dll`,
//! `winmm.dll` or `dxgi.dll` next to programs, and Windows would take those first: a stranger's code, and its
//! messages, inside of ours.
use std::ffi::c_void;
use windows::core::{w, PCSTR};
use windows::Win32::System::LibraryLoader::*;

/// What the helper for libraries that are loaded late tells about the one it is about to load.
#[repr(C)]
pub struct Late {
    size: u32,
    entry: *const c_void,
    place: *const c_void,
    name: PCSTR,
}
type Hook = unsafe extern "system" fn(u32, *const Late) -> *mut c_void;
const BEFORE_LOADING: u32 = 1;

/// Asked before every one of `LATER` in build.rs. Those that are loaded at the start are seen to by the linker (`/DEPENDENTLOADFLAG`).
#[cfg(target_env = "msvc")]
#[used]
#[unsafe(no_mangle)]
pub static __pfnDliNotifyHook2: Hook = from_windows;

unsafe extern "system" fn from_windows(what: u32, late: *const Late) -> *mut c_void {
    if what != BEFORE_LOADING {
        return std::ptr::null_mut();
    }
    // With no answer from us it is looked for in the usual way.
    unsafe { LoadLibraryExA((*late).name, None, LOAD_LIBRARY_SEARCH_SYSTEM32) }.map_or(std::ptr::null_mut(), |m| m.0)
}

/// The folder we were started in is no place for libraries either.
pub fn only_ours() {
    let _ = unsafe { SetDllDirectoryW(w!("")) };
}
