//! Cached GDI drawing resources: offscreen backbuffer, program icons and the scaled wallpaper.

use super::*;
use std::{collections::BTreeMap, sync::{LazyLock, Mutex, mpsc}};

thread_local! {
    /// The window's picture, kept between paints: (bitmap, width, height).
    pub(super) static SURFACE: std::cell::Cell<Option<(HBITMAP, i32, i32)>> = const { std::cell::Cell::new(None) };
}

/// Program icons of the Apps page by (file, index, size), kept for the process. None: asked for, not here yet; 0: the file has
/// no such icon.
type IconKey = (String, i32, i32);
static PROGRAM_ICONS: Mutex<BTreeMap<IconKey, Option<isize>>> = Mutex::new(BTreeMap::new());

/// Loads icons in a thread of its own: the first look into a program's file waits for the virus scanner, half a second and
/// more for a big one (#2183).
static WANTED: LazyLock<mpsc::Sender<IconKey>> = LazyLock::new(|| {
    let (send, wanted) = mpsc::channel::<IconKey>();
    std::thread::spawn(move || {
        for key in wanted {
            let mut ic: HICON = null_mut();
            let ok = unsafe { windows_sys::Win32::UI::Shell::SHDefExtractIconW(wide(&key.0).as_ptr(), key.1, 0, &mut ic, null_mut(), key.2 as u32 & 0xFFFF) } == 0;
            PROGRAM_ICONS.lock().unwrap().insert(key, Some(if ok { ic as isize } else { 0 }));
            unsafe { InvalidateRect(MAIN.load(std::sync::atomic::Ordering::Relaxed) as HWND, null(), 0) };
        }
    });
    send
});

/// The icon of an installed program at `px` pixels; the generic program icon until it is loaded, or when it has none.
pub(super) unsafe fn program_icon(src: &Option<(String, i32)>, px: i32) -> HICON {
    let ic = src.as_ref().map_or(0, |(file, index)| {
        let key = (file.clone(), *index, px);
        let known = PROGRAM_ICONS.lock().unwrap().get(&key).copied();
        if known.is_none() {
            PROGRAM_ICONS.lock().unwrap().insert(key.clone(), None);
            let _ = WANTED.send(key);
        }
        known.flatten().unwrap_or(0)
    });
    if ic == 0 { unsafe { LoadIconW(null_mut(), IDI_APPLICATION) } } else { ic as HICON }
}

type Source<'a> = (Option<&'a std::path::Path>, Option<std::time::SystemTime>);

/// What a scaled wallpaper was made of: its file, when that was written, and the size.
type WallKey = (Option<std::path::PathBuf>, Option<std::time::SystemTime>, i32, i32);

thread_local! {
    /// The scaled wallpaper: decoding it on every repaint would make hovering crawl.
    static WALL: RefCell<Option<(WallKey, HBITMAP)>> = const { RefCell::new(None) };
}

/// The picture scaled to `w`x`h`; the desktop colour where there is none (or GDI+ cannot read it).
pub(crate) unsafe fn scaled_wallpaper(dc: HDC, path: Option<&std::path::Path>, w: i32, h: i32) -> HBITMAP {
    use windows_sys::Win32::Graphics::GdiPlus::*;
    unsafe {
        let (mem, bmp) = (CreateCompatibleDC(dc), CreateCompatibleBitmap(dc, w, h));
        let old = SelectObject(mem, bmp);
        FillRect(mem, &RECT { left: 0, top: 0, right: w, bottom: h }, GetSysColorBrush(COLOR_DESKTOP));
        if let Some(path) = path {
            let (mut img, mut g) = (null_mut(), null_mut());
            if GdipLoadImageFromFile(wide(&path.to_string_lossy()).as_ptr(), &mut img) == Ok {
                let (mut iw, mut ih) = (0, 0);
                GdipGetImageWidth(img, &mut iw);
                GdipGetImageHeight(img, &mut ih);
                if GdipCreateFromHDC(mem, &mut g) == Ok {
                    let (x, y, cw, ch) = winrust_common::live_wallpaper::fill_crop(iw as i32, ih as i32, w, h);
                    GdipSetInterpolationMode(g, InterpolationModeHighQualityBicubic);
                    // mirrored at its edges: past them is nothing, and scaling a small picture up (a solid color) mixes that in as stripes
                    let mut attrs = null_mut();
                    GdipCreateImageAttributes(&mut attrs);
                    GdipSetImageAttributesWrapMode(attrs, WrapModeTileFlipXY, 0, 0);
                    GdipDrawImageRectRectI(g, img, 0, 0, w, h, x, y, cw, ch, UnitPixel, attrs, 0, null_mut());
                    GdipDisposeImageAttributes(attrs);
                    GdipDeleteGraphics(g);
                }
                GdipDisposeImage(img); // releases the file
            }
        }
        SelectObject(mem, old);
        DeleteDC(mem);
        bmp
    }
}

/// Draws the wallpaper in `r`, corners of diameter `d`.
pub(super) unsafe fn preview_picture(dc: HDC, r: RECT, d: i32, (path, mtime): Source) {
    let (w, h) = (r.right - r.left, r.bottom - r.top);
    if w <= 0 || h <= 0 {
        return;
    }
    let key = (path.map(std::path::PathBuf::from), mtime, w, h);
    unsafe {
        let bmp = match WALL.with_borrow(|c| c.as_ref().filter(|c| c.0 == key).map(|c| c.1)) {
            Some(b) => b,
            None => {
                let b = scaled_wallpaper(dc, path, w, h);
                if b.is_null() {
                    return;
                }
                if let Some((_, old)) = WALL.replace(Some((key, b))) {
                    DeleteObject(old as _);
                }
                b
            }
        };
        let mem = CreateCompatibleDC(dc);
        let old = SelectObject(mem, bmp);
        let saved = SaveDC(dc);
        let rgn = CreateRoundRectRgn(r.left, r.top, r.right + 1, r.bottom + 1, d, d);
        ExtSelectClipRgn(dc, rgn, RGN_AND);
        BitBlt(dc, r.left, r.top, w, h, mem, 0, 0, SRCCOPY);
        RestoreDC(dc, saved);
        DeleteObject(rgn as _);
        SelectObject(mem, old);
        DeleteDC(mem);
    }
}

/// Releases the cached picture of the window when it closes.
pub(crate) fn clear_caches() {
    wall::gallery::clear();
    if let Some((_, bmp)) = WALL.take() {
        unsafe { DeleteObject(bmp as _) };
    }
    if let Some((bmp, ..)) = SURFACE.with(|c| c.take()) {
        unsafe { DeleteObject(bmp as _) };
    }
}
