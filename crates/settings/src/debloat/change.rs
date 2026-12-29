//! Turning a switch on and back off. What was there before is written down first, so off means: as it was.
use super::catalog::{Item, Part};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Val {
    Missing,
    Number(u32),
    /// Not a number: not ours to overwrite.
    Other,
}

/// What a switch touches. The tests bring their own, so they never change Windows.
pub(super) trait Windows {
    fn reg(&self, key: &str, value: &str) -> Val;
    fn set_reg(&mut self, key: &str, value: &str, to: Option<u32>) -> bool;
    fn svc(&self, name: &str) -> Option<&'static str>;
    fn set_svc(&mut self, name: &str, mode: &str) -> bool;
    /// The tasks that are on and start with this.
    fn tasks(&self, start: &str) -> Vec<String>;
    fn set_task(&mut self, path: &str, on: bool) -> bool;
    /// The notes: where only an administrator writes when `admin`, as an administrator acts on them.
    fn notes(&self, admin: bool) -> Vec<(String, String)>;
    fn note(&mut self, admin: bool, name: &str, was: Option<&str>) -> bool;
}

fn name_of(p: Part) -> String {
    match p {
        Part::Reg(k, v, _) => format!("reg:{k}:{v}"),
        Part::Svc(s, _) => format!("svc:{s}"),
        Part::Tasks(t) => format!("task:{t}"),
    }
}

/// Is it on? None: this Windows has nothing of it.
pub(super) fn state(w: &dyn Windows, item: &Item) -> Option<bool> {
    let mut there = false;
    let mut on = true;
    for p in &item.parts {
        match *p {
            Part::Reg(k, v, data) => {
                there = true;
                on &= w.reg(k, v) == Val::Number(data);
            }
            Part::Svc(s, _) => {
                if let Some(mode) = w.svc(s) {
                    there = true;
                    on &= mode == "disabled";
                }
            }
            Part::Tasks(_) => {}
        }
    }
    there.then_some(on)
}

/// Did we turn any of it on?
pub(super) fn ours(w: &dyn Windows, item: &Item) -> bool {
    let notes = [w.notes(false), w.notes(true)];
    item.parts.iter().any(|p| notes[usize::from(p.admin())].iter().any(|n| n.0.starts_with(&name_of(*p))))
}

pub(super) fn turn(w: &mut dyn Windows, item: &Item, on: bool) -> bool {
    let mut ok = true;
    for p in &item.parts {
        ok &= if on { put(w, *p) } else { back(w, *p) };
    }
    ok
}

/// The note first, then the change; without the note no change, and without the change no note.
fn noted(w: &mut dyn Windows, admin: bool, name: &str, was: &str, act: impl FnOnce(&mut dyn Windows) -> bool) -> bool {
    let first = !w.notes(admin).iter().any(|n| n.0 == name); // an older note knows better what was there
    if first && !w.note(admin, name, Some(was)) {
        return false;
    }
    let ok = act(w);
    if !ok && first {
        w.note(admin, name, None);
    }
    ok
}

fn put(w: &mut dyn Windows, p: Part) -> bool {
    let name = name_of(p);
    match p {
        Part::Reg(k, v, data) => {
            let was = match w.reg(k, v) {
                Val::Number(n) if n == data => return true,
                Val::Number(n) => n.to_string(),
                Val::Missing => "-".into(),
                Val::Other => return false,
            };
            noted(w, p.admin(), &name, &was, |w| w.set_reg(k, v, Some(data)))
        }
        Part::Svc(s, _) => match w.svc(s) {
            None | Some("disabled") => true,
            Some(mode) => noted(w, true, &name, mode, |w| w.set_svc(s, "disabled")),
        },
        Part::Tasks(start) => {
            // some Windows does not let go of a task: the rest counts
            for t in w.tasks(start) {
                noted(w, true, &format!("task:{t}"), "on", |w| w.set_task(&t, false));
            }
            true
        }
    }
}

fn back(w: &mut dyn Windows, p: Part) -> bool {
    let name = name_of(p);
    let was = w.notes(p.admin()).into_iter().find(|n| n.0 == name).map(|n| n.1);
    let ok = match p {
        // changed by somebody else since: theirs stays
        Part::Reg(k, v, data) if w.reg(k, v) != Val::Number(data) => true,
        Part::Reg(k, v, _) => w.set_reg(k, v, was.as_deref().and_then(|w| w.parse().ok())),
        Part::Svc(s, _) if w.svc(s) != Some("disabled") => true,
        Part::Svc(s, fresh) => {
            let mode = was.as_deref().filter(|m| ["auto", "delayed-auto", "demand"].contains(m)).unwrap_or(fresh);
            w.set_svc(s, mode)
        }
        Part::Tasks(_) => {
            let mut ok = true;
            for (n, _) in w.notes(true).into_iter().filter(|n| n.0.starts_with(&name)) {
                let done = w.set_task(&n["task:".len()..], true);
                ok &= done;
                if done {
                    w.note(true, &n, None);
                }
            }
            return ok;
        }
    };
    if ok && was.is_some() {
        w.note(p.admin(), &name, None);
    }
    ok
}
