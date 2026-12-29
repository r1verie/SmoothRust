//! The battery profile: chosen programs close when the charger goes and come back with it. Unlike Game and Work it needs no
//! administrator, asks before it ends anything, and its undo file belongs to the user.
use super::{Id, profiles::{PROFILE_LOCK, parse_profile, processes, profile_off_with, profile_text}};
use std::{collections::HashMap, path::Path, thread::sleep, time::Duration};
use winrust_common::{install::windows_of, proc};

/// (pid, name in lower case, path): what `processes` gives.
type Proc = (u32, String, Option<String>);

/// Part of Windows, or closed and opened by something else.
const NOT_OFFERED: &[&str] = &[r":\windows\", r"\windowsapps\", r"\edgewebview\", r"\microsoft gameinput\", r"\xboxservice\"];

/// The path without folders that carry a version: an update must not make a chosen program unknown.
fn plain(path: &str) -> String {
    let version = |p: &str| p.strip_prefix("app-").unwrap_or(p).split('.').all(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())) && p.contains('.');
    path.to_lowercase().split('\\').filter(|p| !version(p)).collect::<Vec<_>>().join("\\")
}
fn folder(path: &str) -> String {
    let p = plain(path);
    p[..p.rfind('\\').map_or(0, |i| i + 1)].to_string()
}
fn is(p: &Proc, app: &str) -> bool {
    p.2.as_ref().is_some_and(|e| plain(e) == plain(app))
}

/// The processes of a program: the ones everything else of it was started from, and those with their helpers. A helper is
/// started by the program and lies in its folder; a game started from a launcher is none.
fn family(all: &[Proc], parents: &HashMap<u32, u32>, app: &str) -> (Vec<u32>, Vec<u32>) {
    let mut pids: Vec<u32> = all.iter().filter(|p| is(p, app)).map(|p| p.0).collect();
    let mains = pids.iter().copied().filter(|p| parents.get(p).is_none_or(|q| !pids.contains(q))).collect();
    let near = folder(app);
    let mut i = 0;
    while i < pids.len() {
        let at = pids[i];
        for p in all {
            if parents.get(&p.0) == Some(&at) && !pids.contains(&p.0) && p.2.as_ref().is_some_and(|e| folder(e).starts_with(&near)) {
                pids.push(p.0);
            }
        }
        i += 1;
    }
    (mains, pids)
}

/// The command that starts it as it was started. The name in front may be short or without quotes, so the path takes its place.
fn command(exe: &str, line: &str) -> String {
    let line = line.trim();
    let args = match line.get(..exe.len()) {
        Some(start) if start.eq_ignore_ascii_case(exe) => line[exe.len()..].trim(),
        _ => proc::split_exe(line).map_or("", |s| s.1),
    };
    format!("\"{exe}\" {args}").trim_end().to_string()
}

fn listed(file: &Path) -> Vec<String> {
    std::fs::read_to_string(file).ok().and_then(|t| parse_profile(&t)).map_or(vec![], |p| p.2)
}
fn keep(file: &Path, runs: &[String]) -> Result<(), String> {
    if runs.is_empty() {
        let _ = std::fs::remove_file(file);
        return Ok(());
    }
    crate::store::replace(file, &profile_text(Id::Battery, &[], runs)).map_err(|e| e.to_string())
}

/// Programs that run now and can be chosen, by path.
pub fn running() -> Vec<String> {
    let (all, parents) = (processes(), proc::parent_ids());
    let me = std::env::current_exe().map(|p| p.display().to_string()).unwrap_or_default();
    let mut v = offered(&all, &parents, &me);
    // Of another user, or with more rights than we have: we could not close it.
    v.retain(|(_, pid)| proc::cmdline(*pid).is_some());
    v.into_iter().map(|p| p.0).collect()
}
fn offered(all: &[Proc], parents: &HashMap<u32, u32>, me: &str) -> Vec<(String, u32)> {
    let path = |pid: &u32| all.iter().find(|p| p.0 == *pid).and_then(|p| p.2.as_ref());
    let mut v: Vec<(String, u32)> = vec![];
    for (pid, _, exe) in all {
        let Some(exe) = exe else { continue };
        let low = exe.to_lowercase();
        let helper = parents.get(pid).and_then(path).is_some_and(|p| folder(exe).starts_with(&folder(p)));
        if !helper && !low.eq_ignore_ascii_case(me) && !NOT_OFFERED.iter().any(|n| low.contains(n)) && !v.iter().any(|x| plain(&x.0) == plain(exe)) {
            v.push((exe.clone(), *pid));
        }
    }
    v.sort_by_key(|x| x.0.rsplit('\\').next().unwrap_or("").to_lowercase());
    v
}

/// What became of the chosen programs, by path.
#[derive(Debug, Default, PartialEq)]
pub struct Closed {
    pub closed: Vec<String>,
    /// They still have a window: they may be asking about something unsaved.
    pub stayed: Vec<String>,
}

/// Asks the chosen programs to close, and ends what is left without a window. Notes in `file` how to start them again,
/// before anything is touched. Takes some seconds.
pub fn close(file: &Path, apps: &[String]) -> Result<Closed, String> {
    let _guard = PROFILE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let (all, parents) = (processes(), proc::parent_ids());
    let mut go = vec![];
    for app in apps {
        let (mains, pids) = family(&all, &parents, app);
        let path = |pid: u32| all.iter().find(|p| p.0 == pid).and_then(|p| p.2.clone());
        let Some((exe, line)) = mains.iter().find_map(|&m| Some((path(m)?, proc::cmdline(m)?))) else { continue };
        go.push((command(&exe, &line), exe, mains, pids));
    }
    let mut out = Closed::default();
    if go.is_empty() {
        return Ok(out);
    }
    // Some may still be closed from the last time.
    let mut runs = listed(file);
    runs.retain(|r| !go.iter().any(|g| proc::split_exe(r).is_some_and(|s| plain(s.0) == plain(&g.1))));
    let before = runs.clone();
    runs.extend(go.iter().map(|g| g.0.clone()));
    keep(file, &runs)?;

    let every: Vec<u32> = go.iter().flat_map(|g| g.3.iter().copied()).collect();
    for (w, _) in windows_of(&every) {
        winrust_common::install::ask_to_close(w);
    }
    for _ in 0..20 {
        if windows_of(&every).is_empty() {
            break;
        }
        sleep(Duration::from_millis(200));
    }
    // A moment to save what it has to, for one that ends by itself once its window is gone.
    sleep(Duration::from_millis(1000));
    let mut runs = before;
    for (cmd, exe, mains, pids) in go {
        if !windows_of(&pids).is_empty() {
            out.stayed.push(exe);
            continue;
        }
        // Helpers first: one of them may be there to start the program again.
        let (last, first): (Vec<u32>, Vec<u32>) = pids.iter().partition(|p| mains.contains(p));
        for pid in first.into_iter().chain(last) {
            let was = all.iter().find(|p| p.0 == pid).and_then(|p| p.2.as_ref());
            // The number may belong to something else by now.
            if was.is_some() && proc::exe_path(pid).as_ref() == was {
                proc::kill(pid);
            }
        }
        runs.push(cmd);
        out.closed.push(exe);
    }
    keep(file, &runs)?;
    Ok(out)
}

/// Starts what `close` has closed, unless it runs already. `start` gets the program and what comes after it. What does not
/// start stays in the file, for the next time.
pub fn reopen(file: &Path, start: impl Fn(&str, &str) -> bool) -> Result<String, String> {
    let _guard = PROFILE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let all = processes();
    profile_off_with(file, |_| true, |_| Ok(()), |cmd| {
        let Some((exe, args)) = proc::split_exe(cmd) else { return true };
        // Gone from the disk: there is nothing to try again.
        !Path::new(exe).is_file() || all.iter().any(|p| is(p, exe)) || start(exe, args)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(pid: u32, path: &str) -> Proc {
        (pid, path.rsplit('\\').next().unwrap().to_lowercase(), Some(path.into()))
    }

    #[test]
    fn a_new_version_is_still_the_same_program() {
        assert_eq!(plain(r"C:\R\app-4.0.896\Engine.exe"), r"c:\r\engine.exe");
        assert_eq!(plain(r"C:\R\159.0.4402.78\x.exe"), r"c:\r\x.exe");
        assert_ne!(plain(r"C:\One\update.exe"), plain(r"C:\Two\update.exe"));
        assert_eq!(plain(r"C:\app-data\7\a.b.exe"), r"c:\app-data\7\a.b.exe");
    }

    #[test]
    fn helpers_go_along_but_not_what_was_started_from_it() {
        let all = [p(1, r"C:\L\launcher.exe"), p(2, r"C:\L\launcher.exe"), p(3, r"C:\L\app-1.2\dll\monitor.exe"), p(4, r"C:\Games\game.exe"), p(5, r"C:\L\other.exe")];
        let parents = HashMap::from([(1, 90), (2, 1), (3, 2), (4, 1), (5, 90)]);
        let (mains, mut pids) = family(&all, &parents, r"c:\l\Launcher.exe");
        pids.sort_unstable();
        assert_eq!((mains, pids), (vec![1], vec![1, 2, 3]));
    }

    #[test]
    fn it_starts_as_it_was_started() {
        let exe = r"C:\Program Files\R\R.exe";
        assert_eq!(command(exe, r#""C:\Program Files\R\R.exe" --hidden --a=b,c"#), r#""C:\Program Files\R\R.exe" --hidden --a=b,c"#);
        assert_eq!(command(exe, r"C:\Program Files\R\R.exe --hidden"), r#""C:\Program Files\R\R.exe" --hidden"#);
        assert_eq!(command(exe, "R.exe"), r#""C:\Program Files\R\R.exe""#);
    }

    #[test]
    fn windows_we_and_helpers_are_not_offered() {
        let all = [p(1, r"C:\Windows\explorer.exe"), p(2, r"C:\B\b.exe"), p(3, r"C:\B\b.exe"), p(4, r"C:\B\sub\help.exe"), p(5, r"C:\A\a.exe"), p(6, r"C:\Me\me.exe"), (7, "x".into(), None)];
        let parents = HashMap::from([(2, 1), (3, 2), (4, 3), (5, 1), (6, 1)]);
        let v: Vec<String> = offered(&all, &parents, r"C:\Me\me.exe").into_iter().map(|x| x.0).collect();
        assert_eq!(v, [r"C:\A\a.exe", r"C:\B\b.exe"]);
    }

    #[test]
    fn what_does_not_start_is_tried_again() {
        let file = std::env::temp_dir().join(format!("battery-{}.txt", std::process::id()));
        // A program that exists but does not run under this name, and one that is gone.
        let here = std::env::temp_dir().join(format!("battery-{}.exe", std::process::id()));
        std::fs::write(&here, "").unwrap();
        let cmd = format!("\"{}\" --a", here.display());
        keep(&file, &[cmd.clone(), r#""C:\gone\gone.exe""#.into()]).unwrap();
        assert!(reopen(&file, |_, _| false).is_err());
        assert_eq!(listed(&file), [cmd]);
        assert!(reopen(&file, |exe, args| exe == here.display().to_string() && args == "--a").is_ok());
        assert!(!file.exists());
        let _ = std::fs::remove_file(here);
    }

    /// Starts copies of real programs: one with a window, one without, and one that will not close.
    #[test]
    #[ignore = "opens windows for some seconds"]
    fn real_programs_close_and_come_back() {
        use std::{os::windows::process::CommandExt, process::Command};
        const POWERSHELL: &str = r"WindowsPowerShell\v1.0\powershell.exe";
        let dir = std::env::temp_dir().join(format!("battery real {}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let root = std::env::var("SystemRoot").unwrap();
        let copy = |from: &str, name: &str| {
            let to = dir.join(name);
            std::fs::copy(format!(r"{root}\System32\{from}"), &to).unwrap();
            to.display().to_string()
        };
        let (window, none, stays) = (copy(POWERSHELL, "window.exe"), copy("ping.exe", "ping.exe"), copy(POWERSHELL, "stays.exe"));
        // Nothing in it that needs quotes: it goes through a command line twice.
        let normal = ["-NoProfile", "-Command", "Add-Type -A System.Windows.Forms; [void][Windows.Forms.Form]::new().ShowDialog()"];
        let hidden = |exe: &str, args: &[&str]| Command::new(exe).args(args).creation_flags(0x0800_0000).spawn().unwrap();
        let form = "Add-Type -A System.Windows.Forms; $f=New-Object Windows.Forms.Form; $f.Text='Unsaved'; $f.add_FormClosing({$_.Cancel=$true}); [void]$f.ShowDialog()";
        hidden(&window, &normal);
        hidden(&none, &["-t", "127.0.0.1"]);
        let mut third = hidden(&stays, &["-NoProfile", "-Command", form]);
        sleep(Duration::from_secs(5));
        let runs = |exe: &str| processes().iter().filter(|p| is(p, exe)).count();
        let file = dir.join("unplugged.txt");
        let apps = [window.clone(), none.clone(), stays.clone(), r"C:\not\there.exe".into()];
        let r = close(&file, &apps);
        let after = (runs(&window), runs(&none), runs(&stays));
        let noted = listed(&file);
        let back = reopen(&file, |exe, args| Command::new(exe).raw_arg(args).creation_flags(0x0800_0000).spawn().is_ok());
        sleep(Duration::from_secs(1));
        let again = (runs(&window), runs(&none));
        let line = proc::pids("ping.exe").into_iter().filter(|p| proc::exe_path(*p).as_ref() == Some(&none)).find_map(proc::cmdline);
        let _ = third.kill();
        for exe in [&window, &none, &stays] {
            proc::kill_exe(Path::new(exe));
        }
        sleep(Duration::from_millis(500));
        let left = file.exists();
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(r, Ok(Closed { closed: vec![window.clone(), none.clone()], stayed: vec![stays] }));
        assert_eq!(after, (0, 0, 1));
        assert_eq!(noted.len(), 2);
        assert!(noted[0].contains("ShowDialog") && noted[1] == format!("\"{none}\" -t 127.0.0.1"), "{noted:?}");
        assert!(back.is_ok() && !left, "{back:?}");
        assert_eq!(again, (1, 1));
        assert!(line.is_some_and(|l| l.ends_with("-t 127.0.0.1")));
    }
}
