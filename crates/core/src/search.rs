//! Ranking for Start and Alt+Tab: accent-blind, forgiving, and fast enough to run on every key.

pub fn fold(c: char) -> char {
    match c.to_lowercase().next().unwrap_or(c) {
        'ą' | 'á' | 'à' | 'â' | 'ä' | 'ã' | 'å' | 'ă' => 'a',
        'ć' | 'ç' | 'č' => 'c',
        'ď' | 'đ' => 'd',
        'ę' | 'é' | 'è' | 'ê' | 'ë' | 'ě' => 'e',
        'í' | 'ì' | 'î' | 'ï' => 'i',
        'ł' | 'ľ' | 'ĺ' => 'l',
        'ń' | 'ñ' | 'ň' => 'n',
        'ó' | 'ò' | 'ô' | 'ö' | 'õ' | 'ø' | 'ő' => 'o',
        'ř' | 'ŕ' => 'r',
        'ś' | 'š' | 'ß' | 'ș' | 'ş' => 's',
        'ť' | 'ț' | 'ţ' => 't',
        'ú' | 'ù' | 'û' | 'ü' | 'ů' | 'ű' => 'u',
        'ź' | 'ż' | 'ž' => 'z',
        'ý' | 'ÿ' => 'y',
        c => c,
    }
}

/// Higher is better; `None` when `query` does not match. Every query word must match somewhere.
pub fn score(query: &str, name: &str) -> Option<i32> {
    let name: Vec<char> = name.chars().collect();
    let low: Vec<char> = name.iter().map(|&c| fold(c)).collect();
    let start = |i: usize| i == 0 || !low[i - 1].is_alphanumeric() || (name[i].is_uppercase() && name[i - 1].is_lowercase()) || (low[i].is_ascii_digit() && !low[i - 1].is_ascii_digit());
    let mut total = 0;
    let mut any = false;
    for word in query.split_whitespace() {
        any = true;
        let q: Vec<char> = word.chars().map(fold).collect();
        total += word_score(&q, &low, &start)?;
    }
    any.then_some(total - (low.len() as i32) / 4)
}

fn word_score(q: &[char], low: &[char], start: &dyn Fn(usize) -> bool) -> Option<i32> {
    let n = q.len();
    if n > low.len() {
        return None;
    }
    let mut best: Option<i32> = None;
    for i in 0..=low.len() - n {
        if low[i..i + n] == *q {
            let s = if i == 0 && n == low.len() {
                1000
            } else if i == 0 {
                800
            } else if start(i) {
                600
            } else {
                300 - i.min(40) as i32
            };
            best = best.max(Some(s + n as i32 * 4));
        }
    }
    if best.is_some() {
        return best;
    }
    // Initials: "vsc" finds Visual Studio Code.
    let initials: Vec<char> = (0..low.len()).filter(|&i| low[i].is_alphanumeric() && start(i)).map(|i| low[i]).collect();
    if n >= 2 && initials.starts_with(q) {
        return Some(500 + n as i32 * 4);
    }
    // Letters in order, starting at a word, without big holes.
    if n < 3 {
        return None;
    }
    (0..low.len())
        .filter(|&i| low[i] == q[0] && start(i))
        .filter_map(|s| {
            let (mut at, mut gaps) = (s, 0i32);
            for &c in &q[1..] {
                let next = low[at + 1..].iter().position(|&x| x == c)?;
                gaps += next as i32;
                at += next + 1;
            }
            (gaps <= n as i32).then_some(200 - gaps * 15)
        })
        .max()
}

/// What a search is limited to, by what is written before a colon: `app:chrome`, `folder:music`, `.pdf:bill`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Only {
    All,
    Apps,
    Files,
    Folders,
    /// Files whose name ends in this, in small letters and without the first dot.
    Ending(String),
}
/// That, and what is looked for in it. The words are understood in English and in the language in use.
pub fn only(query: &str) -> (Only, &str) {
    use crate::i18n::tr;
    let q = query.trim();
    let Some((key, rest)) = q.split_once(':') else { return (Only::All, q) };
    if let Some(end) = key.strip_prefix('.') {
        let whole = !end.is_empty() && end.chars().count() <= 12 && end.chars().all(|c| c.is_alphanumeric() || "._-+".contains(c));
        return if whole { (Only::Ending(end.to_lowercase()), rest.trim()) } else { (Only::All, q) };
    }
    // `file:///C:/a.txt` is an address.
    if rest.starts_with("//") {
        return (Only::All, q);
    }
    let plain = |t: &str| t.chars().map(fold).collect::<String>();
    let key = plain(key);
    let is = |words: &[&'static str]| words.iter().any(|w| key == plain(w) || key == plain(tr(w)));
    match () {
        _ if is(&["App", "Apps"]) => (Only::Apps, rest.trim()),
        _ if is(&["File", "Files"]) => (Only::Files, rest.trim()),
        _ if is(&["Folder"]) || key == "folders" => (Only::Folders, rest.trim()),
        _ => (Only::All, q),
    }
}
impl Only {
    /// Whether something on a disk may be shown. `name` in small letters.
    pub fn fits(&self, name: &str, folder: bool) -> bool {
        match self {
            Only::All => true,
            Only::Apps => false,
            Only::Files => !folder,
            Only::Folders => folder,
            Only::Ending(e) => !folder && name.strip_suffix(e.as_str()).is_some_and(|n| n.ends_with('.')),
        }
    }
}

/// `yt lofi` and friends. Returns the label and the address.
pub fn shortcut(query: &str) -> Option<(&'static str, String)> {
    let (key, rest) = query.trim().split_once(' ')?;
    let rest = rest.trim();
    if rest.is_empty() {
        return None;
    }
    let (name, base) = match key.to_lowercase().as_str() {
        "yt" => ("YouTube", "https://www.youtube.com/results?search_query="),
        "gh" => ("GitHub", "https://github.com/search?q="),
        "wiki" | "w" => ("Wikipedia", "https://en.wikipedia.org/w/index.php?search="),
        "maps" => ("Google Maps", "https://www.google.com/maps/search/"),
        "so" => ("Stack Overflow", "https://stackoverflow.com/search?q="),
        "crates" => ("crates.io", "https://crates.io/search?q="),
        _ => return None,
    };
    Some((name, format!("{base}{}", encode(rest))))
}

pub fn encode(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

/// `example.com/x` typed into search is an address, `file.txt` is not.
pub fn as_url(q: &str) -> Option<String> {
    let q = q.trim();
    if q.contains(char::is_whitespace) {
        return None;
    }
    if ["https://", "http://"].iter().any(|s| q.get(..s.len()).is_some_and(|b| b.eq_ignore_ascii_case(s))) {
        return (q.len() > 10).then(|| q.to_string());
    }
    let host = q.split(['/', '?', '#']).next()?;
    let (host, port) = host.split_once(':').unwrap_or((host, "443"));
    let tld = host.rsplit('.').next()?.to_ascii_lowercase();
    let known = ["com", "org", "net", "io", "dev", "pl", "eu", "de", "uk", "app", "ai", "gg", "tv", "me", "co", "gov", "edu", "xyz", "rs"];
    (host.contains('.') && !host.starts_with('.') && !host.contains('@') && port.parse::<u16>().is_ok() && known.contains(&tld.as_str())).then(|| format!("https://{q}"))
}

/// Whether each word of `query` is somewhere in one of the texts. Letters count as in `score`: "ł" is found with "l".
pub fn mentions(query: &str, texts: &[&str]) -> bool {
    let plain = |t: &str| t.chars().map(fold).collect::<String>();
    let texts: Vec<String> = texts.iter().map(|t| plain(t)).collect();
    query.split_whitespace().map(plain).all(|w| texts.iter().any(|t| t.contains(&w)))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_word_before_a_colon_limits_the_search() {
        assert_eq!(only("app:chrome"), (Only::Apps, "chrome"));
        assert_eq!(only(" Apps: visual code "), (Only::Apps, "visual code"));
        assert_eq!(only(".EXE:chrome"), (Only::Ending("exe".into()), "chrome"));
        assert_eq!(only(".tar.gz:"), (Only::Ending("tar.gz".into()), ""));
        assert_eq!((only("file:a b").0, only("folders:x").0), (Only::Files, Only::Folders));
        for q in ["chrome", "10:30", "file:///C:/a.txt", "https://a.b", r"c:\x", ". :x", "note: this", ":x", ".:x"] {
            assert_eq!(only(q), (Only::All, q), "{q}");
        }
        let exe = Only::Ending("exe".into());
        assert!(exe.fits("chrome.exe", false) && !exe.fits("chrome.exe", true) && !exe.fits("exe", false) && !exe.fits("a.notexe", false));
        assert!(Only::Folders.fits("a", true) && !Only::Files.fits("a", true) && !Only::Apps.fits("a", false));
    }
    #[test]
    fn words_in_any_order_and_from_any_of_the_texts() {
        let row = ["Pokaż ostatnie pliki", "Start"];
        for q in ["pokaz", "PLIKI start", "ostat", "  ", "start poka"] {
            assert!(mentions(q, &row), "{q}");
        }
        for q in ["pliku", "start okno"] {
            assert!(!mentions(q, &row), "{q}");
        }
    }
    fn best<'a>(q: &str, names: &[&'a str]) -> Option<&'a str> {
        names.iter().filter_map(|n| score(q, n).map(|s| (s, *n))).max_by_key(|x| x.0).map(|x| x.1)
    }
    #[test]
    fn ranks() {
        let apps = ["Visual Studio Code", "Discord", "Disk Cleanup", "Microsoft Edge", "Settings", "Źródło", "Paint 3D", "Notepad++", "Steam"];
        assert_eq!(best("disc", &apps), Some("Discord"));
        assert_eq!(best("vsc", &apps), Some("Visual Studio Code"));
        assert_eq!(best("code", &apps), Some("Visual Studio Code"));
        assert_eq!(best("zrodlo", &apps), Some("Źródło"));
        assert_eq!(best("edge mic", &apps), Some("Microsoft Edge"));
        assert_eq!(best("dscrd", &apps), Some("Discord"));
        assert_eq!(best("qqq", &apps), None);
        assert_eq!(best("", &apps), None);
        assert!(score("steam", "Steam") > score("steam", "Steam Support Center"));
    }
    #[test]
    fn accents_need_not_be_typed() {
        for (typed, name) in
            [("priklad", "Příklad"), ("tazky", "Ťažký"), ("dabel", "Ďábel"), ("lubica", "Ľubica"), ("erzsebet furdo", "Erzsébet Fürdő"), ("stiri tari", "Știri Țări"), ("dorde", "Đorđe")]
        {
            assert!(score(typed, name).is_some(), "{typed}");
            assert_eq!(score(typed, name), score(name, name), "{typed}");
        }
    }
    #[test]
    fn urls_and_shortcuts() {
        assert_eq!(as_url("github.com/x").as_deref(), Some("https://github.com/x"));
        assert_eq!(as_url("notes.txt"), None);
        assert_eq!(as_url("hello world.com"), None);
        for q in ["GITHUB.COM", "example.com:8443/x", "example.com?q=a.b", "example.com#top"] {
            assert_eq!(as_url(q), Some(format!("https://{q}")));
        }
        assert_eq!(as_url("HTTPS://Example.com").as_deref(), Some("HTTPS://Example.com"));
        for q in ["ola@example.com", "example.com:x", "example.com:", "example.com:99999", "notes.txt?a.com", ".com:80", "https://"] {
            assert_eq!(as_url(q), None, "{q}");
        }
        assert_eq!(shortcut("yt lo fi").unwrap().1, "https://www.youtube.com/results?search_query=lo%20fi");
        assert_eq!(encode("zażółć"), "za%C5%BC%C3%B3%C5%82%C4%87");
    }
}
