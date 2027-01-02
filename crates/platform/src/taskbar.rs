//! Hiding the Windows taskbar, and always being able to bring it back.
//!
//! Before anything is hidden the original state is written to a file. As long as that file
//! exists the taskbar is ours to restore: on exit, by the guard process, or on the next start.
use crate::util::data_dir;
use smooth_core::config::Edge;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::sync::OnceLock;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

fn note() -> PathBuf {
    data_dir().join("taskbar.txt")
}

/// Explorer's taskbars. The tray host of this app has the same class name and must not be touched.
pub fn explorer_bars() -> Vec<HWND> {
    let mut out = vec![];
    unsafe {
        for class in [w!("Shell_TrayWnd"), w!("Shell_SecondaryTrayWnd")] {
            let mut after = None;
            while let Ok(h) = FindWindowExW(None, after, class, None) {
                let mut pid = 0;
                GetWindowThreadProcessId(h, Some(&mut pid));
                if pid != GetCurrentProcessId() && crate::util::process_path(pid).is_some_and(|p| p.to_lowercase().ends_with("\\explorer.exe")) {
                    out.push(h);
                }
                after = Some(h);
            }
        }
    }
    out
}

// Commands of Explorer's taskbar. Microsoft does not document the numbers. The official ways look for the first taskbar and may find
// ours, or end in a message that no program can open this.
const RUN: usize = 401;
const SHOW_DESKTOP: usize = 407;

fn command(bar: HWND, id: usize) -> bool {
    unsafe { PostMessageW(Some(bar), WM_COMMAND, WPARAM(id), LPARAM(0)).is_ok() }
}
/// Hide all windows, or bring back those that were hidden. Explorer keeps track of them.
pub fn toggle_desktop() -> bool {
    explorer_bars().first().is_some_and(|b| command(*b, SHOW_DESKTOP))
}
/// Open the window that runs a command, and bring it to the front. Waits for it, so not for the interface.
pub fn run_dialog() -> bool {
    let Some(bar) = explorer_bars().first().copied() else { return false };
    let mut explorer = 0;
    unsafe { GetWindowThreadProcessId(bar, Some(&mut explorer)) };
    let dialogs = || {
        let (mut out, mut after) = (vec![], None);
        while let Ok(h) = unsafe { FindWindowExW(None, after, w!("#32770"), None) } {
            let mut pid = 0;
            unsafe { GetWindowThreadProcessId(h, Some(&mut pid)) };
            if pid == explorer && unsafe { IsWindowVisible(h) }.as_bool() {
                out.push(h);
            }
            after = Some(h);
        }
        out
    };
    let before = dialogs();
    if !command(bar, RUN) {
        return false;
    }
    for _ in 0..50 {
        std::thread::sleep(Duration::from_millis(20));
        if let Some(h) = dialogs().into_iter().find(|h| !before.contains(h)) {
            crate::util::foreground(h);
            return true;
        }
    }
    false
}

fn data(h: HWND) -> APPBARDATA {
    APPBARDATA { cbSize: size_of::<APPBARDATA>() as u32, hWnd: h, ..Default::default() }
}
fn set_state(state: u32) {
    if let Some(h) = explorer_bars().first() {
        let mut d = data(*h);
        d.lParam = LPARAM(state as isize);
        unsafe { SHAppBarMessage(ABM_SETSTATE, &mut d) };
    }
}

/// Whoever asks Explorer for something waits for its answer, and on some computers that takes very long. So a thread
/// of its own does the asking, one thing after the other, and the interface never stands still for it.
fn ask(what: impl FnOnce() + Send + 'static) {
    type Job = Box<dyn FnOnce() + Send>;
    static ASKER: OnceLock<Sender<Job>> = OnceLock::new();
    let asker = ASKER.get_or_init(|| {
        let (tx, rx) = channel::<Job>();
        crate::util::thread("taskbar", move || rx.into_iter().for_each(|job| job()));
        tx
    });
    let _ = asker.send(Box::new(what));
}
/// Wait until all that was asked so far is done, but not for longer than that.
pub fn finish(time: Duration) -> bool {
    let (tx, rx) = channel();
    ask(move || {
        let _ = tx.send(());
    });
    let since = Instant::now();
    loop {
        match rx.recv_timeout(Duration::from_millis(5)) {
            Ok(()) => return true,
            Err(RecvTimeoutError::Timeout) if since.elapsed() < time => unsafe {
                // Explorer may be waiting for one of our windows itself. This lets them answer, and nothing else.
                let _ = PeekMessageW(&mut MSG::default(), None, 0, 0, PM_NOREMOVE | PM_QS_SENDMESSAGE);
            },
            Err(_) => return false,
        }
    }
}

/// It is being given back, so nobody may hide it again.
static RETURNED: AtomicBool = AtomicBool::new(false);

pub fn hidden() -> bool {
    note().exists()
}
/// The note does not say what Explorer has answered yet, but what Windows does unless told otherwise.
static GUESSED: AtomicBool = AtomicBool::new(false);

fn write(state: u32) -> bool {
    smooth_core::store::write_atomic(&note(), state.to_string().as_bytes()).is_ok()
}
/// The note comes first. Explorer may be busy, or not even there: nothing here waits for it.
fn claim() -> bool {
    if !hidden() {
        if !write(ABS_ALWAYSONTOP) {
            return false;
        }
        GUESSED.store(true, SeqCst);
    }
    RETURNED.store(false, SeqCst);
    cover();
    true
}
/// Our bar can be seen. Explorer may take three seconds for what we ask, and until then nobody is told which screens
/// there are, not even whoever draws a text. So it is not asked before this.
static DRAWN: AtomicBool = AtomicBool::new(false);
pub fn drawn() {
    DRAWN.store(true, SeqCst);
}
pub fn is_drawn() -> bool {
    DRAWN.load(SeqCst)
}

pub fn hide() {
    claim();
    if !DRAWN.load(SeqCst) {
        return;
    }
    ask(|| {
        // What was asked before this may have given it back.
        if claim() {
            tuck();
        }
    });
}
/// Now with Explorer, which has to answer.
fn tuck() {
    if RETURNED.load(SeqCst) || !hidden() || !DRAWN.load(SeqCst) || explorer_bars().is_empty() {
        return;
    }
    if GUESSED.swap(false, SeqCst) {
        write(unsafe { SHAppBarMessage(ABM_GETSTATE, &mut data(HWND::default())) } as u32);
    }
    set_state(ABS_AUTOHIDE);
    cover();
    crate::util::mark("Explorer has answered");
}
/// At sign-in we are there before Explorer. Its taskbar goes the moment it appears, not when all of the bar is ready.
pub fn hide_early() {
    const AWAKE: u32 = 60_000;
    unsafe extern "system" fn hook(_: HWINEVENTHOOK, _: u32, h: HWND, obj: i32, child: i32, _: u32, _: u32) {
        if obj == OBJID_WINDOW.0 && child == 0 && matches!(crate::wins::class(h).as_str(), "Shell_TrayWnd" | "Shell_SecondaryTrayWnd") {
            cover();
            crate::util::mark("Windows showed its taskbar");
        }
    }
    hide();
    crate::util::thread("first look", || unsafe {
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST);
        let hook = SetWinEventHook(EVENT_OBJECT_SHOW, EVENT_OBJECT_SHOW, None, Some(hook), 0, 0, WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS);
        // It may have come in between.
        cover();
        SetTimer(None, 0, AWAKE, None);
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).as_bool() && m.message != WM_TIMER {
            DispatchMessageW(&m);
        }
        let _ = UnhookWinEvent(hook);
    });
}
/// Wait until our bar is drawn, and Explorer is the desktop and has a taskbar. If another taskbar is there first it does not become the desktop,
/// and then neither the settings of Windows nor its keys work. Where we are the shell it never comes, and only our bar counts.
/// `false`: not wanted any more.
pub fn after_explorer(time: Duration, wanted: impl Fn() -> bool) -> bool {
    let since = Instant::now();
    while wanted() && since.elapsed() < time && !ready(DRAWN.load(SeqCst), crate::shell::active(), || !unsafe { GetShellWindow() }.is_invalid() && !explorer_bars().is_empty()) {
        std::thread::sleep(Duration::from_millis(50));
    }
    wanted()
}
fn ready(drawn: bool, alone: bool, explorer: impl Fn() -> bool) -> bool {
    drawn && (alone || explorer())
}
/// Hide what Explorer has shown again.
pub fn cover() {
    if RETURNED.load(SeqCst) || !hidden() {
        return;
    }
    for h in explorer_bars() {
        unsafe {
            if IsWindowVisible(h).as_bool() {
                // Not waiting: if Explorer hangs, the bar must not hang with it.
                let _ = ShowWindowAsync(h, SW_HIDE);
            }
        }
    }
}
/// After Explorer restarted: its new taskbar knows nothing of the old one.
pub fn cover_again() {
    cover();
    ask(tuck);
}
/// Put everything back, without waiting for Explorer longer than that. The guard does what is not done by then.
pub fn give_back(time: Duration) {
    ask(restore);
    if !time.is_zero() {
        finish(time);
    }
}
/// Put everything back. Safe to call at any time, from any process, but it waits for Explorer.
pub fn restore() {
    let Ok(t) = std::fs::read_to_string(note()) else { return };
    let bars = explorer_bars();
    if bars.is_empty() {
        // Explorer is not running; it will start with a visible taskbar and the note stays for later.
        return;
    }
    RETURNED.store(true, SeqCst);
    let show = || {
        for h in &bars {
            unsafe {
                let _ = ShowWindowAsync(*h, SW_SHOWNA);
            }
        }
    };
    show();
    set_state(t.trim().parse().unwrap_or(ABS_ALWAYSONTOP));
    // Not before Explorer has answered. If it never does, there still is something for the guard to go by.
    let _ = std::fs::remove_file(note());
    // Another copy that is still running may have hidden it in the meantime.
    show();
}

/// A taskbar that hides itself can come back stuck in view, until the pointer passes over it.
/// Called once things have calmed down after `restore`.
pub fn settle() {
    let stuck = || unsafe {
        let mut p = POINT::default();
        let _ = GetCursorPos(&mut p);
        explorer_bars().into_iter().any(|h| {
            let mut r = RECT::default();
            let mut m = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
            let ok = IsWindowVisible(h).as_bool() && GetWindowRect(h, &mut r).is_ok() && GetMonitorInfoW(MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST), &mut m).as_bool();
            let s = m.rcMonitor;
            let inside = (r.right.min(s.right) - r.left.max(s.left)).max(0) * (r.bottom.min(s.bottom) - r.top.max(s.top)).max(0);
            // In use, or meant to be there: not stuck.
            ok && inside * 2 > (r.right - r.left) * (r.bottom - r.top) && !PtInRect(&r, p).as_bool()
        })
    };
    let state = unsafe { SHAppBarMessage(ABM_GETSTATE, &mut data(HWND::default())) } as u32;
    if state & ABS_AUTOHIDE != 0 && !hidden() && stuck() {
        set_state(ABS_ALWAYSONTOP);
        set_state(state);
    }
}

/// The part of `m` along an edge, that many pixels deep.
pub fn strip_rect(m: &crate::util::Monitor, edge: Edge, deep: i32) -> RECT {
    let (d, all) = (deep.max(0), whole(m));
    match edge {
        Edge::Bottom => RECT { top: all.bottom - d, ..all },
        Edge::Top => RECT { bottom: all.top + d, ..all },
        Edge::Left => RECT { right: all.left + d, ..all },
        Edge::Right => RECT { left: all.right - d, ..all },
    }
}
fn whole(m: &crate::util::Monitor) -> RECT {
    RECT { left: m.x, top: m.y, right: m.x + m.w, bottom: m.y + m.h }
}

const EDGES: [Edge; 4] = [Edge::Bottom, Edge::Top, Edge::Left, Edge::Right];
/// Whether `work` still overlaps the strip of the bar or the gap at one of the other edges.
pub fn uncovered(work: (i32, i32, i32, i32), m: &crate::util::Monitor, edge: Edge, deep: i32, gap: i32) -> bool {
    EDGES.iter().any(|e| strip_uncovered(work, m, *e, if *e == edge { deep } else { gap }))
}
/// Whether `work` (`left, top, right, bottom`) still overlaps the reserved edge strip.
pub fn strip_uncovered(work: (i32, i32, i32, i32), m: &crate::util::Monitor, edge: Edge, deep: i32) -> bool {
    let s = strip_rect(m, edge, deep);
    deep > 0
        && match edge {
            Edge::Bottom => work.3 > s.top,
            Edge::Top => work.1 < s.bottom,
            Edge::Left => work.0 < s.right,
            Edge::Right => work.2 > s.left,
        }
}

/// Current work area of `monitor` as `(left, top, right, bottom)`.
pub fn work_area(monitor: isize) -> Option<(i32, i32, i32, i32)> {
    let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    unsafe { GetMonitorInfoW(HMONITOR(monitor as _), &mut info).as_bool() }.then(|| {
        let r = info.rcWork;
        (r.left, r.top, r.right, r.bottom)
    })
}

/// Reserves a strip along the screen edge, so maximised windows do not go under the bar.
pub struct Strip {
    hwnd: isize,
    /// Without Explorer nobody keeps count of strips: the monitor whose work area we have changed ourselves.
    own: std::cell::Cell<Option<RECT>>,
    /// Explorer allows a window one strip. So there is one nobody sees for each of the other edges, if they are to have a gap.
    sides: std::cell::RefCell<Vec<isize>>,
}
/// Those there are, for when the program ends without coming to drop them.
static STRIPS: std::sync::Mutex<Vec<(isize, Option<RECT>)>> = std::sync::Mutex::new(vec![]);
fn strips(f: impl FnOnce(&mut Vec<(isize, Option<RECT>)>)) {
    // One that panics while it is at this must not wait for itself.
    match STRIPS.try_lock() {
        Ok(mut s) => f(&mut s),
        Err(std::sync::TryLockError::Poisoned(e)) => f(&mut e.into_inner()),
        Err(_) => {}
    }
}
/// Give back what all of them take from the screens.
pub fn give_strips() {
    let mut all = vec![];
    strips(|s| all = std::mem::take(s));
    all.into_iter().for_each(|(h, own)| free(h, own));
}
fn free(h: isize, own: Option<RECT>) {
    if crate::shell::active() {
        if let Some(all) = own {
            ask(move || crate::shell::work_area(all));
        }
        return;
    }
    ask(move || {
        unsafe { SHAppBarMessage(ABM_REMOVE, &mut data(crate::util::hwnd(h))) };
    });
}
impl Strip {
    pub fn new(hwnd: isize, message: u32) -> Strip {
        strips(|s| s.push((hwnd, None)));
        if crate::shell::active() {
            return Strip { hwnd, own: Default::default(), sides: Default::default() };
        }
        ask(move || {
            let mut d = data(crate::util::hwnd(hwnd));
            d.uCallbackMessage = message;
            unsafe { SHAppBarMessage(ABM_NEW, &mut d) };
        });
        Strip { hwnd, own: Default::default(), sides: Default::default() }
    }
    /// `gap`: how much is kept free at the other edges.
    pub fn set(&self, m: &crate::util::Monitor, edge: Edge, deep: i32, gap: i32) {
        let rc = strip_rect(m, edge, deep);
        if crate::shell::active() {
            let all = whole(m);
            self.own.set(Some(all));
            strips(|s| s.iter_mut().filter(|s| s.0 == self.hwnd).for_each(|s| s.1 = Some(all)));
            let others = EDGES.iter().filter(|e| **e != edge).map(|e| (*e, strip_rect(m, *e, gap))).collect::<Vec<_>>();
            let left = others.into_iter().fold(without(all, rc, edge), |r, (e, s)| without(r, s, e));
            return ask(move || crate::shell::work_area(left));
        }
        self.at(self.hwnd, edge, rc);
        let mut sides = self.sides.borrow_mut();
        if gap <= 0 {
            return sides.drain(..).for_each(drop_side);
        }
        if sides.is_empty() {
            sides.extend((0..EDGES.len() - 1).filter_map(|_| side()));
        }
        for (h, e) in sides.iter().zip(EDGES.iter().filter(|e| **e != edge)) {
            self.at(*h, *e, strip_rect(m, *e, gap));
        }
    }
    fn at(&self, hwnd: isize, edge: Edge, rc: RECT) {
        let edge = match edge {
            Edge::Bottom => ABE_BOTTOM,
            Edge::Top => ABE_TOP,
            Edge::Left => ABE_LEFT,
            Edge::Right => ABE_RIGHT,
        };
        ask(move || {
            let mut d = data(crate::util::hwnd(hwnd));
            d.uEdge = edge;
            d.rc = rc;
            // No ABM_QUERYPOS: the bar's place is fixed, only the reservation matters.
            unsafe { SHAppBarMessage(ABM_SETPOS, &mut d) };
        });
    }
}
/// A window that is never shown and only stands for a strip.
fn side() -> Option<isize> {
    let h = unsafe { CreateWindowExW(WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, w!("STATIC"), None, WS_POPUP, 0, 0, 0, 0, None, None, None, None) }.ok()?.0 as isize;
    strips(|s| s.push((h, None)));
    ask(move || {
        unsafe { SHAppBarMessage(ABM_NEW, &mut data(crate::util::hwnd(h))) };
    });
    Some(h)
}
fn drop_side(h: isize) {
    strips(|s| s.retain(|s| s.0 != h));
    free(h, None);
    // Only once Explorer has let go of it, and by the thread it belongs to.
    ask(move || {
        let _ = unsafe { PostMessageW(Some(crate::util::hwnd(h)), WM_CLOSE, WPARAM(0), LPARAM(0)) };
    });
}
/// What a strip leaves of its monitor, or of what others have left of it.
fn without(all: RECT, strip: RECT, edge: Edge) -> RECT {
    match edge {
        Edge::Bottom => RECT { bottom: strip.top, ..all },
        Edge::Top => RECT { top: strip.bottom, ..all },
        Edge::Left => RECT { left: strip.right, ..all },
        Edge::Right => RECT { right: strip.left, ..all },
    }
}
impl Drop for Strip {
    fn drop(&mut self) {
        strips(|s| s.retain(|s| s.0 != self.hwnd));
        free(self.hwnd, self.own.get());
        self.sides.borrow_mut().drain(..).for_each(drop_side);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "shows the real desktop twice, run with Smooth replacing the taskbar"]
    fn show_desktop_minimizes_and_restores_a_window() {
        unsafe {
            let h = CreateWindowExW(WS_EX_APPWINDOW, w!("STATIC"), w!("Smooth test"), WS_OVERLAPPEDWINDOW | WS_VISIBLE, 80, 80, 240, 100, None, None, None, None).unwrap();
            let settle = || {
                let until = Instant::now() + Duration::from_millis(800);
                while Instant::now() < until {
                    let mut msg = MSG::default();
                    while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                        DispatchMessageW(&msg);
                    }
                    std::thread::sleep(Duration::from_millis(10));
                }
            };
            settle();
            for minimized in [true, false] {
                assert!(toggle_desktop());
                settle();
                assert_eq!(IsIconic(h).as_bool(), minimized);
            }
            DestroyWindow(h).unwrap();
        }
    }

    #[test]
    fn nobody_waits_for_explorer_where_there_is_none() {
        assert!(ready(true, true, || false));
        assert!(!ready(false, true, || true), "our bar first");
        assert!(!ready(true, false, || false) && ready(true, false, || true));
    }

    #[test]
    fn waiting_for_explorer_ends() {
        let since = Instant::now();
        assert!(!after_explorer(Duration::from_secs(9), || false));
        // there or not: no longer than that
        assert!(after_explorer(Duration::from_millis(200), || true));
        assert!(since.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn strip_rect_and_work_area_check_every_edge() {
        let m = crate::util::Monitor { id: 1, name: String::new(), x: -1920, y: 120, w: 1920, h: 1200, scale: 1.0, primary: false };
        let bottom = strip_rect(&m, Edge::Bottom, 60);
        assert_eq!((bottom.left, bottom.top, bottom.right, bottom.bottom), (-1920, 1260, 0, 1320));
        let top = strip_rect(&m, Edge::Top, 60);
        assert_eq!((top.left, top.top, top.right, top.bottom), (-1920, 120, 0, 180));

        for (edge, left) in [(Edge::Top, (-1920, 180, 0, 1320)), (Edge::Bottom, (-1920, 120, 0, 1260)), (Edge::Left, (-1860, 120, 0, 1320)), (Edge::Right, (-1920, 120, -60, 1320))] {
            let w = without(whole(&m), strip_rect(&m, edge, 60), edge);
            assert_eq!((w.left, w.top, w.right, w.bottom), left);
            assert!(strip_uncovered((-1920, 120, 0, 1320), &m, edge, 60) && !strip_uncovered(left, &m, edge, 60));
        }
        // With a gap on every side.
        let r = EDGES.iter().fold(whole(&m), |r, e| without(r, strip_rect(&m, *e, if *e == Edge::Bottom { 60 } else { 8 }), *e));
        assert_eq!((r.left, r.top, r.right, r.bottom), (-1912, 128, -8, 1260));
        assert!(!uncovered((-1912, 128, -8, 1260), &m, Edge::Bottom, 60, 8) && uncovered((-1920, 120, 0, 1260), &m, Edge::Bottom, 60, 8));
        assert!(!uncovered((-1920, 120, 0, 1260), &m, Edge::Bottom, 60, 0));
        // Full monitor work area leaves the strip uncovered.
        assert!(strip_uncovered((-1920, 120, 0, 1320), &m, Edge::Bottom, 60));
        assert!(strip_uncovered((-1920, 120, 0, 1320), &m, Edge::Top, 60));
        // Exact reservation or extra space reserved by another bar is covered.
        assert!(!strip_uncovered((-1920, 120, 0, 1260), &m, Edge::Bottom, 60));
        assert!(!strip_uncovered((-1920, 120, 0, 1200), &m, Edge::Bottom, 60));
        assert!(!strip_uncovered((-1920, 180, 0, 1320), &m, Edge::Top, 60));
        assert!(!strip_uncovered((-1920, 220, 0, 1320), &m, Edge::Top, 60));
        assert!(!strip_uncovered((-1920, 120, 0, 1320), &m, Edge::Bottom, 0));
    }
    #[test]
    #[ignore = "takes a gap from the real work area of the last screen, for half a second"]
    fn a_gap_on_every_side_comes_and_goes() {
        let m = crate::util::monitors().pop().unwrap();
        let was = work_area(m.id).unwrap();
        let (deep, all) = (m.y + m.h - was.3, whole(&m));
        let strip = Strip::new(0, 0);
        for (gap, left) in [(8, (all.left + 8, all.top + 8, all.right - 8, was.3)), (0, (all.left, all.top, all.right, was.3))] {
            strip.set(&m, Edge::Bottom, deep, gap);
            finish(Duration::from_secs(5));
            std::thread::sleep(Duration::from_millis(250));
            println!("gap {gap}: {:?}", work_area(m.id));
            let is = work_area(m.id).unwrap();
            if is != left {
                eprintln!("expected {left:?}");
            }
            assert!(!uncovered(is, &m, Edge::Bottom, deep, gap));
        }
        drop(strip);
        finish(Duration::from_secs(5));
        if crate::shell::active() {
            crate::shell::work_area(RECT { left: was.0, top: was.1, right: was.2, bottom: was.3 });
        }
        println!("was {was:?}, is {:?}", work_area(m.id));
    }
    #[test]
    #[ignore = "opens a window of Windows for a moment"]
    fn the_run_window_comes_to_the_front() {
        assert!(run_dialog());
        std::thread::sleep(Duration::from_millis(200));
        unsafe {
            let h = GetForegroundWindow();
            let mut name = [0; 20];
            let n = GetClassNameW(h, &mut name) as usize;
            assert_eq!(String::from_utf16_lossy(&name[..n]), "#32770");
            PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0)).unwrap();
        }
    }
    #[test]
    fn nobody_waits_for_an_explorer_that_does_not_answer() {
        let (tx, rx) = channel::<()>();
        let (done, order) = channel();
        let first = done.clone();
        ask(move || {
            let _ = rx.recv();
            let _ = first.send(1);
        });
        ask(move || {
            let _ = done.send(2);
        });
        assert!(!finish(Duration::from_millis(30)), "it is still busy, and we go on");
        drop(tx);
        assert!(finish(Duration::from_secs(5)));
        assert_eq!(order.iter().collect::<Vec<_>>(), [1, 2]);
    }
}
