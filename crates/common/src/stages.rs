//! How long each part of coming up took, in one line of the log of the shell: right after the computer was switched on
//! everything is slow, and nobody can watch then.
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use windows_sys::Win32::Foundation::FILETIME;
use windows_sys::Win32::System::SystemInformation::GetSystemTimePreciseAsFileTime;
use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};

static SEEN: Mutex<Vec<(&str, u64)>> = Mutex::new(vec![]);

/// Milliseconds since Windows began to make this process, the loading of its libraries included.
pub fn since_start() -> u64 {
    let zero = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
    let (mut made, mut now, mut other) = (zero, zero, [zero; 3]);
    let [a, b, c] = &mut other;
    unsafe {
        if GetProcessTimes(GetCurrentProcess(), &mut made, a, b, c) == 0 {
            return 0;
        }
        GetSystemTimePreciseAsFileTime(&mut now);
    }
    let whole = |t: FILETIME| (t.dwHighDateTime as u64) << 32 | t.dwLowDateTime as u64;
    whole(now).saturating_sub(whole(made)) / 10_000
}
/// This has just been done.
pub fn done(what: &'static str) {
    if let Ok(mut s) = SEEN.lock() {
        s.push((what, since_start()));
    }
}
/// What was done and when, and it is forgotten.
pub fn line() -> String {
    let s = SEEN.lock().map(|mut s| std::mem::take(&mut *s)).unwrap_or_default();
    s.iter().map(|(what, at)| format!("{what} {at}")).collect::<Vec<_>>().join(", ")
}
static LOG: OnceLock<PathBuf> = OnceLock::new();
/// Where `tell` writes.
pub fn keep(log: PathBuf) {
    let _ = LOG.set(log);
}
/// Everything until now, if anybody wants to know.
pub fn tell(who: &str) {
    if let Some(log) = LOG.get() {
        note(log, &format!("{who}: {}", line()));
    }
}
/// A line at the end of the log, which never grows much.
pub fn note(log: &Path, what: &str) {
    use std::io::Write;
    if std::fs::metadata(log).is_ok_and(|m| m.len() > 64 * 1024) {
        let _ = std::fs::remove_file(log);
    }
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(log) {
        // One write, or two processes would mix their lines.
        let _ = f.write_all(format!("{what}\n").as_bytes());
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn stages_come_in_order_and_once() {
        super::done("a");
        super::done("b");
        let l = super::line();
        assert!(l.starts_with("a ") && l.contains(", b ") && super::line().is_empty(), "{l}");
    }
}
