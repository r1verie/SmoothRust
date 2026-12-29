//! Looking a name up. The scan is WinRust's; what comes first is ours: the user's own files, then the newest.
use super::*;
use std::{cmp::Reverse, sync::atomic::{AtomicU8, Ordering::Relaxed}};

/// So many of the best names are looked at on the drive, for their dates and whether they are still there.
const LOOK: usize = 400;

#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub path: String,
    pub folder: bool,
}

// Where something is, best first.
const UNKNOWN: u8 = 0;
const HOME: u8 = 1;
const ELSEWHERE: u8 = 2;
/// What programs and Windows keep for themselves.
const OF_PROGRAMS: u8 = 3;
/// Shortcuts to apps, which are found as apps, and what is in the bin.
const NOWHERE: u8 = 4;

/// Where each folder is, found out once in a search: thousands of hits share their folders.
struct Places<'a> {
    index: &'a Index,
    /// The names of the folders that lead to the user's own, lowercase, without the drive. Empty on another drive.
    home: Vec<String>,
    seen: Vec<AtomicU8>,
}
impl<'a> Places<'a> {
    fn new(index: &'a Index, letter: char, home: &str) -> Self {
        let home = home.to_lowercase();
        let mut parts = home.split('\\').filter(|p| !p.is_empty());
        let here = parts.next().is_some_and(|d| d.starts_with(letter.to_ascii_lowercase()));
        Self { index, home: if here { parts.map(String::from).collect() } else { vec![] }, seen: (0..index.slots()).map(|_| AtomicU8::new(UNKNOWN)).collect() }
    }
    /// Where the things in folder `at` are; 0 is the drive itself.
    fn of(&self, mut at: u32) -> u8 {
        let mut path = vec![];
        let mut place = loop {
            let known = self.seen.get(at as usize).map_or(UNKNOWN, |s| s.load(Relaxed));
            if known != UNKNOWN {
                break known;
            }
            let Some((parent, name)) = self.index.get(at) else { break ELSEWHERE };
            path.push((at, parent, name));
            at = parent;
            if path.len() > 256 {
                return ELSEWHERE; // a circle in a broken index
            }
        };
        for (at, parent, name) in path.into_iter().rev() {
            let is = |list: &[&str]| list.iter().any(|n| n.eq_ignore_ascii_case(name));
            place = if place == NOWHERE || is(&["Start Menu", "$Recycle.Bin"]) {
                NOWHERE
            } else if place == OF_PROGRAMS || name.starts_with('.') || is(&["AppData", "node_modules", "__pycache__", "target"]) || parent == 0 && is(&["Windows", "ProgramData"]) {
                OF_PROGRAMS
            } else if place == HOME || self.home.last().is_some_and(|h| same_name(name, h)) && self.is_home(at) {
                HOME
            } else {
                ELSEWHERE
            };
            if let Some(s) = self.seen.get(at as usize) {
                s.store(place, Relaxed);
            }
        }
        place
    }
    fn is_home(&self, mut at: u32) -> bool {
        for h in self.home.iter().rev() {
            match self.index.get(at) {
                Some((parent, name)) if same_name(name, h) => at = parent,
                _ => return false,
            }
        }
        at == 0
    }
}

/// Files below a folder, given without its drive. None: there is no such folder.
pub(super) fn below(index: &Index, letter: char, folder: &str, exts: &[&str]) -> Option<Vec<String>> {
    const OUT: u8 = 1;
    const IN: u8 = 2;
    let folder: Vec<String> = folder.split('\\').filter(|p| !p.is_empty()).map(str::to_lowercase).collect();
    let top = match folder.last() {
        None => 0,
        Some(last) => {
            let places = Places { index, home: folder.clone(), seen: vec![] };
            index.par_filter_map(|at, _, name| (same_name(name, last) && places.is_home(at)).then_some(at)).first().copied()?
        }
    };
    let seen: Vec<AtomicU8> = (0..index.slots()).map(|_| AtomicU8::new(UNKNOWN)).collect();
    let inside = |mut at: u32| {
        let mut path = vec![];
        let place = loop {
            if at == top {
                break IN;
            }
            let known = seen.get(at as usize).map_or(OUT, |s| s.load(Relaxed));
            if known != UNKNOWN {
                break known;
            }
            let Some((parent, _)) = index.get(at) else { break OUT };
            path.push(at);
            at = parent;
            if path.len() > 256 {
                break OUT; // a circle in a broken index
            }
        };
        for at in path {
            if let Some(s) = seen.get(at as usize) {
                s.store(place, Relaxed);
            }
        }
        place == IN
    };
    Some(index.par_filter_map(|at, parent, name| (crate::content::list::ends_in(name, exts) && inside(parent)).then(|| full_path(index, letter, at))))
}

fn same_name(name: &str, lower: &str) -> bool {
    if name.is_ascii() { name.eq_ignore_ascii_case(lower) } else { name.to_lowercase() == lower }
}

pub(super) fn full_path(index: &Index, letter: char, mut at: u32) -> String {
    let mut parts = Vec::new();
    // depth cap guards against cycles in a corrupt index
    while let Some((parent, name)) = index.get(at) {
        parts.push(name);
        at = parent;
        if parts.len() > 256 {
            break;
        }
    }
    parts.reverse();
    format!("{letter}:\\{}", parts.join("\\"))
}

/// Case-insensitive `name.contains(t)` for an already-lowercase `t`. Names are scanned millions of times
/// per query, so the ASCII case (nearly all names) must not allocate.
fn contains_ci(name: &str, t: &str) -> bool {
    if !name.is_ascii() {
        return name.to_lowercase().contains(t);
    }
    // Lowercasing an ASCII name cannot introduce a non-ASCII term.
    if !t.is_ascii() {
        return false;
    }
    let (h, n) = (name.as_bytes(), t.as_bytes());
    if n.is_empty() {
        return true;
    }
    if n.len() > h.len() {
        return false;
    }
    // hand-rolled: the first-byte test rejects almost every position without a call
    'at: for i in 0..=h.len() - n.len() {
        if h[i].to_ascii_lowercase() != n[0] {
            continue;
        }
        for j in 1..n.len() {
            if h[i + j].to_ascii_lowercase() != n[j] {
                continue 'at;
            }
        }
        return true;
    }
    false
}

/// A name that is the whole question comes first wherever it is. For the others how well they answer and where they are
/// weigh the same.
type Key = (u8, u8);

/// The best of one drive, not in order.
pub(super) fn best(index: &Index, letter: char, words: &[String], home: &str, rank: &(impl Fn(&str) -> Option<u8> + Sync)) -> Vec<(Key, usize, String)> {
    if words.is_empty() {
        return vec![];
    }
    let places = Places::new(index, letter, home);
    let mut hits = index.par_filter_map(|at, parent, name| {
        if !words.iter().all(|w| contains_ci(name, w)) {
            return None;
        }
        let place = places.of(parent);
        (place != NOWHERE).then_some(())?;
        let rank = rank(&name.to_lowercase())?;
        Some(((if rank == 0 { 0 } else { rank + place }, place), name.len(), at))
    });
    if hits.len() > LOOK {
        hits.select_nth_unstable(LOOK - 1);
        hits.truncate(LOOK);
    }
    hits.into_iter().map(|(key, len, at)| (key, len, full_path(index, letter, at))).collect()
}

/// Of those that answer equally well, the ones changed last. What is hidden or gone is left out.
pub(super) fn newest(mut hits: Vec<(Key, usize, String)>, max: usize) -> Vec<Found> {
    hits.sort_unstable();
    hits.truncate(LOOK);
    let look = |(key, _, path): &(Key, usize, String)| {
        let m = fs::symlink_metadata(path).ok().filter(|m| m.file_attributes() & (0x2 | 0x4) == 0)?;
        Some((*key, Reverse(m.last_write_time()), Found { path: path.clone(), folder: m.is_dir() }))
    };
    let mut found: Vec<_> = thread::scope(|s| {
        let parts: Vec<_> = hits.chunks(LOOK / 4).map(|c| s.spawn(move || c.iter().filter_map(look).collect::<Vec<_>>())).collect();
        parts.into_iter().flat_map(|p| p.join().unwrap_or_default()).collect()
    });
    found.sort_by_key(|f| (f.0, f.1));
    found.into_iter().map(|f| f.2).take(max).collect()
}

#[cfg(test)]
pub(super) fn query(index: &Index, letter: char, words: &[String]) -> (Vec<String>, usize) {
    let mut v: Vec<_> = best(index, letter, words, "", &|_| Some(0)).into_iter().map(|h| h.2).collect();
    v.sort();
    (v.clone(), v.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_has_every_word_in_any_case() {
        for (name, word, want) in [("Report 2024.PDF", "pdf", true), ("Report", "reporter", false), ("aab", "ab", true), ("ÄRGER.txt", "ärger", true), ("arger", "ä", false), ("x", "", true)] {
            assert_eq!(contains_ci(name, word), want, "{name} {word}");
        }
    }

    #[test]
    fn own_files_come_before_those_of_programs() {
        let mut i = Index::default();
        for (at, parent, name) in [
            (1, 0, "Users"), (2, 1, "Me"), (3, 2, "Documents"), (4, 2, "AppData"), (5, 0, "Windows"), (6, 0, "Games"), (7, 4, "Start Menu"), (8, 1, "Other"), (9, 6, "Me"), (10, 3, "Windows"),
            (20, 3, "note.txt"), (21, 4, "note.txt"), (22, 5, "note.txt"), (23, 6, "note.txt"), (24, 7, "note.lnk"), (25, 8, "note.txt"), (26, 9, "note.txt"), (27, 10, "note.txt"), (28, 0, "note.txt"),
        ] {
            i.insert(at, parent, name);
        }
        let mut hits = best(&i, 'C', &["note".into()], r"C:\Users\me", &|_| Some(0));
        hits.sort();
        let got: Vec<_> = hits.into_iter().map(|h| (h.0.1, h.2[3..].to_string())).collect();
        let want = [(1, r"Users\Me\Documents\Windows\note.txt"), (1, r"Users\Me\Documents\note.txt"), (2, r"Games\Me\note.txt"), (2, r"Games\note.txt"), (2, r"Users\Other\note.txt"), (2, "note.txt"), (3, r"Users\Me\AppData\note.txt"), (3, r"Windows\note.txt")];
        assert_eq!(got, want.map(|w| (w.0, w.1.to_string())));
        assert!(best(&i, 'D', &["note".into()], r"C:\Users\me", &|_| Some(0)).iter().all(|h| h.0.1 != HOME));
    }

    #[test]
    fn files_below_a_folder_by_their_ending() {
        let mut i = Index::default();
        for (at, parent, name) in [(1, 0, "Users"), (2, 1, "Me"), (3, 2, "Work"), (4, 0, "Me"), (5, 3, "a.TXT"), (6, 3, "b.exe"), (7, 4, "c.txt"), (8, 2, "d.md"), (9, 0, "e.txt"), (10, 3, "txt")] {
            i.insert(at, parent, name);
        }
        let of = |folder: &str| below(&i, 'C', folder, &["txt", "md"]).map(|mut v| {
            v.sort();
            v
        });
        assert_eq!(of(r"\users\me").unwrap(), [r"C:\Users\Me\Work\a.TXT", r"C:\Users\Me\d.md"]);
        assert_eq!(of("").unwrap().len(), 4);
        assert_eq!(of(r"\Users\Gone"), None);
        // the folder of the same name somewhere else is another one
        assert_eq!(of(r"\Me").unwrap(), [r"C:\Me\c.txt"]);
    }

    #[test]
    fn the_name_that_was_asked_for_comes_first_anywhere() {
        let mut i = Index::default();
        for (at, parent, name) in [(1, 0, "Users"), (2, 1, "me"), (3, 0, "Windows"), (4, 0, "Git"), (5, 3, "hosts"), (6, 2, "ghosts"), (7, 4, "hostsaccess"), (8, 2, "hosts of all")] {
            i.insert(at, parent, name);
        }
        let mut hits = best(&i, 'C', &["hosts".into()], r"C:\Users\me", &|n| Some(if n == "hosts" { 0 } else if n.starts_with("hosts") { 1 } else { 3 }));
        hits.sort();
        assert_eq!(hits.iter().map(|h| &h.2[3..]).collect::<Vec<_>>(), [r"Windows\hosts", r"Users\me\hosts of all", r"Git\hostsaccess", r"Users\me\ghosts"]);
    }

    #[test]
    fn a_circle_of_folders_ends() {
        let mut i = Index::default();
        for (at, parent) in [(1, 2), (2, 1), (3, 1)] {
            i.insert(at, parent, "loop");
        }
        assert_eq!(query(&i, 'C', &["loop".into()]).1, 3);
    }

    #[test]
    fn what_is_gone_is_not_found() {
        let dir = std::env::temp_dir().join(format!("smooth-newest-{}", std::process::id()));
        fs::create_dir_all(dir.join("there")).unwrap();
        let p = |n: &str| dir.join(n).to_string_lossy().into_owned();
        let found = newest(vec![((1, 1), 4, p("gone")), ((2, 1), 5, p("there"))], 8);
        assert_eq!(found, [Found { path: p("there"), folder: true }]);
        fs::remove_dir_all(dir).unwrap();
    }
}
