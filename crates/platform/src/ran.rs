//! What was typed into the Run window, where Windows itself keeps it. So ours and that of Windows know the same lines.
use crate::util::{reg_set_text, reg_text};
use windows::Win32::System::Registry::HKEY_CURRENT_USER;

const KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\RunMRU";
const ORDER: &str = "MRUList";
/// One for each letter.
const MOST: usize = 26;

/// The lines, the newest first. Each ends with a mark of the Run window.
fn read(order: &str, line: impl Fn(char) -> Option<String>) -> Vec<String> {
    order.chars().filter_map(line).map(|l| l.strip_suffix("\\1").map_or(l.clone(), str::to_string)).filter(|l| !l.trim().is_empty()).collect()
}
/// The letter a line goes to, and the new order. One that is known keeps its letter; with none left the oldest gives its own.
fn place(order: &str, known: impl Fn(char) -> Option<String>, line: &str) -> (char, String) {
    let mark = format!("{line}\\1");
    let same = order.chars().find(|c| known(*c).is_some_and(|l| l.eq_ignore_ascii_case(&mark)));
    let free = || ('a'..='z').take(MOST).find(|c| !order.contains(*c));
    let c = same.or_else(free).or_else(|| order.chars().last()).unwrap_or('a');
    (c, std::iter::once(c).chain(order.chars().filter(|o| *o != c)).collect())
}
fn value(c: char) -> Option<String> {
    reg_text(HKEY_CURRENT_USER, KEY, &c.to_string())
}

pub fn lines() -> Vec<String> {
    read(&reg_text(HKEY_CURRENT_USER, KEY, ORDER).unwrap_or_default(), value)
}
pub fn add(line: &str) {
    let order = reg_text(HKEY_CURRENT_USER, KEY, ORDER).unwrap_or_default();
    let (c, order) = place(&order, value, line);
    if reg_set_text(HKEY_CURRENT_USER, KEY, &c.to_string(), &format!("{line}\\1")).is_ok() {
        let _ = reg_set_text(HKEY_CURRENT_USER, KEY, ORDER, &order);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn known(c: char) -> Option<String> {
        match c {
            'a' => Some("explorer.exe\\1".into()),
            'b' => Some("ipconfig\\1".into()),
            'c' => Some("cmd\\1".into()),
            _ => None,
        }
    }
    #[test]
    fn the_newest_comes_first() {
        assert_eq!(read("cab", known), ["cmd", "explorer.exe", "ipconfig"]);
        assert!(read("", known).is_empty() && read("xyz", known).is_empty());
    }
    #[test]
    fn a_line_is_there_once() {
        assert_eq!(place("cab", known, "IPConfig"), ('b', "bca".into()));
        assert_eq!(place("cab", known, "winver"), ('d', "dcab".into()));
        assert_eq!(place("", known, "winver"), ('a', "a".into()));
        let all: String = ('a'..='z').collect();
        assert_eq!(place(&all, known, "winver").0, 'z');
    }
}
