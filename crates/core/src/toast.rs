//! What a notification says and shows, taken from its original text (XML).

/// The words in it, one entry for each piece of text that is not empty.
pub fn lines(xml: &str) -> Vec<String> {
    let mut out = vec![];
    // Buttons and fields come after the visible part.
    let mut rest = &xml[..xml.find("</visual").unwrap_or(xml.len())];
    while let Some(i) = rest.find("<text") {
        rest = &rest[i + 5..];
        let Some(end) = end_of_tag(rest) else { break };
        let (tag, after) = (&rest[..end], &rest[end + 1..]);
        rest = after;
        if tag.ends_with('/') || !tag.is_empty() && !tag.starts_with(char::is_whitespace) {
            continue;
        }
        let Some(n) = after.find("</text") else { break };
        let words = match after[..n].trim().strip_prefix("<![CDATA[").and_then(|t| t.strip_suffix("]]>")) {
            Some(t) => t.trim().to_string(),
            None => plain(&after[..n]).trim().to_string(),
        };
        rest = &after[n..];
        if !words.is_empty() {
            // However a file ends its lines, XML has only one way.
            out.push(words.replace("\r\n", "\n"));
        }
    }
    out
}
/// A call, an alarm or a reminder: it stays until somebody presses one of its buttons.
pub fn needs_answer(xml: &str) -> bool {
    let Some(rest) = xml.find("<toast").map(|i| &xml[i + 6..]) else { return false };
    let tag = &rest[..end_of_tag(rest).unwrap_or(rest.len())];
    let Some(value) = tag.find("scenario").and_then(|i| tag[i + 8..].trim_start().strip_prefix('=')) else { return false };
    let value = value.trim_start().trim_start_matches(['"', '\'']).to_ascii_lowercase();
    ["incomingcall", "alarm", "reminder"].iter().any(|s| value.starts_with(s))
}
/// A `>` inside of quotes does not end a tag.
fn end_of_tag(s: &str) -> Option<usize> {
    let mut quote = None;
    s.char_indices().find_map(|(i, c)| {
        match (quote, c) {
            (None, '>') => return Some(i),
            (None, '"' | '\'') => quote = Some(c),
            (Some(q), _) if q == c => quote = None,
            _ => {}
        }
        None
    })
}

/// A picture shown beside the words, usually whoever wrote them.
#[derive(Clone, Debug, PartialEq)]
pub struct Face {
    pub path: String,
    pub round: bool,
}

/// The picture that stands in for the app's icon, if it is a file on this PC.
pub fn face(xml: &str) -> Option<Face> {
    let mut rest = xml;
    while let Some(i) = rest.find("<image") {
        rest = &rest[i + 6..];
        let tag = &rest[..rest.find('>')?];
        if attr(tag, "placement").is_some_and(|p| p.eq_ignore_ascii_case("appLogoOverride")) {
            let path = file(&attr(tag, "src")?)?;
            return Some(Face { path, round: attr(tag, "hint-crop").is_some_and(|c| c.eq_ignore_ascii_case("circle")) });
        }
    }
    None
}

/// What a click on a notification does.
#[derive(Clone, Debug, PartialEq)]
pub enum Click {
    /// An address anybody can open.
    Open(String),
    /// The program that sent it gets these words back, and only that one knows what they mean.
    Tell(String),
    /// It says nothing about clicks, but has this name, by which its program may know it.
    Named(String),
}
/// The words in the first tag.
fn head(xml: &str) -> Option<&str> {
    let rest = &xml[xml.find("<toast")? + 6..];
    let tag = &rest[..end_of_tag(rest)?];
    tag.starts_with(char::is_whitespace).then_some(tag)
}
/// What a click on it does, if it says so.
pub fn click(xml: &str) -> Option<Click> {
    let tag = head(xml)?;
    let words = attr(tag, "launch").filter(|w| !w.is_empty())?;
    match attr(tag, "activationType").unwrap_or_default().to_ascii_lowercase().as_str() {
        "protocol" => is_link(&words).then_some(Click::Open(words)),
        "" | "foreground" | "background" => Some(Click::Tell(words)),
        _ => None,
    }
}
/// What a click on one with this name does. Programs made with Electron rarely write anything about clicks into a
/// notification: they remember which one leads where.
pub fn click_named(xml: &str, tag: &str) -> Option<Click> {
    // Mostly the first tag says nothing at all.
    let elsewhere = head(xml).is_some_and(|t| attr(t, "activationType").is_some());
    click(xml).or_else(|| (xml.contains("<toast") && !elsewhere && tag_words(tag).is_some()).then(|| Click::Named(tag.into())))
}
/// How a program made with Electron is told that the notification of this name was clicked. It takes the words apart at
/// these signs, so a name with one of them would not arrive whole.
pub fn tag_words(tag: &str) -> Option<String> {
    (!tag.is_empty() && !tag.contains(['&', '='])).then(|| format!("type=click&tag={tag}"))
}
/// The class that an app of a package names for such words, in the manifest of the package.
pub fn listener(manifest: &str, app: &str) -> Option<String> {
    let of = |s: &str, name| attr(&s[..end_of_tag(s)?], name);
    let own = manifest.split("<Application").skip(1).find(|a| of(a, "Id").is_some_and(|id| id == app))?;
    of(&own[own.find("ToastNotificationActivation")?..], "ToastActivatorCLSID")
}
/// `ms-settings:…` or `https://…`, but no file and nothing that starts a program by its path. A notification has no reason
/// either to look through folders of another computer, or to start a troubleshooter that runs what it is told.
fn is_link(s: &str) -> bool {
    let Some((scheme, _)) = s.split_once(':') else { return false };
    // One letter is a drive.
    let named = scheme.len() > 1 && scheme.starts_with(|c: char| c.is_ascii_alphabetic()) && scheme.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'));
    named && !["file", "shell", "search", "search-ms", "ms-msdt"].iter().any(|n| scheme.eq_ignore_ascii_case(n))
}

fn attr(tag: &str, name: &str) -> Option<String> {
    let mut at = 0;
    loop {
        let i = at + tag[at..].find(name)?;
        at = i + name.len();
        let Some(v) = tag[at..].trim_start().strip_prefix('=').map(str::trim_start) else { continue };
        if !tag[..i].ends_with(char::is_whitespace) {
            continue;
        }
        let q = v.chars().next().filter(|c| matches!(c, '"' | '\''))?;
        let v = &v[1..];
        return Some(plain(&v[..v.find(q)?]));
    }
}
fn plain(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let end = rest.find(';').unwrap_or(0);
        let c = match rest.get(1..end).unwrap_or("") {
            "quot" => Some('"'),
            "apos" => Some('\''),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "amp" => Some('&'),
            n => n.strip_prefix('#').and_then(|n| n.strip_prefix(['x', 'X']).map_or_else(|| n.parse().ok(), |h| u32::from_str_radix(h, 16).ok())).and_then(char::from_u32),
        };
        // Whatever it is instead stays as it is.
        out.push(c.unwrap_or('&'));
        rest = &rest[if c.is_some() { end + 1 } else { 1 }..];
    }
    out + rest
}
/// `C:\…` or `file:///C:/…`. Whatever would have to be fetched is left alone.
fn file(src: &str) -> Option<String> {
    let p = match src.get(..5) {
        Some(f) if f.eq_ignore_ascii_case("file:") => decode(src[5..].trim_start_matches('/')),
        _ => src.to_string(),
    };
    let p = p.replace('/', "\\");
    let b = p.as_bytes();
    (b.len() > 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && b[2] == b'\\').then_some(p)
}
fn decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = vec![];
    let mut i = 0;
    while i < b.len() {
        match (b[i], s.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(h, 16).ok())) {
            (b'%', Some(c)) => {
                out.push(c);
                i += 3;
            }
            (c, _) => {
                out.push(c);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn link(xml: &str) -> Option<String> {
        click(xml).and_then(|c| if let Click::Open(l) = c { Some(l) } else { None })
    }
    #[test]
    fn a_name_will_do_when_nothing_is_said_about_clicks() {
        let named = |xml, tag| click_named(xml, tag);
        assert_eq!(named("<toast><visual/></toast>", "7c1e-4b"), Some(Click::Named("7c1e-4b".into())));
        assert_eq!(named(r#"<toast launch=""/>"#, "a"), Some(Click::Named("a".into())));
        assert_eq!(named(r#"<toast launch="chat=7"/>"#, "a"), Some(Click::Tell("chat=7".into())));
        for (xml, tag) in [("<toast/>", ""), ("<toast/>", "a&type=reply"), ("<toast/>", "a=b"), ("", "a"), (r#"<toast activationType="protocol" launch="calc.exe"/>"#, "a")] {
            assert_eq!(named(xml, tag), None, "{xml} {tag}");
        }
        assert_eq!(tag_words("n#https://a.b#07").as_deref(), Some("type=click&tag=n#https://a.b#07"));
    }
    #[test]
    fn finds_who_hears_a_click() {
        let m = r#"<Package><Applications><Application Id="Other" Executable="o.exe"><uap:VisualElements/></Application>
            <Application Id="App" Executable="a.exe"><Extensions><desktop:Extension Category="windows.toastNotificationActivation">
            <desktop:ToastNotificationActivation ToastActivatorCLSID="0a-1b"/></desktop:Extension></Extensions></Application></Applications></Package>"#;
        assert_eq!(listener(m, "App").as_deref(), Some("0a-1b"));
        assert_eq!((listener(m, "Other"), listener(m, "None")), (None, None));
    }
    #[test]
    fn calls_and_alarms_need_an_answer() {
        for x in [r#"<toast launch="a>b" scenario="incomingCall"><visual/>"#, "<toast scenario = 'alarm'>", r#"<toast scenario="reminder" duration="long">"#] {
            assert!(needs_answer(x), "{x}");
        }
        // The word in a message says nothing.
        for x in ["<toast><visual><text>scenario=\"alarm\"</text></visual></toast>", r#"<toast scenario="default">"#, r#"<toast scenario="urgent">"#, "<toast>", ""] {
            assert!(!needs_answer(x), "{x}");
        }
    }
    #[test]
    fn reads_the_words() {
        let xml = &r#"<toast launch="a>b"><visual><binding template="ToastGeneric"><text hint-maxLines="1"> Ola &amp; Jan </text><text/><text></text>
            <image src="x"/><group><subgroup><text id='2' lang="a>b">1 &lt; 2 &#380;&#x142;&nbsp;</text></subgroup></group><text><![CDATA[a & b]]></text><text>c{end}d</text></binding></visual>
            <actions><input id="r" type="text"/><action content="x"/><text>no</text></actions></toast>"#
            .replace("{end}", "\r\n");
        assert_eq!(lines(xml), ["Ola & Jan", "1 < 2 żł&nbsp;", "a & b", "c\nd"]);
        for x in ["", "<text", "<text>", "<text>ą", "<texts>a</texts>", "<text a=\"", "<toast><visual/></toast>", "&", "<text>&</text"] {
            assert!(lines(x).iter().all(|l| l == "&"), "{x}");
        }
    }
    #[test]
    fn finds_who_wrote() {
        let f = |p: &str, round| Some(Face { path: p.into(), round });
        assert_eq!(face(r#"<toast><image placement="hero" src="C:\a.png"/><image placement="appLogoOverride" hint-crop="circle" src="C:\b &amp; c.png"/></toast>"#), f(r"C:\b & c.png", true));
        assert_eq!(face("<image src='file:///C%3A%5CTemp%5Cz%C4%85b.png' placement = 'appLogoOverride'/>"), f(r"C:\Temp\ząb.png", false));
        assert_eq!(face(r#"<image id="1" placement="appLogoOverride" src="C:\Temp/x"/>"#), f(r"C:\Temp\x", false));
    }
    #[test]
    fn finds_where_a_click_leads() {
        let to = |l: &str| Some(l.to_string());
        assert_eq!(link(r#"<toast activationType="protocol" launch="ms-settings:printers"><visual/></toast>"#), to("ms-settings:printers"));
        assert_eq!(link("<?xml version='1.0'?><toast launch='https://example.com/?a=1&amp;b=>' scenario='reminder' activationType = 'Protocol'/>"), to("https://example.com/?a=1&b=>"));
        for x in [
            "",
            "<toast",
            "<toast>",
            "<toasts activationType=\"protocol\" launch=\"a-b:c\"/>",
            // Only the program itself knows what this means.
            r#"<toast launch="ms-settings:printers"/>"#,
            r#"<toast activationType="foreground" launch="ms-settings:printers"/>"#,
            r#"<toast activationType="protocol"/>"#,
            // A button leads somewhere else than the notification.
            r#"<toast><actions><action activationType="protocol" launch="ms-settings:printers"/></actions></toast>"#,
            // Nothing that would start a program or open a file.
            r#"<toast activationType="protocol" launch=""/>"#,
            r#"<toast activationType="protocol" launch="calc.exe"/>"#,
            r#"<toast activationType="protocol" launch="C:\Windows\notepad.exe"/>"#,
            r#"<toast activationType="protocol" launch="\\server\a.exe"/>"#,
            r#"<toast activationType="protocol" launch="File:///C:/Windows/notepad.exe"/>"#,
            r#"<toast activationType="protocol" launch="shell:AppsFolder\x"/>"#,
            r#"<toast activationType="protocol" launch=" ms-settings:printers"/>"#,
            r#"<toast activationType="protocol" launch="1a:b"/>"#,
        ] {
            assert_eq!(link(x), None, "{x}");
        }
    }
    #[test]
    fn leaves_the_rest_alone() {
        for x in [
            "",
            "<image",
            "<image >",
            r#"<image src="C:\a.png"/>"#,
            r#"<image placement="appLogoOverride" src="https://example.com/a.png"/>"#,
            r#"<image placement="appLogoOverride" src="ms-appx:///a.png"/>"#,
            r#"<image placement="appLogoOverride" src="\\server\a.png"/>"#,
            r#"<image placement="appLogoOverride" xsrc="C:\a.png"/>"#,
            "<image placement=\"appLogoOverride\" src=\"ą",
        ] {
            assert_eq!(face(x), None, "{x}");
        }
    }
}
