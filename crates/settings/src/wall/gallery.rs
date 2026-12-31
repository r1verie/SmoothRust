//! The pictures of a folder on the Wallpapers page: a click shows one on the desktop, a right click offers the lock screen too.
//! The folder is read and the pictures are made in threads; until one is there its place is drawn empty.

use crate::*;
use std::{
    path::{Path, PathBuf},
    sync::{Condvar, Mutex, atomic::{AtomicBool, Ordering::SeqCst}},
    time::SystemTime,
};

/// Pictures in a line, the rows a line is high, and how many are shown before "Show all".
pub(crate) const PER_LINE: usize = 5;
pub(crate) const LINE_ROWS: u8 = 3;
/// How high one of those is.
pub(crate) const ROW: i32 = 36;
const NAME_H: i32 = 22;
const FIRST: usize = PER_LINE * 2;

const KEPT: usize = 128; // more than the largest window shows
const WAITING: usize = 64;
const MAKERS: usize = 3;

#[derive(Clone, PartialEq, Debug)]
pub(crate) struct Pic {
    pub(crate) path: PathBuf,
    written: Option<SystemTime>,
}

impl Pic {
    fn name(&self) -> String {
        self.path.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
    }
}

static ALL: AtomicBool = AtomicBool::new(false);
static FOLDER: Mutex<Option<PathBuf>> = Mutex::new(None);
/// The folder that was read last and what is in it.
static FOUND: Mutex<Option<(PathBuf, Vec<Pic>)>> = Mutex::new(None);
static LOOKING: AtomicBool = AtomicBool::new(false);
/// The picture under the pointer.
static HOT: Mutex<Option<PathBuf>> = Mutex::new(None);

fn is_picture(p: &Path) -> bool {
    p.extension().and_then(|e| e.to_str()).is_some_and(|e| ["jpg", "jpeg", "png", "bmp", "gif", "tif", "tiff", "webp", "jfif"].iter().any(|k| e.eq_ignore_ascii_case(k)))
}

/// The pictures in `dir` itself, the newest first.
fn read(dir: &Path) -> Vec<Pic> {
    let Ok(list) = std::fs::read_dir(dir) else { return vec![] };
    let mut pics: Vec<Pic> = list
        .flatten()
        .filter_map(|e| {
            use std::os::windows::fs::MetadataExt;
            let (path, meta) = (e.path(), e.metadata().ok()?);
            const HIDDEN: u32 = 2;
            // a link to a picture is not a file by its own metadata
            (is_picture(&path) && !meta.is_dir() && meta.file_attributes() & HIDDEN == 0).then(|| Pic { written: meta.modified().ok(), path })
        })
        .collect();
    pics.sort_by(|a, b| b.written.cmp(&a.written).then_with(|| a.path.cmp(&b.path)));
    pics
}

/// Where the chosen folder is remembered.
fn file() -> Option<PathBuf> {
    winrust_common::home::dir().map(|d| d.join("wallpaper-folder.txt"))
}

/// The folder nobody chose: that of the wallpaper on the desktop, or Pictures. Windows' own copy of the wallpaper lies in a
/// folder of its own, with nothing to choose from.
fn first_folder(wallpaper: Option<&Path>, pictures: Option<PathBuf>) -> Option<PathBuf> {
    let beside = wallpaper.and_then(Path::parent).filter(|d| d.is_dir() && !d.ends_with(r"Microsoft\Windows\Themes"));
    beside.map(PathBuf::from).or(pictures)
}

/// Decided once: a picture chosen from somewhere else does not change it.
fn folder() -> Option<PathBuf> {
    if let Some(d) = FOLDER.lock().ok()?.clone() {
        return Some(d);
    }
    let kept = file().and_then(|f| std::fs::read_to_string(f).ok()).map(|s| PathBuf::from(s.trim())).filter(|d| d.is_dir());
    let dir = kept.or_else(|| first_folder(backdrop::still().0.as_deref(), super::pictures().ok()))?;
    *FOLDER.lock().ok()? = Some(dir.clone());
    Some(dir)
}

/// Reads the folder again in a thread; the page is told only when something changed.
fn look() {
    if LOOKING.swap(true, SeqCst) {
        return;
    }
    std::thread::spawn(|| {
        crate::com::hold_mta();
        let now = folder().map(|d| (d.clone(), read(&d)));
        let changed = FOUND.lock().is_ok_and(|mut f| {
            let changed = *f != now;
            *f = now;
            changed
        });
        LOOKING.store(false, SeqCst);
        if changed {
            ping_page();
        }
    });
}

/// Asks for another folder.
pub(crate) fn choose(owner: HWND) {
    let Some(dir) = sys::pick_folder_from(owner, folder().as_deref()) else { return };
    if let Some(f) = file() {
        let _ = std::fs::write(f, &dir);
    }
    if let Ok(mut f) = FOLDER.lock() {
        *f = Some(dir.into());
    }
    ALL.store(false, SeqCst);
    look();
}

/// This folder, read at once, its second picture under the pointer.
#[cfg(test)]
pub(crate) fn show(dir: PathBuf) {
    let pics = read(&dir);
    hover(pics.get(1).map(|p| p.path.clone()));
    *FOLDER.lock().unwrap() = Some(dir.clone());
    *FOUND.lock().unwrap() = Some((dir, pics));
}

pub(crate) fn toggle_all() {
    ALL.fetch_xor(true, SeqCst);
}

fn rows_of(dir: Option<&Path>, pics: &[Pic], all: bool) -> Vec<Row> {
    let value = dir.map(|d| {
        let name = d.file_name().map_or_else(|| d.display().to_string(), |n| n.to_string_lossy().into_owned());
        if pics.is_empty() { name } else { format!("{name} · {}", pics.len()) }
    });
    let hint = t!("Щёлкните картинку, чтобы поставить её на рабочий стол; правая кнопка — экран блокировки", "Click a picture for the desktop, right-click it for the lock screen");
    let mut rows = vec![Row::Hint(
        Box::new(Row::Item(t!("Папка с картинками", "Picture folder").into(), value.unwrap_or_default(), Cmd::WallFolder)),
        hint.into(),
    )];
    for line in pics.chunks(PER_LINE).take(if all { usize::MAX } else { FIRST / PER_LINE }) {
        rows.extend((0..LINE_ROWS).map(|k| Row::Walls(line.to_vec(), k)));
    }
    if pics.is_empty() && dir.is_some() {
        rows.push(Row::Info(t!("В этой папке нет картинок", "There are no pictures in this folder").into(), String::new()));
    } else if pics.len() > FIRST {
        let text = if all { t!("Свернуть", "Show fewer").to_string() } else { tf!("Показать все: {}", "Show all {}", pics.len()) };
        rows.push(Row::Item(text, String::new(), Cmd::WallAll));
    }
    rows
}

/// What was found last; the folder is looked at again meanwhile.
pub(crate) fn rows() -> Vec<Row> {
    look();
    let found = FOUND.lock().ok().and_then(|f| f.clone());
    let (dir, pics) = found.map_or((None, vec![]), |(d, p)| (Some(d), p));
    rows_of(dir.as_deref(), &pics, ALL.load(SeqCst))
}

/// The picture of column `c` in a line whose first row starts at `top`, in a page from `left` to `right`.
fn tile(left: i32, right: i32, top: i32, c: usize, dpi: i32) -> RECT {
    let p = |v: i32| v * dpi / 96;
    let (l, r) = (left + p(10), right - p(10));
    let (x0, x1) = (l + (r - l) * c as i32 / PER_LINE as i32 + p(7), l + (r - l) * (c as i32 + 1) / PER_LINE as i32 - p(7));
    let room = p(ROW * LINE_ROWS as i32 - NAME_H);
    let h = ((x1 - x0) * 9 / 16).min(room - p(4));
    let y = top + (room - h) / 2;
    RECT { left: x0, top: y, right: x1, bottom: y + h }
}

/// The picture under a point of the window.
pub(crate) fn at(a: &App, cw: i32, x: i32, y: i32) -> Option<&Pic> {
    if a.home || a.page != WALL_PAGE {
        return None;
    }
    let i = row_at_scrolled(a, cw, x, y)?;
    let rows = &a.pages.get(a.page)?.rows;
    let Row::Walls(line, k) = &rows[i] else { return None };
    let p = |v: i32| v * a.dpi / 96;
    let ((l, r), top) = (col(cw, a.dpi), p(ROWS_TOP + row_top(rows, i - *k as usize)) - p(a.scroll));
    let (x0, w) = (l + p(10), (r - l - p(20)).max(1));
    let c = (x - x0).checked_mul(PER_LINE as i32).filter(|&v| v >= 0)? / w;
    let t = tile(l, r, top, c as usize, a.dpi);
    // the name under it counts too, the gaps do not
    (x >= t.left && x < t.right && y >= t.top && y < t.bottom + p(NAME_H)).then(|| line.get(c as usize)).flatten()
}

/// The pointer moved, or left (None). True when another picture is to light up.
pub(crate) fn hover(now: Option<PathBuf>) -> bool {
    HOT.lock().is_ok_and(|mut h| *h != now && { *h = now; true })
}

/// Draws the part of a line of pictures that lies in the row `r`.
pub(crate) unsafe fn paint(mem: HDC, ink: &mut draw::Ink, r: RECT, line: &[Pic], k: u8, t: &Theme, dpi: i32) {
    let p = |v: i32| v * dpi / 96;
    let rd = |v: i32| if t.square { 0 } else { p(v) };
    let top = r.top - p(ROW * k as i32);
    let current = backdrop::still().0;
    let hot = HOT.lock().ok().and_then(|h| h.clone());
    unsafe {
        let sv = SaveDC(mem);
        IntersectClipRect(mem, r.left, r.top, r.right, r.bottom);
        let whole = ink.clip;
        ink.clip = RECT { left: r.left, top: r.top.max(whole.top), right: r.right, bottom: r.bottom.min(whole.bottom) };
        for (c, pic) in line.iter().enumerate() {
            let view = tile(r.left, r.right, top, c, dpi);
            let chosen = current.as_deref().is_some_and(|w| same(w, &pic.path));
            let lit = hot.as_deref() == Some(&*pic.path);
            if chosen || lit {
                shape(mem, inset(view, -p(3)), if chosen { t.accent } else { t.dim }, rd(18));
                shape(mem, inset(view, -p(1)), t.card, rd(14));
            }
            if !draw_thumb(mem, view, rd(12), pic) {
                shape(mem, view, mix(t.card, t.fg, 0.08), rd(12));
            }
            let under = RECT { left: view.left, top: view.bottom + p(4), right: view.right, bottom: view.bottom + p(NAME_H) };
            ink.body(12.0, &pic.name(), under, if chosen || lit { t.fg } else { t.dim }, DT_CENTER);
        }
        ink.clip = whole;
        RestoreDC(mem, sv);
    }
}

fn same(a: &Path, b: &Path) -> bool {
    a.as_os_str().to_string_lossy().to_lowercase() == b.as_os_str().to_string_lossy().to_lowercase()
}

/// Shows it on the desktop, in a thread: a file that is only in the cloud is fetched first.
pub(crate) fn set(path: PathBuf) {
    std::thread::spawn(move || {
        match backdrop::set(&path.to_string_lossy()) {
            Ok(()) => ping(),
            Err(e) => note(e),
        }
    });
}

/// The menu of the picture under the pointer. False: there is none.
pub(crate) unsafe fn menu(hwnd: HWND, x: i32, y: i32) -> bool {
    unsafe {
        let mut rc: RECT = std::mem::zeroed();
        GetClientRect(hwnd, &mut rc);
        let Some(path) = APP.with_borrow(|a| at(a, rc.right, x, y).map(|p| p.path.clone())) else { return false };
        let lock = winrust_common::lock_screen::is_supported_ext(&path);
        let m = CreatePopupMenu();
        let add = |id: usize, on: bool, s: &str| _ = AppendMenuW(m, if on { MF_STRING } else { MF_STRING | MF_GRAYED }, id, wide(s).as_ptr());
        add(1, true, t!("Сделать фоном рабочего стола", "Set as desktop background"));
        add(2, lock, t!("Сделать картинкой экрана блокировки", "Set as lock screen"));
        add(3, lock, t!("Для рабочего стола и экрана блокировки", "Set as both"));
        AppendMenuW(m, MF_SEPARATOR, 0, null());
        add(4, true, t!("Показать в папке", "Show in folder"));
        let mut pt = POINT { x, y };
        ClientToScreen(hwnd, &mut pt);
        winrust_common::style::menus();
        let cmd = TrackPopupMenu(m, TPM_RETURNCMD | TPM_RIGHTBUTTON, pt.x, pt.y, 0, hwnd, null());
        DestroyMenu(m);
        if matches!(cmd, 1 | 3) {
            set(path.clone());
        }
        match cmd {
            2 | 3 => super::lock::set_from_path(path),
            4 => _ = run_cmd(hwnd, "", Cmd::Reveal(path.to_string_lossy().into_owned())),
            _ => {}
        }
        true
    }
}

type Key = (Pic, i32, i32);

/// The small pictures. 0 = the file has none.
struct Shelf {
    done: Vec<(Key, isize)>, // the one used last at the end
    wanted: Vec<Key>,        // the last one is made first: it is what is on screen now
    making: Vec<Key>,
    makers: usize,
}

static SHELF: Mutex<Shelf> = Mutex::new(Shelf { done: vec![], wanted: vec![], making: vec![], makers: 0 });
static BELL: Condvar = Condvar::new();

impl Shelf {
    fn find(&mut self, key: &Key) -> Option<isize> {
        let i = self.done.iter().position(|d| d.0 == *key)?;
        let d = self.done.remove(i);
        let bmp = d.1;
        self.done.push(d);
        Some(bmp)
    }

    fn want(&mut self, key: Key) {
        if self.making.contains(&key) {
            return;
        }
        self.wanted.retain(|k| *k != key);
        self.wanted.push(key);
        if self.wanted.len() > WAITING {
            self.wanted.remove(0); // scrolled past; asked for again when it comes back
        }
    }

    /// Puts it on the shelf. What fell off is to be deleted.
    fn put(&mut self, key: Key, bmp: isize) -> Vec<isize> {
        self.making.retain(|k| *k != key);
        self.done.push((key, bmp));
        let over = self.done.len().saturating_sub(KEPT);
        self.done.drain(..over).map(|d| d.1).collect()
    }
}

fn free(list: Vec<isize>) {
    list.into_iter().filter(|&b| b != 0).for_each(|b| _ = unsafe { DeleteObject(b as _) });
}

/// Draws the picture in `r`, corners of diameter `d`. False: it is not made yet, or cannot be.
unsafe fn draw_thumb(dc: HDC, r: RECT, d: i32, pic: &Pic) -> bool {
    let (w, h) = (r.right - r.left, r.bottom - r.top);
    if w <= 0 || h <= 0 || unsafe { RectVisible(dc, &r) } == 0 {
        return true;
    }
    let key = (pic.clone(), w, h);
    let Ok(mut s) = SHELF.lock() else { return false };
    let Some(bmp) = s.find(&key) else {
        s.want(key);
        if s.makers < MAKERS {
            s.makers += 1;
            std::thread::spawn(maker);
        }
        BELL.notify_one();
        return false;
    };
    // the shelf stays locked: a maker could delete it otherwise
    bmp != 0 && unsafe {
        let mem = CreateCompatibleDC(dc);
        let old = SelectObject(mem, bmp as _);
        let saved = SaveDC(dc);
        let rgn = CreateRoundRectRgn(r.left, r.top, r.right + 1, r.bottom + 1, d, d);
        ExtSelectClipRgn(dc, rgn, RGN_AND);
        BitBlt(dc, r.left, r.top, w, h, mem, 0, 0, SRCCOPY);
        RestoreDC(dc, saved);
        DeleteObject(rgn as _);
        SelectObject(mem, old);
        DeleteDC(mem);
        true
    }
}

fn maker() {
    crate::com::hold_mta();
    loop {
        let key = {
            let Ok(mut s) = SHELF.lock() else { return };
            loop {
                if let Some(k) = s.wanted.pop() {
                    s.making.push(k.clone());
                    break k;
                }
                let Ok(next) = BELL.wait(s) else { return };
                s = next;
            }
        };
        let bmp = unsafe { small(&key.0.path, key.1, key.2) } as isize;
        let Ok(mut s) = SHELF.lock() else { return };
        let old = s.put(key, bmp);
        drop(s);
        free(old);
        unsafe { InvalidateRect(MAIN.load(std::sync::atomic::Ordering::Relaxed) as HWND, null(), 0) };
    }
}

/// The picture Windows shows for the file in a folder, filling `w` x `h`: it keeps those it made, and has one for a file that is
/// only in the cloud without fetching it. Null = there is none.
unsafe fn small(path: &Path, w: i32, h: i32) -> HBITMAP {
    use windows::Win32::{Foundation::SIZE, UI::Shell::{IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF_BIGGERSIZEOK, SIIGBF_THUMBNAILONLY}};
    unsafe {
        // the side is that of a square around it: a wide picture needs more to fill the height
        let side = (w.max(h) * 3 / 2).max(256);
        let made = SHCreateItemFromParsingName::<_, _, IShellItemImageFactory>(&windows::core::HSTRING::from(path), None)
            .and_then(|i| i.GetImage(SIZE { cx: side, cy: side }, SIIGBF_THUMBNAILONLY | SIIGBF_BIGGERSIZEOK));
        let screen = GetDC(null_mut());
        let out = match made {
            Ok(b) => {
                let src = b.0 as HBITMAP;
                let mut info: BITMAP = std::mem::zeroed();
                GetObjectW(src as _, size_of::<BITMAP>() as i32, &mut info as *mut _ as _);
                let (from, to, bmp) = (CreateCompatibleDC(screen), CreateCompatibleDC(screen), CreateCompatibleBitmap(screen, w, h));
                let (old_from, old_to) = (SelectObject(from, src as _), SelectObject(to, bmp as _));
                let (x, y, cw, ch) = winrust_common::live_wallpaper::fill_crop(info.bmWidth, info.bmHeight, w, h);
                SetStretchBltMode(to, HALFTONE);
                SetBrushOrgEx(to, 0, 0, null_mut());
                StretchBlt(to, 0, 0, w, h, from, x, y, cw, ch, SRCCOPY);
                SelectObject(from, old_from);
                SelectObject(to, old_to);
                DeleteDC(from);
                DeleteDC(to);
                DeleteObject(src as _);
                bmp
            }
            Err(_) if is_away(path) => null_mut(),
            Err(_) => draw::scaled_wallpaper(screen, Some(path), w, h),
        };
        ReleaseDC(null_mut(), screen);
        out
    }
}

/// Is the file only in the cloud? Reading it would fetch it.
fn is_away(path: &Path) -> bool {
    use std::os::windows::fs::MetadataExt;
    const RECALL: u32 = 0x0040_0000 | 0x0004_0000 | 0x1000; // on data access, on open, offline
    std::fs::metadata(path).is_ok_and(|m| m.file_attributes() & RECALL != 0)
}

/// Releases the pictures when the window closes.
pub(crate) fn clear() {
    if let Ok(mut s) = SHELF.lock() {
        s.wanted.clear();
        let all = s.done.drain(..).map(|d| d.1).collect();
        free(all);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pic(name: &str) -> Pic {
        Pic { path: PathBuf::from(name), written: None }
    }

    #[test]
    fn a_folder_gives_its_pictures_the_newest_first() {
        let dir = std::env::temp_dir().join(format!("smooth-gallery-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("inner.png")).unwrap();
        for (i, n) in ["old.JPG", "notes.txt", "new.webp", "none"].iter().enumerate() {
            std::fs::write(dir.join(n), b"x").unwrap();
            let when = SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000 * (i as u64 + 1));
            std::fs::File::options().write(true).open(dir.join(n)).unwrap().set_modified(when).unwrap();
        }
        let names: Vec<String> = read(&dir).iter().map(Pic::name).collect();
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(names, ["new", "old"]);
        assert!(read(&dir).is_empty());
    }

    #[test]
    fn long_folders_are_folded() {
        let count = |n: usize, all| {
            let pics: Vec<Pic> = (0..n).map(|i| pic(&format!("{i}.png"))).collect();
            let rows = rows_of(Some(Path::new(r"C:\p")), &pics, all);
            let walls = rows.iter().filter(|r| matches!(r, Row::Walls(..))).count();
            (walls, rows.iter().any(|r| matches!(r, Row::Item(_, _, Cmd::WallAll))))
        };
        let high = LINE_ROWS as usize;
        assert_eq!(count(0, false), (0, false));
        assert_eq!(count(3, false), (high, false));
        assert_eq!(count(10, false), (2 * high, false));
        assert_eq!(count(11, false), (2 * high, true));
        assert_eq!(count(11, true), (3 * high, true));
    }

    #[test]
    fn a_click_finds_the_picture_it_is_on() {
        let pics: Vec<Pic> = (0..6).map(|i| pic(&format!("{i}.png"))).collect();
        for dpi in [96, 144, 192] {
            let mut a = App { dpi, page: WALL_PAGE, scroll: 20, ..App::default() };
            a.pages = (0..=WALL_PAGE).map(|_| Page { title: String::new(), rows: vec![] }).collect();
            a.pages[WALL_PAGE].rows = rows_of(Some(Path::new("p")), &pics, false);
            let (cw, p) = (1010 * dpi / 96, |v: i32| v * dpi / 96);
            let (l, r) = col(cw, dpi);
            for (i, want) in pics.iter().enumerate() {
                let first = 1 + i / PER_LINE * LINE_ROWS as usize;
                let t = tile(l, r, p(ROWS_TOP + row_top(&a.pages[WALL_PAGE].rows, first)) - p(a.scroll), i % PER_LINE, dpi);
                for (x, y) in [(t.left, t.top), (t.right - 1, t.bottom - 1), ((t.left + t.right) / 2, (t.top + t.bottom) / 2)] {
                    assert_eq!(at(&a, cw, x, y), Some(want), "{i} at {dpi}");
                }
                assert_eq!(at(&a, cw, t.left - p(4), t.top + 5), None);
            }
            let empty = tile(l, r, p(ROWS_TOP + row_top(&a.pages[WALL_PAGE].rows, 4)) - p(a.scroll), 3, dpi);
            assert_eq!(at(&a, cw, empty.left + 5, empty.top + 5), None);
        }
    }

    #[test]
    fn the_shelf_keeps_what_was_used_last() {
        let mut s = Shelf { done: vec![], wanted: vec![], making: vec![], makers: 0 };
        let key = |i: usize| (pic(&i.to_string()), 1, 1);
        for i in 0..KEPT {
            assert!(s.put(key(i), i as isize + 1).is_empty());
        }
        assert_eq!(s.find(&key(0)), Some(1));
        assert_eq!(s.put(key(KEPT), 999), [2]); // the second: the first was looked at
        for i in 0..WAITING + 5 {
            s.want(key(1000 + i));
        }
        s.want(key(1010));
        assert_eq!((s.wanted.len(), s.wanted.last()), (WAITING, Some(&key(1010))));
        s.making.push(key(7));
        s.want(key(7));
        assert_ne!(s.wanted.last(), Some(&key(7)));
    }

    #[test]
    fn without_a_choice_it_is_the_folder_of_the_wallpaper() {
        let tmp = std::env::temp_dir();
        let pictures = Some(PathBuf::from(r"C:\Pictures"));
        assert_eq!(first_folder(Some(&tmp.join("a.png")), pictures.clone()).map(|d| d.join("x")), Some(tmp.join("x")));
        assert_eq!(first_folder(Some(Path::new(r"Q:\gone\a.png")), pictures.clone()), pictures);
        assert_eq!(first_folder(None, pictures.clone()), pictures);
    }
}
