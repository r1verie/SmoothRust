//! Where windows go when they are minimised. Windows asks the shell for that place right before its animation begins, and lets
//! the window fly there, and out of there again. Without an answer they all go down, wherever the bar is.
//! With the genie effect it is a picture of the window that goes there instead.
use crate::win;
use smooth_compose::genie::Genie;
use smooth_core::rect;
use smooth_platform::util::{hwnd, id};
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Diagnostics::Debug::{ReadProcessMemory, WriteProcessMemory};
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
use windows::Win32::UI::WindowsAndMessaging::*;
use winrust_common::fg::NoTransitions;

/// `HSHELL_GETMINRECT`
pub const ASKED: usize = 5;
/// How long a window takes to the bar.
const WAY: Duration = Duration::from_millis(360);
/// One that has not gone by then stays: it asks whether to save, or it was something else that Windows wanted to know.
const PATIENCE: Duration = Duration::from_millis(400);
/// In this time the shadow of a window that has arrived comes up around it.
const SHADE: Duration = Duration::from_millis(120);
/// A window that was called back is there after this time. If it is not, it was sent away again meanwhile.
const BACK: Duration = Duration::from_millis(300);
/// So long Windows may take from telling that a window is minimised to asking for its place.
const ASKS: Duration = Duration::from_millis(30);
/// What was on the screen so long ago is still what is there, and it is not looked at more often than this.
const FRESH: Duration = Duration::from_millis(2300);
const AGAIN: Duration = Duration::from_millis(200);
/// Some programs make their window long before they show it. Meanwhile what is there is looked at again after this time.
const STALE: Duration = Duration::from_millis(2000);
/// So long after a window was shown it may go anywhere on its screen without being seen.
const WIDE: Duration = Duration::from_millis(160);
/// The animation of Windows for one that closes is over after this time.
const CLEARS: Duration = Duration::from_millis(280);
/// How far such a shadow reaches, at the usual scale.
const REACH: i32 = 64;

/// What a window is that shows a picture of another one.
const SHOW: WINDOW_EX_STYLE = WINDOW_EX_STYLE(WS_EX_NOREDIRECTIONBITMAP.0 | WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0 | WS_EX_TOPMOST.0 | WS_EX_TRANSPARENT.0 | WS_EX_LAYERED.0);

#[derive(Default)]
pub struct Goals {
    /// The buttons of windows in the bar, in pixels of the desktop, and the window that bar is in.
    pub windows: HashMap<isize, (RECT, isize)>,
    /// Where they were when that was looked at last.
    pub frames: HashMap<isize, RECT>,
    /// The strips at the edges that belong to a bar, and the window it is in.
    pub bars: Vec<(RECT, isize)>,
    /// The bar is an upright one.
    pub upright: bool,
    /// Our own animation takes the place of the one of Windows.
    pub genie: bool,
}

/// A window on its way: the picture lies on it until it is gone, and then leaves.
struct Flight {
    window: isize,
    show: isize,
    genie: Genie,
    /// What it is made of, when the window itself is closed.
    _picture: Option<Picture>,
    /// What hides a window that is there already.
    hides: Option<Cover>,
    /// What lay on its place when it went, until this has set out.
    cover: Option<Still>,
    /// The animation of Windows would be seen behind ours.
    _quiet: NoTransitions,
    /// Out of the bar, and not into it.
    comes: bool,
    since: Instant,
    left: Option<Instant>,
    /// Where it set out, 0 at the window and 1 at the bar, and how long it takes from there.
    from: f32,
    time: Duration,
    /// It was called back, or sent away again, on its way.
    turned: bool,
    /// The place of the window.
    frame: RECT,
    /// Its button, the window of that bar, and if it is an upright one.
    goal: (RECT, isize, bool),
    /// What hides the window lies on all of this screen, and only a part of it is seen after a while.
    wide: bool,
}
impl Flight {
    fn at(&self) -> f32 {
        let part = self.left.map_or(0.0, |t| t.elapsed().as_secs_f32() / self.time.as_secs_f32()).min(1.0);
        way(self.from, self.comes, part)
    }
    /// Set out, or turn round where it is.
    fn go(&mut self, comes: bool) -> bool {
        self.from = if self.left.is_some() { self.at() } else if comes { 1.0 } else { 0.0 };
        self.comes = comes;
        let to = if comes { 0.0 } else { 1.0 };
        self.time = WAY.mul_f32((to - self.from).abs().max(0.05));
        let ok = self.genie.go(self.from, to, self.time).is_ok();
        self.left = Some(Instant::now());
        self.cover = None;
        ok
    }
    fn turn(&mut self, comes: bool) -> bool {
        self.turned = true;
        if let Some(p) = &self.hides {
            p.fade(1.0);
        }
        self.go(comes)
    }
    /// Many windows go to another place or fill the screen right after they were shown. Then its picture goes there instead.
    fn follow(&mut self) {
        let Some(now) = seen(self.window).filter(|n| n.right > n.left && n.bottom > n.top) else { return };
        let old = self.frame;
        let moved = [now.left - old.left, now.top - old.top, now.right - old.right, now.bottom - old.bottom].iter().any(|d| d.abs() > 2);
        if let (true, Some(p)) = (self.wide, &mut self.hides) {
            if self.since.elapsed() > WIDE || moved {
                let part = around(self.window, now);
                p.keep(below(self.window), &part);
                let _ = p.only(part);
            }
        }
        if !moved {
            return;
        }
        self.frame = now;
        let Ok((show, genie)) = stage(self.window, self.window, true, now, self.goal) else { return };
        let _first = Hurry::new();
        let from = self.at();
        let time = WAY.mul_f32(from.max(0.05));
        if genie.go(from, 0.0, time).is_err() {
            drop(genie);
            win::destroy(show);
            return;
        }
        (self.from, self.time, self.left) = (from, time, Some(Instant::now()));
        drop(std::mem::replace(&mut self.genie, genie));
        win::destroy(std::mem::replace(&mut self.show, show));
    }
    /// Before a window comes back, what is there now is laid over its place. The flight itself must not be in that picture.
    fn hide(&mut self) -> bool {
        if self.hides.is_some() {
            return true;
        }
        unsafe {
            let Ok(p) = Cover::now(self.window, with_shadow(self.window, self.frame)) else { return false };
            let under = p.place(self.show);
            let _ = DwmFlush();
            self.hides = Some(p);
            under.is_ok()
        }
    }
}
/// How far something is that set out at `from`, after a part of its time.
fn way(from: f32, comes: bool, part: f32) -> f32 {
    from + (if comes { 0.0 } else { 1.0 } - from) * part
}
impl Drop for Flight {
    fn drop(&mut self) {
        // What hides the window goes first, or for a moment there would be nothing where it is.
        self.hides = None;
        win::destroy(self.show);
    }
}

/// The window is seen or gone in the next image of the screen, whatever else the computer does: until this ends, we go first.
struct Hurry(i32);
impl Hurry {
    fn new() -> Hurry {
        unsafe {
            let was = GetThreadPriority(GetCurrentThread());
            let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL);
            Hurry(was)
        }
    }
}
impl Drop for Hurry {
    fn drop(&mut self) {
        let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY(self.0)) };
    }
}

thread_local! {
    /// How the thread that listens tells the other one to look, and if it has to in any case.
    static LOOKS: RefCell<Option<std::sync::mpsc::SyncSender<bool>>> = const { RefCell::new(None) };
    /// Windows that were there before anything was started, from the top down, and when the screen is to be looked at again after one of them changed.
    static KNOWN: RefCell<Vec<isize>> = const { RefCell::new(vec![]) };
    static DUE: std::cell::Cell<Option<Instant>> = const { std::cell::Cell::new(None) };
    static GOALS: RefCell<Goals> = RefCell::default();
    /// A window that is on its way, and shows no animation of Windows.
    static QUIET: RefCell<Option<(isize, NoTransitions)>> = const { RefCell::new(None) };
    /// This one flies as Windows does it, for nothing of ours lies there.
    static THEIRS: std::cell::Cell<isize> = const { std::cell::Cell::new(0) };
    static STILL: RefCell<Option<Still>> = const { RefCell::new(None) };
    static FLIGHTS: RefCell<Vec<Flight>> = const { RefCell::new(vec![]) };
}

pub fn set(mut g: Goals) {
    if g.genie {
        g.frames = g.windows.keys().filter_map(|h| Some((*h, seen(*h)?))).collect();
    }
    GOALS.with_borrow_mut(|old| {
        // One that is minimised says nothing of where it was.
        for (h, r) in std::mem::take(&mut old.frames) {
            if g.windows.contains_key(&h) {
                g.frames.entry(h).or_insert(r);
            }
        }
        *old = g;
    });
}
/// The picture of the window in front, which nobody sees. When Windows asks where that window is to go, it is gone as soon as it
/// has the answer, and until then there is no new picture of it: this one lies on its place at once.
struct Still {
    show: isize,
    window: isize,
    /// How large that was, with its border.
    outer: (i32, i32),
    picture: smooth_compose::genie::Still,
    /// It lies there since then.
    shown: Option<Instant>,
}
impl Still {
    fn new() -> Result<Still> {
        unsafe {
            let show = id(CreateWindowExW(SHOW, w!("STATIC"), w!(""), WS_POPUP, 0, 0, 8, 8, None, None, None, None)?);
            let made = SetLayeredWindowAttributes(hwnd(show), Default::default(), 255, LWA_ALPHA).and_then(|_| smooth_compose::genie::Still::new(show));
            let still = BOOL(1);
            let _ = DwmSetWindowAttribute(hwnd(show), DWMWA_TRANSITIONS_FORCEDISABLED, &still as *const _ as _, 4);
            Ok(Still { show, window: 0, outer: (0, 0), picture: made.inspect_err(|_| win::destroy(show))?, shown: None })
        }
    }
    fn lie(&mut self, bar: isize) -> bool {
        let Some(size) = self.picture.size() else { return false };
        let Some(f) = frame_of(self.window, size).filter(|f| (f.right - f.left - size.0).abs() < 3 && (f.bottom - f.top - size.1).abs() < 40) else { return false };
        self.shown = Some(Instant::now());
        unsafe { SetWindowPos(hwnd(self.show), Some(hwnd(win::lowest(bar))), f.left, f.top, size.0, size.1, SWP_NOACTIVATE | SWP_SHOWWINDOW) }.is_ok()
    }
}
impl Drop for Still {
    fn drop(&mut self) {
        win::destroy(self.show);
    }
}
/// This window is in front now, or has another size.
pub fn front(h: isize) {
    let known = GOALS.with_borrow(|g| g.genie && g.windows.contains_key(&h));
    STILL.with_borrow_mut(|s| {
        if s.as_ref().is_some_and(|s| s.shown.is_some()) {
            return;
        }
        if !known || unsafe { IsIconic(hwnd(h)) }.as_bool() {
            *s = None;
            return;
        }
        if s.is_none() {
            *s = Still::new().ok();
        }
        if let Some(t) = s {
            let mut r = RECT::default();
            let _ = unsafe { GetWindowRect(hwnd(h), &mut r) };
            let outer = (r.right - r.left, r.bottom - r.top);
            if (t.window, t.outer) != (h, outer) {
                (t.window, t.outer) = (h, outer);
                if t.picture.hold(h, corner(h)).is_err() {
                    *s = None;
                }
            }
        }
    });
}
/// Where a window is, without the invisible border around it.
fn seen(h: isize) -> Option<RECT> {
    let mut r = RECT::default();
    unsafe {
        if IsIconic(hwnd(h)).as_bool() {
            return None;
        }
        DwmGetWindowAttribute(hwnd(h), DWMWA_EXTENDED_FRAME_BOUNDS, &mut r as *mut _ as _, size_of::<RECT>() as u32).ok()?;
    }
    Some(r)
}

/// What the message carries: the window, and room for the answer. That looks like a `RECT`, but is read as two points of
/// half the size.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Question {
    window: HWND,
    place: [i16; 4],
    rest: [i32; 2],
}

/// Where a window comes from that is just starting, and until when it is waited for.
pub struct Start {
    pub place: (RECT, isize),
    pub until: Instant,
}

/// The answer to Windows. `false`: we do not know the window.
pub fn answer(l: LPARAM) -> bool {
    unsafe {
        // Anyone can send us a number that is no address.
        if !InSendMessage().as_bool() {
            return false;
        }
        let mut q = Question::default();
        if ReadProcessMemory(GetCurrentProcess(), l.0 as _, &mut q as *mut _ as _, size_of::<Question>(), None).is_err() {
            return false;
        }
        let h = id(q.window);
        let Some((mut place, bar)) = GOALS.with_borrow(|g| g.windows.get(&h).copied()) else { return false };
        // It is what it is going to be already: small, or back again. Then nothing of it may still be on the way.
        if IsIconic(q.window).as_bool() {
            if GOALS.with_borrow(|g| g.genie) && covered(h, bar) {
                // A place without any size: Windows shows no animation of its own then. Only to forbid it would come too late.
                (place.left, place.top) = ((place.left + place.right) / 2, (place.top + place.bottom) / 2);
                (place.right, place.bottom) = (place.left, place.top);
                // Its picture cannot be had while it waits for our answer. It flies right after that.
                QUIET.set(Some((h, NoTransitions::new(h as _))));
                SetTimer(None, 0, 200, Some(step));
                win::push(win::Ev::Leaving(h));
            } else {
                THEIRS.set(h);
            }
        } else {
            // One that was sent away and called back several times catches up with that behind what hides it.
            FLIGHTS.with_borrow_mut(|f| f.retain(|f| f.window != h || f.comes || f.hides.is_some()));
        }
        q.place = [place.left, place.top, place.right, place.bottom].map(|v| v as i16);
        WriteProcessMemory(GetCurrentProcess(), l.0 as _, &q as *const _ as _, size_of::<Question>(), None).is_ok()
    }
}

/// Windows says that a window is minimised. It asks for its place at the same time, and until it has the answer nobody gets a
/// picture of that window: both would wait for each other, and the window would be gone meanwhile.
pub fn minimised(h: isize) {
    if !GOALS.with_borrow(|g| g.genie && g.windows.contains_key(&h)) || FLIGHTS.with_borrow(|f| f.iter().any(|f| f.window == h && !f.comes)) {
        return;
    }
    let asked = || THEIRS.get() == h || QUIET.with_borrow(|q| q.as_ref().is_some_and(|q| q.0 == h));
    let since = Instant::now();
    while asks() && !asked() && since.elapsed() < ASKS {
        unsafe {
            MsgWaitForMultipleObjects(None, false, (ASKS - since.elapsed().min(ASKS)).as_millis() as u32 + 1, QS_SENDMESSAGE);
            // This lets in what other programs send, and takes nothing out of the queue.
            let _ = PeekMessageW(&mut MSG::default(), None, 0, 0, PM_NOREMOVE | PM_QS_SENDMESSAGE);
        }
    }
    if THEIRS.replace(0) != h {
        leave(h, false);
    }
}
/// Windows only asks if it shows an animation itself.
fn asks() -> bool {
    let mut a = ANIMATIONINFO { cbSize: size_of::<ANIMATIONINFO>() as u32, ..Default::default() };
    unsafe { SystemParametersInfoW(SPI_GETANIMATION, a.cbSize, Some(&mut a as *mut _ as _), Default::default()) }.is_ok() && a.iMinAnimate != 0
}

/// Something of ours lies on the place of a window that is gone in a moment.
fn covered(h: isize, bar: isize) -> bool {
    if FLIGHTS.with_borrow(|f| f.iter().any(|f| f.window == h)) {
        return true;
    }
    // "Show desktop" puts all of them away at once.
    if FLIGHTS.with_borrow(|f| f.len() >= 2) {
        return false;
    }
    STILL.with_borrow_mut(|s| match s {
        Some(t) if t.window == h && t.shown.is_none() => {
            let ok = t.lie(bar);
            if !ok {
                *s = None;
            }
            ok
        }
        _ => false,
    })
}

/// Lay the picture of a window on it that is about to go, whether it is closed or minimised. Comes back when that can be seen,
/// so that nothing flickers in between.
pub fn leave(h: isize, closing: bool) {
    go(h, closing, false);
}
/// We are about to minimise this window ourselves.
pub fn send(h: isize) {
    go(h, false, true);
}
fn go(h: isize, closing: bool, ours: bool) {
    let cover = STILL.with_borrow_mut(|s| s.take_if(|s| s.shown.is_some())).filter(|s| s.window == h);
    let Some((upright, (place, bar))) = GOALS.with_borrow(|g| g.windows.get(&h).filter(|_| g.genie).map(|w| (g.upright, *w))) else { return };
    // One that is still on its way out of the bar turns round. What hides the window stays until that is gone.
    let turned = !closing && FLIGHTS.with_borrow_mut(|f| {
        let Some(f) = f.iter_mut().find(|f| f.window == h && f.comes && f.left.is_some()) else { return false };
        // What we hear may be old: it is on its way back already. If it is not, `advance` finds out.
        if !ours && (f.left.is_some_and(|t| t.elapsed() < BACK / 2 && f.from > 0.0 && f.turned) || !unsafe { IsIconic(hwnd(h)) }.as_bool()) {
            return true;
        }
        f.turn(false)
    });
    if turned {
        return;
    }
    let _first = Hurry::new();
    // "Show desktop" puts all of them away at once: that is no moment for a show.
    FLIGHTS.with_borrow_mut(|f| f.retain(|f| f.window != h || !f.comes));
    if FLIGHTS.with_borrow(|f| f.len() >= 2 || f.iter().any(|f| f.window == h)) {
        return;
    }
    FLIES.store(true, Relaxed);
    let Ok(mut f) = lay(h, if closing { How::Closing } else { How::Going }, place, upright, bar) else {
        FLIES.store(false, Relaxed);
        return;
    };
    f.cover = cover;
    FLIGHTS.with_borrow_mut(|all| all.push(f));
    unsafe {
        let _ = DwmFlush();
        SetTimer(None, 0, USER_TIMER_MINIMUM, Some(step));
    }
    advance();
}

/// A window that is about to come back, or has just been opened, comes out of the bar. It is at its place already or will be at
/// once, and what was there before hides it until its picture has arrived. `from`: for one that is not known yet.
pub fn arrive(h: isize, from: Option<(RECT, isize)>) {
    // One that is always on top lies on whatever could hide it.
    if unsafe { GetWindowLongW(hwnd(h), GWL_EXSTYLE) } as u32 & WS_EX_TOPMOST.0 != 0 {
        return;
    }
    let Some((upright, (place, bar))) = GOALS.with_borrow(|g| Some((g.upright, from.or_else(|| g.windows.get(&h).copied())?)).filter(|_| g.genie)) else { return };
    let _first = Hurry::new();
    // One that is still on its way into the bar turns round where it is.
    let mut mine = FLIGHTS.with_borrow_mut(|f| f.iter().position(|f| f.window == h).map(|i| f.remove(i)));
    if let Some(mut f) = mine.take_if(|f| f.left.is_some()) {
        if f.comes || f.hide() && f.turn(true) {
            FLIGHTS.with_borrow_mut(|all| all.push(f));
            return;
        }
        // It must not be in the picture of what is there.
        drop(f);
        let _ = unsafe { DwmFlush() };
    }
    drop(mine);
    if FLIGHTS.with_borrow(|f| f.len() >= 2) {
        return;
    }
    // What hides the window is on the screen by then: its picture was waited for after that.
    let Ok(mut f) = lay(h, How::Coming, place, upright, bar) else { return };
    if f.go(true) {
        FLIGHTS.with_borrow_mut(|all| all.push(f));
        unsafe { SetTimer(None, 0, USER_TIMER_MINIMUM, Some(step)) };
    }
}

unsafe extern "system" fn step(_: HWND, _: u32, timer: usize, _: u32) {
    advance();
    if FLIGHTS.with_borrow(|f| f.is_empty()) {
        FLIES.store(false, Relaxed);
        QUIET.take();
        STILL.with_borrow_mut(|s| s.take_if(|s| s.shown.is_some()));
        let _ = unsafe { KillTimer(None, timer) };
    }
}
/// Windows that are gone now set out, and those that have arrived are done.
pub fn advance() {
    FLIGHTS.with_borrow_mut(|all| {
        all.retain_mut(|f| {
            if let Some(t) = f.left {
                let small = unsafe { IsIconic(hwnd(f.window)) }.as_bool();
                if f.comes && small && t.elapsed() > BACK && !f.turn(false) {
                    return false;
                }
                if f.comes && !small && f.wide && f.left.is_some_and(|t| t.elapsed() < f.time) {
                    f.follow();
                }
                let over = f.left.unwrap_or(t).elapsed().saturating_sub(f.time);
                if let Some(p) = f.hides.as_ref().filter(|_| f.comes) {
                    p.fade(1.0 - over.as_secs_f32() / SHADE.as_secs_f32());
                    return over < SHADE + Duration::from_millis(30);
                }
                return over < Duration::from_millis(50);
            }
            let w = hwnd(f.window);
            if unsafe { !IsWindowVisible(w).as_bool() || IsIconic(w).as_bool() } {
                return f.go(false);
            }
            f.since.elapsed() < PATIENCE
        })
    });
}

/// The same for one that may be minimised; `size`: how large its picture is.
pub fn frame_of(h: isize, size: (i32, i32)) -> Option<RECT> {
    let w = hwnd(h);
    unsafe {
        if !IsIconic(w).as_bool() {
            return seen(h);
        }
        let mut p = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
        GetWindowPlacement(w, &mut p).ok()?;
        let mut m = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        if !GetMonitorInfoW(MonitorFromRect(&p.rcNormalPosition, MONITOR_DEFAULTTONEAREST), &mut m).as_bool() {
            return None;
        }
        if p.flags.contains(WPF_RESTORETOMAXIMIZED) {
            return Some(m.rcWork);
        }
        // It is counted from the corner of the work area.
        let n = p.rcNormalPosition;
        // One that fills a half of the screen has another size than the one it goes back to.
        let border = n.right - n.left - size.0;
        if !(0..60).contains(&border) {
            let last = GOALS.with_borrow(|g| g.frames.get(&h).copied());
            if let Some(r) = last.filter(|r| (r.right - r.left - size.0).abs() < 3 && (r.bottom - r.top - size.1).abs() < 3) {
                return Some(r);
            }
        }
        let (x, y) = (n.left + m.rcWork.left - m.rcMonitor.left + (n.right - n.left - size.0) / 2, n.top + m.rcWork.top - m.rcMonitor.top);
        Some(RECT { left: x, top: y, right: x + size.0, bottom: y + size.1 })
    }
}

#[derive(Clone, Copy, PartialEq)]
enum How {
    Going,
    /// The window itself will be gone.
    Closing,
    Coming,
}
fn lay(h: isize, how: How, place: RECT, upright: bool, bar: isize) -> Result<Flight> {
    let none = || Error::empty();
    // One that has just been opened comes into sight at any moment: what hides it has to be there first, everything else can wait.
    let size = if how == How::Coming && !unsafe { IsIconic(hwnd(h)) }.as_bool() { None } else { Some(Genie::size(bar, h).ok_or_else(none)?) };
    let f = size.map_or_else(|| seen(h), |s| frame_of(h, s)).filter(|f| f.right > f.left && f.bottom > f.top).ok_or_else(none)?;
    let mut wide = false;
    let picture = if how == How::Closing { Some(Picture::of(&f)?) } else { None };
    let hides = match how {
        How::Going | How::Closing => None,
        How::Coming => {
            let area = with_shadow(h, f);
            // Nobody knows where it goes in the first moments, so all of its screen stays as it was for so long.
            let p = if size.is_some() {
                Cover::now(h, area)?
            } else {
                let screen = screen_of(&f).ok_or_else(none)?;
                let (mut all, mut shot) = (ready(), before());
                match shot.take_if(|b| b.at.elapsed() < FRESH && b.holds(&screen)) {
                    Some(b) => {
                        let r = all.iter().position(|r| r.screen == screen && r.has).map(|i| all.remove(i));
                        wide = r.as_ref().is_none_or(|r| r.part == screen);
                        let mut p = match r {
                            Some(r) => Cover::ready(r, b),
                            None => Cover::new(b, screen)?,
                        };
                        if !wide {
                            p.keep(below(h), &area);
                        }
                        p
                    }
                    // It was faster than the first look at the screen.
                    None => Cover::now(h, area)?,
                }
            };
            p.place(win::lowest(bar))?;
            Some(p)
        }
    };
    let from = picture.as_ref().map_or(h, |p| p.0);
    let (show, genie) = stage(h, from, how == How::Coming, f, (place, bar, upright))?;
    if let Some(p) = &hides {
        let _ = p.place(show);
    }
    let quiet = QUIET.take().filter(|q| q.0 == h).map_or_else(|| NoTransitions::new(h as _), |q| q.1);
    Ok(Flight { window: h, show, genie, _picture: picture, hides, cover: None, _quiet: quiet, comes: how == How::Coming, since: Instant::now(), left: None, from: 0.0, time: WAY, turned: false, frame: f, goal: (place, bar, upright), wide })
}
fn screen_of(r: &RECT) -> Option<RECT> {
    let mut m = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    unsafe { GetMonitorInfoW(MonitorFromRect(r, MONITOR_DEFAULTTONEAREST), &mut m) }.as_bool().then_some(m.rcMonitor)
}
/// How round Windows makes the corners of a window.
fn corner(h: isize) -> f32 {
    let w = hwnd(h);
    unsafe {
        let mut p = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
        let whole = IsZoomed(w).as_bool() || GetWindowPlacement(w, &mut p).is_ok() && IsIconic(w).as_bool() && p.flags.contains(WPF_RESTORETOMAXIMIZED);
        let framed = GetWindowLongW(w, GWL_STYLE) as u32 & (WS_CAPTION.0 | WS_THICKFRAME.0) != 0;
        if !framed || whole || IsWindowArranged(w).as_bool() || !winrust_common::win11() {
            return 0.0;
        }
        8.0 * windows::Win32::UI::HiDpi::GetDpiForWindow(w).max(96) as f32 / 96.0
    }
}
/// The picture of the window `h` at its place `f`, ready to set out. `source`: what it is made of.
fn stage(h: isize, source: isize, comes: bool, f: RECT, (place, bar, upright): (RECT, isize, bool)) -> Result<(isize, Genie)> {
    let goal = ((place.left + place.right) / 2, (place.top + place.bottom) / 2);
    let (x, y) = (f.left.min(goal.0 - 8), f.top.min(goal.1 - 8));
    let (w, t) = (f.right.max(goal.0 + 8) - x, f.bottom.max(goal.1 + 8) - y);
    let at = |a: i32, b: i32| ((a - x) as f32, (b - y) as f32);
    let ((fx, fy), goal) = (at(f.left, f.top), at(goal.0, goal.1));
    unsafe {
        let show = id(CreateWindowExW(SHOW, w!("STATIC"), w!(""), WS_POPUP, x, y, w, t, None, None, None, None)?);
        let made = (|| {
            SetLayeredWindowAttributes(hwnd(show), Default::default(), 255, LWA_ALPHA)?;
            let genie = Genie::new(show, source, comes, rect(fx, fy, (f.right - f.left) as f32, (f.bottom - f.top) as f32), corner(h), goal, upright)?;
            // Under the bar, into which it goes, and under its blur.
            SetWindowPos(hwnd(show), Some(hwnd(win::lowest(bar))), x, y, w, t, SWP_NOACTIVATE | SWP_SHOWWINDOW)?;
            Ok(genie)
        })();
        let genie = made.inspect_err(|_: &Error| win::destroy(show))?;
        Ok((show, genie))
    }
}

/// With what is around it, as far as there is a screen, but without the strip of a bar, for that lies above. The shadow of a bar
/// reaches further than its strip and would be there twice, so the windows of one that is near have to be left out of the picture.
fn with_shadow(h: isize, f: RECT) -> RECT {
    let mut r = around(h, f);
    GOALS.with_borrow(|g| g.bars.iter().for_each(|b| { beside(&mut r, &f, &b.0); }));
    r
}
/// The window that was in front until this one came: it gets another shadow now.
fn below(h: isize) -> Option<(isize, RECT)> {
    let first = unsafe { GetTopWindow(None) }.ok().map(id)?;
    let on_top = |w: isize| unsafe { GetWindowLongW(hwnd(w), GWL_EXSTYLE) } as u32 & WS_EX_TOPMOST.0 != 0;
    let w = std::iter::once(first).chain(win::beneath(first)).find(|w| *w != h && !on_top(*w) && smooth_platform::wins::is_program(*w))?;
    Some((w, seen(w)?))
}
/// The shadow, the border and the title of a window at `f`: all of it that looks different without the keyboard.
fn rim(f: RECT, by: i32) -> [RECT; 4] {
    let (title, line) = ((by * 5 / 8).min(f.bottom - f.top), 2);
    let (l, t, r, b) = (f.left - by, f.top + title, f.right + by, f.bottom + by);
    [
        RECT { left: l, top: f.top - by, right: r, bottom: t },
        RECT { left: l, top: t, right: f.left + line, bottom: b },
        RECT { left: f.right - line, top: t, right: r, bottom: b },
        RECT { left: f.left + line, top: f.bottom - line, right: f.right - line, bottom: b },
    ]
}
/// Cut the strip `b` off `r`, which reaches around `f`. Not if it lies on `f` itself.
fn beside(r: &mut RECT, f: &RECT, b: &RECT) -> bool {
    if b.left >= r.right || b.right <= r.left || b.top >= r.bottom || b.bottom <= r.top {
        return true;
    }
    if b.right <= f.left {
        r.left = b.right;
    } else if b.left >= f.right {
        r.right = b.left;
    } else if b.bottom <= f.top {
        r.top = b.bottom;
    } else if b.top >= f.bottom {
        r.bottom = b.top;
    } else {
        return false;
    }
    true
}
/// Do that while these windows of ours are in no picture of the screen. On the screen itself they stay.
fn without<T>(list: &[isize], f: impl FnOnce() -> T) -> T {
    let set = |how| list.iter().for_each(|h| { let _ = unsafe { SetWindowDisplayAffinity(hwnd(*h), how) }; });
    if !list.is_empty() {
        set(WDA_EXCLUDEFROMCAPTURE);
        let _ = unsafe { DwmFlush() };
    }
    let out = f();
    if !list.is_empty() {
        set(WDA_NONE);
    }
    out
}
fn reach(h: isize) -> i32 {
    REACH * unsafe { windows::Win32::UI::HiDpi::GetDpiForWindow(hwnd(h)) }.max(96) as i32 / 96
}
fn around(h: isize, f: RECT) -> RECT {
    unsafe {
        let by = reach(h);
        let [x, y, w, t] = [SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN].map(|m| GetSystemMetrics(m));
        RECT { left: (f.left - by).max(x).min(f.left), top: (f.top - by).max(y).min(f.top), right: (f.right + by).min(x + w).max(f.right), bottom: (f.bottom + by).min(y + t).max(f.bottom) }
    }
}

/// A picture of a part of the screens.
struct Shot {
    dc: HDC,
    bitmap: HBITMAP,
    old: HGDIOBJ,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    at: Instant,
}
impl Shot {
    fn of(r: RECT) -> Result<Shot> {
        let (x, y, w, h) = (r.left, r.top, r.right - r.left, r.bottom - r.top);
        unsafe {
            let screen = GetDC(None);
            let (dc, bitmap) = (CreateCompatibleDC(Some(screen)), CreateCompatibleBitmap(screen, w, h));
            let old = SelectObject(dc, bitmap.into());
            let taken = BitBlt(dc, 0, 0, w, h, Some(screen), x, y, SRCCOPY);
            ReleaseDC(None, screen);
            let me = Shot { dc, bitmap, old, x, y, w, h, at: Instant::now() };
            taken.map(|_| me)
        }
    }
    /// Give a part of it to a window that then lies there, and how much of that is seen.
    fn show(&self, window: isize, part: RECT, seen: f32) -> Result<()> {
        let (x, y) = (part.left.max(self.x), part.top.max(self.y));
        let size = SIZE { cx: part.right.min(self.x + self.w) - x, cy: part.bottom.min(self.y + self.h) - y };
        unsafe { UpdateLayeredWindow(hwnd(window), None, Some(&POINT { x, y }), Some(&size), Some(self.dc), Some(&POINT { x: x - self.x, y: y - self.y }), Default::default(), Some(&seen_by(seen)), ULW_ALPHA) }
    }
    fn holds(&self, r: &RECT) -> bool {
        r.left >= self.x && r.top >= self.y && r.right <= self.x + self.w && r.bottom <= self.y + self.h
    }
}
impl Drop for Shot {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.old);
            let _ = DeleteDC(self.dc);
            let _ = DeleteObject(self.bitmap.into());
        }
    }
}
// It is a picture in memory, and only one thread at a time has it.
unsafe impl Send for Shot {}
/// What was on the screens before a window that is about to open was there.
static BEFORE: Mutex<Option<Shot>> = Mutex::new(None);
fn before() -> std::sync::MutexGuard<'static, Option<Shot>> {
    BEFORE.lock().unwrap_or_else(|e| e.into_inner())
}
/// What will hide the window lies on every screen already, and lets everything through. So the thread that hears of the window can
/// put it up at once, whatever the bar is busy with: a frame later it would have been seen.
struct Ready {
    window: isize,
    screen: RECT,
    /// How much of that is hidden.
    part: RECT,
    /// It has a picture.
    has: bool,
    /// It hides a window since then.
    up: Option<Instant>,
}
/// A window is there, and hidden if that is possible.
static HIDES: AtomicBool = AtomicBool::new(false);
/// A window flies into the bar. To look at the screens meanwhile would hold it up.
static FLIES: AtomicBool = AtomicBool::new(false);
/// How often something went that was in the picture.
static CHANGES: AtomicU32 = AtomicU32::new(0);
static READY: Mutex<Vec<Ready>> = Mutex::new(vec![]);
fn ready() -> std::sync::MutexGuard<'static, Vec<Ready>> {
    READY.lock().unwrap_or_else(|e| e.into_inner())
}
/// So long the bar may take to notice a window that is hidden. After that it is shown as it is.
const NOTICE: Duration = Duration::from_millis(400);
fn lay_ready() {
    let bars = GOALS.with_borrow(|g| g.bars.clone());
    let Some(first) = bars.first() else { return };
    let mut all = ready();
    for m in smooth_platform::util::monitors() {
        let screen = RECT { left: m.x, top: m.y, right: m.x + m.w, bottom: m.y + m.h };
        let bar = bars.iter().find(|b| b.0.left < screen.right && b.0.right > screen.left && b.0.top < screen.bottom && b.0.bottom > screen.top).unwrap_or(first).1;
        let made = veil(screen).and_then(|o| unsafe {
            SetWindowPos(o, Some(hwnd(win::lowest(bar))), 0, 0, 0, 0, SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW).inspect_err(|_| win::destroy(id(o)))?;
            Ok(o)
        });
        if let Ok(o) = made {
            all.push(Ready { window: id(o), screen, part: screen, has: false, up: None });
        }
    }
}
/// A window that is to show a picture of a part of the screen.
fn veil(r: RECT) -> Result<HWND> {
    unsafe {
        let more = WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_LAYERED;
        let o = CreateWindowExW(more, w!("STATIC"), w!(""), WS_POPUP, r.left, r.top, r.right - r.left, r.bottom - r.top, None, None, None, None)?;
        let still = BOOL(1);
        let _ = DwmSetWindowAttribute(o, DWMWA_TRANSITIONS_FORCEDISABLED, &still as *const _ as _, 4);
        Ok(o)
    }
}
/// The window of a program is there: nothing of it is to be seen.
fn hide_opened(h: isize) {
    HIDES.store(true, Relaxed);
    let Some(screen) = seen(h).and_then(|r| screen_of(&r)) else { return };
    let mut all = ready();
    if let Some(r) = all.iter_mut().find(|r| r.screen == screen && r.has && r.up.is_none()) {
        let place = seen(h).map(|f| around(h, f));
        match (place, before().as_ref()) {
            // One that was just closed is still in the picture. It must not come back, so only the place of the new one is hidden.
            (Some(p), Some(s)) if DUE.get().is_some() && s.show(r.window, p, 1.0).is_ok() => r.part = p,
            _ => fade(r.window, 1.0),
        }
        r.up = Some(Instant::now());
    }
}

/// The thread that waits for a window; 0: none does.
static WAITS: AtomicU32 = AtomicU32::new(0);

/// A program makes its window some time before it shows it. That is the moment to look at what is there without it.
unsafe extern "system" fn made(_: HWINEVENTHOOK, event: u32, h: HWND, object: i32, child: i32, _: u32, _: u32) {
    if WAITS.load(Relaxed) != unsafe { GetCurrentThreadId() } || object != OBJID_WINDOW.0 || child != 0 || h.is_invalid() {
        return;
    }
    // The one in front loses its shadow to the new one before that says that it is shown.
    let new = event == EVENT_SYSTEM_FOREGROUND && !KNOWN.with_borrow(|k| k.contains(&id(h)));
    if !new && matches!(event, EVENT_OBJECT_HIDE | EVENT_SYSTEM_MINIMIZESTART | EVENT_SYSTEM_FOREGROUND) {
        // What was seen until now is not there any more. It must not come back for the moment in which another window opens.
        let changed = KNOWN.with_borrow_mut(|k| {
            let at = k.iter().position(|k| *k == id(h));
            // The one on top may get the keyboard back at any time: nothing looks different then.
            at.filter(|i| *i > 0 || event != EVENT_SYSTEM_FOREGROUND).map(|i| k[..=i].rotate_right(1)).is_some()
        });
        if changed && !HIDES.load(Relaxed) {
            let (mut lying, mut all) = (ready(), before());
            CHANGES.fetch_add(1, Relaxed);
            lying.iter_mut().for_each(|r| r.has = false);
            *all = None;
            // At once, and once more when nothing of it is left.
            DUE.set(Some(Instant::now() + CLEARS));
        }
        if changed || event == EVENT_SYSTEM_FOREGROUND {
            // Also when only the keyboard went elsewhere: the shadows are others then.
            LOOKS.with_borrow(|l| l.as_ref().map(|l| l.try_send(true)));
        }
        return;
    }
    if smooth_platform::wins::is_program(id(h)) {
        return hide_opened(id(h));
    }
    if new {
        LOOKS.with_borrow(|l| l.as_ref().map(|l| l.try_send(true)));
        return;
    }
    if before().as_ref().is_some_and(|b| b.at.elapsed() < AGAIN) {
        return;
    }
    let mut cloaked = 0u32;
    unsafe {
        let _ = DwmGetWindowAttribute(h, DWMWA_CLOAKED, &mut cloaked as *mut _ as _, 4);
        let small = GetWindowLongW(h, GWL_STYLE) as u32 & WS_CHILD.0 != 0 || GetWindowLongW(h, GWL_EXSTYLE) as u32 & (WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0) != 0;
        // One that can be seen already would be in the picture.
        if small || IsWindowVisible(h).as_bool() && cloaked == 0 {
            return;
        }
    }
    LOOKS.with_borrow(|l| l.as_ref().map(|l| l.try_send(false)));
}
/// All that we show ourselves: the bars, their panels, and windows that fly.
fn ours() -> Vec<isize> {
    unsafe {
        let me = GetCurrentProcessId();
        let mine = |h: &isize| { let mut p = 0; GetWindowThreadProcessId(hwnd(*h), Some(&mut p)); p == me && IsWindowVisible(hwnd(*h)).as_bool() && !smooth_platform::wins::is_program(*h) };
        GetTopWindow(None).map(|t| std::iter::once(id(t)).chain(win::beneath(id(t))).filter(mine).collect()).unwrap_or_default()
    }
}
/// `waits`: the thread that this is done for. As soon as the window is there, what is seen now is of no use.
fn look(waits: u32, again: bool) {
    let changes = CHANGES.load(Relaxed);
    let wanted = || WAITS.load(Relaxed) == waits && !HIDES.load(Relaxed) && !FLIES.load(Relaxed) && CHANGES.load(Relaxed) == changes;
    if !wanted() || !again && before().as_ref().is_some_and(|b| b.at.elapsed() < AGAIN) {
        return;
    }
    let _first = Hurry::new();
    let [x, y, w, h] = [SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN].map(|m| unsafe { GetSystemMetrics(m) });
    let now = without(&ours(), || Shot::of(RECT { left: x, top: y, right: x + w, bottom: y + h })).ok();
    let (mut lying, mut all) = (ready(), before());
    if let Some(s) = now.filter(|_| wanted()) {
        for r in lying.iter_mut() {
            (r.has, r.part) = (s.show(r.window, r.screen, 0.0).is_ok(), r.screen);
        }
        *all = Some(s);
    }
}
/// Something was started, and its window will come within this time. It takes a while to look at whole screens, and the bar must
/// hear of the window at once: so another thread does that, and only until the window is there.
pub fn expect(time: Duration) {
    if !GOALS.with_borrow(|g| g.genie) {
        return;
    }
    expected();
    lay_ready();
    let (tell, told) = std::sync::mpsc::sync_channel(1);
    HIDES.store(false, Relaxed);
    smooth_platform::util::thread("before", move || unsafe {
        // The window may come at any moment, so this one only listens, and another one looks.
        let me = GetCurrentThreadId();
        smooth_platform::util::thread("looks", move || {
            told.iter().for_each(|again| look(me, again));
        });
        LOOKS.set(Some(tell));
        let look = |again| LOOKS.with_borrow(|l| l.as_ref().map(|l| l.try_send(again)));
        let _first = Hurry::new();
        let mut m = MSG::default();
        // It has a queue from here on, and can be told to end.
        let _ = PeekMessageW(&mut m, None, 0, 0, PM_NOREMOVE);
        WAITS.store(GetCurrentThreadId(), Relaxed);
        let hooks = [EVENT_OBJECT_CREATE, EVENT_OBJECT_SHOW, EVENT_OBJECT_UNCLOAKED, EVENT_OBJECT_HIDE, EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_FOREGROUND].map(|e| SetWinEventHook(e, e, None, Some(made), 0, 0, WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS));
        let since = Instant::now();
        SetTimer(None, 0, 100, None);
        // Some are there before they could be heard of.
        look(true);
        KNOWN.set(GetTopWindow(None).map(|t| std::iter::once(id(t)).chain(win::beneath(id(t))).filter(|h| smooth_platform::wins::is_program(*h)).collect()).unwrap_or_default());
        while GetMessageW(&mut m, None, 0, 0).as_bool() && since.elapsed() < time {
            if WAITS.load(Relaxed) != GetCurrentThreadId() {
                break;
            }
            for r in ready().iter_mut().filter(|r| r.up.is_some_and(|t| t.elapsed() > NOTICE)) {
                fade(r.window, 0.0);
                r.up = None;
                HIDES.store(false, Relaxed);
            }
            if let Some(t) = DUE.get().filter(|_| m.message == WM_TIMER && !FLIES.load(Relaxed)) {
                DUE.set(Some(t).filter(|t| *t > Instant::now()));
                look(true);
            }
            if m.message == WM_TIMER && before().as_ref().is_none_or(|b| b.at.elapsed() > STALE) {
                look(false);
            }
        }
        hooks.into_iter().for_each(|h| { let _ = UnhookWinEvent(h); });
        if WAITS.compare_exchange(GetCurrentThreadId(), 0, Relaxed, Relaxed).is_ok() {
            // Only the thread that made a window can destroy it.
            ready().drain(..).for_each(|r| { let _ = PostMessageW(Some(hwnd(r.window)), WM_CLOSE, WPARAM(0), LPARAM(0)); });
            *before() = None;
        }
    });
}
/// It is there, or something else was started.
pub fn expected() {
    seen_enough();
    ready().drain(..).for_each(|r| win::destroy(r.window));
    *before() = None;
}
/// Nothing is looked at any more: that would only be in the way of the window.
pub fn seen_enough() {
    let thread = WAITS.swap(0, Relaxed);
    if thread != 0 {
        let _ = unsafe { PostThreadMessageW(thread, WM_QUIT, WPARAM(0), LPARAM(0)) };
    }
}

/// What lies over a place on the screen, so that nothing of what happens there is seen. It has its colours from the first moment on:
/// a window that had to be painted would be white until then, and again whenever another part of it is to be seen.
struct Cover {
    window: isize,
    shot: Shot,
    part: RECT,
    /// Around another window. Its shadow would change in one place now and in another when this goes: so all of it stays until then.
    rim: Vec<isize>,
}
impl Cover {
    /// One that lies there already.
    fn ready(r: Ready, shot: Shot) -> Cover {
        let me = Cover { window: r.window, shot, part: r.part, rim: vec![] };
        me.fade(1.0);
        me
    }
    /// Not shown yet.
    fn new(shot: Shot, part: RECT) -> Result<Cover> {
        let mut me = Cover { window: id(veil(part)?), shot, part: RECT::default(), rim: vec![] };
        me.only(part)?;
        Ok(me)
    }
    /// Of what is there at this moment, for a window that comes to `part`.
    fn now(h: isize, part: RECT) -> Result<Cover> {
        let other = below(h).filter(|o| meet(&around(o.0, o.1), &part));
        let all = other.map_or(part, |o| {
            let a = around(o.0, o.1);
            RECT { left: a.left.min(part.left), top: a.top.min(part.top), right: a.right.max(part.right), bottom: a.bottom.max(part.bottom) }
        });
        let mut me = Cover::new(without(&ours(), || Shot::of(all))?, part)?;
        me.keep(other, &part);
        Ok(me)
    }
    /// Under this window, and there to be seen.
    fn place(&self, under: isize) -> Result<()> {
        let mut last = under;
        for w in std::iter::once(&self.window).chain(&self.rim) {
            unsafe { SetWindowPos(hwnd(*w), Some(hwnd(last)), 0, 0, 0, 0, SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW)? };
            last = *w;
        }
        Ok(())
    }
    /// The rim of this window, if a part of it is in `part`, stays as it was for as long as that is hidden.
    fn keep(&mut self, other: Option<(isize, RECT)>, part: &RECT) {
        let Some((w, f)) = other.filter(|o| self.rim.is_empty() && meet(&around(o.0, o.1), part)) else { return };
        // One that fills the screen shows no shadow.
        if unsafe { IsZoomed(hwnd(w)) }.as_bool() {
            return;
        }
        let s = &self.shot;
        for r in rim(f, reach(w)) {
            let r = RECT { left: r.left.max(s.x), top: r.top.max(s.y), right: r.right.min(s.x + s.w), bottom: r.bottom.min(s.y + s.h) };
            if r.left >= r.right || r.top >= r.bottom {
                continue;
            }
            let Ok(o) = veil(r) else { continue };
            self.rim.push(id(o));
            let _ = s.show(id(o), r, 1.0);
            if unsafe { IsWindowVisible(hwnd(self.window)) }.as_bool() {
                let _ = unsafe { SetWindowPos(o, Some(hwnd(self.window)), 0, 0, 0, 0, SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW) };
            }
        }
    }
    /// Only this part of the picture is seen from now on.
    fn only(&mut self, part: RECT) -> Result<()> {
        if self.part == part {
            return Ok(());
        }
        self.part = part;
        self.shot.show(self.window, part, 1.0)
    }
    /// How much of it is seen.
    fn fade(&self, part: f32) {
        fade(self.window, part);
        self.rim.iter().for_each(|w| fade(*w, part));
    }
}
fn meet(a: &RECT, b: &RECT) -> bool {
    a.left < b.right && a.right > b.left && a.top < b.bottom && a.bottom > b.top
}
fn fade(cover: isize, part: f32) {
    let _ = unsafe { UpdateLayeredWindow(hwnd(cover), None, None, None, None, None, Default::default(), Some(&seen_by(part)), ULW_ALPHA) };
}
fn seen_by(part: f32) -> BLENDFUNCTION {
    BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, SourceConstantAlpha: (part.clamp(0.0, 1.0) * 255.0).round() as u8, ..Default::default() }
}
impl Drop for Cover {
    fn drop(&mut self) {
        self.rim.drain(..).for_each(win::destroy);
        win::destroy(self.window);
    }
}

/// A window of ours with a picture of a part of the screen, where nobody sees it.
struct Picture(isize, HBITMAP);
impl Picture {
    fn of(r: &RECT) -> Result<Picture> {
        let (w, h) = (r.right - r.left, r.bottom - r.top);
        unsafe {
            let screen = GetDC(None);
            let (dc, b) = (CreateCompatibleDC(Some(screen)), CreateCompatibleBitmap(screen, w, h));
            let old = SelectObject(dc, b.into());
            let taken = BitBlt(dc, 0, 0, w, h, Some(screen), r.left, r.top, SRCCOPY);
            SelectObject(dc, old);
            let _ = DeleteDC(dc);
            ReleaseDC(None, screen);
            // `SS_BITMAP`
            let style = WS_POPUP | WINDOW_STYLE(0xE);
            let made = taken.and_then(|_| CreateWindowExW(WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW, w!("STATIC"), w!(""), style, r.left, r.top, w, h, None, None, None, None));
            let o = made.inspect_err(|_| {
                let _ = DeleteObject(b.into());
            })?;
            let me = Picture(id(o), b);
            let still = BOOL(1);
            let _ = DwmSetWindowAttribute(o, DWMWA_TRANSITIONS_FORCEDISABLED, &still as *const _ as _, 4);
            SendMessageW(o, STM_SETIMAGE, Some(WPARAM(IMAGE_BITMAP.0 as usize)), Some(LPARAM(b.0 as isize)));
            SetWindowPos(o, Some(HWND_BOTTOM), r.left, r.top, w, h, SWP_NOACTIVATE | SWP_SHOWWINDOW)?;
            let _ = UpdateWindow(o);
            // It is painted where the window is that hides it. Its content stays when it goes off the screen.
            let _ = GdiFlush();
            let _ = DwmFlush();
            let x = GetSystemMetrics(SM_XVIRTUALSCREEN) + GetSystemMetrics(SM_CXVIRTUALSCREEN) + 64;
            SetWindowPos(o, None, x, r.top, 0, 0, SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOSIZE)?;
            Ok(me)
        }
    }
}
impl Drop for Picture {
    fn drop(&mut self) {
        win::destroy(self.0);
        unsafe {
            let _ = DeleteObject(self.1.into());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_strip_of_a_bar_is_not_in_the_picture() {
        let r = |left, top, right, bottom| RECT { left, top, right, bottom };
        let f = r(60, 100, 800, 700);
        let cut = |b: RECT| { let mut a = r(0, 36, 864, 764); (beside(&mut a, &f, &b), a) };
        assert_eq!(cut(r(0, 0, 54, 1080)), (true, r(54, 36, 864, 764)), "left");
        assert_eq!(cut(r(820, 0, 880, 1080)), (true, r(0, 36, 820, 764)), "right");
        assert_eq!(cut(r(0, 0, 1920, 54)), (true, r(0, 54, 864, 764)), "top");
        assert_eq!(cut(r(0, 720, 1920, 780)), (true, r(0, 36, 864, 720)), "bottom");
        assert_eq!(cut(r(0, 1026, 1920, 1080)), (true, r(0, 36, 864, 764)), "far away");
        assert!(!cut(r(0, 690, 1920, 780)).0, "on the window");
    }
    #[test]
    fn a_window_turns_round_where_it_is() {
        assert_eq!((way(0.0, false, 0.0), way(0.0, false, 1.0)), (0.0, 1.0));
        // Called back after a third of the way, it goes back over that third.
        let third = way(0.0, false, 0.33);
        assert_eq!((way(third, true, 0.0), way(third, true, 1.0)), (third, 0.0));
        assert!(way(third, true, 0.5) < third);
    }
}
