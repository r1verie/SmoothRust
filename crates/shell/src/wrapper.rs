//! The shell of Windows in permanent mode: a small process that starts the bar and the desktop and waits for them.
//! It runs from a copy that only an administrator can change. As long as all goes well it does nothing at all; if the bar
//! does not come up or ends in a way it should not, or if somebody holds left Shift and left Ctrl while signing in,
//! everything is undone and Explorer takes over (`permanent.rs`). The same happens for the keys in `safety.rs` at any later
//! time, in Safe Mode, and when nobody has said at the first sign-in that all is well.
use crate::{guard, install, intercept, parts, permanent, safety, win};
use smooth_core::i18n::{own, tr};
use smooth_platform::{shell, util};
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};
use winrust_common::stages;
use windows::core::HSTRING;
use windows::Win32::Foundation::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LCONTROL, VK_LSHIFT};
use windows::Win32::UI::WindowsAndMessaging::*;

/// To try all of this on a desktop of its own, next to the one in use: nothing of Windows is touched then, and nothing
/// else is started or ended. Never in a program that is given to anybody.
const DRY: bool = cfg!(feature = "dry");

/// Windows starts its shell again when it ends, whatever that is by then; but not when it ends with this. (Explorer does
/// the same when it is told to go.)
const DONE: i32 = 1;

/// How long the bar may take to come up. Right after the computer was switched on everything is slow.
const PATIENCE: Duration = Duration::from_secs(60);
/// The keys that undo it all count for this long.
const KEYS: Duration = Duration::from_secs(6);
/// After an update another copy takes over, which first waits for the one before to end.
const HANDOVER: Duration = Duration::from_secs(50);

struct Process(HANDLE);
impl Drop for Process {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(self.0) };
    }
}
impl Process {
    fn start(exe: &Path, args: &[&str]) -> Option<Self> {
        use std::os::windows::io::IntoRawHandle;
        let p = safety::unless_leaving(|| Command::new(exe).args(args).creation_flags(CREATE_NEW_PROCESS_GROUP.0 | DETACHED_PROCESS.0).spawn()).ok()?;
        Some(Self(HANDLE(p.into_raw_handle() as _)))
    }
    fn open(pid: u32) -> Option<Self> {
        unsafe { OpenProcess(PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_TERMINATE, false, pid) }.ok().map(Self)
    }
    fn id(&self) -> u32 {
        unsafe { GetProcessId(self.0) }
    }
    /// What it ended with, if it has ended.
    fn ended(&self) -> Option<u32> {
        let mut code = 0;
        unsafe {
            if WaitForSingleObject(self.0, 0) != WAIT_OBJECT_0 {
                return None;
            }
            let _ = GetExitCodeProcess(self.0, &mut code);
        }
        Some(code)
    }
    fn end(&self) {
        unsafe {
            let _ = TerminateProcess(self.0, 1);
            WaitForSingleObject(self.0, 3000);
        }
    }
}

/// Not more than `most` times in `time`.
struct Tries {
    at: Vec<Instant>,
    most: usize,
    time: Duration,
}
impl Tries {
    fn new(most: usize, time: Duration) -> Self {
        Self { at: vec![], most, time }
    }
    fn again(&mut self, now: Instant) -> bool {
        self.at.retain(|t| now - *t < self.time);
        self.at.push(now);
        self.at.len() <= self.most
    }
}

fn held() -> bool {
    [VK_LSHIFT, VK_LCONTROL].into_iter().all(|k| unsafe { GetAsyncKeyState(k.0 as i32) } < 0)
}
pub fn log() -> std::path::PathBuf {
    util::data_dir().join("shell.log")
}
pub fn note(what: &str) {
    stages::note(&log(), &format!("{} {what}", util::local_now()));
}

/// Windows starts us here at every sign-in.
pub fn be() {
    // Started by hand next to a desktop that is there: nothing to do.
    let there = unsafe { GetShellWindow() };
    if !there.is_invalid() || !shell::claim() {
        std::process::exit(DONE);
    }
    let _ = std::fs::create_dir_all(util::data_dir());
    note("start");
    // Before anything that can go wrong.
    safety::listen(|| leave(Why::Keys));
    leave(run())
}
/// Ends this process, and with it our time as the shell. Whoever comes first says why.
fn leave(why: Why) -> ! {
    safety::leaving();
    note(&format!("back to Explorer: {why:?}"));
    back(why);
    std::process::exit(DONE)
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Why {
    Keys,
    /// The question whether to keep it was answered with no.
    No,
    /// It was not answered the last time.
    Unanswered,
    /// Windows runs with only the most necessary.
    Safe,
    /// There is no program to run any more.
    Missing,
    /// It has not come up in time.
    Slow,
    /// It has ended with this.
    Ended(u32),
    Desktop,
    /// The session ends. Nothing is undone.
    Over,
}

/// Returns only when it must not go on.
fn run() -> Why {
    if held() {
        return Why::Keys;
    }
    if safety::safe_mode() {
        return Why::Safe;
    }
    let trial = permanent::trial();
    match trial {
        permanent::Trial::Unanswered => return Why::Unanswered,
        // Whatever comes now, a computer that has to be switched off for it has Explorer the next time.
        permanent::Trial::New => permanent::begun(),
        permanent::Trial::Kept => {}
    }
    let Some(exe) = (if DRY { std::env::current_exe().ok() } else { permanent::program() }) else { return Why::Missing };
    shell::hide_minimised();
    let began = Instant::now();
    // A clean exit following replacement of the installed binary is an
    // update. Count repeated exits of the same binary against the retry limit.
    let revision = || {
        let file = std::fs::metadata(&exe).ok()?;
        Some((file.modified().ok()?, file.len()))
    };
    let mut running = revision();
    let desktop = || Process::start(&exe, &[parts::FILES, "--desktop"]);
    let (Some(mut desk), Some(mut bar)) = (desktop(), Process::start(&exe, &[])) else { return Why::Missing };
    // After what is to be seen first.
    let mut host = store_apps();
    let mut told = false;
    const FROZEN: u32 = WAIT_TIMEOUT.0;
    loop {
        std::thread::sleep(Duration::from_millis(15));
        if began.elapsed() < KEYS && held() {
            desk.end();
            bar.end();
            return Why::Keys;
        }
        let up = win::up();
        if !told && (up || desk_there() || began.elapsed() > Duration::from_secs(5)) {
            told = true;
            shell::ready();
        }
        if up {
            break;
        }
        // It may give way to a copy that is quicker, but one must be there in the end.
        if let Some(code) = bar.ended().filter(|c| *c != 0) {
            return if over(code) { Why::Over } else { Why::Ended(code) };
        }
        if began.elapsed() > PATIENCE {
            bar.end();
            return Why::Slow;
        }
    }
    note(&format!("up after {} ms, {} ms after the shell was started", began.elapsed().as_millis(), stages::since_start()));
    if let Some(me) = std::env::current_exe().ok().filter(|_| !DRY) {
        let _ = Command::new(me).arg(crate::autostart::FLAG).creation_flags(DETACHED_PROCESS.0).spawn();
    }
    if trial == permanent::Trial::New {
        safety::question(|| leave(Why::No));
    }
    while began.elapsed() < KEYS {
        std::thread::sleep(Duration::from_millis(50));
        if held() {
            bar.end();
            return Why::Keys;
        }
    }
    // Holds almost nothing in memory while it waits.
    let _ = unsafe { SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX) };
    let minute = Duration::from_secs(60);
    let (mut bars, mut desks, mut hosts) = (Tries::new(3, minute * 10), Tries::new(3, minute), Tries::new(5, minute * 10));
    let (mut bar_pulse, mut desk_pulse) = (safety::Pulse::default(), safety::Pulse::default());
    loop {
        let all: Vec<HANDLE> = [Some(bar.0), Some(desk.0), host.as_ref().map(|h| h.0)].into_iter().flatten().collect();
        let which = unsafe { WaitForMultipleObjects(&all, false, safety::LOOK.as_millis() as u32) }.0;
        match which {
            0 => {
                let code = bar.ended().unwrap_or(0);
                if code != 0 {
                    // It was up and running: one crash is no reason to give up the whole desktop.
                    if over(code) {
                        return Why::Over;
                    }
                    if !bars.again(Instant::now()) {
                        return Why::Ended(code);
                    }
                    note(&format!("the bar has ended with {code:#x} and is started again"));
                    running = revision();
                    bar = match Process::start(&exe, &[]) {
                        Some(p) => p,
                        None => return Why::Missing,
                    };
                    continue;
                }
                // It was asked to end: for an update, or because Windows ends the session.
                let successor = next(HANDOVER);
                let current = revision();
                let updated = running.is_some() && current.is_some() && current != running;
                running = current;
                bar = match successor {
                    Some(p) => p,
                    None if over(0) => return Why::Over,
                    None if !updated && !bars.again(Instant::now()) => return Why::Ended(0),
                    None => match Process::start(&exe, &[]) {
                        Some(p) => p,
                        None => return Why::Missing,
                    },
                };
            }
            1 => {
                if over(desk.ended().unwrap_or(0)) {
                    return Why::Over;
                }
                if !desks.again(Instant::now()) {
                    return Why::Desktop;
                }
                note(&format!("the desktop has ended with {:#x} and is started again", desk.ended().unwrap_or(0)));
                desk = match desktop() {
                    Some(p) => p,
                    None => return Why::Missing,
                };
            }
            FROZEN if safety::asks_or_locked() => {}
            FROZEN => {
                // Ended here, they are started again above like after a crash.
                if bar_pulse.frozen(safety::answers(win::host_window(), bar.id())) {
                    note("the bar does not answer any more");
                    bar.end();
                }
                if desk_pulse.frozen(safety::answers(safety::desktop(), desk.id())) {
                    note("the desktop does not answer any more");
                    desk.end();
                }
            }
            2 if hosts.again(Instant::now()) => host = store_apps(),
            2 => host = None,
            _ => std::thread::sleep(Duration::from_secs(1)), // never seen; not in circles, whatever it is
        }
    }
}
/// The bar that takes over from the one that has just ended.
fn next(time: Duration) -> Option<Process> {
    let since = Instant::now();
    while since.elapsed() < time {
        if let Some(p) = win::owner().and_then(Process::open) {
            return Some(p);
        }
        // Nobody is on the way: the new version is started by the old file, which is there for as long.
        if since.elapsed() > Duration::from_secs(4) && !winrust_common::proc::list().iter().any(|(_, n)| n.to_lowercase().ends_with(".old.exe") && n.to_lowercase().starts_with("smooth")) {
            return None;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    None
}
/// Is Windows ending the session, and our programs with it? It ends us too, a moment later.
fn over(code: u32) -> bool {
    const BY_WINDOWS: [u32; 3] = [0x4001_0004, 0xC000_013A, 0xC000_026B];
    let ending = || unsafe { GetSystemMetrics(SM_SHUTTINGDOWN) } != 0;
    if BY_WINDOWS.contains(&code) || ending() {
        return true;
    }
    std::thread::sleep(Duration::from_secs(2));
    ending()
}
fn desk_there() -> bool {
    use windows::core::w;
    unsafe { FindWindowW(w!("Progman"), w!("rs-desktop")).is_ok_and(|h| IsWindowVisible(h).as_bool()) }
}

/// Settings and the apps of the Store live in a part of Windows that Explorer brings along. There is one without Explorer.
fn store_apps() -> Option<Process> {
    let exe = Path::new(&std::env::var_os("SystemRoot")?).join(r"System32\ShellAppRuntime.exe");
    if DRY || !exe.is_file() {
        return None;
    }
    // It would start the programs of the sign-in too.
    winrust_common::settings::suppress_runtime_run();
    Process::start(&exe, &[])
}

/// Undo everything, in the order that counts, and have Explorer take over.
fn back(why: Why) {
    if why == Why::Over {
        return;
    }
    if DRY {
        // Ours are ended as they would be, and that is all.
        let me = std::env::current_exe().ok().and_then(|e| Some(e.file_name()?.to_string_lossy().into_owned())).unwrap_or_default();
        winrust_common::proc::list().into_iter().filter(|(p, n)| *p != std::process::id() && n.eq_ignore_ascii_case(&me)).for_each(|(p, _)| winrust_common::proc::kill(p));
        return;
    }
    let clean = permanent::back();
    note(if clean { "undone" } else { "undone for this user; the rest needs an administrator" });
    for p in winrust_common::proc::list().into_iter().filter(|(p, n)| *p != std::process::id() && (ours(n) || n.eq_ignore_ascii_case("ShellAppRuntime.exe"))) {
        winrust_common::proc::kill(p.0);
    }
    shell::release();
    // Only now.
    if !(clean && winrust_common::proc::start_shell_explorer().is_ok()) {
        intercept::real("");
    }
    if matches!(why, Why::Keys | Why::No) {
        return;
    }
    for _ in 0..100 {
        if guard::shell_is_there() {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    smooth_core::i18n::set_language(util::system_look().language);
    let text = match why {
        Why::Unanswered => own("Nobody chose to keep SmoothRust as the desktop of Windows, so Windows Explorer is back. SmoothRust Shell is off."),
        Why::Safe => own("Windows runs in Safe Mode, so Windows Explorer is back. SmoothRust Shell is off. You can turn it on again in the settings of SmoothRust."),
        _ => tr("SmoothRust did not work as the desktop of Windows, so Windows Explorer is back. SmoothRust Shell is off."),
    };
    let _ = unsafe { MessageBoxW(None, &HSTRING::from(text), &HSTRING::from(smooth_core::APP), MB_OK | MB_ICONINFORMATION | MB_SETFOREGROUND) };
}

/// The program, under its name or the one it had before.
fn ours(name: &str) -> bool {
    let n = name.to_lowercase();
    ["smoothrust", "smooth-desktop"].iter().any(|o| n.starts_with(o))
}

/// Is this the copy that Windows starts as its shell?
pub fn is_me() -> bool {
    std::env::current_exe().is_ok_and(|e| e == install::protected("smooth-shell.exe"))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn not_in_circles() {
        let (mut t, now) = (Tries::new(2, Duration::from_secs(60)), Instant::now());
        assert!(t.again(now) && t.again(now) && !t.again(now));
        assert!(t.again(now + Duration::from_secs(61)));
    }
    #[test]
    fn both_names_are_ours() {
        assert!(ours("SmoothRust.exe") && ours("SmoothRust.old2.exe") && ours("smooth-desktop.exe"));
        assert!(!ours("smooth-shell.exe") && !ours("smooth-keys.exe") && !ours("explorer.exe"));
    }
    #[test]
    fn a_program_and_what_it_ends_with() {
        let p = Process::start(Path::new(r"C:\Windows\System32\cmd.exe"), &["/c", "exit 7"]).unwrap();
        unsafe { WaitForSingleObject(p.0, 5000) };
        assert_eq!(p.ended(), Some(7));
        assert!(over(0x4001_0004) && !is_me());
    }
}
