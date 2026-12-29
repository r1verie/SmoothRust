//! The Debloat page: what Windows does that nobody asked for, each with a switch of its own. After WinRust's debloat (see
//! licenses/winrust). Everything is off until it is picked and applied, and off again puts back what was there before.
//! What concerns the whole computer is done by a helper with administrator rights; it takes the names of switches, nothing else.
use crate::*;
use std::{collections::HashMap, sync::Mutex};

mod catalog;
mod change;
mod real;

use catalog::{Group, Item, items};
use change::{ours, state, turn};
use real::Real;

const FLAG: &str = "--debloat";

#[derive(Default)]
struct State {
    busy: bool,
    /// Switches that shall change, and to what.
    want: Option<HashMap<&'static str, bool>>,
    note: String,
}

static STATE: Mutex<State> = Mutex::new(State { busy: false, want: None, note: String::new() });

fn with<T>(f: impl FnOnce(&mut State) -> T) -> T {
    f(&mut STATE.lock().unwrap_or_else(|e| e.into_inner()))
}

pub(crate) fn pick(id: &str) {
    let all = items();
    let Some(item) = all.iter().find(|i| i.id == id) else { return };
    let Some(now) = state(&Real::default(), item) else { return };
    with(|s| {
        if !s.busy {
            flip(s.want.get_or_insert_default(), item.id, now);
        }
    });
}

/// A second click takes the first one back.
fn flip(want: &mut HashMap<&'static str, bool>, id: &'static str, now: bool) {
    if want.remove(id).is_none() {
        want.insert(id, !now);
    }
}

/// Picks everything we turned on to be turned off again.
pub(crate) fn pick_all_back() {
    let w = Real::default();
    let list: HashMap<_, _> = items().iter().filter(|i| ours(&w, i)).map(|i| (i.id, false)).collect();
    with(|s| {
        if !s.busy {
            s.want = Some(list);
        }
    });
}

/// The words for the helper: whose settings, then `on:name` and `off:name`.
fn words(sid: &str, list: &[(&'static str, bool)]) -> Vec<String> {
    [FLAG, sid].into_iter().map(String::from).chain(list.iter().map(|(id, on)| format!("{}:{id}", if *on { "on" } else { "off" }))).collect()
}

fn parse(args: &[String], all: &[Item]) -> Option<(String, Vec<(usize, bool)>)> {
    let (sid, rest) = args.split_first().filter(|(s, r)| winrust_common::reg::valid_sid(s) && !r.is_empty())?;
    let list = rest.iter().map(|w| {
        let (how, id) = w.split_once(':')?;
        let on = match how {
            "on" => true,
            "off" => false,
            _ => return None,
        };
        Some((all.iter().position(|i| i.id == id)?, on))
    });
    Some((sid.clone(), list.collect::<Option<_>>()?))
}

/// `--debloat <sid> <words>`: the helper. 0 done, 1 not all of it, 2 not one of ours.
pub(crate) fn run_cli(args: &[String]) -> i32 {
    let all = items();
    let Some((sid, list)) = parse(args, &all) else { return 2 };
    if !winrust_common::proc::elevated() {
        return 1;
    }
    let mut w = Real { sid: Some(sid) };
    let mut ok = true;
    for (i, on) in list {
        ok &= turn(&mut w, &all[i], on);
    }
    i32::from(!ok)
}

fn own_sid() -> Option<String> {
    use windows_sys::Win32::{
        Foundation::{CloseHandle, LocalFree},
        Security::{Authorization::ConvertSidToStringSidW, GetTokenInformation, TOKEN_QUERY, TOKEN_USER, TokenUser},
        System::Threading::{GetCurrentProcess, OpenProcessToken},
    };
    unsafe {
        let mut token = null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return None;
        }
        let mut buf = [0u64; 32]; // TOKEN_USER and the longest SID, aligned
        let mut len = 0;
        let ok = GetTokenInformation(token, TokenUser, buf.as_mut_ptr().cast(), size_of_val(&buf) as u32, &mut len);
        CloseHandle(token);
        let mut text = null_mut();
        if ok == 0 || ConvertSidToStringSidW((*buf.as_ptr().cast::<TOKEN_USER>()).User.Sid, &mut text) == 0 {
            return None;
        }
        let n = (0..).take_while(|&i| *text.add(i) != 0).count();
        let sid = String::from_utf16_lossy(std::slice::from_raw_parts(text, n));
        LocalFree(text.cast());
        Some(sid)
    }
}

/// Does what is picked. The part that needs permission comes first: when it is refused, nothing has changed.
pub(crate) fn apply(done: fn()) {
    let list: Vec<(&'static str, bool)> = with(|s| {
        if s.busy {
            return vec![];
        }
        let list: Vec<_> = s.want.iter().flatten().map(|(id, on)| (*id, *on)).collect();
        s.busy = !list.is_empty();
        list
    });
    if list.is_empty() {
        return;
    }
    std::thread::spawn(move || {
        let all = items();
        let admin = |id: &str| all.iter().any(|i| i.id == id && i.admin());
        let (high, own): (Vec<_>, Vec<_>) = list.iter().copied().partition(|(id, _)| admin(id));
        let go = high.is_empty() || own_sid().is_some_and(|sid| crate::net::run_elevated_args(&words(&sid, &high)).is_some());
        let mut w = Real::default();
        if go {
            for (id, on) in own {
                if let Some(i) = all.iter().find(|i| i.id == id) {
                    turn(&mut w, i, on);
                }
            }
        }
        // what counts is what Windows has now
        let left: Vec<&str> = list.iter().filter_map(|(id, on)| all.iter().find(|i| i.id == *id && state(&w, i) != Some(*on)).map(|i| i.name)).collect();
        with(|s| {
            s.note = if !go {
                t!("Ничего не изменено: разрешения не было", "Nothing was changed: no permission was given").into()
            } else if left.is_empty() {
                t!("Готово. Кое-что подействует после перезагрузки", "Done. Some of it takes effect after a restart").into()
            } else {
                tf!("Не получилось: {}", "Did not work: {}", left.join(", "))
            };
            if go {
                s.want = None;
            }
            s.busy = false;
        });
        done();
    });
}

pub(crate) fn rows() -> Vec<Row> {
    let w = Real::default();
    let list: Vec<_> = items().into_iter().filter_map(|i| state(&w, &i).map(|on| (on, ours(&w, &i), i))).collect();
    with(|s| rows_of(s, &list))
}

fn rows_of(s: &State, list: &[(bool, bool, Item)]) -> Vec<Row> {
    let mut rows = vec![Row::Header(title().into())];
    let want = |i: &Item| s.want.as_ref().and_then(|w| w.get(i.id)).copied();
    let picked: Vec<&Item> = list.iter().map(|l| &l.2).filter(|i| want(i).is_some()).collect();
    if s.busy {
        rows.push(Row::Info(t!("Применяется…", "Applying…").into(), String::new()));
    } else if picked.is_empty() {
        let on = list.iter().filter(|l| l.0).count();
        rows.push(Row::Info(t!("Включено", "Turned on").into(), tf!("{} из {}", "{} of {}", on, list.len())));
    } else {
        let hint = if picked.iter().any(|i| i.admin()) { t!("Windows один раз спросит разрешение", "Windows asks for permission once") } else { t!("Разрешение не нужно", "No permission needed") };
        rows.push(Row::Hint(Box::new(Row::Item(t!("Применить", "Apply").into(), tf!("изменений: {}", "changes: {}", picked.len()), Cmd::DebloatApply)), hint.into()));
    }
    if !s.note.is_empty() && !s.busy {
        rows.push(Row::Info(t!("В прошлый раз", "Last time").into(), s.note.clone()));
    }
    if !s.busy && list.iter().any(|l| l.1 && want(&l.2) != Some(false)) {
        rows.push(Row::Hint(Box::new(Row::Item(t!("Вернуть всё как было", "Put everything back").into(), String::new(), Cmd::DebloatBack)), t!("Выбирает всё, что было включено здесь", "Picks everything that was turned on here").into()));
    }
    for (group, head) in [
        (Group::Privacy, t!("Данные о вас", "Data about you")),
        (Group::Ads, t!("Реклама и советы", "Ads and tips")),
        (Group::Ai, t!("Искусственный интеллект", "Artificial intelligence")),
        (Group::Background, t!("Работа в фоне", "In the background")),
    ] {
        let mut of = list.iter().filter(|l| l.2.group == group).peekable();
        if of.peek().is_none() {
            continue;
        }
        rows.push(Row::Header(head.into()));
        for (on, _, i) in of {
            let name = if want(i).is_some() { tf!("{}  ·  ещё не применено", "{}  ·  not applied yet", i.name) } else { i.name.into() };
            rows.push(Row::Hint(Box::new(Row::Optional(Cmd::DebloatPick(i.id), name, want(i).unwrap_or(*on))), i.note.into()));
        }
    }
    rows
}

pub(crate) fn title() -> &'static str {
    t!("Лишнее в Windows", "Debloat")
}

#[cfg(test)]
mod tests;
