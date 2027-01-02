//! What may be typed into the Run window: taken apart into what to open and what to give it.

/// `%NAME%` replaced by what `value` says; a name nobody knows stays as it is.
pub fn expand(line: &str, value: impl Fn(&str) -> Option<String>) -> String {
    let mut out = String::new();
    let mut rest = line;
    while let Some(start) = rest.find('%') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        match after.find('%').and_then(|end| Some((end, value(&after[..end]).filter(|_| end > 0)?))) {
            Some((end, v)) => {
                out.push_str(&v);
                rest = &after[end + 1..];
            }
            None => {
                out.push('%');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// What to open, and its arguments. A path with spaces needs no quotes where `exists` says that there is such a thing.
pub fn split(line: &str, exists: impl Fn(&str) -> bool) -> (String, String) {
    let line = line.trim();
    if let Some(quoted) = line.strip_prefix('"') {
        let (what, args) = quoted.split_once('"').unwrap_or((quoted, ""));
        return (what.into(), args.trim().into());
    }
    if exists(line) {
        return (line.into(), String::new());
    }
    // the longest beginning that is there, else the first word
    let cuts: Vec<usize> = line.match_indices(' ').map(|m| m.0).collect();
    let cut = cuts.iter().rev().find(|&&i| exists(&line[..i])).or(cuts.first()).copied();
    cut.map_or((line.into(), String::new()), |i| (line[..i].into(), line[i..].trim().into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn variables_are_replaced() {
        let value = |n: &str| (n == "TEMP").then(|| r"C:\t".to_string());
        assert_eq!(expand(r"%TEMP%\a", value), r"C:\t\a");
        assert_eq!(expand("100% of %nothing%", value), "100% of %nothing%");
        assert_eq!(expand("%%TEMP%", value), r"%C:\t");
    }

    #[test]
    fn a_line_is_taken_apart() {
        let exists = |p: &str| p == r"C:\Program Files\a.exe";
        let s = |l: &str| split(l, exists);
        let pair = |a: &str, b: &str| (a.to_string(), b.to_string());
        assert_eq!(s("notepad"), pair("notepad", ""));
        assert_eq!(s("ping -t  1.1.1.1"), pair("ping", "-t  1.1.1.1"));
        assert_eq!(s(r#""C:\a b\c.exe" /x"#), pair(r"C:\a b\c.exe", "/x"));
        assert_eq!(s(r"C:\Program Files\a.exe"), pair(r"C:\Program Files\a.exe", ""));
        assert_eq!(s(r"C:\Program Files\a.exe /x y"), pair(r"C:\Program Files\a.exe", "/x y"));
    }
}
