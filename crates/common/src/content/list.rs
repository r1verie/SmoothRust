//! The files that are worth looking into, without WinRust's service: from the names we keep (`names`), or by walking the folder.
use super::each_thread;
use crate::search::{Exclude, hidden};
use std::{
    path::PathBuf,
    sync::{Condvar, Mutex},
};

/// The files below `folder` that end in one of `exts`, without those that a rule hides.
pub(super) fn files(folder: &str, exts: &str, rules: &[Exclude], alive: &(impl Fn() -> bool + Sync)) -> Vec<String> {
    let exts: Vec<&str> = exts.split(',').collect();
    if let Some(mut v) = crate::names::below(folder, &exts) {
        v.retain(|p| !hidden(rules, p));
        return v;
    }
    walk(folder, &exts, rules, alive)
}

/// Whether a name ends in one of these, which are lowercase.
pub(crate) fn ends_in(name: &str, exts: &[&str]) -> bool {
    name.rsplit_once('.').is_some_and(|(_, e)| exts.iter().any(|x| x.eq_ignore_ascii_case(e)))
}

/// The folders still to read, and how many are being read: it is over when both are none.
struct Left {
    dirs: Vec<PathBuf>,
    busy: usize,
}

fn walk(folder: &str, exts: &[&str], rules: &[Exclude], alive: &(impl Fn() -> bool + Sync)) -> Vec<String> {
    let first = PathBuf::from(if folder.ends_with(':') { format!("{folder}\\") } else { folder.into() });
    let (left, more, out) = (Mutex::new(Left { dirs: vec![first], busy: 0 }), Condvar::new(), Mutex::new(vec![]));
    each_thread(|| {
        let mut found = vec![];
        loop {
            let mut l = left.lock().unwrap_or_else(|e| e.into_inner());
            let dir = loop {
                if let Some(d) = l.dirs.pop() {
                    break Some(d);
                }
                if l.busy == 0 {
                    break None;
                }
                l = more.wait(l).unwrap_or_else(|e| e.into_inner());
            };
            let Some(dir) = dir else { break };
            l.busy += 1;
            drop(l);
            let mut dirs = vec![];
            if alive() {
                for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
                    // A link is neither: what it leads to is found where it is, and a circle ends.
                    let Ok(kind) = e.file_type() else { continue };
                    let path = e.path();
                    let text = path.to_string_lossy();
                    if kind.is_dir() {
                        if !hidden(rules, &text) {
                            dirs.push(path);
                        }
                    } else if kind.is_file() && ends_in(&text, exts) && !hidden(rules, &text) {
                        found.push(text.into_owned());
                    }
                }
            }
            let mut l = left.lock().unwrap_or_else(|e| e.into_inner());
            l.dirs.extend(dirs);
            l.busy -= 1;
            more.notify_all();
        }
        out.lock().unwrap_or_else(|e| e.into_inner()).append(&mut found);
    });
    out.into_inner().unwrap_or_else(|e| e.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::search::parse_excludes;

    #[test]
    fn a_folder_is_walked_to_the_bottom() {
        let root = std::env::temp_dir().join(format!("smooth-inside-{}", std::process::id()));
        for d in [r"a\b\c", r"a\node_modules\x"] {
            std::fs::create_dir_all(root.join(d)).unwrap();
        }
        for f in ["one.TXT", r"a\two.md", r"a\b\c\three.txt", r"a\b\c\no.exe", "txt", r"a\node_modules\x\four.txt"] {
            std::fs::write(root.join(f), "x").unwrap();
        }
        let top = root.to_string_lossy().into_owned();
        let names = |alive: bool| {
            let mut v: Vec<_> = walk(&top, &["txt", "md"], &parse_excludes("node_modules"), &|| alive).iter().map(|p| p[top.len() + 1..].to_string()).collect();
            v.sort();
            v
        };
        assert_eq!(names(true), [r"a\b\c\three.txt", r"a\two.md", "one.TXT"]);
        assert!(names(false).is_empty());
        std::fs::remove_dir_all(root).unwrap();
        assert!(names(true).is_empty(), "a folder that is gone");
    }
}
