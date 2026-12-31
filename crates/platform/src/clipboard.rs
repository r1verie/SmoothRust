//! Reading and writing the clipboard. Anything a password manager marks as secret is ignored.
use crate::image::Pixels;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::Diagnostics::Debug::ReadProcessMemory;
use windows::Win32::System::Memory::*;
use windows::Win32::System::Ole::*;
use windows::Win32::System::Threading::GetCurrentProcess;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, HWND_MESSAGE};
use std::sync::{Mutex, MutexGuard, TryLockError};

#[derive(Clone, Debug, PartialEq)]
pub enum Clip {
    Text(String),
    Files(Vec<String>),
    Image(Pixels),
    /// A picture as a PNG file has it, with whatever is transparent in it.
    Png(Vec<u8>),
}

/// One thread of ours at a time. Windows lets a program in twice, and what one thread was still
/// reading was gone as soon as the other put something new in.
static OURS: Mutex<()> = Mutex::new(());

struct Open {
    /// A window only to open it with. Without one, everybody else without one gets in too.
    window: Option<HWND>,
    _ours: MutexGuard<'static, ()>,
}
impl Open {
    fn new(owner: isize) -> Option<Open> {
        let mut tries = 0..30;
        // Another program may be holding it for a moment.
        let mut again = || {
            std::thread::sleep(std::time::Duration::from_millis(5));
            tries.next().is_some()
        };
        let ours = loop {
            match OURS.try_lock() {
                Ok(g) => break g,
                Err(TryLockError::Poisoned(g)) => break g.into_inner(),
                Err(TryLockError::WouldBlock) if again() => {}
                Err(TryLockError::WouldBlock) => return None,
            }
        };
        let window = match owner {
            0 => Some(unsafe { CreateWindowExW(Default::default(), w!("STATIC"), None, Default::default(), 0, 0, 0, 0, Some(HWND_MESSAGE), None, None, None) }.ok()?),
            _ => None,
        };
        let with = window.unwrap_or_else(|| crate::util::hwnd(owner));
        loop {
            if unsafe { OpenClipboard(Some(with)) }.is_ok() {
                return Some(Open { window, _ours: ours });
            }
            if !again() {
                window.map(|w| unsafe { DestroyWindow(w) });
                return None;
            }
        }
    }
}
impl Drop for Open {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseClipboard();
            self.window.map(|w| DestroyWindow(w));
        }
    }
}

/// The window that last put something in.
pub fn owner() -> isize {
    unsafe { GetClipboardOwner() }.map_or(0, crate::util::id)
}
/// The program that window belongs to, if it can be told.
pub fn owner_program() -> Option<String> {
    let h = unsafe { GetClipboardOwner() }.ok()?;
    crate::util::process_path(crate::wins::pid(h))
}
/// Ask to be told, through `WM_CLIPBOARDUPDATE`, when the clipboard changes.
pub fn watch(h: isize) {
    unsafe {
        let _ = AddClipboardFormatListener(crate::util::hwnd(h));
    }
}

/// More than this is not something to keep a note of.
const LONGEST: usize = 200_000;
/// Nor are more files than this. A part of them would look like all, and long lists take Windows ever longer.
const MOST_FILES: u32 = 2_000;
/// The name under which programs leave a picture as a PNG file.
const PNG: PCWSTR = w!("PNG");

/// Text in a block of memory that another program filled, with or without a zero at its end.
/// # Safety
/// `g` must be a live handle.
pub unsafe fn text_in(g: HGLOBAL) -> Option<String> {
    let b = unsafe { copy(g) }?;
    let t = crate::util::text(&b.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).collect::<Vec<_>>());
    (!t.trim().is_empty() && t.len() < LONGEST).then_some(t)
}
fn bytes(format: u32) -> Option<Vec<u8>> {
    unsafe { copy(HGLOBAL(GetClipboardData(format).ok()?.0)) }
}
unsafe fn read_own(p: *const u8, to: &mut [u8]) -> bool {
    to.is_empty() || unsafe { ReadProcessMemory(GetCurrentProcess(), p as _, to.as_mut_ptr() as _, to.len(), None) }.is_ok()
}
unsafe fn copy(g: HGLOBAL) -> Option<Vec<u8>> {
    unsafe {
        let p = GlobalLock(g) as *const u8;
        if p.is_null() {
            return None;
        }
        // Whoever filled it may take it back at any time. Read like this, that is no answer instead of a crash.
        let mut v = vec![0u8; GlobalSize(g)];
        let whole = read_own(p, &mut v);
        let _ = GlobalUnlock(g);
        whole.then_some(v)
    }
}

pub fn read(owner: isize) -> Option<Clip> {
    read_changed(owner, &mut 0)
}

/// Several notifications may refer to the same clipboard contents. Check while
/// open, before copying or decoding a potentially large bitmap. Zero is unknown.
pub fn read_changed(owner: isize, last: &mut u32) -> Option<Clip> {
    unsafe {
        let _open = Open::new(owner)?;
        let sequence = GetClipboardSequenceNumber();
        if sequence != 0 && sequence == *last {
            return None;
        }
        let clip = read_open()?;
        *last = GetClipboardSequenceNumber();
        Some(clip)
    }
}

fn read_open() -> Option<Clip> {
    unsafe {
        let has = |f: u32| IsClipboardFormatAvailable(f).is_ok();
        for name in [w!("ExcludeClipboardContentFromMonitorProcessing"), w!("Clipboard Viewer Ignore")] {
            if has(RegisterClipboardFormatW(name)) {
                return None;
            }
        }
        let history = RegisterClipboardFormatW(w!("CanIncludeInClipboardHistory"));
        if has(history) && bytes(history).is_some_and(|b| b.first() == Some(&0)) {
            return None;
        }
        if has(CF_HDROP.0 as u32) {
            let d = HDROP(GetClipboardData(CF_HDROP.0 as u32).ok()?.0);
            return Some(Clip::Files(dropped(d))).filter(|c| *c != Clip::Files(vec![]));
        }
        if has(CF_UNICODETEXT.0 as u32) {
            return text_in(HGLOBAL(GetClipboardData(CF_UNICODETEXT.0 as u32).ok()?.0)).map(Clip::Text);
        }
        // The usual bitmap knows nothing of transparency.
        let png = RegisterClipboardFormatW(PNG);
        if let Some(b) = has(png).then(|| bytes(png)).flatten().filter(|b| b.starts_with(b"\x89PNG\r\n\x1a\n")) {
            return Some(Clip::Png(b));
        }
        if has(CF_DIB.0 as u32) {
            return dib(&bytes(CF_DIB.0 as u32)?).map(Clip::Image);
        }
        None
    }
}

/// Paths carried by a drag or a file copy; none if there are too many.
pub fn dropped(d: HDROP) -> Vec<String> {
    unsafe {
        let n = DragQueryFileW(d, u32::MAX, None);
        if n > MOST_FILES {
            return vec![];
        }
        (0..n)
            .map(|i| {
                let mut b = vec![0u16; DragQueryFileW(d, i, None) as usize + 1];
                DragQueryFileW(d, i, Some(&mut b));
                crate::util::text(&b)
            })
            .collect()
    }
}

/// A device-independent bitmap. GDI converts every variant for us.
fn dib(b: &[u8]) -> Option<Pixels> {
    unsafe {
        if b.len() < size_of::<BITMAPINFOHEADER>() {
            return None;
        }
        let h = std::ptr::read_unaligned(b.as_ptr() as *const BITMAPINFOHEADER);
        let (w, rows) = (h.biWidth, h.biHeight.unsigned_abs());
        if h.biSize < 40 || w <= 0 || rows == 0 || w > 20_000 || rows > 20_000 || !matches!(h.biBitCount, 8 | 16 | 24 | 32) {
            return None;
        }
        let colors = if h.biBitCount <= 8 {
            if h.biClrUsed > 0 {
                h.biClrUsed.min(256)
            } else {
                1 << h.biBitCount
            }
        } else {
            h.biClrUsed.min(256)
        };
        let masks = if h.biCompression == BI_BITFIELDS.0 && h.biSize == 40 { 12 } else { 0 };
        let start = h.biSize as usize + masks + colors as usize * 4;
        let stride = (w as usize * h.biBitCount as usize).div_ceil(32) * 4;
        if b.len() < start + stride * rows as usize {
            return None;
        }
        let dc = GetDC(None);
        let bmp = CreateDIBitmap(dc, Some(&h), CBM_INIT as u32, Some(b.as_ptr().add(start) as _), Some(b.as_ptr() as *const BITMAPINFO), DIB_RGB_COLORS);
        ReleaseDC(None, dc);
        let mut p = crate::image::from_hbitmap(bmp)?;
        let _ = DeleteObject(bmp.into());
        p.bgra.as_chunks_mut::<4>().0.iter_mut().for_each(|q| q[3] = 255);
        Some(p)
    }
}

/// The picture on white paper, from the bottom row up.
fn as_dib(p: &Pixels) -> Vec<u8> {
    let h = BITMAPINFOHEADER { biSize: 40, biWidth: p.w as i32, biHeight: p.h as i32, biPlanes: 1, biBitCount: 32, ..Default::default() };
    let mut b = Vec::with_capacity(40 + p.bgra.len());
    b.extend_from_slice(unsafe { std::slice::from_raw_parts(&h as *const _ as *const u8, 40) });
    for row in p.bgra.chunks_exact(p.w as usize * 4).rev() {
        b.extend(row.as_chunks::<4>().0.iter().flat_map(|q| {
            let rest = 255 - q[3];
            [q[0].saturating_add(rest), q[1].saturating_add(rest), q[2].saturating_add(rest), 255]
        }));
    }
    b
}
/// Copy an opaque crop straight from the frozen desktop to Windows' clipboard storage.
/// Rows in a CF_DIB are bottom-up. The source alpha from BitBlt is undefined.
fn crop_rows(dst:&mut [u8], src:&[u8], stride:usize, width:usize) {
    for (to,from) in dst.chunks_exact_mut(width).rev().zip(src.chunks(stride)) {
        to.copy_from_slice(&from[..width]);
        for a in to[3..].iter_mut().step_by(4) { *a=255; }
    }
}
pub fn write_crop(owner:isize, source:&[u8], stride:usize, w:u32,h:u32)->bool {
    let width=w as usize*4;
    if width==0 || h==0 || w>20000 || h>20000 || stride<width
        || stride.checked_mul(h as usize-1).and_then(|n|n.checked_add(width)).is_none_or(|n|n>source.len()) {return false;}
    let header=BITMAPINFOHEADER{biSize:40,biWidth:w as i32,biHeight:h as i32,biPlanes:1,biBitCount:32,..Default::default()};
    let len=width*h as usize;
    unsafe {
        let Ok(g)=GlobalAlloc(GMEM_MOVEABLE|GMEM_ZEROINIT,len+40) else{return false};
        let ptr=GlobalLock(g).cast::<u8>();
        if !ptr.is_null() {
            ptr.cast::<BITMAPINFOHEADER>().write_unaligned(header);
            crop_rows(std::slice::from_raw_parts_mut(ptr.add(40),len),source,stride,width);
            let _=GlobalUnlock(g);
            if let Some(_open)=Open::new(owner) {
                if EmptyClipboard().is_ok() && SetClipboardData(CF_DIB.0 as u32,Some(HANDLE(g.0))).is_ok(){return true;}
            }
        }
        let _=GlobalFree(Some(g));
        false
    }
}
#[test]
fn crop_skips_padding_and_reverses_rows(){
    let mut dst=[0;8];
    crop_rows(&mut dst,&[1,2,3,0,9,9,9,9,4,5,6,0],8,4);
    assert_eq!(dst,[4,5,6,255,1,2,3,255]);
}

fn put(format: u32, data: &[u8]) -> bool {
    unsafe {
        let Ok(g) = GlobalAlloc(GMEM_MOVEABLE, data.len()) else { return false };
        let p = GlobalLock(g) as *mut u8;
        if p.is_null() {
            return false;
        }
        std::ptr::copy_nonoverlapping(data.as_ptr(), p, data.len());
        let _ = GlobalUnlock(g);
        SetClipboardData(format, Some(HANDLE(g.0))).is_ok()
    }
}
pub fn write(owner: isize, c: &Clip) -> bool {
    unsafe {
        let Some(_open) = Open::new(owner) else { return false };
        let _ = EmptyClipboard();
        match c {
            Clip::Text(t) => put(CF_UNICODETEXT.0 as u32, &t.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect::<Vec<_>>()),
            Clip::Files(f) => {
                // DROPFILES: offset 20, unicode names, a double zero at the end.
                let mut b = vec![0u8; 20];
                b[0] = 20;
                b[16] = 1;
                b.extend(f.iter().flat_map(|f| f.encode_utf16().chain([0])).chain([0]).flat_map(u16::to_le_bytes));
                put(CF_HDROP.0 as u32, &b)
            }
            Clip::Image(p) => put(CF_DIB.0 as u32, &as_dib(p)),
            // Both, because half of all programs know only one of them.
            Clip::Png(b) => {
                let plain = crate::image::decode(b, 0).is_ok_and(|p| put(CF_DIB.0 as u32, &as_dib(&p)));
                put(RegisterClipboardFormatW(PNG), b) || plain
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn transparent_pictures_lie_on_white() {
        // Clear, half red (premultiplied), solid blue, above a row of black.
        let top = [[0, 0, 0, 0], [0, 0, 128, 128], [255, 0, 0, 255]];
        let p = Pixels { w: 3, h: 2, bgra: top.into_iter().chain([[0, 0, 0, 255]; 3]).flatten().collect() };
        let back = dib(&as_dib(&p)).unwrap();
        let want = [[255, 255, 255, 255], [127, 127, 255, 255], [255, 0, 0, 255]];
        assert_eq!((back.w, back.h), (3, 2));
        assert_eq!(back.bgra, want.into_iter().chain([[0, 0, 0, 255]; 3]).flatten().collect::<Vec<u8>>());
    }
    /// A copy is taken while the memory goes away and comes back: an answer or none, never a crash.
    #[test]
    fn memory_that_goes_away_is_no_crash() {
        use windows::Win32::System::Memory::{VirtualAlloc, VirtualFree, MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_READWRITE};
        let n = 4 << 20;
        unsafe {
            let p = VirtualAlloc(None, n, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE);
            let mut v = vec![0u8; n];
            assert!(read_own(p as _, &mut v));
            VirtualFree(p, 0, MEM_RELEASE).unwrap();
            assert!(!read_own(p as _, &mut v));
        }
    }
    #[test]
    fn one_thread_of_ours_at_a_time() {
        // Not the clipboard itself: that is the user's.
        let a = OURS.lock().unwrap_or_else(|e| e.into_inner());
        let t = std::thread::spawn(|| Open::new(0).is_none());
        assert!(t.join().unwrap());
        drop(a);
    }
    #[test]
    fn many_files_are_kept_whole_or_not_at_all() {
        let kept = |n: u32| {
            let paths: Vec<String> = (0..n).map(|i| format!(r"C:\Trip\{i}.jpg")).collect();
            // DROPFILES, as in `write`.
            let mut b = vec![0u8; 20];
            b[0] = 20;
            b[16] = 1;
            b.extend(paths.iter().flat_map(|p| p.encode_utf16().chain([0])).chain([0]).flat_map(u16::to_le_bytes));
            unsafe {
                let g = GlobalAlloc(GMEM_FIXED, b.len()).unwrap();
                std::ptr::copy_nonoverlapping(b.as_ptr(), g.0 as *mut u8, b.len());
                let v = dropped(HDROP(g.0));
                let _ = GlobalFree(Some(g));
                (v == paths, v.len())
            }
        };
        assert_eq!(kept(800), (true, 800));
        assert_eq!(kept(MOST_FILES), (true, 2000));
        assert_eq!(kept(MOST_FILES + 1), (false, 0));
    }
}
