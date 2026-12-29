use super::{catalog::*, change::*, real::*, *};
use std::collections::BTreeMap;

/// A Windows of paper.
#[derive(Default, Clone, PartialEq, Debug)]
struct Paper {
    reg: BTreeMap<String, Option<u32>>, // None: not a number
    svc: BTreeMap<String, &'static str>,
    tasks: BTreeMap<String, bool>,
    notes: [BTreeMap<String, String>; 2],
    refuse: Vec<&'static str>,
}

impl Windows for Paper {
    fn reg(&self, k: &str, v: &str) -> Val {
        self.reg.get(&format!("{k}:{v}")).map_or(Val::Missing, |n| n.map_or(Val::Other, Val::Number))
    }
    fn set_reg(&mut self, k: &str, v: &str, to: Option<u32>) -> bool {
        if self.refuse.contains(&v) {
            return false;
        }
        let name = format!("{k}:{v}");
        match to {
            Some(n) => drop(self.reg.insert(name, Some(n))),
            None => drop(self.reg.remove(&name)),
        }
        true
    }
    fn svc(&self, n: &str) -> Option<&'static str> {
        self.svc.get(n).copied()
    }
    fn set_svc(&mut self, n: &str, mode: &str) -> bool {
        let mode = ["auto", "delayed-auto", "demand", "disabled"].into_iter().find(|m| *m == mode).unwrap();
        self.svc.insert(n.into(), mode).is_some()
    }
    fn tasks(&self, start: &str) -> Vec<String> {
        self.tasks.iter().filter(|(n, on)| **on && n.starts_with(start)).map(|(n, _)| n.clone()).collect()
    }
    fn set_task(&mut self, p: &str, on: bool) -> bool {
        self.tasks.insert(p.into(), on).is_some()
    }
    fn notes(&self, admin: bool) -> Vec<(String, String)> {
        self.notes[usize::from(admin)].clone().into_iter().collect()
    }
    fn note(&mut self, admin: bool, name: &str, was: Option<&str>) -> bool {
        let n = &mut self.notes[usize::from(admin)];
        match was {
            Some(w) => drop(n.insert(name.into(), w.into())),
            None => drop(n.remove(name)),
        }
        true
    }
}

const APPRAISER: &str = r"\Microsoft\Windows\Application Experience\Microsoft Compatibility Appraiser Exp";

fn paper() -> Paper {
    let mut w = Paper::default();
    for i in items() {
        for p in i.parts {
            match p {
                Part::Svc("Fax", _) => {}
                Part::Svc(s, fresh) => drop(w.svc.insert(s.into(), fresh)),
                Part::Reg(k, v @ ("SilentInstalledAppsEnabled" | "SoftLandingEnabled"), _) => drop(w.reg.insert(format!("{k}:{v}"), Some(1))),
                _ => {}
            }
        }
    }
    w.svc.insert("MapsBroker".into(), "auto");
    w.tasks.insert(APPRAISER.into(), true);
    w.tasks.insert(r"\Microsoft\Windows\Feedback\Siuf\DmClient".into(), false);
    w
}

#[test]
fn on_and_off_again_leaves_windows_as_it_was() {
    let before = paper();
    let mut w = before.clone();
    for i in items() {
        assert_eq!(state(&w, &i), Some(false), "{}", i.id);
        assert!(turn(&mut w, &i, true) && turn(&mut w, &i, true), "{}", i.id);
        assert!(state(&w, &i) == Some(true) && ours(&w, &i), "{}", i.id);
    }
    assert!(!w.tasks[APPRAISER]);
    for i in items() {
        assert!(turn(&mut w, &i, false));
        assert!(!ours(&w, &i));
    }
    assert_eq!(w, before);
}

#[test]
fn what_somebody_else_changed_since_stays() {
    let all = items();
    let i = all.iter().find(|i| i.id == "storeapps").unwrap();
    let Part::Reg(k, v, _) = i.parts[0] else { panic!() };
    let mut w = paper();
    turn(&mut w, i, true);
    w.set_reg(k, v, Some(1));
    assert!(turn(&mut w, i, false));
    assert!(w.reg(k, v) == Val::Number(1) && !ours(&w, i));
}

#[test]
fn without_a_note_off_means_a_fresh_windows() {
    let mut w = paper();
    w.svc.insert("DiagTrack".into(), "disabled");
    let all = items();
    let i = all.iter().find(|i| i.id == "telemetry").unwrap();
    let Part::Reg(k, v, d) = i.parts[0] else { panic!() };
    w.set_reg(k, v, Some(d));
    assert!(turn(&mut w, i, false));
    assert_eq!((w.svc("DiagTrack"), w.reg(k, v)), (Some("auto"), Val::Missing));
}

#[test]
fn what_fails_leaves_no_note_and_odd_values_are_not_touched() {
    let all = items();
    let i = all.iter().find(|i| i.id == "edge").unwrap();
    let Part::Reg(k, v, _) = i.parts[0] else { panic!() };
    let mut w = Paper { refuse: vec!["StartupBoostEnabled"], ..Paper::default() };
    assert!(!turn(&mut w, i, true));
    assert_eq!(w.notes(true).len(), 1, "only the value that was set");
    let mut w = Paper::default();
    w.reg.insert(format!("{k}:{v}"), None);
    assert!(!turn(&mut w, i, true));
    assert_eq!(w.reg(k, v), Val::Other);
}

#[test]
fn a_switch_without_anything_behind_it_is_not_shown() {
    let all = items();
    assert_eq!(state(&Paper::default(), all.iter().find(|i| i.id == "aiservice").unwrap()), None);
}

#[test]
fn the_helper_takes_our_switches_only() {
    let all = items();
    let sid = "S-1-5-21-1-2-3-1001";
    let good = words(sid, &[("edge", true), ("unused", false)]);
    assert_eq!(good[0], FLAG);
    let (s, l) = parse(&good[1..], &all).unwrap();
    assert_eq!((s.as_str(), all[l[0].0].id, l[0].1, all[l[1].0].id, l[1].1), (sid, "edge", true, "unused", false));
    for bad in [&[][..], &[sid], &["on:edge"], &["x", "on:edge"], &[sid, "edge"], &[sid, "on:edge", "on:nothing"], &[sid, "maybe:edge"], &[r"S-1-5\..", "on:edge"]] {
        assert_eq!(run_cli(&bad.iter().map(|s| s.to_string()).collect::<Vec<_>>()), 2, "{bad:?}");
    }
    // they go on a command line as they are
    assert!(all.iter().all(|i| i.id.bytes().all(|b| b.is_ascii_lowercase())));
}

#[test]
fn only_the_users_own_values_go_without_permission() {
    let no: Vec<_> = items().into_iter().filter(|i| !i.admin()).map(|i| i.id).collect();
    assert_eq!(no, ["adid", "promoted", "suggestions", "lock", "delay"]);
    let mixed: Vec<_> = items().into_iter().filter(|i| i.admin() && i.parts.iter().any(|p| !p.admin())).map(|i| i.id).collect();
    assert!(mixed.is_empty(), "{mixed:?}");
}

#[test]
fn picking_changes_nothing_until_applied() {
    let list = || items().into_iter().map(|i| (i.id == "adid", i.id == "adid", i)).collect::<Vec<_>>();
    let applies = |s: &State| rows_of(s, &list()).iter().any(|r| matches!(r, Row::Hint(i, _) if matches!(i.as_ref(), Row::Item(_, _, Cmd::DebloatApply))));
    let on = |s: &State| rows_of(s, &list()).iter().filter(|r| matches!(r, Row::Hint(i, _) if matches!(i.as_ref(), Row::Optional(_, _, true)))).count();
    let mut s = State::default();
    assert!(!applies(&s) && on(&s) == 1);
    flip(s.want.get_or_insert_default(), "edge", false);
    flip(s.want.get_or_insert_default(), "adid", true);
    assert!(applies(&s) && on(&s) == 1 && s.want.as_ref().unwrap()["edge"] && !s.want.as_ref().unwrap()["adid"]);
    flip(s.want.get_or_insert_default(), "edge", false);
    flip(s.want.get_or_insert_default(), "adid", true);
    assert!(!applies(&s));
    s.busy = true;
    assert!(!applies(&s));
}

#[test]
fn tasks_are_found_by_their_beginning_and_their_own_switch() {
    let csv = "\"\\A\\Task Exp\",\"N/A\",\"Ready\"\r\n\"\\A\\Task Exp\",\"N/A\",\"Ready\"\r\n\"\\B\\Task\",\"N/A\",\"Ready\"\r\n";
    assert_eq!(names(csv, r"\a\task"), [r"\A\Task Exp"]);
    assert!(task_on("<Triggers><Enabled>false</Enabled></Triggers><Settings><Hidden>true</Hidden></Settings>"));
    assert!(!task_on("<Settings><Enabled>false</Enabled></Settings>") && !task_on(""));
}

#[test]
fn the_real_registry_is_written_and_put_back() {
    let key: &'static str = Box::leak(format!(r"HKCU\Software\SmoothDesktopTest\{}", std::process::id()).into_boxed_str());
    let sid = own_sid().unwrap();
    assert!(winrust_common::reg::valid_sid(&sid));
    for who in [None, Some(sid)] { // for oneself, and as the helper does it
        let mut w = Real { sid: who };
        assert_eq!(w.reg(key, "a"), Val::Missing);
        assert!(w.set_reg(key, "a", Some(7)) && w.reg(key, "a") == Val::Number(7));
        assert!(winrust_common::reg::set_text(key, "b", "x") && w.reg(key, "b") == Val::Other);
        assert!(w.set_reg(key, "a", None) && w.set_reg(key, "b", None) && w.reg(key, "a") == Val::Missing);
    }
    winrust_common::reg::delete_tree(key).unwrap();
}

#[test]
#[ignore] // only reads this Windows
fn live_states() {
    let t = std::time::Instant::now();
    let w = Real::default();
    for i in items() {
        println!("{:12} {:?} {}", i.id, state(&w, &i), i.name);
    }
    println!("{:?}", t.elapsed());
    for i in items() {
        for p in i.parts {
            if let Part::Tasks(s) = p {
                println!("{s}: {:?}", w.tasks(s));
            }
        }
    }
}
