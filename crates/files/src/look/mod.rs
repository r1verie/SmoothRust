//! A look into the selected file with the space bar, as on a Mac: a card with its picture, its name and what it is. Music
//! and videos play. The keyboard stays in the list, so the arrows go on to the next file. Nothing of it is there while no
//! card is open.
#![allow(unsafe_op_in_unsafe_fn)]
use crate::*;
use std::{cell::{Cell, RefCell}, sync::Mutex, time::Instant};
use windows_sys::Win32::Graphics::{Dwm::DwmSetWindowAttribute, Gdi::*};

mod hdr;
mod load;
mod document;
mod player;
mod psd;
mod stage;
pub use load::{Media, Pic, is_drawing, picture};
use load::{Later, Loaded};
use player::Player;
use smooth_shapes::geom::{Rect, rect};
use stage::Stage;

const CLASS: &str = "RxLook";
const DISMISS_DOC: u32 = WM_APP + 83;
const LOADED: u32 = WM_APP + 71;
const GONE: usize = 4;
const CLOCK: usize = 5;
const DESK: usize = 6;
const WAIT: usize = 7;
/// For so long a picture may still come before the card is shown without it: changed at once, it would twitch.
const GRACE: u32 = 60;
const HEAD: f32 = 40.0;
const PAD: f32 = 18.0;
const INFO: f32 = 190.0;
/// Beside an icon there is room for a longer name.
const WIDE: f32 = 300.0;
const LINE: f32 = 19.0;
/// Something that comes and goes: how much of it is there, from 0 to 1.
#[derive(Clone, Copy)]
pub struct Fade { from: f32, to: f32, since: Instant }
impl Fade {
    pub fn new() -> Self { Self { from: 0.0, to: 0.0, since: Instant::now() } }
    pub fn go(&mut self, to: f32) { if self.to != to { *self = Self { from: self.at(), to, since: Instant::now() }; } }
    /// How much of its time has passed, from 0 to 1. Without the animations of Windows all of it has, at once.
    fn passed(&self) -> f32 {
        if !winrust_common::motion::enabled() { return 1.0; }
        let ms = if self.to > self.from { 170.0 } else { 110.0 };
        (self.since.elapsed().as_secs_f32() * 1000.0 / ms).min(1.0)
    }
    pub fn at(&self) -> f32 {
        let t = self.passed();
        if t >= 1.0 { return self.to; }
        self.from + (self.to - self.from) * (1.0 - (1.0 - t).powi(3))
    }
    pub fn done(&self) -> bool { self.from == self.to || self.passed() >= 1.0 }
    pub fn gone(&self) -> bool { self.to == 0.0 && self.done() }
    /// How large it is meanwhile.
    pub fn size(&self) -> f32 { 0.92 + 0.08 * self.at() }
}
/// `r` smaller around its middle.
pub fn shrunk(r: RECT, by: f32) -> RECT {
    let (dx, dy) = (((r.right - r.left) as f32 * (1.0 - by) / 2.0) as i32, ((r.bottom - r.top) as f32 * (1.0 - by) / 2.0) as i32);
    RECT { left: r.left + dx, top: r.top + dy, right: r.right - dx, bottom: r.bottom - dy }
}
/// Rounded by Windows, with its shadow and a thin line around it. `small`: for a small window.
pub unsafe fn rounded(h: HWND, small: bool) {
    let (round, line) = (if small { 3u32 } else { 2 }, ui::pal().line);
    DwmSetWindowAttribute(h, 33, &round as *const _ as _, 4);
    DwmSetWindowAttribute(h, 34, &line as *const _ as _, 4);
}
pub unsafe fn draw(dc: HDC, bmp: HBITMAP, to: RECT) {
    let mut bm: BITMAP = std::mem::zeroed();
    GetObjectW(bmp as _, size_of::<BITMAP>() as i32, &mut bm as *mut _ as _);
    let src = CreateCompatibleDC(dc);
    let old = SelectObject(src, bmp as _);
    let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: 255, AlphaFormat: AC_SRC_ALPHA as u8 };
    AlphaBlend(dc, to.left, to.top, to.right - to.left, to.bottom - to.top, src, 0, 0, bm.bmWidth, bm.bmHeight, blend);
    SelectObject(src, old);
    DeleteDC(src);
}

#[derive(Clone, Copy, PartialEq)]
enum Part { Close, Open, Play, Bar, Video, Head }
/// In units of the interface.
#[derive(Default, Clone, Copy)]
struct Lay { all: Rect, pic: Rect, close: Rect, open: Rect, text: Rect, play: Rect, bar: Rect, times: Rect, name_h: f32 }

struct Look {
    win: HWND, // takes the pointer; what is seen is on the stage
    root: HWND,
    path: PathBuf, // asked for, maybe not there yet
    file: Option<Loaded>,
    next: Option<Loaded>, // waits a moment for its picture
    stage: Stage,
    lay: Lay,
    at: (f32, f32), // its middle, in pixels of the stage
    spot: Option<RECT>, // where the file is on the screen; none once the card was moved by hand
    work: RECT,
    leaving: bool,
    document: Option<document::Viewer>,
    player: Option<Player>,
    video: HWND,
    hot: Option<Part>,
    down: Option<Part>,
    from: (i32, i32), // where the pointer was
    drag: f64,
    keys: Keys,
}
/// What the controls of music show, on its way to what is true.
struct Keys {
    on: bool,
    said: Option<Instant>, // when it was clicked: the player takes a moment
    sign: Fade, // 0 the bars, 1 the triangle
    seen: f32, // where the knob is; negative: nowhere yet
    aim: Option<(f64, Instant)>, // the player goes there
    sought: Instant,
    step: Instant,
    drawn: Option<(i32, i32, u64, u64, Option<Part>)>,
}
impl Keys { fn new() -> Self { let now = Instant::now(); Self { on: true, said: None, sign: Fade::new(), seen: -1.0, aim: None, sought: now, step: now, drawn: None } } }
thread_local! {
    static LOOK: RefCell<Option<Look>> = const { RefCell::new(None) };
    static HELD: Cell<Option<u32>> = const { Cell::new(None) }; // when the space bar went down, until it is let go
}
type Job = (usize, usize, PathBuf, (i32, i32));
static LATEST: AtomicUsize = AtomicUsize::new(0);
/// What to read next, and whether a thread is there for it.
static NEXT: Mutex<(Option<Job>, bool)> = Mutex::new((None, false));
enum Read { Card(Loaded), Later(Later) }
/// Read for the card of that number, and not yet taken by the window.
static DONE: Mutex<Vec<(usize, Read)>> = Mutex::new(Vec::new());
/// How many big files are being read. Another card does not wait for those before it, but there are never many.
static BIG: AtomicUsize = AtomicUsize::new(0);

/// Is a card open (or about to be)? One that is closing is not.
pub fn open() -> bool { LOOK.with_borrow(|l| l.as_ref().is_some_and(|l| !l.leaving)) }
pub fn owns_focus(h: HWND) -> bool {
    LOOK.try_with(|l| l.try_borrow().is_ok_and(|v| v.as_ref().is_some_and(|l| l.win == h || unsafe { IsChild(l.win, h) != 0 }))).unwrap_or(false)
}
/// What the space bar does. The settings of SmoothRust leave a mark for the second and the third.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Way { Both, Hold, Press }
fn way() -> Way {
    let mark = |name| crate::desk::pos_file().with_file_name(name).exists();
    if mark("hold-preview") { Way::Hold } else if mark("press-preview") { Way::Press } else { Way::Both }
}
/// Held for longer than this, in milliseconds, the space bar only shows the card for as long as it is down.
const LONG: u32 = 350;
/// Does the card go when the space bar is let go after so long?
fn goes(way: Way, held: u32) -> bool {
    match way { Way::Both => held >= LONG, Way::Hold => true, Way::Press => false }
}
/// The space bar was let go. By the time of the messages: a card that takes a while to come makes no long press of a tap.
pub fn key_up() { let_go(HELD.get().map_or(0, |since| (unsafe { GetMessageTime() } as u32).wrapping_sub(since))); }
/// The same for who knows how long it was held.
pub fn let_go(held: u32) {
    release();
    if open() && goes(way(), held) { close(); }
}
pub fn release() { HELD.set(None); }

fn ask(win: HWND, path: PathBuf, sizes: (i32, i32)) {
    let id = LATEST.fetch_add(1, Relaxed) + 1;
    let mut next = NEXT.lock().unwrap();
    next.0 = Some((id, win as usize, path, sizes));
    if std::mem::replace(&mut next.1, true) { return; }
    std::thread::spawn(|| {
        use windows_sys::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL};
        loop {
            let (id, win, path, (most, icon)) = {
                let mut next = NEXT.lock().unwrap();
                let Some(job) = next.0.take() else { next.1 = false; return };
                job
            };
            let go = || LATEST.load(Relaxed) == id;
            let card = load::quick(path.clone(), most, icon);
            let more = card.more;
            done(id, win, Read::Card(card));
            if !more || !go() { continue; }
            // From here on another thread may take what is asked for next.
            let alone = BIG.fetch_add(1, Relaxed) < 2;
            if alone { NEXT.lock().unwrap().1 = false; }
            unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL); }
            done(id, win, Read::Later(load::slow(&path, most, &go)));
            BIG.fetch_sub(1, Relaxed);
            if alone { return; }
            unsafe { SetThreadPriority(GetCurrentThread(), 0); }
        }
    });
}
fn done(id: usize, win: usize, it: Read) {
    let mut done = DONE.lock().unwrap();
    done.retain(|d| d.0 == LATEST.load(Relaxed));
    if LATEST.load(Relaxed) != id { return; }
    done.push((id, it));
    unsafe { PostMessageW(win as HWND, LOADED, 0, 0); }
}

/// The space bar is down. It repeats while it is held.
pub fn show(h: HWND, path: &Path) {
    if HELD.get().is_some() { return; }
    HELD.set(Some(unsafe { GetMessageTime() } as u32));
    if open() { close(); return; }
    unsafe {
        let (root, desk) = (GetAncestor(h, GA_ROOT), ondesk::on() || crate::desk());
        drop_now();
        let (inst, class) = (GetModuleHandleW(ptr::null()), w(CLASS));
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(proc), hInstance: inst, lpszClassName: class.as_ptr(), hCursor: LoadCursorW(0 as _, IDC_ARROW), ..std::mem::zeroed() });
        let spot = spot(desk);
        let screen = spot.filter(|_| desk).map_or_else(|| screen(root), |s| monitor(MonitorFromRect(&s, MONITOR_DEFAULTTONEAREST)));
        let win = CreateWindowExW(WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | if desk { WS_EX_TOPMOST } else { 0 }, class.as_ptr(), w(if desk { "desktop" } else { "" }).as_ptr(), WS_POPUP, 0, 0, 0, 0, root, ptr::null_mut(), inst, ptr::null());
        if win.is_null() { return; }
        // The file is read while the stage is being made.
        ask(win, path.to_path_buf(), sizes(screen.rcWork, path));
        let Ok(stage) = Stage::new(root, desk, screen.rcMonitor) else { DestroyWindow(win); return };
        let (m, a) = (screen.rcMonitor, screen.rcWork);
        let mut on = a;
        if !desk { GetWindowRect(root, &mut on); }
        let at = (((on.left + on.right) / 2 - m.left) as f32, ((on.top + on.bottom) / 2 - m.top) as f32);
        LOOK.set(Some(Look { win, root, path: path.to_path_buf(), file: None, next: None, stage, lay: Lay::default(), at, spot, work: a, leaving: false, document: None, player: None, video: ptr::null_mut(), hot: None, down: None, from: (0, 0), drag: 0.0, keys: Keys::new() }));
        PostMessageW(win, LOADED, 0, 0); // what came meanwhile found no card
        // The keyboard there is Explorer's: what it does is seen only by looking.
        if desk { SetTimer(win, DESK, 150, None); }
    }
}
/// Another file may be selected now.
pub fn follow() {
    if owns_focus(unsafe { GetForegroundWindow() }) { return; }
    if !open() { return; }
    let p = if ondesk::on() { if unsafe { ondesk::in_front() } { ondesk::picked() } else { None } } else { selected().2.into_iter().next() };
    let Some(p) = &p else { return close() };
    let new = LOOK.with_borrow_mut(|l| l.as_mut().filter(|l| l.path != *p).map(|l| {
        l.path = p.clone();
        l.next = None;
        unsafe { KillTimer(l.win, WAIT); }
        // Along a list it only goes up and down.
        if let Some(old) = l.spot { l.spot = spot(ondesk::on()).map(|s| if ondesk::on() || crate::desk() { s } else { RECT { left: old.left, right: old.right, ..s } }).or(l.spot); }
        (l.win, l.work)
    }));
    if let Some((win, work)) = new { ask(win, p.clone(), sizes(work, p)); }
}
pub fn close() {
    LATEST.fetch_add(1, Relaxed);
    let now = LOOK.with_borrow_mut(|l| {
        let Some(l) = l.as_mut() else { return false };
        if l.leaving { return false; }
        (l.leaving, l.next) = (true, None);
        l.quiet();
        let ms = if l.file.is_some() { l.stage.leave() } else { 0 };
        unsafe {
            KillTimer(l.win, DESK);
            KillTimer(l.win, WAIT);
            ShowWindow(l.win, SW_HIDE);
            if ms > 0 { SetTimer(l.win, GONE, ms + 20, None); }
        }
        ms == 0
    });
    if now { drop_now(); }
}
fn drop_now() {
    if let Some(mut l) = LOOK.take() {
        l.quiet();
        unsafe { DestroyWindow(l.win); }
    }
}

unsafe fn screen(on: HWND) -> MONITORINFO {
    let mut p = POINT { x: 0, y: 0 };
    GetCursorPos(&mut p);
    // The window behind the desktop is nowhere.
    let m = if ondesk::on() { MonitorFromPoint(p, MONITOR_DEFAULTTONEAREST) } else { MonitorFromWindow(on, MONITOR_DEFAULTTONEAREST) };
    monitor(m)
}
unsafe fn monitor(m: HMONITOR) -> MONITORINFO {
    let mut mi: MONITORINFO = std::mem::zeroed();
    mi.cbSize = size_of::<MONITORINFO>() as u32;
    GetMonitorInfoW(m, &mut mi);
    mi
}
/// Where the selected file is on the screen: in a list only as far as its name goes.
fn spot(desk: bool) -> Option<RECT> {
    if desk && ondesk::on() { return ondesk::spot(); }
    unsafe {
        let (list, _, paths) = selected();
        let i = usize::try_from(put(list, LVM_GETNEXTITEM, usize::MAX, LVNI_SELECTED as isize)).ok()?;
        let rows = put(list, LVM_GETVIEW, 0, 0) == LV_VIEW_DETAILS as isize;
        let mut r = RECT { left: if rows { LVIR_LABEL } else { LVIR_BOUNDS } as i32, ..std::mem::zeroed() };
        if put(list, LVM_GETITEMRECT, i, &mut r as *mut _ as isize) == 0 { return None; }
        if rows {
            let name = w(&paths.first()?.file_name()?.to_string_lossy());
            r.right = r.right.min(r.left + put(list, LVM_GETSTRINGWIDTHW, 0, name.as_ptr() as isize) as i32 + ui::sc(12));
        }
        let mut p = POINT { x: 0, y: 0 };
        ClientToScreen(list, &mut p);
        Some(RECT { left: r.left + p.x, top: r.top + p.y, right: r.right + p.x, bottom: r.bottom + p.y })
    }
}
/// The middle of a card of that size, like a bubble of the file: under it, over it where there is no room below, and
/// beside it where there is none at all. `icon`: in the middle of it, else from where the name starts.
fn beside(s: RECT, (w, h): (f32, f32), a: RECT, gap: f32, icon: bool) -> (f32, f32) {
    let [l, t, r, b] = [s.left, s.top, s.right, s.bottom].map(|v| v as f32);
    let fit = |v: f32, size: f32, from: i32, to: i32| v.min(to as f32 - size).max(from as f32);
    let (x, y) = if b + gap + h <= a.bottom as f32 { (None, b + gap) }
        else if t - gap - h >= a.top as f32 { (None, t - gap - h) }
        else { (Some(if r + gap + w <= a.right as f32 || l - gap - w < a.left as f32 { r + gap } else { l - gap - w }), (t + b - h) / 2.0) };
    let x = x.unwrap_or(if icon { (l + r - w) / 2.0 } else { l });
    (fit(x, w, a.left, a.right) + w / 2.0, fit(y, h, a.top, a.bottom) + h / 2.0)
}
/// Of a picture and of an icon.
fn sizes(a: RECT, path: &Path) -> (i32, i32) {
    if is_pic(path) || is_drawing(path) {
        return ((a.right - a.left).max(a.bottom - a.top).clamp(360, 4096), ui::sc(96));
    }
    (ui::sc(360).min((a.bottom - a.top) * 6 / 10), ui::sc(96))
}
fn lay((iw, ih): (f32, f32), (name_h, lines): (f32, usize), plays: bool, open_w: f32, wide: f32) -> Lay {
    let words = name_h + 6.0 + LINE * lines as f32;
    let info = words + if plays { 50.0 } else { 0.0 };
    let (box_w, box_h) = (iw.max(104.0), ih.max(info).max(96.0));
    let (w, h) = (PAD * 3.0 + box_w + wide, HEAD + box_h + PAD);
    let (x, top) = (PAD * 2.0 + box_w, HEAD + (box_h - info) / 2.0);
    let foot = top + words + 8.0;
    Lay {
        all: rect(0.0, 0.0, w.round(), h.round()),
        pic: rect((PAD + (box_w - iw) / 2.0).round(), (HEAD + (box_h - ih) / 2.0).round(), iw, ih),
        close: rect(10.0, 8.0, 24.0, 24.0),
        open: rect(w - 10.0 - open_w, 8.0, open_w, 24.0),
        text: rect(x, top, wide, words),
        play: rect(x - 7.0, foot, 28.0, 28.0),
        bar: rect(x + 26.0, foot, wide - 26.0, 28.0),
        times: rect(x + 26.0, foot + 24.0, wide - 26.0, 18.0),
        name_h,
    }
}
fn open_text(app: Option<&str>) -> String {
    match app {
        Some(a) => format!("{} {a}", t!("Открыть в", "Open with", pl: "Otwórz w", de: "Öffnen mit", es: "Abrir con", fr: "Ouvrir avec", pt: "Abrir com", tr: "Şununla aç:", uk: "Відкрити в", ar: "فتح باستخدام", ja: "アプリで開く:", zh: "打开方式:", tw: "開啟方式:")),
        None => open_label().to_string(),
    }
}
fn clock(s: f64) -> String { let s = s as u64; if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{}:{:02}", s / 60, s % 60) } }

/// Until something else is seen of music that plays: the knob a quarter of a pixel on, or the next second.
fn pause(at: f64, long: f64, wide: f32) -> u32 {
    if long <= 0.0 { return 100; }
    let (step, second) = (long / (wide.max(1.0) as f64 * 4.0), 1.0 - at.fract());
    ((step.min(second) * 1000.0) as u32 + 1).clamp(15, 250)
}

impl Look {
    fn quiet(&mut self) {
        self.document = None;
        unsafe {
            KillTimer(self.win, CLOCK);
            let video = std::mem::replace(&mut self.video, ptr::null_mut());
            if !video.is_null() {
                // The player still shows on it: it closes the window when it is done, whatever becomes of this one.
                ShowWindow(video, SW_HIDE);
                SetWindowLongPtrW(video, GWLP_HWNDPARENT, 0);
                if self.player.is_none() { DestroyWindow(video); }
            }
        }
        self.player = None;
    }
    unsafe fn read(&mut self, it: Read) {
        match (it, self.next.take()) {
            (Read::Card(f), _) if f.more => { self.next = Some(f); SetTimer(self.win, WAIT, GRACE, None); }
            (Read::Card(f), _) => self.take(f),
            (Read::Later(it), Some(mut f)) => { f.fill(it); self.take(f); }
            (Read::Later(it), None) => if let Some(f) = self.file.as_mut().filter(|f| f.more) {
                f.fill(it);
                if f.pic.is_some() { self.place(false); }
            }
        }
    }
    unsafe fn take(&mut self, f: Loaded) {
        KillTimer(self.win, WAIT);
        self.quiet();
        self.keys = Keys::new();
        let (first, plays) = (self.file.is_none(), f.media.is_some());
        self.file = Some(f);
        self.place(first);
        // Once the card stands still: the arrows go past a file without a sound of it.
        if plays { SetTimer(self.win, CLOCK, 220, None); }
    }
    /// The card as its file needs it, where that file is.
    unsafe fn place(&mut self, first: bool) {
        let Some(f) = self.file.as_mut() else { return };
        let k = self.stage.scale;
        let size = f.pic.as_ref().map_or((128.0, 128.0), |p| (p.w as f32 / k, p.h as f32 / k));
        let wide = if f.own { INFO } else { self.stage.name_width(&f.name).clamp(INFO, WIDE) };
        let name_h = self.stage.name_height(&f.name, wide);
        let open_w = self.stage.width(&open_text(f.app.as_deref())) + 22.0;
        self.lay = lay(size, (name_h, f.lines.len()), f.media.is_some(), open_w.min(300.0), wide);
        let doc = document::supported(&f.path) && preview::local_file(&f.path);
        let large = doc || f.own && (is_pic(&f.path) || is_drawing(&f.path));
        if large {
            let a = self.work;
            let mw = ((a.right - a.left) as f32 * 0.94 / k - 24.0).max(1.0);
            let mh = ((a.bottom - a.top) as f32 * 0.94 / k - HEAD - 12.0).max(1.0);
            let fit = (mw / size.0).min(mh / size.1).min(1.0);
            let (w, h) = if doc { (mw, mh) } else { ((size.0 * fit).round(), (size.1 * fit).round()) };
            let width = (w + 24.0).max(220.0).min(mw + 24.0);
            let ow = open_w.min(width - 62.0);
            self.lay = Lay {
                all: rect(0.0, 0.0, width, HEAD + h + 12.0),
                close: rect(10.0, 8.0, 24.0, 24.0),
                open: rect(width - ow - 10.0, 8.0, ow, 24.0),
                pic: rect((width - w) / 2.0, HEAD, w, h),
                ..Lay::default()
            };
            self.at = (((a.left + a.right) / 2 - self.stage.origin.0) as f32,
                       ((a.top + a.bottom) / 2 - self.stage.origin.1) as f32);
        }
        self.stage.picture(if doc { None } else { f.pic.take() });
        self.keys.drawn = None;
        if let Some(s) = self.spot.filter(|_| !large) {
            let (c, o) = (self.shape(), self.stage.origin);
            let at = beside(s, (c.w, c.h), self.work, ui::sc(6) as f32, s.bottom - s.top > ui::sc(40));
            self.at = (at.0 - o.0 as f32, at.1 - o.1 as f32);
        }
        self.settle(self.work);
        self.paint();
        self.controls();
        let r = self.shape();
        // It grows out of the file.
        let from = self.spot.map_or(r.center_point(), |s| {
            let o = self.stage.origin;
            ((((s.left + s.right) / 2 - o.0) as f32).clamp(r.x, r.right()), (((s.top + s.bottom) / 2 - o.1) as f32).clamp(r.y, r.bottom()))
        });
        self.stage.show(r, self.lay.all, first.then_some(from));
        self.arrange();
        if doc && self.document.is_none() {
            self.document = document::Viewer::start(self.win, &self.path, self.lay.pic.scale(k));
        }
    }
    /// In pixels of the stage.
    fn shape(&self) -> Rect {
        let (w, h) = ((self.lay.all.w * self.stage.scale).round(), (self.lay.all.h * self.stage.scale).round());
        rect((self.at.0 - w / 2.0).round(), (self.at.1 - h / 2.0).round(), w, h)
    }
    /// Keeps it where all of it is seen.
    fn settle(&mut self, a: RECT) {
        let (s, o) = (self.shape(), self.stage.origin);
        let fit = |at: f32, size: f32, from: i32, to: i32| at.min(to as f32 - size / 2.0).max(from as f32 + size / 2.0);
        self.at = (fit(self.at.0, s.w, a.left - o.0, a.right - o.0), fit(self.at.1, s.h, a.top - o.1, a.bottom - o.1));
    }
    /// The window for the pointer and the one of the video go where the card is.
    unsafe fn arrange(&self) {
        let (s, o) = (self.shape(), self.stage.origin);
        let (x, y) = (o.0 + s.x as i32, o.1 + s.y as i32);
        SetWindowPos(self.win, if ondesk::on() || crate::desk() { HWND_TOPMOST } else { HWND_TOP }, x, y, s.w as i32, s.h as i32, SWP_NOACTIVATE | SWP_SHOWWINDOW);
        if !self.video.is_null() {
            let p = self.lay.pic.scale(self.stage.scale);
            SetWindowPos(self.video, ptr::null_mut(), x + p.x as i32, y + p.y as i32, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
        }
    }
    unsafe fn start(&mut self) {
        let Some(f) = &self.file else { return };
        if f.media == Some(Media::Video) {
            if f.more { return; } // its first picture says how large it is

            let p = self.lay.pic.scale(self.stage.scale);
            // A window of its own: Windows draws no video on glass. Clicks fall through it onto the card.
            self.video = CreateWindowExW(WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, w("Static").as_ptr(), ptr::null(), WS_POPUP, 0, 0, p.w as i32, p.h as i32, self.win, ptr::null_mut(), GetModuleHandleW(ptr::null()), ptr::null());
            let (round, none) = (2u32, 0xFFFF_FFFEu32);
            DwmSetWindowAttribute(self.video, 33, &round as *const _ as _, 4);
            DwmSetWindowAttribute(self.video, 34, &none as *const _ as _, 4);
            self.arrange();
        }
        self.player = Some(Player::new(&f.path, self.video));
        SetTimer(self.win, CLOCK, 30, None);
    }
    fn hit(&self, lp: LPARAM) -> Option<Part> {
        let k = self.stage.scale;
        let (x, y) = (lp as i16 as f32 / k, (lp >> 16) as i16 as f32 / k);
        let l = &self.lay;
        if l.close.contains(x, y) { return Some(Part::Close); }
        if l.open.contains(x, y) { return Some(Part::Open); }
        if self.player.is_some() {
            if l.play.contains(x, y) { return Some(Part::Play); }
            if l.bar.contains(x, y) { return Some(Part::Bar); }
            if !self.video.is_null() && l.pic.contains(x, y) { return Some(Part::Video); }
        }
        Some(Part::Head)
    }
    fn part_at(&self, lp: LPARAM) -> f64 {
        let r = self.lay.bar;
        ((lp as i16 as f32 / self.stage.scale - r.x) / r.w).clamp(0.0, 1.0) as f64
    }
    fn paint(&self) { if let Some(f) = &self.file { self.stage.card(&self.lay, f, self.hot); } }
    /// Everything there glides. It is painted only when that can be seen, and at rest nothing runs.
    fn controls(&mut self) {
        let Some(f) = &self.file else { return };
        if f.media.is_none() { return self.stage.no_controls(); }
        let (playing, at, long) = self.player.as_ref().map_or((true, 0.0, 0.0), |p| (p.playing(), p.at(), p.long()));
        let (k, held) = (&mut self.keys, self.down == Some(Part::Bar));
        if k.said.is_none_or(|t| t.elapsed().as_millis() > 500) { (k.on, k.said) = (playing, None); }
        k.sign.go(if k.on { 0.0 } else { 1.0 });
        if k.aim.is_some_and(|(to, t)| (to - at).abs() < 0.7 || t.elapsed().as_millis() > 1200) { k.aim = None; }
        let goal = if held { self.drag } else if long > 0.0 { (k.aim.map_or(at, |a| a.0) / long).clamp(0.0, 1.0) } else { 0.0 } as f32;
        let wide = self.lay.bar.w * self.stage.scale;
        let dt = k.step.elapsed().as_secs_f32().min(0.1);
        k.step = Instant::now();
        let far = k.seen >= 0.0 && ((goal - k.seen) * wide).abs() > 1.5 && winrust_common::motion::enabled();
        k.seen = if far { k.seen + (goal - k.seen) * (1.0 - (-dt / 0.045).exp()) } else { goal };
        let moves = far || !k.sign.done();
        let hot = if held { self.down } else { self.hot };
        let now = ((k.seen * wide * 4.0).round() as i32, (k.sign.at() * 100.0) as i32, (k.seen as f64 * long) as u64, long as u64, hot);
        let (sign, seen, on) = (k.sign.at(), k.seen, k.on);
        if k.drawn.replace(now) != Some(now) { self.stage.controls(&self.lay, sign, seen, long, hot); }
        if self.player.is_none() { return; }
        let waits = !self.video.is_null() && unsafe { IsWindowVisible(self.video) } == 0;
        unsafe {
            if moves { winrust_common::frames::next(self.win, CLOCK); }
            else if on || held || self.keys.said.is_some() || self.keys.aim.is_some() { SetTimer(self.win, CLOCK, if waits { 30 } else { pause(at, long, wide) }, None); }
            else { KillTimer(self.win, CLOCK); } // nothing changes until it is clicked
        }
    }
    /// Goes on from `part` of the whole.
    fn seek(&mut self, part: f64) {
        let Some(p) = &self.player else { return };
        let to = part * p.long();
        p.seek(to);
        (self.keys.aim, self.keys.sought) = (Some((to, Instant::now())), Instant::now());
    }
}

unsafe extern "system" fn proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if m == LOADED {
        LOOK.with(|l| {
            let Ok(mut l) = l.try_borrow_mut() else { PostMessageW(h, LOADED, 0, 0); return };
            let Some(l) = l.as_mut().filter(|l| l.win == h && !l.leaving) else { return };
            let all = std::mem::take(&mut *DONE.lock().unwrap());
            for (_, it) in all.into_iter().filter(|d| d.0 == LATEST.load(Relaxed)) { l.read(it); }
        });
        return 0;
    }
    // Messages come in while the card is being changed too: those need nothing of it.
    let with = |f: &mut dyn FnMut(&mut Look)| LOOK.with(|l| if let Ok(mut l) = l.try_borrow_mut() { if let Some(l) = l.as_mut().filter(|l| l.win == h) { f(l); } });
    match m {
        DISMISS_DOC => { release(); close(); return 0; }
        WM_TIMER => match wp {
            GONE => { KillTimer(h, GONE); drop_now(); }
            DESK => follow(),
            WAIT => with(&mut |l| { KillTimer(h, WAIT); if let Some(f) = l.next.take() { l.take(f); } }),
            CLOCK => with(&mut |l| {
                if l.player.as_ref().is_some_and(|p| p.failed()) { KillTimer(h, CLOCK); l.quiet(); return l.controls(); }
                if l.player.is_none() { return l.start(); }
                // the first picture is there: before that it would be black
                if !l.video.is_null() && IsWindowVisible(l.video) == 0 && l.player.as_ref().is_some_and(|p| p.playing() && p.at() > 0.0) { ShowWindow(l.video, SW_SHOWNA); }
                l.controls();
            }),
            _ => {}
        },
        WM_MOUSEACTIVATE => return MA_NOACTIVATE as LRESULT,
        WM_MOUSEMOVE | WM_MOUSELEAVE => {
            with(&mut |l| {
                let hot = if m == WM_MOUSEMOVE { l.hit(lp) } else { None };
                match l.down {
                    Some(Part::Bar) if m == WM_MOUSEMOVE => {
                        l.drag = l.part_at(lp);
                        // a video shows where it is; music would only crackle
                        if !l.video.is_null() && l.keys.sought.elapsed().as_millis() > 90 { l.seek(l.drag); }
                        l.controls();
                    }
                    Some(Part::Head) if m == WM_MOUSEMOVE => {
                        let mut p = POINT { x: 0, y: 0 };
                        GetCursorPos(&mut p);
                        let by = (p.x - l.from.0, p.y - l.from.1);
                        l.from = (p.x, p.y);
                        if by != (0, 0) { l.spot = None; }
                        l.at = (l.at.0 + by.0 as f32, l.at.1 + by.1 as f32);
                        l.stage.put(l.shape());
                        l.arrange();
                    }
                    _ => {}
                }
                if std::mem::replace(&mut l.hot, hot) != hot { l.paint(); l.controls(); }
            });
            if m == WM_MOUSEMOVE {
                use windows_sys::Win32::UI::Input::KeyboardAndMouse::{TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent};
                TrackMouseEvent(&mut TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: h, dwHoverTime: 0 });
            }
        }
        WM_LBUTTONDOWN => {
            with(&mut |l| {
                let mut p = POINT { x: 0, y: 0 };
                GetCursorPos(&mut p);
                (l.down, l.from) = (l.hit(lp), (p.x, p.y));
                if l.down == Some(Part::Bar) { l.drag = l.part_at(lp); l.controls(); }
            });
            SetCapture(h);
        }
        WM_LBUTTONUP => {
            let mut done = None;
            with(&mut |l| {
                let down = l.down.take();
                if down == Some(Part::Bar) { l.seek(l.part_at(lp)); }
                else if down.is_some() && down == l.hit(lp) {
                    match (down, &l.player) {
                        (Some(Part::Play | Part::Video), Some(p)) => { p.toggle(); (l.keys.on, l.keys.said) = (!l.keys.on, Some(Instant::now())); }
                        (Some(b @ (Part::Close | Part::Open)), _) => done = Some((b, l.root, l.path.clone())),
                        _ => {}
                    }
                }
                l.controls();
            });
            ReleaseCapture();
            if let Some((b, root, path)) = done {
                close();
                if b == Part::Open { let dir = path.is_dir(); if dir && ondesk::on() { ondesk::open_folder(&path); } else if dir { activate(root, path, dir); } else { actions::shell_open(root, path); } }
            }
        }
        WM_CAPTURECHANGED => with(&mut |l| l.down = None),
        _ => return DefWindowProcW(h, m, wp, lp),
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    #[test]
    fn nothing_on_the_card_overlaps() {
        for (pic, plays) in [((96.0, 96.0), false), ((360.0, 200.0), true), ((30.0, 360.0), true), ((360.0, 20.0), true)] {
            let l = lay(pic, (66.0, 4), plays, 120.0, INFO);
            assert!(l.pic.right() < l.text.x && l.text.right() < l.all.w && l.pic.bottom() < l.all.h && l.pic.y >= l.close.bottom());
            assert!(l.close.right() < l.open.x && l.open.right() < l.all.w && l.text.y >= l.open.bottom() && l.text.bottom() < l.all.h);
            if plays { assert!(l.text.bottom() <= l.play.y && l.play.right() < l.bar.x && l.times.bottom() < l.all.h); }
        }
    }
    #[test]
    fn a_tap_leaves_the_card_and_a_long_press_takes_it_along() {
        assert!(!goes(Way::Both, 0) && !goes(Way::Both, 120) && goes(Way::Both, LONG) && goes(Way::Both, 5000));
        assert!(goes(Way::Hold, 10) && !goes(Way::Press, 5000));
    }
    #[test]
    fn the_card_stands_by_its_file() {
        let a = RECT { left: 0, top: 0, right: 1920, bottom: 1040 };
        let at = |l, t, h, icon| beside(RECT { left: l, top: t, right: l + 100, bottom: t + 20 }, (600.0, h), a, 6.0, icon);
        assert_eq!(at(300, 100, 260.0, false), (600.0, 256.0)); // under it, from where the name starts
        assert_eq!(at(800, 100, 260.0, true).0, 850.0); // under the middle of an icon
        assert_eq!(at(300, 900, 260.0, false), (600.0, 764.0)); // over it
        assert_eq!(at(1700, 100, 260.0, false).0, 1620.0); // all of it is seen
        assert_eq!((at(300, 500, 800.0, false), at(1700, 500, 800.0, false).0), ((706.0, 510.0), 1394.0)); // no room but beside it
    }
    #[test]
    fn it_is_painted_only_when_something_changes() {
        assert_eq!((pause(0.0, 0.0, 400.0), pause(0.0, 160.0, 400.0), pause(0.0, 1.0, 400.0), pause(5.0, 36000.0, 400.0)), (100, 101, 15, 250));
        assert!(pause(5.98, 1600.0, 400.0) < 25);
    }
    #[test]
    fn times() { assert_eq!((clock(65.4), clock(3661.0), clock(0.0)), ("1:05".into(), "1:01:01".into(), "0:00".into())); }
    #[test]
    fn a_fade_can_turn_round() {
        let mut f = Fade::new();
        assert!(f.gone());
        f.go(1.0);
        assert!(f.at() < 0.9);
        f.since -= Duration::from_millis(200);
        assert!(f.done() && f.at() == 1.0 && f.size() == 1.0);
        f.go(0.0);
        assert!(f.at() > 0.1 && !f.gone());
        // Turned round half way it ends exactly where it should all the same.
        for at in [0.1f32, 0.3, 0.7, 0.9] {
            for to in [0.0, 1.0] {
                let f = Fade { from: at, to, since: Instant::now() - Duration::from_millis(200) };
                assert!(f.done() && f.at() == to && f.gone() == (to == 0.0));
            }
        }
    }
}
