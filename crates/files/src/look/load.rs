//! What a preview shows of a file, read away from the window.
use super::*;
use windows::{core::PCWSTR, Win32::{Foundation::SIZE as Size, System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize}, UI::Shell::{IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF, SIIGBF_ICONONLY, SIIGBF_INCACHEONLY, SIIGBF_RESIZETOFIT, SIIGBF_THUMBNAILONLY}}};

/// Pixels from the top, premultiplied.
pub struct Pic { pub w: i32, pub h: i32, pub bits: Vec<u32> }

fn ext(p: &Path) -> String { p.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default() }
fn is_psd(p: &Path) -> bool { matches!(ext(p).as_str(), "psd" | "psb") }
/// Pictures that Windows shows only with a program for them, or not at all.
pub fn is_drawing(p: &Path) -> bool {
    hdr::supported(p) || is_psd(p) || matches!(ext(p).as_str(), "ico" | "svg" | "ai" | "eps" | "tga" | "dds" | "jxl" | "dng" | "cr2" | "cr3" | "nef" | "arw" | "orf" | "rw2" | "raf" | "xcf" | "kra" | "clip" | "afphoto" | "afdesign" | "af")
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Media { Audio, Video }
pub fn media(p: &Path) -> Option<Media> {
    match ext(p).as_str() {
        "mp3" | "wav" | "flac" | "m4a" | "aac" | "wma" | "ogg" | "opus" | "aif" | "aiff" => Some(Media::Audio),
        "mp4" | "mkv" | "avi" | "mov" | "wmv" | "webm" | "m4v" | "mpg" | "mpeg" => Some(Media::Video),
        _ => None,
    }
}

/// Icons come with colours as they are, not yet weakened by how see-through a pixel is: their edges would shine.
fn premultiply(bits: &mut [u32]) {
    if !bits.iter().any(|b| { let a = b >> 24; (b >> 16 & 255) > a || (b >> 8 & 255) > a || (b & 255) > a }) { return; }
    for b in bits {
        let a = *b >> 24;
        let c = |s: u32| ((*b >> s & 255) * a + 127) / 255 << s;
        *b = a << 24 | c(16) | c(8) | c(0);
    }
}
impl Pic {
    /// Takes the bitmap.
    unsafe fn from(bmp: HBITMAP) -> Option<Self> {
        let mut bm: BITMAP = std::mem::zeroed();
        GetObjectW(bmp as _, size_of::<BITMAP>() as i32, &mut bm as *mut _ as _);
        let (w, h) = (bm.bmWidth, bm.bmHeight.abs());
        let mut bits = vec![0u32; (w * h).max(0) as usize];
        let mut bi = header(w, h);
        let dc = CreateCompatibleDC(ptr::null_mut());
        let got = GetDIBits(dc, bmp, 0, h as u32, bits.as_mut_ptr().cast(), &mut bi, DIB_RGB_COLORS);
        DeleteDC(dc);
        DeleteObject(bmp as _);
        if got == 0 || bits.is_empty() { return None; }
        if bits.iter().all(|b| b >> 24 == 0) { bits.iter_mut().for_each(|b| *b |= 0xFF00_0000); }
        premultiply(&mut bits);
        Some(Self { w, h, bits })
    }
    /// The caller deletes it.
    pub fn bitmap(&self) -> HBITMAP {
        unsafe {
            let mut to = ptr::null_mut();
            let b = CreateDIBSection(ptr::null_mut(), &header(self.w, self.h), DIB_RGB_COLORS, &mut to, ptr::null_mut(), 0);
            if !b.is_null() { ptr::copy_nonoverlapping(self.bits.as_ptr(), to.cast(), self.bits.len()); }
            b
        }
    }
}
fn header(w: i32, h: i32) -> BITMAPINFO {
    BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, ..unsafe { std::mem::zeroed() } }, ..unsafe { std::mem::zeroed() } }
}

unsafe fn shell(p: &Path, most: i32, how: SIIGBF) -> Option<Pic> {
    let f: IShellItemImageFactory = SHCreateItemFromParsingName(PCWSTR(w(&p.to_string_lossy()).as_ptr()), None).ok()?;
    Pic::from(f.GetImage(Size { cx: most, cy: most }, how).ok()?.0 as _)
}
/// The picture of what is in a file, not its icon.
fn inside(p: &Path, most: i32, go: &dyn Fn() -> bool) -> Option<Pic> {
    if hdr::supported(p) { return hdr::load(p,most,go); }
    (if is_psd(p) { psd::read(p, most as usize, go) } else { None }).or_else(|| unsafe { shell(p, most, SIIGBF_RESIZETOFIT | SIIGBF_THUMBNAILONLY) })
}
struct Com;
impl Com { fn new() -> Self { unsafe { let _ = CoInitializeEx(None, COINIT_MULTITHREADED); } Self } }
impl Drop for Com { fn drop(&mut self) { unsafe { CoUninitialize() } } }

/// For the picture next to the pointer.
pub fn picture(p: &Path, most: i32, go: &dyn Fn() -> bool) -> Option<Pic> {
    let _com = Com::new();
    inside(p, most, go)
}

pub struct Loaded { pub path: PathBuf, pub name: String, pub lines: Vec<String>, pub pic: Option<Pic>, pub own: bool, pub app: Option<String>, pub media: Option<Media>, pub more: bool }
impl Loaded {
    /// What took longer to read. Without a picture it stays as it is.
    pub fn fill(&mut self, it: Later) {
        self.more = false;
        let Some(pic) = it.pic else { return };
        (self.pic, self.own) = (Some(pic), true);
        if let Some(d) = it.dims.filter(|d| !self.lines.contains(d)) { self.lines.insert(self.lines.len().saturating_sub(1), d); }
    }
}
/// The picture itself: to make it from a big file can take seconds.
pub struct Later { pic: Option<Pic>, dims: Option<String> }

fn app(p: &Path) -> Option<String> {
    let e = w(&format!(".{}", p.extension()?.to_string_lossy()));
    let (mut buf, mut n) = ([0u16; 200], 200);
    unsafe { AssocQueryStringW(ASSOCF_VERIFY, ASSOCSTR_FRIENDLYAPPNAME, e.as_ptr(), ptr::null(), buf.as_mut_ptr(), &mut n) == 0 }
        .then(|| String::from_utf16_lossy(&buf[..(n as usize).saturating_sub(1).min(200)])).filter(|s| !s.is_empty())
}

fn dims(path: &Path) -> Option<String> {
    let (w, h) = if is_psd(path) { psd::dims(path) } else { details::picture_dims(path) }?;
    Some(format!("{w} × {h}"))
}
/// All that is known of a file at once, with its picture if Windows has kept one. `more`: there may be a (better) one.
pub fn quick(path: PathBuf, most: i32, icon: i32) -> Loaded {
    let _com = Com::new();
    let meta = fs::metadata(&path).ok();
    let dir = meta.as_ref().is_some_and(|m| m.is_dir());
    if document::supported(&path) && preview::local_file(&path) {
        return Loaded { path, name: String::new(), lines: vec![], pic: None, own: false, app: None, media: None, more: false };
    }
    let here = preview::local_file(&path); // or it would be downloaded
    let media = media(&path).filter(|_| here);
    let name = path.file_name().map_or_else(|| path.to_string_lossy().into_owned(), |n| n.to_string_lossy().into_owned());
    let mut lines = vec![type_text(&name, dir)];
    if let Some(m) = meta.as_ref().filter(|_| !dir) { lines.push(size_text(m.len())); }
    let mut pic = if here && !is_psd(&path) { unsafe { shell(&path, most, SIIGBF_RESIZETOFIT | SIIGBF_THUMBNAILONLY | SIIGBF_INCACHEONLY) } } else { None };
    let own = pic.is_some();
    // One that was kept for smaller icons is only good until the real one comes.
    let more = here && !document::supported(&path) && (hdr::supported(&path) || is_pic(&path) || pic.as_ref().is_none_or(|p| p.w.max(p.h) < most * 9 / 10));
    if own && media.is_none() { lines.extend(dims(&path)); }
    if let Some(m) = &meta { lines.push(date_text(m.last_write_time())); }
    lines.retain(|l| !l.is_empty());
    if pic.is_none() { pic = unsafe { shell(&path, icon, SIIGBF_RESIZETOFIT | SIIGBF_ICONONLY) }; }
    // Some packaged apps supply a square tile with a thin light keyline.
    // Only trim complete, uniform outlines on fallback icons, never photos.
    if !own && !dir {
        if let Some(p) = &mut pic {
            let n = p.w as usize;
            if p.w == p.h && n >= 32 && p.bits.len() == n*n {
                let edge = |i: usize| i < n || i >= n*(n-1) || i%n == 0 || i%n == n-1;
                let c = p.bits[0];
                if c >> 24 != 0 && p.bits.iter().enumerate().all(|(i,b)| !edge(i) || *b == c) {
                    for i in 0..n*n { if edge(i) { p.bits[i] = 0; } }
                }
            }
        }
    }
    let app = if dir { None } else { app(&path) };
    Loaded { path, name, lines, pic, own, app, media, more }
}
pub fn slow(path: &Path, most: i32, go: &dyn Fn() -> bool) -> Later {
    let _com = Com::new();
    // Only the explicit Space preview needs full resolution. Hover uses picture().
    let pic = if go() && is_pic(path) {
        smooth_platform::image::load(&path.to_string_lossy(), most as u32).ok().map(|p| Pic {
            w: p.w as i32, h: p.h as i32,
            bits: p.bgra.chunks_exact(4).map(|c| u32::from_le_bytes(c.try_into().unwrap())).collect(),
        })
    } else { None }.or_else(|| if go() { inside(path, most, go) } else { None });
    let dims = if pic.is_some() && media(path).is_none() { dims(path) } else { None };
    Later { pic, dims }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn see_through_edges_do_not_shine() {
        let mut p = [0x80FF_FFFF, 0xFF10_2030, 0];
        premultiply(&mut p);
        assert_eq!(p, [0x8080_8080, 0xFF10_2030, 0]);
        let was = p;
        premultiply(&mut p);
        assert_eq!(p, was);
    }
    #[test]
    fn kinds() {
        assert_eq!((media(Path::new("a.MP3")), media(Path::new("a.mkv")), media(Path::new("a.txt"))), (Some(Media::Audio), Some(Media::Video), None));
        assert!(is_drawing(Path::new("a.PSD")) && !is_drawing(Path::new("a.txt")));
    }
    #[test]
    fn the_picture_can_come_later() {
        let card = || Loaded { path: "a.png".into(), name: "a.png".into(), lines: vec!["PNG".into(), "1 MB".into(), "today".into()], pic: None, own: false, app: None, media: None, more: true };
        let pic = || Some(Pic { w: 1, h: 1, bits: vec![0] });
        let mut f = card();
        f.fill(Later { pic: None, dims: Some("1 × 1".into()) });
        assert!(!f.more && !f.own && f.lines.len() == 3);
        let mut f = card();
        f.fill(Later { pic: pic(), dims: Some("1 × 1".into()) });
        assert!(!f.more && f.own && f.lines == ["PNG", "1 MB", "1 × 1", "today"]);
        f.fill(Later { pic: pic(), dims: Some("1 × 1".into()) });
        assert_eq!(f.lines.len(), 4);
    }
}
