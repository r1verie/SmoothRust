//! The log of the shell: when it was started, and why something in it ended.
use std::path::Path;

/// A line at the end of the log, which never grows much.
pub fn note(log: &Path, what: &str) {
    use std::io::Write;
    if std::fs::metadata(log).is_ok_and(|m| m.len() > 64 * 1024) {
        let _ = std::fs::remove_file(log);
    }
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(log) {
        // One write, or two processes would mix their lines.
        let _ = f.write_all(format!("{what}\n").as_bytes());
    }
}
