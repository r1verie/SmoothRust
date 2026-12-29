//! This Windows.
use super::change::{Val, Windows};
use winrust_common::{launch, reg, svc};

/// `sid`: whose settings, when an administrator does it for somebody.
#[derive(Default)]
pub(super) struct Real {
    pub sid: Option<String>,
}

const NOTES: [&str; 2] = [r"HKCU\Software\SmoothDesktop\Debloat", r"HKLM\SOFTWARE\SmoothDesktop\Debloat"];

impl Real {
    fn key(&self, key: &str) -> String {
        self.sid.as_deref().map_or_else(|| key.to_string(), |s| reg::for_user(key, s))
    }
}

fn schtasks(args: &[&str]) -> Option<String> {
    use std::os::windows::process::CommandExt;
    let out = std::process::Command::new(launch::system_program("schtasks.exe")).args(args).creation_flags(0x0800_0000).output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

/// The task's own switch; the ones of its triggers are not meant.
pub(super) fn task_on(xml: &str) -> bool {
    xml.split("<Settings>").nth(1).and_then(|s| s.split("</Settings>").next()).is_some_and(|s| !s.contains("<Enabled>false</Enabled>"))
}

/// The first column of `schtasks /query /fo csv /nh`: `\Folder\Name`.
pub(super) fn names(csv: &str, start: &str) -> Vec<String> {
    let start = start.to_lowercase();
    let mut v: Vec<String> = csv.lines().filter_map(|l| l.strip_prefix('"')?.split('"').next()).filter(|n| n.to_lowercase().starts_with(&start)).map(String::from).collect();
    v.dedup();
    v
}

impl Windows for Real {
    fn reg(&self, key: &str, value: &str) -> Val {
        let key = self.key(key);
        match reg::get_dword(&key, value) {
            Some(n) => Val::Number(n),
            None if reg::exists(&key, Some(value)) => Val::Other,
            None => Val::Missing,
        }
    }
    fn set_reg(&mut self, key: &str, value: &str, to: Option<u32>) -> bool {
        let key = self.key(key);
        match to {
            Some(n) => reg::set_dword(&key, value, n),
            None => reg::delete_value(&key, value),
        }
    }
    fn svc(&self, name: &str) -> Option<&'static str> {
        svc::start_mode(name)
    }
    fn set_svc(&mut self, name: &str, mode: &str) -> bool {
        let ok = svc::set_start(name, mode);
        if ok && mode == "disabled" {
            svc::stop(name);
        } else if ok && mode != "demand" {
            svc::start(name);
        }
        ok
    }
    fn tasks(&self, start: &str) -> Vec<String> {
        let all = schtasks(&["/query", "/fo", "csv", "/nh"]).unwrap_or_default();
        names(&all, start).into_iter().filter(|t| schtasks(&["/query", "/tn", t, "/xml"]).is_some_and(|x| task_on(&x))).collect()
    }
    fn set_task(&mut self, path: &str, on: bool) -> bool {
        schtasks(&["/change", "/tn", path, if on { "/enable" } else { "/disable" }]).is_some()
            // gone since: nothing to turn on again
            || on && schtasks(&["/query", "/fo", "csv", "/nh"]).is_some_and(|all| !names(&all, path).iter().any(|n| n.eq_ignore_ascii_case(path)))
    }
    fn notes(&self, admin: bool) -> Vec<(String, String)> {
        reg::values(&self.key(NOTES[usize::from(admin)])).into_iter().filter_map(|(n, ty, b)| Some((n, reg::text(ty, &b)?))).collect()
    }
    fn note(&mut self, admin: bool, name: &str, was: Option<&str>) -> bool {
        let key = self.key(NOTES[usize::from(admin)]);
        match was {
            Some(was) => reg::set_text(&key, name, was),
            None => reg::delete_value(&key, name),
        }
    }
}
