use std::{cell::RefCell, collections::HashMap, ffi::c_void, path::{Path, PathBuf}, sync::{LazyLock, Mutex}};
use windows::{core::*, Win32::{Foundation::*, System::Com::*, UI::{Shell::{Common::ITEMIDLIST, *}, WindowsAndMessaging::SW_SHOWNORMAL}}};

// ---------- phones, cameras and other portable (MTP) devices ----------
// They are not drives: Windows shows them under This PC through the shell. Their folders get readable paths here
// ("Portable devices\Nothing Phone\Internal storage\DCIM"), mapped to the shell's own items. Their parsing names do not survive
// SHCreateItemFromParsingName on some phones: the storage folder then never opened (#319).

pub const PORTABLE: &str = "Portable devices";

thread_local! {
    pub(super) static ITEMS: RefCell<std::collections::HashMap<PathBuf, IShellItem>> = RefCell::new(std::collections::HashMap::new());
}

/// Where everything seen on a device is, as the shell's own address: any thread can make an item of it.
static KNOWN: LazyLock<Mutex<HashMap<PathBuf, Vec<u8>>>> = LazyLock::new(Default::default);
/// The folders listed so far. A phone takes some 90 ms for every file: one that was seen before is shown at once.
static LISTED: LazyLock<Mutex<HashMap<PathBuf, Vec<(String, bool)>>>> = LazyLock::new(Default::default);

fn keep(path: PathBuf, it: &IShellItem) {
    unsafe {
        let Ok(pidl) = SHGetIDListFromObject(it) else { return };
        let bytes = std::slice::from_raw_parts(pidl as *const u8, ILGetSize(Some(pidl)) as usize).to_vec();
        CoTaskMemFree(Some(pidl as *const c_void));
        KNOWN.lock().unwrap_or_else(|e| e.into_inner()).insert(path, bytes);
    }
}

/// The shell's item of something on a device that was listed before.
pub(super) fn known(p: &Path) -> Option<IShellItem> {
    ITEMS.with_borrow(|m| m.get(p).cloned()).or_else(|| {
        let at = KNOWN.lock().unwrap_or_else(|e| e.into_inner()).get(p).cloned()?;
        unsafe { SHCreateItemFromIDList(at.as_ptr() as *const ITEMIDLIST) }.ok()
    })
}

/// The shell can be asked on this thread while it lives.
struct Com(bool);
impl Com {
    fn new() -> Com { Com(unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) }.is_ok()) }
}
impl Drop for Com { fn drop(&mut self) { if self.0 { unsafe { CoUninitialize() } } } }

pub fn is_portable(p: &PathBuf) -> bool { p.starts_with(PORTABLE) }

/// Resolve Paste after the menu closes. A portable item is a Shell object, not a directory on disk.
pub fn paste_target<'a>(dir: &'a Path, paths: &'a [PathBuf]) -> Result<&'a Path> {
    use windows::Win32::System::SystemServices::SFGAO_FOLDER;
    let [p] = paths else { return Ok(dir) };
    let folder = if is_portable(p) {
        // The cache is keyed by display path. Two sibling rows can share it; neither can safely be picked by name.
        let name = p.strip_prefix(dir).ok();
        let count = crate::ST.with_borrow(|st| if st.dir != dir { 0 } else {
            st.rows.iter().filter(|r| !r.hdr && Some(Path::new(&r.name)) == name).take(2).count()
        });
        if count != 1 { return Err((if count == 0 { ERROR_NOT_FOUND } else { ERROR_DUP_NAME }).to_hresult().into()); }
        let it = known(p).ok_or_else(|| Error::from(ERROR_NOT_FOUND.to_hresult()))?;
        unsafe { it.GetAttributes(SFGAO_FOLDER)? }.0 & SFGAO_FOLDER.0 != 0
    } else { p.is_dir() };
    Ok(if folder { p } else { dir })
}

#[test]
fn portable_paste_uses_the_shell_item_at_selection() {
    use windows::Win32::System::Ole::{OleInitialize, OleUninitialize};
    unsafe { OleInitialize(None).unwrap() };
    let dir = PathBuf::from(PORTABLE).join("Synthetic paste target");
    let exe = std::env::current_exe().unwrap();
    crate::ST.with_borrow_mut(|st| {
        st.dir = dir.clone();
        st.rows = ["folder", "file"].map(|name| crate::row(name.into(), None)).into();
    });
    for (name, real, folder) in [("folder", exe.parent().unwrap(), true), ("file", exe.as_path(), false)] {
        let key = dir.join(name);
        let object = super::fileop::item(&real.to_owned()).unwrap();
        ITEMS.with_borrow_mut(|m| assert!(m.insert(key.clone(), object).is_none()));
        let target = paste_target(&dir, std::slice::from_ref(&key));
        if folder {
            crate::ST.with_borrow_mut(|st| st.rows.push(crate::row(name.into(), None)));
            assert_eq!(paste_target(&dir, std::slice::from_ref(&key)).unwrap_err().code(), ERROR_DUP_NAME.to_hresult());
            drop(crate::ST.with_borrow_mut(|st| st.rows.pop()));
        }
        drop(ITEMS.with_borrow_mut(|m| m.remove(&key)));
        assert_eq!(target.unwrap(), if folder { &key } else { &dir });
        assert_eq!(paste_target(&dir, std::slice::from_ref(&key)).unwrap_err().code(), ERROR_NOT_FOUND.to_hresult());
    }
    crate::ST.with_borrow_mut(|st| { st.rows.clear(); st.dir.clear(); });
    unsafe { OleUninitialize() };
}

pub(super) unsafe fn name_of(it: &IShellItem, sigdn: SIGDN) -> Option<String> {
    unsafe {
        let p = it.GetDisplayName(sigdn).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as *const c_void));
        s
    }
}

/// None when the folder cannot be opened (the device is gone).
unsafe fn children(parent: &IShellItem, width: usize, seen: impl FnMut(&[IShellItem]) -> bool) -> Option<Vec<IShellItem>> { unsafe {
    collect_children(width, seen, || parent.BindToHandler(None, &BHID_EnumItems).ok(),
                     |en: &mut IEnumShellItems, buf, n| en.Next(buf, Some(n)).is_ok())
} }

/// `seen` is shown all there is after each batch of `width`; false: nobody wants the rest.
fn collect_children<E, T>(mut width: usize, mut seen: impl FnMut(&[T]) -> bool, mut open: impl FnMut() -> Option<E>, mut next: impl FnMut(&mut E, &mut [Option<T>], &mut u32) -> bool) -> Option<Vec<T>> {
    let mut en = open()?;
    let mut out = vec![];
    loop {
        let mut buf = [const { None }; 32];
        let mut n = 0;
        if !next(&mut en, &mut buf[..width], &mut n) {
            if width == 1 { break; }
            let Some(fresh) = open() else { break };
            // A failed batch can advance the cursor: retry single items from the beginning, never splice two listings.
            en = fresh; width = 1; out.clear(); continue;
        }
        if n == 0 { break; }
        out.extend(buf.into_iter().take(n as usize).flatten()); // include the final partial batch (S_FALSE)
        if !seen(&out) { return None; }
    }
    Some(out)
}

#[test]
fn shell_enumeration_keeps_partial_batches_and_restarts_on_failure() {
    for fail_at in [None, Some(1), Some(2)] {
        let mut calls = 0;
        let out = collect_children(32, |_: &[i32]| true, || Some(0..65), |input, buf, n| {
            calls += 1;
            if Some(calls) == fail_at { input.next(); return false; } // the failing batch consumed an item
            for (slot, item) in buf.iter_mut().zip(input) { *slot = Some(item); *n += 1; }
            true
        }).unwrap();
        assert_eq!(out, (0..65).collect::<Vec<_>>());
        assert_eq!(calls, fail_at.map_or(4, |failed| failed + 66));
    }
}

/// Drive roots that Explorer currently exposes in This PC. Called off the UI thread.
pub(crate) fn this_pc_drive_mask() -> Option<u32> {
    let _com = Com::new();
    unsafe {
        let pc = SHGetKnownFolderItem::<IShellItem>(&FOLDERID_ComputerFolder, KF_FLAG_DEFAULT, None).ok()?;
        let items: IEnumShellItems = pc.BindToHandler(None, &BHID_EnumItems).ok()?;
        let mut mask = 0;
        loop {
            let mut item = [None];
            let mut count = 0;
            items.Next(&mut item, Some(&mut count)).ok()?;
            if count == 0 { break; }
            let Some(path) = item[0].as_ref().and_then(|item| name_of(item, SIGDN_FILESYSPATH)) else { continue; };
            if let [letter, b':', b'\\'] = path.as_bytes() {
                let letter = letter.to_ascii_uppercase();
                if letter.is_ascii_uppercase() { mask |= 1 << (letter - b'A'); }
            }
        }
        (mask != 0).then_some(mask)
    }
}

/// The devices under This PC that are not drives (no file-system path): phones, cameras, media players.
pub fn portable_devices() -> Vec<String> {
    let _com = Com::new();
    unsafe {
        let Ok(pc) = SHGetKnownFolderItem::<IShellItem>(&FOLDERID_ComputerFolder, KF_FLAG_DEFAULT, None) else { return vec![] };
        children(&pc, 32, |_| true).unwrap_or_default().iter().filter_map(|it| {
            use windows::Win32::System::SystemServices::{SFGAO_FILESYSANCESTOR, SFGAO_FILESYSTEM, SFGAO_FOLDER};
            let a = it.GetAttributes(SFGAO_FOLDER | SFGAO_FILESYSTEM | SFGAO_FILESYSANCESTOR).ok()?.0;
            // drives and known folders carry a file-system path or contain one; a device has neither
            if a & SFGAO_FOLDER.0 == 0 || a & (SFGAO_FILESYSTEM.0 | SFGAO_FILESYSANCESTOR.0) != 0 { return None; }
            let parse = name_of(it, SIGDN_DESKTOPABSOLUTEPARSING)?;
            if !parse.contains(r"\\?\") { return None; } // device paths (\\?\usb#..., \\?\swd#wpdbusenum#...), not shell folders like Network
            let shown = name_of(it, SIGDN_NORMALDISPLAY)?;
            keep(PathBuf::from(PORTABLE).join(&shown), it);
            Some(shown)
        }).collect()
    }
}

/// The rows of a folder as they were when it was last read.
pub fn portable_listed(dir: &Path) -> Option<Vec<(String, bool)>> {
    LISTED.lock().unwrap_or_else(|e| e.into_inner()).get(dir).cloned()
}

/// The rows of a portable-device folder: (name, is folder). None when the device is gone.
pub fn portable_rows(dir: &PathBuf) -> Option<Vec<(String, bool)>> { portable_read(dir, |_| true) }

/// `portable_rows`, which shows `seen` the rows there are so far; false from it ends the reading.
pub fn portable_read(dir: &PathBuf, mut seen: impl FnMut(&[(String, bool)]) -> bool) -> Option<Vec<(String, bool)>> {
    let _com = Com::new();
    if dir.as_os_str() == PORTABLE {
        return Some(portable_devices().into_iter().map(|n| (n, true)).collect());
    }
    let it = known(dir).or_else(|| { portable_devices(); known(dir) }).or_else(|| find(dir))?;
    unsafe {
        let mut rows = Vec::new();
        let mut done = 0;
        children(&it, 8, |all| {
            if all.len() < done { (done, rows) = (0, Vec::new()); } // it began anew
            rows.extend(all[done..].iter().filter_map(|c| {
                let shown = name_of(c, SIGDN_NORMALDISPLAY)?;
                use windows::Win32::System::SystemServices::SFGAO_FOLDER;
                let folder = c.GetAttributes(SFGAO_FOLDER).is_ok_and(|a| a.0 & SFGAO_FOLDER.0 != 0);
                keep(dir.join(&shown), c);
                Some((shown, folder))
            }));
            done = all.len();
            seen(&rows)
        })?;
        LISTED.lock().unwrap_or_else(|e| e.into_inner()).insert(dir.clone(), rows.clone());
        Some(rows)
    }
}

/// A folder nobody has listed yet, as when a window starts in it: from the device down.
fn find(dir: &Path) -> Option<IShellItem> {
    let up = dir.parent().filter(|p| is_portable(&p.to_path_buf()) && p.as_os_str() != PORTABLE)?.to_path_buf();
    portable_read(&up, |_| true)?;
    known(dir)
}

/// Apartment-agnostic shell item identifier for marshaling cached portable (MTP) items to a background STA worker.
pub struct PortablePidl(*mut ITEMIDLIST);
unsafe impl Send for PortablePidl {}
impl Drop for PortablePidl {
    fn drop(&mut self) {
        if !self.0.is_null() { unsafe { CoTaskMemFree(Some(self.0 as *const c_void)) }; }
    }
}

/// Captures PIDLs on the UI thread for any portable paths in `paths` or `dest` so a background STA worker can bind them.
pub fn marshal_portable(paths: &[PathBuf], dest: &PathBuf) -> Vec<(PathBuf, PortablePidl)> {
    let mut out = Vec::new();
    for p in paths.iter().chain(std::iter::once(dest)) {
        if !is_portable(p) || out.iter().any(|(seen, _)| seen == p) { continue; }
        let Some(it) = known(p) else { continue };
        if let Ok(pidl) = unsafe { SHGetIDListFromObject(&it) } {
            out.push((p.clone(), PortablePidl(pidl)));
        }
    }
    out
}

/// Keeps worker-thread `IShellItem` entries alive for the duration of a background transfer and drops them before `OleUninitialize`.
pub struct PortableScope(Vec<PathBuf>);
impl Drop for PortableScope {
    fn drop(&mut self) {
        ITEMS.with_borrow_mut(|m| {
            for p in &self.0 { m.remove(p); }
        });
    }
}

/// Registers marshaled portable PIDLs in the calling STA thread's `ITEMS` map.
pub fn enter_portable(pidls: Vec<(PathBuf, PortablePidl)>) -> PortableScope {
    let mut keys = Vec::with_capacity(pidls.len());
    for (path, pidl) in pidls {
        if let Ok(item) = unsafe { SHCreateItemFromIDList::<IShellItem>(pidl.0) } {
            ITEMS.with_borrow_mut(|m| { m.insert(path.clone(), item); });
            keys.push(path);
        }
    }
    PortableScope(keys)
}

/// Opens a file on a device with its default app (the shell copies it out first, as Explorer does).
pub fn open_portable(h: *mut c_void, p: &PathBuf) -> Result<()> {
    let at = KNOWN.lock().unwrap_or_else(|e| e.into_inner()).get(p).cloned().ok_or(Error::empty())?;
    let hw = h as isize;
    // a film takes a while to come over: not on the window's thread
    std::thread::spawn(move || unsafe {
        let _com = Com::new();
        let mut ei = SHELLEXECUTEINFOW { cbSize: size_of::<SHELLEXECUTEINFOW>() as u32, fMask: SEE_MASK_IDLIST | SEE_MASK_NOASYNC, hwnd: HWND(hw as *mut c_void), lpIDList: at.as_ptr() as *mut c_void, nShow: SW_SHOWNORMAL.0, ..Default::default() };
        let _ = ShellExecuteExW(&mut ei);
    });
    Ok(())
}


/// With a phone connected: how long its folders take, in parts and the second time.
#[test]
#[ignore = "needs a phone"]
fn a_phone_is_read_in_parts() {
    std::thread::spawn(|| {
        let t = std::time::Instant::now();
        let all = portable_devices();
        println!("devices {} after {:?}", all.len(), t.elapsed());
        let mut dir = PathBuf::from(PORTABLE).join(&all[0]);
        for depth in 0..3 {
            let (t, mut first, mut parts) = (std::time::Instant::now(), None, 0);
            let rows = portable_read(&dir, |_| { parts += 1; first.get_or_insert(t.elapsed()); true }).unwrap();
            println!("level {depth}: {} rows in {:?}, first after {first:?}, {parts} parts", rows.len(), t.elapsed());
            assert_eq!(portable_listed(&dir).unwrap(), rows);
            let nth = std::env::var("PHONE_FOLDER").ok().and_then(|n| n.parse().ok()).filter(|_| depth == 1).unwrap_or(0);
            let Some(next) = rows.iter().filter(|r| r.1).nth(nth) else { break };
            dir.push(&next.0);
        }
    }).join().unwrap();
}
