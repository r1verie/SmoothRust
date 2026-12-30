//! The snipping tool: a picture of a part of the screen, or a film of it. The recorder is from WinRust's topbar. It runs in a process of its own, only
//! while it records: the encoder brings the drivers of every graphics card with it, and with the process they are gone.
//! The bar tells it what to do on its standard input (`pause`, `go`, `stop`) and reads on its output how it is getting on.
//! When the bar goes away the input ends, and the recording is finished like after `stop`.
#![allow(unsafe_op_in_unsafe_fn)]
use std::io::{BufRead, Write};
use std::mem::{size_of, zeroed};
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU32, Ordering::Relaxed};
use std::thread;
use std::time::{Duration, Instant};
use windows::Win32::System::Com::CoInitializeEx;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::Power::{ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED, SetThreadExecutionState};
use windows_sys::Win32::UI::HiDpi::SetThreadDpiAwarenessContext;
use windows_sys::Win32::UI::WindowsAndMessaging::*;
use winrust_common::t;

mod capture;
mod frame;
mod gpu;
mod mp4;
mod pick;
mod plan;
mod sound;
mod still;
use capture::capture;
use plan::Rt;
use sound::Sound;

static STOP: AtomicBool = AtomicBool::new(false);
static PAUSED: AtomicBool = AtomicBool::new(false);
static TIME: AtomicI64 = AtomicI64::new(0); // length so far, 100 ns
static NO_MIC: AtomicBool = AtomicBool::new(false); // the microphone was wanted and never opened
static MAIN: AtomicU32 = AtomicU32::new(0); // the thread with the windows

/// What the user chose.
#[derive(Clone, Copy)]
struct How {
    fps: i64,
    sound: Sound,
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

/// A line for whoever started us. They may be gone.
fn say(line: &str) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{line}").and_then(|()| out.flush());
}

/// What is wanted.
pub struct Want {
    /// The user chooses what; else it is a film of the screen under the pointer.
    pub choose: bool,
    /// Begin with the choice of a picture.
    pub picture: bool,
    /// A film may be chosen too.
    pub film: bool,
    pub sixty: bool,
    pub computer: bool,
    pub mic: bool,
    /// Let a panel of ours go away first.
    pub wait: Duration,
    pub films: PathBuf,
    pub pictures: PathBuf,
}
/// Writes a picture: where to, its width and height, and its pixels.
pub type Save = fn(&Path, u32, u32, Vec<u8>) -> Result<(), String>;

/// Takes a picture or records, into a new file. Says `shot` and the file, or `filming` once an area is chosen and
/// `started`. At the end it says `cancelled`, `failed` and why, or `done`: file, width, height, whether the microphone
/// was missing, and why it ended if nobody stopped it.
pub fn run(want: &Want, save: Save) {
    let how = How { fps: if want.sixty { 60 } else { 30 }, sound: Sound { computer: want.computer, mic: want.mic } };
    unsafe {
        MAIN.store(windows_sys::Win32::System::Threading::GetCurrentThreadId(), Relaxed);
        thread::spawn(listen);
        SetThreadDpiAwarenessContext(-4isize as _); // real pixels of every screen
        thread::sleep(want.wait);
        let at = if want.choose { pick::area(want.picture, want.film) } else { pick::here().map(pick::Choice::Film) };
        let r = match at.filter(|_| !STOP.load(Relaxed)) {
            None => return say("cancelled"),
            Some(pick::Choice::Picture(r, still)) => {
                let _ = CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
                let (w, h, px) = still.cut(r);
                let done = new_file(&want.pictures, t!("Снимок экрана", "Screenshot"), "png").and_then(|p| save(&p, w, h, px).map(|()| p));
                return match done {
                    Ok(p) => say(&format!("shot\t{}", p.display())),
                    Err(why) => say(&format!("failed\t{}", why.trim())),
                };
            }
            Some(pick::Choice::Film(r)) => r,
        };
        say("filming");
        match session(r, how, &want.films) {
            Ok((file, why)) => {
                let (w, h) = plan::video_size(r.2 - r.0, r.3 - r.1);
                say(&format!("done\t{}\t{w}\t{h}\t{}\t{}", file.display(), NO_MIC.load(Relaxed) as u8, why.unwrap_or_default().trim()));
            }
            Err(why) => say(&format!("failed\t{}", why.trim())),
        }
    }
}

/// What the bar asks for, until it is gone.
fn listen() {
    for line in std::io::stdin().lock().lines().map_while(Result::ok) {
        match line.trim() {
            "pause" => PAUSED.store(true, Relaxed),
            "go" => PAUSED.store(false, Relaxed),
            "stop" => break,
            _ => {}
        }
    }
    STOP.store(true, Relaxed);
    // wakes the one who waits for the pointer
    unsafe { PostThreadMessageW(MAIN.load(Relaxed), WM_NULL, 0, 0) };
}

fn new_file(folder: &Path, what: &str, ext: &str) -> Result<PathBuf, String> {
    std::fs::create_dir_all(folder).map_err(|e| e.to_string())?;
    let mut t: SYSTEMTIME = unsafe { zeroed() };
    unsafe { windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut t) };
    let stem = format!("{what} {:04}-{:02}-{:02} {:02}-{:02}-{:02}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond);
    (1..).map(|n| folder.join(if n == 1 { format!("{stem}.{ext}") } else { format!("{stem} ({n}).{ext}") })).find(|p| !p.exists()).ok_or_else(String::new)
}

unsafe fn session(r: Rt, how: How, folder: &Path) -> Result<(PathBuf, Option<String>), String> {
    let path = new_file(folder, t!("Запись", "Recording"), "mp4")?;
    let _frame = frame::Frame::around(r);
    let host = frame::host();
    let (file, to) = (path.clone(), host as isize);
    let worker = thread::spawn(move || {
        let result = capture(r, how, &file, &STOP, true);
        PostMessageW(to as HWND, frame::OVER, 0, 0);
        result
    });
    if !host.is_null() {
        let mut m: MSG = zeroed();
        while GetMessageW(&mut m, null_mut(), 0, 0) > 0 {
            DispatchMessageW(&m);
        }
    }
    let why = worker.join().unwrap_or_else(|_| Err(String::new()))?;
    Ok((path, why))
}

#[cfg(test)]
mod tests;
