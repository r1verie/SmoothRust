//! The screen recorder, from WinRust's topbar: a part of the screen into an MP4 file. It runs in a process of its own, only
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

/// Records the screen under the pointer, or with `area` what the user drags over, into a new file in `folder`.
/// Says `started`, and at the end `cancelled`, `failed` and why, or `done`: file, width, height, whether the microphone
/// was missing, and why it ended if nobody stopped it.
pub fn run(area: bool, sixty: bool, computer: bool, mic: bool, folder: &Path) {
    let how = How { fps: if sixty { 60 } else { 30 }, sound: Sound { computer, mic } };
    unsafe {
        MAIN.store(windows_sys::Win32::System::Threading::GetCurrentThreadId(), Relaxed);
        thread::spawn(listen);
        let soon = area.then(|| thread::spawn(|| capture::get_ready()));
        let at = if area { pick::area() } else { pick::here() };
        _ = soon.map(|s| s.join());
        let Some(r) = at.filter(|_| !STOP.load(Relaxed)) else { return say("cancelled") };
        match session(r, how, folder) {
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

fn new_file(folder: &Path) -> Result<PathBuf, String> {
    std::fs::create_dir_all(folder).map_err(|e| e.to_string())?;
    let mut t: SYSTEMTIME = unsafe { zeroed() };
    unsafe { windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut t) };
    let stem = format!("{} {:04}-{:02}-{:02} {:02}-{:02}-{:02}", t!("Запись", "Recording"), t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond);
    (1..).map(|n| folder.join(if n == 1 { format!("{stem}.mp4") } else { format!("{stem} ({n}).mp4") })).find(|p| !p.exists()).ok_or_else(String::new)
}

unsafe fn session(r: Rt, how: How, folder: &Path) -> Result<(PathBuf, Option<String>), String> {
    let path = new_file(folder)?;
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
