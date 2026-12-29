//! `text:words` in the search field: files that say it, not files that are called so. Newest first, as they are found.
use super::*;
use std::sync::Mutex;
use winrust_common::content::{self, Query};

/// Where to look: the folder that was typed, or else what the search field is set to.
fn places(asked: &Query, scope: SearchScope, dir: &Path) -> Vec<String> {
    match (scope, drive_of(dir)) {
        _ if asked.folder.is_some() => asked.folder.iter().cloned().collect(),
        (SearchScope::All, _) => crate::recycle::drives().into_iter().map(|d| d.to_string()).collect(),
        (SearchScope::Drive, Some(d)) => vec![format!("{d}:\\")],
        _ => vec![dir.to_string_lossy().into_owned()],
    }
}

pub(super) fn start(h: HWND, q: &str, asked: Query, scope: SearchScope, dir: &Path) {
    let places = places(&asked, scope, dir);
    let where_ = if let [one] = &places[..] { format!(" - {one}") } else { String::new() };
    prepare_search_list(h, q, Vec::new(), &where_, "", true);
    let (era, hw, q) = (wm::LISTING.current(), h as isize, q.to_string());
    std::thread::spawn(move || {
        let send = |rows, done| { let _ = wm::SEARCH.post(hw, SearchStep { era, q: q.clone(), where_: where_.clone(), rows, done, cut: false, flipped: false }); };
        for folder in places {
            let asked = Query { phrase: asked.phrase.clone(), exts: asked.exts.clone(), folder: Some(folder) };
            // Each time all that were found so far are given, by one thread at a time.
            let given = Mutex::new(0);
            content::search(&asked, || wm::LISTING.is_live(era), |hits| {
                let mut n = given.lock().unwrap_or_else(|e| e.into_inner());
                let rows: Vec<Row> = hits[(*n).min(hits.len())..].iter().map(|p| row(p.clone(), fs::metadata(p).ok().as_ref())).collect();
                *n = hits.len();
                if !rows.is_empty() { send(rows, false); }
            });
        }
        content::release();
        if wm::LISTING.is_live(era) { send(Vec::new(), true); }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_looks_where_the_field_says() {
        let q = |s: &str| content::parse(s).unwrap();
        let dir = Path::new(r"D:\Work");
        assert_eq!(places(&q("text:a"), SearchScope::Folder, dir), [r"D:\Work"]);
        assert_eq!(places(&q("text:a"), SearchScope::Drive, dir), [r"D:\"]);
        assert_eq!(places(&q(r"text:a C:\Other"), SearchScope::Drive, dir), [r"C:\Other"]);
        assert!(!places(&q("text:a"), SearchScope::All, dir).is_empty());
    }
}
