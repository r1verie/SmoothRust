//! Looking at folders and taking them away, without ever leaving through a link.
use super::*;

/// A folder that is still being filled counts as new: two days, and never what this start of Windows made.
pub(super) fn age() -> Duration {
    let up = unsafe { windows_sys::Win32::System::SystemInformation::GetTickCount64() };
    Duration::from_secs(2 * 86400).max(Duration::from_millis(up))
}

/// Bytes at `p`, not through links.
pub(super) fn size_of(p: &Path) -> u64 {
    let Ok(m) = p.symlink_metadata() else { return 0 };
    if m.file_type().is_symlink() {
        0
    } else if m.is_dir() {
        fs::read_dir(p).into_iter().flatten().flatten().map(|e| if e.file_type().is_ok_and(|t| t.is_file()) { e.metadata().map_or(0, |m| m.len()) } else { size_of(&e.path()) }).sum()
    } else {
        m.len()
    }
}

/// True when `p` or a folder above it is a symlink or junction. A user can put one in place of %TEMP%, a cache or the
/// quarantine, and the cleaner would then delete or move what it points at.
// Checked right before use, not held open: a swap during the operation itself still wins.
pub(super) fn linked(p: &Path) -> bool { p.ancestors().any(|a| a.symlink_metadata().is_ok_and(|m| m.file_type().is_symlink())) }

/// Neither written nor made within `age`; a folder: nothing in it either. What cannot be read counts as new.
pub(super) fn older(p: &Path, age: Duration) -> bool {
    older_depth(p, age, 64)
}

fn older_depth(p: &Path, age: Duration, depth: usize) -> bool {
    let Ok(m) = p.symlink_metadata() else { return false };
    let own = [m.modified(), m.created()].into_iter().all(|t| t.is_ok_and(|t| t.elapsed().is_ok_and(|e| e >= age)));
    if !own || m.file_type().is_symlink() || !m.is_dir() {
        return own;
    }
    let Ok(rd) = fs::read_dir(p) else { return false };
    depth > 0 && rd.into_iter().all(|e| e.is_ok_and(|e| older_depth(&e.path(), age, depth - 1)))
}

/// What lies in `dir` and is old, whole: a folder with one new file in it stays as it is.
pub(super) fn leftovers(dir: &Path) -> Vec<PathBuf> {
    leftovers_of(dir, age())
}

pub(super) fn leftovers_of(dir: &Path, age: Duration) -> Vec<PathBuf> {
    fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| older(p, age)).collect()
}

/// A file, a folder with all in it, or a link (never what it points at). What is in use stays.
pub(super) fn remove(p: &Path) {
    use std::os::windows::fs::FileTypeExt;
    let Ok(m) = p.symlink_metadata() else { return };
    let t = m.file_type();
    let _ = if t.is_symlink_dir() {
        fs::remove_dir(p)
    } else if t.is_dir() {
        // one file in use must not save the others
        fs::remove_dir_all(p).or_else(|_| {
            wipe(p);
            fs::remove_dir(p)
        })
    } else {
        fs::remove_file(p)
    };
}

/// Empties a folder.
pub(super) fn wipe(dir: &Path) {
    fs::read_dir(dir).into_iter().flatten().flatten().for_each(|e| remove(&e.path()));
}

/// Nobody wrote, read or made the file for `days`.
pub(super) fn quiet_for(m: &fs::Metadata, days: u64) -> bool {
    [m.modified(), m.accessed(), m.created()].into_iter().flatten().max().is_some_and(|t| t.elapsed().is_ok_and(|e| e > Duration::from_secs(days * 86400)))
}

pub(super) fn subdirs(base: &Path, pred: impl Fn(&str) -> bool) -> Vec<PathBuf> {
    fs::read_dir(base).into_iter().flatten().flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()) && pred(&e.file_name().to_string_lossy())).map(|e| e.path()).collect()
}
