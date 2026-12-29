//! Opening files, and what the player says while they play.
use super::engine::{Engine, State, Trouble};
use super::layout::{layout, show_controls};
use super::playlist::{after_end, cue_at, folder_of, is_media, is_subtitles, is_video, m3u, neighbour, srt, tick_repaints};
use super::state::*;
use crate::gui::*;
use std::path::{Path, PathBuf};
use windows_sys::Win32::Graphics::Gdi::InvalidateRect;
use winrust_common::t;

const TIMER: usize = 1;

/// The clock runs only while there is something to follow: a file that plays, or a pointer in full screen.
pub(super) fn arm(h: HWND) {
    unsafe { SetTimer(h, TIMER, 250, None) };
}

pub(super) fn title() -> &'static str {
    t!("Плеер", "Player", ar: "المشغّل", zh: "播放器", tw: "媒體播放器", uk: "Плеєр", es: "Reproductor", fr: "Lecteur", de: "Player", tr: "Oynatıcı", pl: "Odtwarzacz")
}

pub(super) fn open(h: HWND, track: Track) {
    let p = &track.path;
    if let Some(old) = PLAYER.take() {
        old.close();
        super::wndproc::new_screen(h);
    }
    let screen = SCREEN_HWND.get() as HWND;
    SUBS.set(vec![]);
    SUB_LINE.with_borrow_mut(String::clear);
    let new = Engine::open(p, screen, h);
    for c in [&PLAYED, &PLAYING, &FAILED] {
        c.set(false);
    }
    POS.set(0);
    DUR.set(0);
    PROG.set(0.0);
    DELAY.set(0);
    set_current(&track);
    if CURRENT.get().is_none() {
        set_list(folder_of(p));
    }
    let kind = if is_video(p) {
        ScreenKind::Video
    } else {
        let name = p.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let total = LIST.with_borrow(Vec::len);
        let ext = p.extension().map(|e| e.to_string_lossy().to_uppercase()).unwrap_or_default();
        let sub = if total > 1 { format!("{} / {}", CURRENT.get().unwrap_or(0) + 1, total) } else { ext };
        ScreenKind::Audio(name, sub)
    };
    SCREEN.set(if new.is_ok() { kind } else { ScreenKind::Empty });
    set_text(h, &format!("{} — {}", p.file_name().unwrap_or_default().to_string_lossy(), title()));
    match new {
        Ok(e) => {
            e.volume(volume());
            if RATE.get() != 1.0 {
                e.rate(RATE.get());
            }
            PLAYER.set(Some(e));
            FRESH.set(true);
            PLAYING.set(true);
            own_subs(&p.with_extension("srt"));
            arm(h);
        }
        Err(e) => failed(h, &e),
    }
    layout(h);
    unsafe { InvalidateRect(screen, std::ptr::null(), 0) };
}

/// Says it once, and offers VLC where it is installed. The box comes after what is going on now: the window may not even be
/// there yet.
fn failed(h: HWND, why: &str) {
    if FAILED.replace(true) {
        return;
    }
    if unsafe { IsWindowVisible(h) } == 0 {
        FAILED.set(false);
        unsafe { PostMessageW(h, super::engine::NEWS, 0, 0) };
        return;
    }
    let name = current_file().and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned())).unwrap_or_default();
    let text = format!("{name}\n\n{}", if why.is_empty() { "Windows cannot play this file." } else { why });
    if vlc().is_none() {
        info(h, &text);
    } else if msg_box(h, &format!("{text}\n\nOpen it in VLC instead?"), MB_OKCANCEL | MB_ICONINFORMATION) == IDOK {
        in_vlc(h);
    }
}

/// VLC, for what Windows does not know. Only what an administrator has installed.
pub(super) fn vlc() -> Option<PathBuf> {
    let exe = PathBuf::from(winrust_common::reg::get_text(r"HKLM\SOFTWARE\VideoLAN\VLC", "InstallDir")?).join("vlc.exe");
    exe.is_file().then_some(exe)
}

pub(super) fn open_row(h: HWND, i: usize) {
    if let Some(track) = Track::row(i) {
        open(h, track);
    }
}

pub(super) fn step(h: HWND, by: isize) {
    let Some(cur) = CURRENT.get() else { return };
    if let Some(next) = neighbour(LIST.with_borrow(Vec::len), cur, by) {
        open_row(h, next);
    }
}

pub(super) fn read_text(p: &Path) -> Option<String> {
    let small = std::fs::metadata(p).is_ok_and(|m| m.len() < 4 << 20);
    small.then(|| std::fs::read(p).ok()).flatten().and_then(|b| crate::notepad::decode(&b)).map(|d| d.0)
}

/// The player of Windows has none: we show them below the picture.
fn own_subs(p: &Path) -> bool {
    SUBS.set(read_text(p).map(|t| srt(&t)).unwrap_or_default());
    SUB_LINE.with_borrow_mut(String::clear);
    !SUBS.with_borrow(Vec::is_empty)
}

pub(super) fn load_subs(h: HWND, p: &Path) -> bool {
    let some = own_subs(p);
    layout(h);
    some
}

pub(super) fn no_subs(h: HWND) {
    SUBS.set(vec![]);
    SUB_LINE.with_borrow_mut(String::clear);
    layout(h);
}

/// By so many milliseconds, 0 = back on time.
pub(super) fn delay_subs(h: HWND, by: i64) {
    if !SUBS.with_borrow(Vec::is_empty) {
        DELAY.set(if by == 0 { 0 } else { DELAY.get() + by });
        arm(h);
    }
}

pub(super) fn pick(h: HWND) {
    if let Some(p) = open_file(h, &filter()) {
        open_all(h, vec![p]);
    }
}

/// The same file in VLC itself.
pub(super) fn in_vlc(h: HWND) {
    let (Some(vlc), Some(p)) = (vlc(), current_file()) else { return };
    if PLAYING.get() {
        toggle(h);
    }
    let _ = std::process::Command::new(vlc).arg(p).spawn();
}

/// Several files make a playlist of their own; one .m3u is read as a list; one file brings its folder.
pub(super) fn open_all(h: HWND, mut files: Vec<PathBuf>) {
    // subtitles dropped on a film belong to it
    if files.len() == 1 && is_subtitles(&files[0]) && PLAYER.with_borrow(Option::is_some) {
        load_subs(h, &files[0]);
        return;
    }
    if files.len() > 1 {
        files.retain(|f| is_media(f)); // a whole album comes with its cover and texts
        if files.is_empty() {
            return;
        }
    }
    let list = files.len() == 1 && files[0].extension().is_some_and(|e| e.eq_ignore_ascii_case("m3u") || e.eq_ignore_ascii_case("m3u8"));
    if list {
        let dir = files[0].parent().map(Path::to_path_buf).unwrap_or_default();
        files = read_text(&files[0]).map(|t| m3u(&t, &dir)).unwrap_or_default();
        files.retain(|f| is_media(f));
        if files.is_empty() {
            return info(h, "The list has no files");
        }
    } else if files.len() < 2 {
        set_list(vec![]);
        ALONE.set(files.first().is_some_and(|f| is_video(f)));
        if let Some(track) = files.pop().and_then(Track::file) {
            open(h, track);
        }
        return;
    }
    ALONE.set(false);
    set_list(files);
    open_row(h, 0);
}

pub(super) fn save_list(h: HWND) {
    let Some(mut to) = save_file(h, "", "*.m3u8|*.m3u8|") else { return };
    if to.extension().is_none() {
        to.set_extension("m3u8");
    }
    let body: String = LIST.with_borrow(|l| l.iter().map(|f| format!("{}\r\n", f.display())).collect());
    if let Err(e) = crate::notepad::write_atomic(&to, body.as_bytes()) {
        info(h, &format!("{}: {e}", to.display()));
    }
}

/// WM_COPYDATA's dwData: "play this" from a player that was just started.
const OPEN_MAGIC: usize = 0x534D_504C;

pub(super) fn open_request(h: HWND, lp: LPARAM) -> LRESULT {
    use windows_sys::Win32::System::DataExchange::COPYDATASTRUCT;
    let c = unsafe { &*(lp as *const COPYDATASTRUCT) };
    // with a question on the screen it cannot
    if c.dwData != OPEN_MAGIC || c.lpData.is_null() || unsafe { IsWindowEnabled(h) } == 0 {
        return 0;
    }
    let bytes = unsafe { std::slice::from_raw_parts(c.lpData as *const u8, c.cbData as usize) };
    let u: Vec<u16> = bytes.chunks_exact(2).map(|b| u16::from_le_bytes([b[0], b[1]])).collect();
    let path = from_w(&u);
    unsafe { ReplyMessage(1) }; // the other one need not wait for what the file brings, such as a question
    if !path.is_empty() {
        open_all(h, vec![path.into()]);
    }
    winrust_common::fg::force_restore(h);
    1
}

/// Gives the file to the player that is open. False = there is none that takes it.
pub(super) fn hand_over(p: Option<&Path>) -> bool {
    use windows_sys::Win32::System::DataExchange::COPYDATASTRUCT;
    let path = p.map(|p| std::path::absolute(p).unwrap_or(p.into()).to_string_lossy().into_owned()).unwrap_or_default();
    let text = w(&path);
    unsafe {
        let h = FindWindowW(w(super::CLASS).as_ptr(), std::ptr::null());
        if h.is_null() {
            return false;
        }
        let mut pid = 0;
        GetWindowThreadProcessId(h, &mut pid);
        AllowSetForegroundWindow(pid);
        let c = COPYDATASTRUCT { dwData: OPEN_MAGIC, cbData: (text.len() * 2) as u32, lpData: text.as_ptr() as *mut _ };
        let mut r = 0usize;
        SendMessageTimeoutW(h, WM_COPYDATA, 0, &c as *const _ as isize, SMTO_ABORTIFHUNG, 2000, &mut r) != 0 && r == 1
    }
}

pub(super) fn set_rate(rate: f32) {
    RATE.set(rate);
    if let Some(p) = player() {
        p.rate(rate);
    }
}

pub(super) fn toggle(h: HWND) {
    let Some(p) = player() else { return };
    if matches!(p.state(), State::Ended | State::Idle | State::Failed) {
        // from the beginning
        let track = CURRENT.get().and_then(Track::row).or_else(|| current_file().and_then(Track::file));
        if let Some(t) = track {
            open(h, t);
        }
        return;
    }
    // the button follows the click at once; the engine changes a little later and `tick` catches up
    let playing = PLAYING.get();
    p.pause(playing);
    PLAYING.set(!playing);
    PENDING.set(4);
    arm(h);
    redraw(h);
}

/// While a film plays, Windows neither turns the screen off nor goes to sleep. It holds for this thread until it is taken back.
fn keep_awake(on: bool) {
    use windows_sys::Win32::System::Power::{ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED, SetThreadExecutionState};
    if AWAKE.replace(on) != on {
        unsafe { SetThreadExecutionState(ES_CONTINUOUS | if on { ES_DISPLAY_REQUIRED | ES_SYSTEM_REQUIRED } else { 0 }) };
    }
}

/// The pointer at `now`: how many ticks it has rested there.
pub(super) fn rested((at, ticks): ((i32, i32), u32), now: (i32, i32)) -> ((i32, i32), u32) {
    (now, if at == now { ticks.saturating_add(1) } else { 0 })
}

/// In full screen a pointer that rests for 3 s goes away while something plays, and the controls with it; the next move
/// brings them back.
fn hide_resting_pointer(h: HWND) {
    let mut pt = POINT { x: 0, y: 0 };
    unsafe {
        GetCursorPos(&mut pt);
        let rest = rested(REST.get(), (pt.x, pt.y));
        REST.set(rest);
        if FULL.get().is_some() && PLAYING.get() && rest.1 >= 12 && UI.with_borrow(|u| u.drag.is_none() && u.hot == Part::None) {
            show_controls(h, false);
            if GetAncestor(WindowFromPoint(pt), GA_ROOT) == h {
                SetCursor(std::ptr::null_mut());
            }
        }
    }
}

/// The engine takes a file with nothing in it for one that is over.
pub(super) fn ended_in_nothing(state: State, pos: i64, len: i64) -> bool {
    state == State::Ended && pos == 0 && len == 0
}

pub(super) fn tick(h: HWND) {
    hide_resting_pointer(h);
    let Some(p) = player() else {
        keep_awake(false);
        if current_file().is_some() && SCREEN.with_borrow(|s| *s == ScreenKind::Empty) {
            failed(h, "");
        }
        if FULL.get().is_none() {
            unsafe { KillTimer(h, TIMER) };
        }
        return;
    };
    let state = p.state();
    let (pos, len) = p.time();
    let (pos, len) = (pos * (TICKS / 1000), len * (TICKS / 1000));
    let seek_drag = UI.with_borrow(|u| u.drag == Some(Part::Seek));
    let line = SUBS.with_borrow(|s| cue_at(s, pos, DELAY.get()));
    let sub_changed = SUB_LINE.with_borrow_mut(|cur| {
        let new = *cur != line;
        *cur = line;
        new
    });
    if !matches!(state, State::Ended | State::Idle | State::Failed) {
        POS.set(pos);
        DUR.set(len);
        if len > 0 && !seek_drag {
            PROG.set((pos as f64 / len as f64).clamp(0.0, 1.0) as f32);
        }
    }
    if state == State::Playing {
        PLAYED.set(true);
        if FRESH.take() {
            // some of it is only heard now that there is a sound to set it on
            p.volume(volume());
            if RATE.get() != 1.0 {
                p.rate(RATE.get());
            }
        }
    }
    if PENDING.get() > 0 {
        PENDING.set(PENDING.get() - 1);
    } else {
        PLAYING.set(matches!(state, State::Playing | State::Loading));
    }
    if !PLAYING.get() {
        show_controls(h, true);
    }
    keep_awake(PLAYING.get() && SCREEN.with_borrow(|s| *s == ScreenKind::Video));
    match p.trouble() {
        _ if state == State::Failed => {
            PLAYING.set(false);
            failed(h, "");
        }
        Trouble::Part => failed(h, "Windows can play only a part of this file: its picture or its sound is missing."),
        _ => {}
    }
    if ended_in_nothing(state, POS.get(), DUR.get()) {
        PLAYED.set(false);
        failed(h, "");
        return redraw(h);
    }
    if state == State::Ended && PLAYED.take() {
        let by = after_end(REPEAT.get(), CURRENT.get(), LIST.with_borrow(Vec::len), ALONE.get());
        match by {
            Some(0) => {
                if let Some(t) = CURRENT.get().and_then(Track::row).or_else(|| current_file().and_then(Track::file)) {
                    open(h, t);
                }
            }
            Some(by) => step(h, by),
            None => {
                PLAYING.set(false);
                POS.set(DUR.get());
                PROG.set(1.0);
                show_controls(h, true);
            }
        }
        return redraw(h);
    }
    if tick_repaints(SHOWN.get(), shown(), DUR.get(), sub_changed, false) {
        redraw(h);
    }
    if !PLAYING.get() && PENDING.get() == 0 && FULL.get().is_none() {
        unsafe { KillTimer(h, TIMER) }; // what changes next, the engine or a hand on the window tells
    }
}

pub(super) fn frac(r: &RECT, x: i32) -> f32 {
    let w = (r.right - r.left).max(1);
    ((x - r.left) as f32 / w as f32).clamp(0.0, 1.0)
}

/// The part of the track, 0..1, that is `seconds` after `pos`, not past the ends; None = nothing to seek in.
pub(super) fn moved(pos: i64, len: i64, seconds: i64) -> Option<f32> {
    (len > 0).then(|| ((pos + seconds * TICKS) as f32 / len as f32).clamp(0.0, 1.0))
}

pub(super) fn seek_by(h: HWND, seconds: i64) {
    if let Some(f) = moved(POS.get(), DUR.get(), seconds) {
        seek_to(f);
        redraw(h);
    }
}

pub(super) fn seek_to(f: f32) {
    let f = f.clamp(0.0, 1.0);
    PROG.set(f);
    let len = DUR.get();
    let to = (len as f64 * f as f64) as i64;
    POS.set(to);
    if let Some(p) = player().filter(|_| len > 0) {
        p.seek(to / (TICKS / 1000));
    }
}
