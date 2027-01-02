//! Opens a picture or a video so that its program can go on to those beside it. Such a program does not look into the folder
//! by itself: Windows tells it which files are there and in which order, and finds that out from the view the file was opened
//! in. Here that view is no window but an object which knows as much as Windows asks for: the folder, and how it is sorted (#58).

use std::path::Path;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::Win32::System::Com::*;
use windows::Win32::UI::Shell::Common::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

/// The view of a folder, to whoever asks for it by this name.
const VIEW: GUID = GUID::from_u128(0xcde725b0_ccc9_4519_917e_325d72fab4ce);
/// What is given as the instance is an object to ask, not a program.
const IS_SITE: u32 = 0x0800_0000;

/// The property behind a column of ours: name, date, type, size.
fn property(col: usize) -> PROPERTYKEY {
    let pid = match col {
        1 => 14,
        2 => 4,
        3 => 12,
        _ => 10,
    };
    PROPERTYKEY { fmtid: GUID::from_u128(0xb725f130_47ef_101a_a5f1_02608c9eebac), pid }
}

/// Files whose programs leaf through a folder.
pub(crate) fn has_neighbours(path: &Path) -> bool {
    let Some(ext) = path.extension() else { return false };
    let mut dot = std::ffi::OsString::from(".");
    dot.push(ext);
    let (mut kind, mut flag) = (PERCEIVED::default(), 0);
    unsafe { AssocGetPerceivedType(&HSTRING::from(dot.as_os_str()), &mut kind, &mut flag, None) }.is_ok()
        && matches!(kind, PERCEIVED_TYPE_IMAGE | PERCEIVED_TYPE_VIDEO)
}

/// Open `path` as from a view of its folder that is sorted by this column. False when that did not work and nothing was shown.
pub(crate) fn open(path: &Path, col: usize, up: bool) -> bool {
    let Some(dir) = path.parent() else { return false };
    let view: IServiceProvider = View { dir: dir.as_os_str().into(), by: property(col), up }.into();
    let Ok(site) = view.cast::<IUnknown>() else { return false };
    let (file, dir) = (HSTRING::from(path.as_os_str()), HSTRING::from(dir.as_os_str()));
    let mut i = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: IS_SITE | SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
        lpVerb: w!("open"),
        lpFile: PCWSTR(file.as_ptr()),
        lpDirectory: PCWSTR(dir.as_ptr()),
        nShow: SW_SHOWNORMAL.0,
        hInstApp: HINSTANCE(site.as_raw()),
        ..Default::default()
    };
    unsafe { ShellExecuteExW(&mut i) }.is_ok()
}

#[implement(IServiceProvider, IFolderView2, IPersistIDList, IColumnManager)]
struct View {
    dir: HSTRING,
    by: PROPERTYKEY,
    up: bool,
}
fn no<T>() -> Result<T> {
    Err(E_NOTIMPL.into())
}
impl IServiceProvider_Impl for View_Impl {
    fn QueryService(&self, service: *const GUID, what: *const GUID, out: *mut *mut core::ffi::c_void) -> Result<()> {
        unsafe {
            *out = std::ptr::null_mut();
            if *service != VIEW {
                return Err(E_NOINTERFACE.into());
            }
            self.to_interface::<IFolderView2>().query(&*what, out).ok()
        }
    }
}
impl IPersist_Impl for View_Impl {
    fn GetClassID(&self) -> Result<GUID> { no() }
}
impl IPersistIDList_Impl for View_Impl {
    fn SetIDList(&self, _: *const ITEMIDLIST) -> Result<()> { no() }
    fn GetIDList(&self) -> Result<*mut ITEMIDLIST> {
        let mut p = std::ptr::null_mut();
        unsafe { SHParseDisplayName(&self.dir, None, &mut p, 0, None)? };
        Ok(p)
    }
}
impl IColumnManager_Impl for View_Impl {
    fn SetColumnInfo(&self, _: *const PROPERTYKEY, _: *const CM_COLUMNINFO) -> Result<()> { no() }
    fn GetColumnInfo(&self, _: *const PROPERTYKEY, _: *mut CM_COLUMNINFO) -> Result<()> { no() }
    fn GetColumnCount(&self, _: CM_ENUM_FLAGS) -> Result<u32> { Ok(1) }
    fn GetColumns(&self, _: CM_ENUM_FLAGS, keys: *mut PROPERTYKEY, n: u32) -> Result<()> {
        if keys.is_null() || n == 0 {
            return Err(E_INVALIDARG.into());
        }
        unsafe { *keys = property(0) };
        Ok(())
    }
    fn SetColumns(&self, _: *const PROPERTYKEY, _: u32) -> Result<()> { no() }
}
impl IFolderView_Impl for View_Impl {
    fn GetCurrentViewMode(&self) -> Result<u32> { Ok(FVM_DETAILS.0 as u32) }
    fn SetCurrentViewMode(&self, _: u32) -> Result<()> { no() }
    fn GetFolder(&self, what: *const GUID, out: *mut *mut core::ffi::c_void) -> Result<()> {
        unsafe {
            let item: IShellItem = SHCreateItemFromParsingName(&self.dir, None)?;
            item.BindToHandler::<_, IShellFolder>(None, &BHID_SFObject)?.query(&*what, out).ok()
        }
    }
    fn Item(&self, _: i32) -> Result<*mut ITEMIDLIST> { no() }
    fn ItemCount(&self, _: &_SVGIO) -> Result<i32> { no() }
    fn Items(&self, _: &_SVGIO, _: *const GUID, _: *mut *mut core::ffi::c_void) -> Result<()> { no() }
    fn GetSelectionMarkedItem(&self) -> Result<i32> { Ok(0) }
    fn GetFocusedItem(&self) -> Result<i32> { Ok(0) }
    fn GetItemPosition(&self, _: *const ITEMIDLIST) -> Result<POINT> { no() }
    fn GetSpacing(&self, _: *mut POINT) -> Result<()> { no() }
    fn GetDefaultSpacing(&self) -> Result<POINT> { no() }
    fn GetAutoArrange(&self) -> Result<()> { Ok(()) }
    fn SelectItem(&self, _: i32, _: u32) -> Result<()> { no() }
    fn SelectAndPositionItems(&self, _: u32, _: *const *const ITEMIDLIST, _: *const POINT, _: u32) -> Result<()> { no() }
}
impl IFolderView2_Impl for View_Impl {
    fn SetGroupBy(&self, _: *const PROPERTYKEY, _: BOOL) -> Result<()> { no() }
    fn GetGroupBy(&self, key: *mut PROPERTYKEY, up: *mut BOOL) -> Result<()> {
        // By nothing.
        unsafe {
            if !key.is_null() { *key = PROPERTYKEY::default(); }
            if !up.is_null() { *up = true.into(); }
        }
        Ok(())
    }
    fn SetViewProperty(&self, _: *const ITEMIDLIST, _: *const PROPERTYKEY, _: *const PROPVARIANT) -> Result<()> { no() }
    fn GetViewProperty(&self, _: *const ITEMIDLIST, _: *const PROPERTYKEY) -> Result<PROPVARIANT> { no() }
    fn SetTileViewProperties(&self, _: *const ITEMIDLIST, _: &PCWSTR) -> Result<()> { no() }
    fn SetExtendedTileViewProperties(&self, _: *const ITEMIDLIST, _: &PCWSTR) -> Result<()> { no() }
    fn SetText(&self, _: FVTEXTTYPE, _: &PCWSTR) -> Result<()> { no() }
    fn SetCurrentFolderFlags(&self, _: u32, _: u32) -> Result<()> { no() }
    fn GetCurrentFolderFlags(&self) -> Result<u32> { Ok(0) }
    fn GetSortColumnCount(&self) -> Result<i32> { Ok(1) }
    fn SetSortColumns(&self, _: *const SORTCOLUMN, _: i32) -> Result<()> { no() }
    fn GetSortColumns(&self, to: *mut SORTCOLUMN, n: i32) -> Result<()> {
        if to.is_null() || n < 1 {
            return Err(E_INVALIDARG.into());
        }
        unsafe { *to = SORTCOLUMN { propkey: self.by, direction: if self.up { SORT_ASCENDING } else { SORT_DESCENDING } } };
        Ok(())
    }
    fn GetItem(&self, _: i32, _: *const GUID, _: *mut *mut core::ffi::c_void) -> Result<()> { no() }
    fn GetVisibleItem(&self, _: i32, _: BOOL) -> Result<i32> { no() }
    /// Only asked for to see that there is one.
    fn GetSelectedItem(&self, _: i32) -> Result<i32> { Ok(0) }
    fn GetSelection(&self, _: BOOL) -> Result<IShellItemArray> { no() }
    fn GetSelectionState(&self, _: *const ITEMIDLIST) -> Result<u32> { no() }
    fn InvokeVerbOnSelection(&self, _: &PCSTR) -> Result<()> { no() }
    fn SetViewModeAndIconSize(&self, _: FOLDERVIEWMODE, _: i32) -> Result<()> { no() }
    fn GetViewModeAndIconSize(&self, mode: *mut FOLDERVIEWMODE, size: *mut i32) -> Result<()> {
        unsafe {
            if !mode.is_null() { *mode = FVM_DETAILS; }
            if !size.is_null() { *size = 16; }
        }
        Ok(())
    }
    fn SetGroupSubsetCount(&self, _: u32) -> Result<()> { no() }
    fn GetGroupSubsetCount(&self) -> Result<u32> { no() }
    fn SetRedraw(&self, _: BOOL) -> Result<()> { no() }
    fn IsMoveInSameFolder(&self) -> Result<()> { no() }
    fn DoRename(&self) -> Result<()> { no() }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pictures_and_videos_have_neighbours() {
        for (name, want) in [("a.png", true), ("b.JPG", true), ("c.mp4", true), ("d.txt", false), ("e.exe", false), ("f", false)] {
            assert_eq!(has_neighbours(Path::new(name)), want, "{name}");
        }
    }
    #[test]
    fn the_view_tells_its_folder_and_order() {
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let dir = std::env::temp_dir();
        let site: IServiceProvider = View { dir: dir.as_os_str().into(), by: property(1), up: false }.into();
        unsafe {
            let v: IFolderView2 = site.QueryService(&VIEW).unwrap();
            let mut s = [SORTCOLUMN::default()];
            v.GetSortColumns(&mut s).unwrap();
            assert_eq!((s[0].propkey.pid, s[0].direction), (14, SORT_DESCENDING));
            let p = v.cast::<IPersistIDList>().unwrap().GetIDList().unwrap();
            assert!(!p.is_null());
            CoTaskMemFree(Some(p as _));
            assert!(site.QueryService::<IFolderView2>(&GUID::zeroed()).is_err());
        }
    }
}
