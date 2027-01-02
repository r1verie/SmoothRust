//! The first moments after signing in, in permanent mode: a dozen programs want to start with Windows, all at once.
//! Until they have, they stand behind what somebody uses. They get what is left of the processors, which is nearly all of
//! it, but never what the bar, the desktop or the window in front needs. Then all is as if we had not been here.
//!
//! The bar does it, not the process that starts them: that one is a copy that updates do not reach.
use crate::autostart::{load, times, FLAG};
use smooth_platform::{shell, util};
use std::collections::HashMap;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};
use winrust_common::proc;

const LOOK: Duration = Duration::from_millis(250);
/// The one that starts them is there by then, or there is none: the bar was only started again.
const WAIT: Duration = Duration::from_secs(12);
/// Nobody stays behind for longer than this after the last one was started.
const LONGEST: Duration = Duration::from_secs(30);
/// The computer has calmed down: so little of it is busy, for so many looks.
const CALM: (f64, u32) = (0.35, 8);

/// A process, if it is still the one it was.
struct Open(HANDLE);
impl Drop for Open {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(self.0) };
    }
}
fn open(pid: u32) -> Option<(Open, u64)> {
    unsafe {
        let p = Open(OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SET_INFORMATION, false, pid).ok()?);
        let [mut born, mut a, mut b, mut c] = [FILETIME::default(); 4];
        GetProcessTimes(p.0, &mut born, &mut a, &mut b, &mut c).ok()?;
        Some((p, (born.dwHighDateTime as u64) << 32 | born.dwLowDateTime as u64))
    }
}
fn change(pid: u32, born: Option<u64>, from: PROCESS_CREATION_FLAGS, to: PROCESS_CREATION_FLAGS) {
    let Some((p, b)) = open(pid) else { return };
    // One that has chosen its place itself keeps it.
    if born.is_none_or(|x| x == b) && unsafe { GetPriorityClass(p.0) } == from.0 {
        let _ = unsafe { SetPriorityClass(p.0, to) };
    }
}

/// Everything that `root` has started, and what that has started: when it was made, by number.
#[derive(Default)]
struct Family(HashMap<u32, (u64, String)>);
impl Family {
    /// Those that were not here yet. A parent may be gone by now, but its children still name it.
    fn grow(&mut self, all: &[(u32, u32, String)], root: u32, born: impl Fn(u32) -> Option<u64>) {
        loop {
            let new: Vec<_> = all.iter().filter(|(p, by, _)| *p != root && !self.0.contains_key(p) && (*by == root || self.0.contains_key(by))).collect();
            let was = self.0.len();
            for (p, by, name) in new {
                let Some(b) = born(*p) else { continue };
                // Numbers are used again: nobody is older than who has made him.
                if self.0.get(by).is_none_or(|x| x.0 <= b) {
                    self.0.insert(*p, (b, name.to_lowercase()));
                }
            }
            if self.0.len() == was {
                return;
            }
        }
    }
}

/// For as long as Windows is starting, the bar and the desktop come first.
pub fn hurry() {
    let me = |c| {
        let _ = unsafe { SetPriorityClass(GetCurrentProcess(), c) };
    };
    me(ABOVE_NORMAL_PRIORITY_CLASS);
    util::thread("hurry", move || {
        std::thread::sleep(Duration::from_secs(25));
        me(NORMAL_PRIORITY_CLASS);
    });
}

pub fn start() {
    if !shell::active() {
        return;
    }
    hurry();
    util::thread("gentle", run);
}
fn run() {
    let began = Instant::now();
    let starter = loop {
        let found = proc::tree().into_iter().find(|(p, _, n)| {
            let n = n.to_lowercase();
            (n == "smooth-shell.exe" || n == "smooth-desktop.exe") && proc::cmdline(*p).is_some_and(|l| l.contains(FLAG))
        });
        match found {
            Some(p) => break p.0,
            None if began.elapsed() > WAIT => return,
            None => std::thread::sleep(LOOK),
        }
    };
    let Some((held, _)) = open(starter) else { return };
    // Whoever is started by one of the lower class is in it too.
    let _ = unsafe { SetPriorityClass(held.0, BELOW_NORMAL_PRIORITY_CLASS) };
    let (mut family, mut gone, mut calm, mut then) = (Family::default(), None::<Instant>, 0, times());
    loop {
        family.grow(&proc::tree(), starter, |p| open(p).map(|o| o.1));
        // Somebody works with this one already.
        let mut front = 0;
        unsafe { GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut front)) };
        if let Some(name) = family.0.get(&front).map(|f| f.1.clone()) {
            for (p, (b, _)) in family.0.iter().filter(|(_, f)| f.1 == name) {
                change(*p, Some(*b), BELOW_NORMAL_PRIORITY_CLASS, NORMAL_PRIORITY_CLASS);
            }
        }
        if gone.is_none() && unsafe { WaitForSingleObject(held.0, 0) } != WAIT_TIMEOUT {
            gone = Some(Instant::now());
        }
        let now = times();
        let busy = then.zip(now).map_or(1.0, |(a, b)| load(a, b));
        then = now;
        calm = if busy < CALM.0 { calm + 1 } else { 0 };
        if gone.is_some_and(|g| calm >= CALM.1 || g.elapsed() > LONGEST) {
            break;
        }
        std::thread::sleep(LOOK);
    }
    for (p, (b, _)) in &family.0 {
        change(*p, Some(*b), BELOW_NORMAL_PRIORITY_CLASS, NORMAL_PRIORITY_CLASS);
    }
    crate::wrapper::note(&format!("{} processes of the sign-in, calm after {} ms", family.0.len(), began.elapsed().as_millis()));
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_family_and_nobody_else() {
        let all = [(2, 1, "a.exe"), (3, 2, "B.exe"), (4, 9, "x.exe"), (5, 3, "c.exe"), (6, 2, "old.exe")].map(|(p, by, n)| (p, by, n.to_string()));
        let mut f = Family::default();
        f.grow(&all, 1, |p| Some(if p == 6 { 1 } else { p as u64 * 10 }));
        let mut who: Vec<_> = f.0.keys().copied().collect();
        who.sort();
        assert_eq!(who, [2, 3, 5]);
        assert_eq!(f.0[&3].1, "b.exe");
        // 3 is gone, and what it has started before still belongs here.
        f.grow(&[(7, 3, "d.exe".to_string())], 1, |_| Some(99));
        assert!(f.0.contains_key(&7));
    }
    #[test]
    fn behind_and_back() {
        use std::os::windows::process::CommandExt;
        let class = |p| unsafe { GetPriorityClass(open(p).unwrap().0 .0) };
        // The child of one that stands behind does so too.
        let mut c = std::process::Command::new(r"C:\Windows\System32\cmd.exe").args(["/c", "ping -n 4 127.0.0.1 >nul"]).creation_flags(CREATE_NO_WINDOW.0 | BELOW_NORMAL_PRIORITY_CLASS.0).spawn().unwrap();
        let mut f = Family::default();
        for _ in 0..50 {
            f.grow(&proc::tree(), c.id(), |p| open(p).map(|o| o.1));
            if f.0.values().any(|v| v.1 == "ping.exe") {
                break;
            }
            std::thread::sleep(Duration::from_millis(30));
        }
        let (ping, born) = f.0.iter().find(|(_, v)| v.1 == "ping.exe").map(|(p, v)| (*p, v.0)).unwrap();
        assert_eq!(class(ping), BELOW_NORMAL_PRIORITY_CLASS.0);
        change(ping, Some(born + 1), BELOW_NORMAL_PRIORITY_CLASS, NORMAL_PRIORITY_CLASS);
        assert_eq!(class(ping), BELOW_NORMAL_PRIORITY_CLASS.0, "another one with the same number");
        change(ping, Some(born), BELOW_NORMAL_PRIORITY_CLASS, NORMAL_PRIORITY_CLASS);
        assert_eq!(class(ping), NORMAL_PRIORITY_CLASS.0);
        let _ = c.kill();
    }
}
