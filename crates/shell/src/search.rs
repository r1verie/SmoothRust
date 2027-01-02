//! What typing in Start finds.
use crate::state::*;
use crate::ui::g;
use smooth_core::i18n::{own, tr};
use winrust_common::content;
use smooth_core::removal::Remove;
use smooth_core::search::Only;
use smooth_core::{calc, quickadd, search};

/// Pages of Windows settings people look for, with words they might type.
const PAGES: &[(&str, &str, char)] = &[
    ("Display", "ms-settings:display", g::SCREEN),
    ("Sound", "ms-settings:sound", g::SPEAKER),
    ("Bluetooth and devices", "ms-settings:bluetooth", g::BLUETOOTH),
    ("Wi-Fi", "ms-settings:network-wifi", g::WIFI[4]),
    ("Network and internet", "ms-settings:network", g::NETWORK),
    ("Wallpaper", "ms-settings:personalization-background", g::PICTURE),
    ("Colours", "ms-settings:personalization-colors", g::BRUSH),
    ("Installed apps", "ms-settings:appsfeatures", g::APPS),
    ("Default apps", "ms-settings:defaultapps", g::APPS),
    ("Startup apps", "ms-settings:startupapps", g::APPS),
    ("Windows Update", "ms-settings:windowsupdate", g::RESTART),
    ("Power and sleep", "ms-settings:powersleep", g::POWER),
    ("Storage", "ms-settings:storagesense", g::DISK),
    ("Mouse", "ms-settings:mousetouchpad", g::SETTINGS),
    ("Keyboard", "ms-settings:easeofaccess-keyboard", g::KEYBOARD),
    ("Language and region", "ms-settings:regionlanguage", g::GLOBE),
    ("Date and time", "ms-settings:dateandtime", g::CLOCK),
    ("Printers and scanners", "ms-settings:printers", g::FILE),
    ("Accounts", "ms-settings:yourinfo", g::PERSON),
    ("Privacy and security", "ms-settings:privacy", g::SHIELD),
    ("Windows Security", "windowsdefender:", g::SHIELD),
    ("Night light", "ms-settings:nightlight", g::NIGHT),
    ("Taskbar", "ms-settings:taskbar", g::APPS),
    ("About this PC", "ms-settings:about", g::INFO),
];

pub fn hit(title: &str, sub: &str, icon: IconRef, kind: &'static str, act: Act, score: i32) -> Hit {
    Hit { title: title.into(), sub: sub.into(), icon, act, kind, more: vec![], score }
}

pub fn app_hit(st: &State, id: &str, score: i32) -> Hit {
    let key = st.cfg.bar.icons.get(id).cloned().unwrap_or(id.into());
    let game = id.starts_with("steam:");
    let mut h = hit(&st.app_name(id), "", IconRef::App(key), if game { tr("Game") } else { tr("App") }, Act::Launch(id.into()), score);
    h.more = with_app(st, id).concat();
    h
}
/// Where the program of an app is.
pub fn place(st: &State, id: &str) -> Option<(char, &'static str, Act)> {
    let a = st.app(id);
    let act = match a {
        // A pinned program goes by its path.
        None if id.contains(":\\") => Act::Reveal(id.into()),
        Some(a) if a.target.contains(":\\") => Act::Reveal(a.target.clone()),
        Some(a) if !a.place.is_empty() => Act::Url(a.place.clone()),
        _ => return None,
    };
    Some((g::FOLDER, tr("Open file location"), act))
}
/// What else can be done with an app: to run it, to have it at hand, to be rid of it.
pub fn with_app(st: &State, id: &str) -> [Vec<(char, &'static str, Act)>; 3] {
    let mut run = vec![];
    if !id.starts_with("steam:") {
        run.push((g::SHIELD, tr("Run as administrator"), Act::Admin(id.into())));
    }
    run.extend(place(st, id));
    if let Some((family, _)) = id.split_once('!') {
        run.push((g::SETTINGS, tr("App settings"), Act::Url(format!("ms-settings:appsfeatures-app?{family}"))));
    }
    let mut v = vec![];
    let start = st.start_pins().contains(id);
    v.push(if start { (g::UNPIN, tr("Unpin from Start"), Act::StartPin(id.into(), false)) } else { (g::PIN, tr("Pin to Start"), Act::StartPin(id.into(), true)) });
    let bar = st.pins().iter().any(|p| p == id) && !st.cfg.bar.hidden_apps.iter().any(|h| h == id);
    v.push(if bar { (g::UNPIN, tr("Unpin from the bar"), Act::Unpin(id.into())) } else { (g::PIN, tr("Pin to the bar"), Act::Pin(id.into())) });
    v.push((g::HIDE, own("Hide from Start and search"), Act::HideStart(id.into(), true)));
    let gone = match st.app(id).map_or(&Remove::No, |a| &a.remove) {
        Remove::No => vec![],
        // Steam asks by itself, and the list of Windows has a button of its own.
        Remove::Steam(_) => vec![(g::DELETE, tr("Uninstall…"), Act::Uninstall(id.into()))],
        Remove::List => vec![(g::DELETE, tr("Uninstall…"), Act::Url("ms-settings:appsfeatures".into()))],
        Remove::Package(_) | Remove::Entry(_) => vec![(g::DELETE, tr("Uninstall…"), Act::Open(What::Menu(Menu::Uninstall(id.into()))))],
    };
    [run, v, gone]
}
/// After something was pinned or unpinned, with the results still on the screen.
pub fn pins_changed(st: &mut State) {
    let more: Vec<_> = st.results.iter().map(|h| if let Act::Launch(id) = &h.act { Some(with_app(st, id).concat()) } else { None }).collect();
    for (h, more) in st.results.iter_mut().zip(more) {
        h.more = more.unwrap_or(std::mem::take(&mut h.more));
    }
}
pub fn file_hit(f: &smooth_platform::files::Hit) -> Hit {
    let dir = std::path::Path::new(&f.path).parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
    let mut h = hit(&f.name, &dir, IconRef::File(f.path.clone()), if f.folder { tr("Folder") } else { tr("File") }, Act::Url(f.path.clone()), 59);
    h.more = vec![(g::FOLDER, tr("Show in folder"), Act::Reveal(f.path.clone())), (g::COPY, tr("Copy the path"), Act::Copy(f.path.clone()))];
    h
}

/// Whether files that say it are asked for, not files that are called so.
pub fn inside(st: &State, query: &str) -> bool {
    st.cfg.search.files && content::asked(query).is_some()
}
/// What stands there until the first one is found.
fn waiting(query: &str) -> Hit {
    let (title, sub) = match content::parse(query) {
        None => ("Type what the file says", r"You can add a type or a folder: invoice *.pdf D:\Work".to_string()),
        Some(q) => ("Looking inside files…", q.folder.unwrap_or_else(|| own("In your own folders").into())),
    };
    hit(own(title), &sub, IconRef::Glyph(g::SEARCH), own("Search"), Act::None, 0)
}
/// Is this file among them already?
fn has(v: &[Hit], path: &str) -> bool {
    v.iter().any(|h| matches!(&h.icon, IconRef::File(p) if p.eq_ignore_ascii_case(path)))
}
/// Add the files that are new.
pub fn join(v: &mut Vec<Hit>, more: impl IntoIterator<Item = Hit>) {
    for h in more {
        if !matches!(&h.icon, IconRef::File(p) if has(v, p)) {
            v.push(h);
        }
    }
}
/// The programs of apps, for `.exe:chrome`: most of them are where no search for files looks.
pub fn programs(st: &State, query: &str) -> Vec<Hit> {
    let (only, q) = search::only(query);
    if !matches!(only, Only::Ending(_)) {
        return vec![];
    }
    let mut v: Vec<(i32, Hit)> = vec![];
    for a in st.apps_shown().filter(|a| a.target.contains(":\\")) {
        let name = a.target.rsplit('\\').next().unwrap_or_default();
        let score = if q.is_empty() { Some(0) } else { search::score(q, name).max(search::score(q, &a.name)) };
        if let Some(s) = score.filter(|_| only.fits(&name.to_lowercase(), false) && !v.iter().any(|h| has(std::slice::from_ref(&h.1), &a.target))) {
            v.push((s, file_hit(&smooth_platform::files::Hit { name: name.into(), path: a.target.clone(), folder: false })));
        }
    }
    v.sort_by_key(|h| -h.0);
    v.into_iter().map(|h| h.1).collect()
}
fn apps(st: &State, q: &str) -> Vec<Hit> {
    let found = st.apps_shown().filter_map(|a| {
        let s = if q.is_empty() { 0 } else { search::score(q, &a.name)? };
        // Something already open or pinned is more likely to be meant.
        let known = st.tasks.iter().any(|t| t.id == a.id) as i32 * 25;
        Some(app_hit(st, &a.id, s + known))
    });
    found.collect()
}

/// Everything that can be answered at once. Files arrive later, from `file_hit`.
pub fn results(st: &State, query: &str) -> Vec<Hit> {
    let q = query.trim();
    if q.is_empty() {
        return vec![];
    }
    if inside(st, q) {
        return vec![waiting(q)];
    }
    let mut v = vec![];
    if let Some(p) = smooth_platform::files::typed_path(q) {
        // Until the disk has answered, so that Enter opens it at once and does not ask the web.
        let at = std::path::Path::new(&p);
        let (name, dir) = (at.file_name().unwrap_or(at.as_os_str()).to_string_lossy(), at.parent().map(|d| d.to_string_lossy()).unwrap_or_default());
        return vec![hit(&name, &dir, IconRef::Glyph(g::FILE), tr("File"), Act::Url(p.clone()), 58)];
    }
    match search::only(q) {
        (Only::All, _) => {}
        (Only::Apps, q) => {
            v = apps(st, q);
            sort(&mut v);
            return v;
        }
        _ => return programs(st, q),
    }
    if let Some(x) = calc::eval(q, smooth_platform::util::decimal_comma()) {
        let s = calc::show(x);
        v.push(hit(&s, q, IconRef::Glyph(g::CALC), tr("Result"), Act::Copy(s.replace(' ', "")), 1000));
    }
    let words: Vec<&str> = q.split_whitespace().collect();
    if let Some(s) = quickadd::timer(q) {
        v.push(hit(&format!("{} {}", tr("Timer"), smooth_core::i18n::exact(s)), "", IconRef::Glyph(g::TIMER), tr("Command"), Act::Timer(s), 990));
    }
    if let Some((name, url)) = search::shortcut(q) {
        v.push(hit(&format!("{}: {}", name, words[1..].join(" ")), "", IconRef::Glyph(g::GLOBE), tr("Web"), Act::Url(url), 950));
    }
    v.extend(apps(st, q));
    let commands: [(&'static str, char, Act); 14] = [
        ("Settings", g::SETTINGS, Act::Open(What::Settings(Page::General))),
        ("Lock", g::LOCK, Act::Session(Session::Lock)),
        ("Sleep", g::MOON, Act::Session(Session::Sleep)),
        ("Restart", g::RESTART, Act::Session(Session::Restart)),
        ("Shut down", g::POWER, Act::Session(Session::ShutDown)),
        ("Sign out", g::SIGN_OUT, Act::Session(Session::SignOut)),
        ("Focus", g::FOCUS, Act::Focus),
        ("Quick settings", g::SETTINGS, Act::Open(What::Quick(Quick::Main))),
        ("Screenshot", g::PICTURE, Act::Snip),
        ("Record screen", g::RECORD, Act::Record(false)),
        ("Record area", g::RECORD, Act::Record(true)),
        ("Clipboard", g::STASH, Act::Open(What::Clips)),
        ("Colour picker", g::PICKER, Act::ColorPicker),
        ("Weather", g::SUN, Act::Open(What::Weather)),
    ];
    for (name, glyph, act) in commands {
        if name == "Weather" && st.weather.is_none() {
            continue;
        }
        if let Some(s) = search::score(q, tr(name)).max(search::score(q, name)) {
            v.push(hit(tr(name), smooth_core::APP, IconRef::Glyph(glyph), tr("Command"), act, s - 30));
        }
    }
    v.extend(players(st, q));
    for (name, url, glyph) in PAGES {
        if let Some(s) = search::score(q, tr(name)).max(search::score(q, name)) {
            v.push(hit(tr(name), tr("Windows settings"), IconRef::Glyph(*glyph), tr("Settings"), Act::Url(url.to_string()), s - 45));
        }
    }
    v.extend(crate::tools::hits(st, q));
    for w in &st.wins {
        if q.chars().count() >= 3 {
            if let Some(s) = search::score(q, &w.title).filter(|s| *s > 100) {
                let id = st.owner.get(&w.hwnd).cloned().unwrap_or_default();
                v.push(hit(&w.title, &st.app_name(&id), IconRef::App(id), tr("Open window"), Act::Window(w.hwnd), s - 70));
            }
        }
    }
    if let Some(u) = search::as_url(q) {
        v.push(hit(q, tr("Open in the browser"), IconRef::Glyph(g::GLOBE), tr("Web"), Act::Url(u), 940));
    }
    let e = st.cfg.search.engine;
    v.push(hit(q, &tr("Search with {}").replace("{}", e.name()), IconRef::Glyph(g::GLOBE), tr("Web"), Act::Url(e.url(q)), 40));
    if st.cfg.search.files && q.chars().count() >= 3 {
        v.push(hit(own("Search inside files"), q, IconRef::Glyph(g::FILE), own("Search"), Act::Inside(q.into()), 39));
    }
    sort(&mut v);
    v
}
/// What can be done with everything that plays, or could. The one in the pill comes first.
fn players(st: &State, q: &str) -> Vec<Hit> {
    use smooth_platform::media::{Button, Cmd};
    if !st.cfg.home.media {
        return vec![];
    }
    let now = st.track.as_ref();
    let current = now.and_then(|t| st.players.iter().find(|p| p.app == t.app && p.playing == t.playing).or(st.players.iter().find(|p| p.app == t.app))).map(|p| p.key);
    let mut v = vec![];
    for p in &st.players {
        let first = current == Some(p.key);
        let app = st.player_name(&p.app);
        let song = now.filter(|_| first).map(|t| if t.artist.is_empty() { t.title.clone() } else { format!("{} – {}", t.title, t.artist) });
        for (can, word, glyph, button) in [
            // "Pause" was typed for the one that now can play, and the other way round.
            (p.can_play_pause && p.playing, "Pause", g::PAUSE, Button::Pause),
            (p.can_play_pause && !p.playing, "Play", g::PLAY, Button::Play),
            (p.can_next, "Next", g::NEXT, Button::Next),
            (p.can_prev, "Previous", g::PREV, Button::Previous),
        ] {
            let title = format!("{}: {}", tr(word), song.as_ref().unwrap_or(&app));
            let turned = match button {
                _ if st.pressed != Some(p.key) => None,
                Button::Pause => Some("Play"),
                Button::Play => Some("Pause"),
                _ => None,
            };
            let app = if turned.is_some() && !p.playing { format!("{app} · {}", tr("Paused")) } else { app.clone() };
            let score = [tr(word), word].into_iter().chain(turned.into_iter().flat_map(|w| [tr(w), w])).collect::<Vec<_>>().iter().flat_map(|w| [search::score(q, w), search::score(q, &format!("{w} {app}"))]).flatten().max();
            if let Some(s) = score.filter(|_| can) {
                v.push(hit(&title, &app, IconRef::Glyph(glyph), tr("Music"), Act::Media(Cmd::Preview(p.key, button)), s + if first { 60 } else { 45 }));
            }
        }
    }
    v
}
pub fn sort(v: &mut [Hit]) {
    // Files come in the order of how well they answer, which stays.
    let len = |h: &Hit| if matches!(h.icon, IconRef::File(_)) { 0 } else { h.title.len() };
    v.sort_by(|a, b| b.score.cmp(&a.score).then(len(a).cmp(&len(b))));
}
/// Recompute search results after the app list changed, keeping file hits that arrived earlier.
pub fn refresh(st: &State, query: &str, previous: &[Hit]) -> Vec<Hit> {
    if inside(st, query) {
        return previous.to_vec();
    }
    let mut v = results(st, query);
    if !v.is_empty() || search::only(query).0 != Only::All {
        join(&mut v, previous.iter().filter(|h| matches!(&h.icon, IconRef::File(p) if !st.hides_file(p))).cloned());
        sort(&mut v);
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    fn state() -> State {
        let look = smooth_platform::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None };
        let mut st = State::new(Default::default(), look);
        st.apps = ["Notepad", "Notion", "Steam", "Calculator"].iter().map(|n| smooth_platform::apps::App { id: n.to_lowercase(), name: n.to_string(), ..Default::default() }).collect();
        st
    }
    #[test]
    fn a_hidden_app_is_not_found() {
        let mut st = state();
        st.apps[0].target = r"C:\Notes\n.exe".into();
        st.apps.push(smooth_platform::apps::App { id: crate::tools::RUN_APP.into(), name: "Run".into(), ..Default::default() });
        let there = |st: &State, q: &str, name: &str| results(st, q).iter().any(|h| h.title == name);
        assert!(there(&st, "note", "Notepad") && there(&st, "run", "Run") && there(&st, ".exe:n", "n.exe"));
        let file = |p: &str| file_hit(&smooth_platform::files::Hit { name: "x".into(), path: p.into(), folder: false });
        let was = [file(r"C:\Menu\notepad.LNK"), file(r"C:\notes\N.exe"), file(r"C:\notepad.txt")];
        st.cfg.search.hidden = vec!["notepad".into(), crate::tools::RUN_APP.into()];
        assert!(!there(&st, "note", "Notepad") && there(&st, "no", "Notion"), "only that one");
        assert!(!there(&st, "app: note", "Notepad") && !there(&st, ".exe:n", "n.exe"));
        assert!(!there(&st, "run", "Run"), "nor the tool of that name");
        let files = refresh(&st, "note", &was).iter().filter(|h| matches!(h.icon, IconRef::File(_))).count();
        assert_eq!(files, 1, "its shortcut and its program are gone, the text is not");
        assert_eq!(st.apps_shown().count(), 3);
        st.cfg.restore();
        assert_eq!(st.cfg.search.hidden.len(), 2);
        st.cfg.search.hidden.clear();
        assert!(there(&st, "note", "Notepad") && there(&st, "run", "Run"));
    }
    #[test]
    fn music_is_told_what_to_do() {
        use smooth_platform::media::{Button, Cmd, Player};
        let mut st = state();
        let player = |key, app: &str, playing| Player { key, app: app.into(), playing, can_play_pause: true, can_prev: true, can_next: true };
        st.players = vec![player(1, "Chrome", true), player(2, "Spotify", true), player(3, "Notepad", false)];
        let asked = |st: &State, q: &str| results(st, q).into_iter().filter_map(|h| if let Act::Media(Cmd::Preview(k, b)) = h.act { Some((k, b)) } else { None }).collect::<Vec<_>>();
        assert_eq!(asked(&st, "pause"), [(1, Button::Pause), (2, Button::Pause)].map(|x| x), "both that play");
        assert_eq!(asked(&st, "pause spot")[0], (2, Button::Pause));
        assert_eq!(asked(&st, "play")[0], (3, Button::Play));
        assert!(matches!(results(&st, "next")[0].act, Act::Media(_)));
        st.track = Some(smooth_platform::media::Track { app: "Spotify".into(), title: "Song".into(), artist: "Band".into(), cover: None, playing: true, position: 0.0, duration: 0.0, at: std::time::Instant::now(), can_next: true, can_prev: true, can_seek: false, sources: 3 });
        assert_eq!(asked(&st, "pause")[0], (2, Button::Pause), "the one in the pill comes first");
        assert_eq!(results(&st, "pause")[0].title, "Pause: Song – Band");
        // Paused from here, its line stays and lets it play again.
        (st.players[1].playing, st.pressed) = (false, Some(2));
        let first = results(&st, "pause").remove(0);
        assert!(matches!(first.act, Act::Media(Cmd::Preview(2, Button::Play))), "{}", first.title);
        assert_eq!((first.title.as_str(), first.sub.as_str()), ("Play: Song – Band", "Spotify · Paused"));
    }
    #[test]
    fn the_obvious_answer_comes_first() {
        let st = state();
        let first = |q: &str| results(&st, q)[0].title.clone();
        assert_eq!(first("notep"), "Notepad");
        assert_eq!(first("2+2*3"), "8");
        assert_eq!(first("timer 10"), "Timer 10m");
        assert_eq!(first("таймер 10"), "Timer 10m");
        assert_eq!(first("таймер 1ч 30м"), "Timer 1h 30m");
        assert_eq!(first("yt lofi beats"), "YouTube: lofi beats");
        assert_eq!(first("rust-lang.org"), "rust-lang.org");
        assert_eq!(first("shut"), "Shut down");
        assert_eq!(first("how tall is the eiffel tower"), "how tall is the eiffel tower");
        assert!(results(&st, "  ").is_empty());
    }
    #[test]
    fn files_can_be_looked_into() {
        let mut st = state();
        let last = |st: &State, q: &str| results(st, q).last().map(|h| h.act.clone());
        assert!(matches!(last(&st, "invoice"), Some(Act::Inside(q)) if q == "invoice"));
        assert!(!matches!(last(&st, "in"), Some(Act::Inside(_))));
        // Then the answers are files alone, and there is something to read until they come.
        let titles = |st: &State, q: &str| results(st, q).iter().map(|h| h.title.clone()).collect::<Vec<_>>();
        assert_eq!(titles(&st, "text:"), ["Type what the file says"]);
        assert_eq!(titles(&st, "Text: notepad"), ["Looking inside files…"]);
        assert_eq!(results(&st, r"text: a D:\Work")[0].sub, r"D:\Work");
        let none: Vec<Hit> = vec![];
        assert!(refresh(&st, "text: notepad", &none).is_empty(), "nothing found stays so");
        st.cfg.search.files = false;
        assert!(titles(&st, "text: notepad").len() > 1 || titles(&st, "text: notepad") != ["Looking inside files…"]);
        assert!(!matches!(last(&st, "invoice"), Some(Act::Inside(_))));
    }
    #[test]
    fn pinning_from_the_results_can_be_taken_back() {
        let mut st = state();
        st.results = results(&st, "notep");
        let can = |st: &State, on: bool| st.results[0].more.iter().any(|m| matches!(&m.2, Act::StartPin(id, x) if id == "notepad" && *x == on));
        assert!(can(&st, true) && !can(&st, false));
        st.cfg.bar.start_pins = Some(smooth_core::start::StartPins::from_bar(&["notepad".into()]));
        pins_changed(&mut st);
        assert!(can(&st, false) && !can(&st, true));
        assert!(st.results.iter().filter(|h| !matches!(h.act, Act::Launch(_))).all(|h| h.more.is_empty()));
    }
    #[test]
    fn an_app_can_be_found_and_removed() {
        let mut st = state();
        let what = |st: &State, id: &str| with_app(st, id).concat().iter().map(|m| m.1).collect::<Vec<_>>();
        let (at, off) = ("Open file location", "Uninstall…");
        assert!(![at, off].iter().any(|t| what(&st, "notepad").contains(t)));
        (st.apps[0].target, st.apps[0].remove) = (r"C:\Notes\n.exe".into(), Remove::Entry(Default::default()));
        assert!([at, off].iter().all(|t| what(&st, "notepad").contains(t)));
        // Nothing goes without a question.
        assert!(with_app(&st, "notepad")[2].iter().all(|m| matches!(&m.2, Act::Open(What::Menu(Menu::Uninstall(id))) if id == "notepad")));
        (st.apps[1].id, st.apps[1].place) = ("Notion_x!App".into(), r"C:\Apps\Notion".into());
        assert!([at, "App settings"].iter().all(|t| what(&st, "Notion_x!App").contains(t)));
        assert!(what(&st, r"D:\tool.exe").contains(&at));
    }
    /// Reads the sources, so that no text of the interface is forgotten.
    #[test]
    fn everything_has_a_translation() {
        fn walk(dir: &std::path::Path, out: &mut Vec<String>) {
            for f in std::fs::read_dir(dir).unwrap().flatten() {
                if f.path().is_dir() {
                    walk(&f.path(), out);
                } else if f.path().extension().is_some_and(|e| e == "rs") {
                    let s = std::fs::read_to_string(f.path()).unwrap();
                    out.extend(s.split("tr(\"").skip(1).filter_map(|t| Some(t[..t.find("\")")?].to_string())));
                }
            }
        }
        let mut all: Vec<String> = PAGES.iter().map(|p| p.0.to_string()).collect();
        all.extend(crate::tools::TOOLS[..crate::tools::IN_MENU].iter().map(|t| t.name.to_string()));
        walk(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut all);
        all.retain(|t| !t.contains("\").skip"));
        assert!(all.len() > 300);
        let missing: Vec<_> = all.iter().filter(|t| !smooth_core::i18n::known(t)).collect();
        assert!(missing.is_empty(), "{missing:?}");
    }
    #[test]
    fn a_path_is_not_for_the_web() {
        let path = r"C:\Some where\Green Meadow - promo.mp4";
        let v = results(&state(), path);
        assert!(v.len() == 1 && v[0].title == "Green Meadow - promo.mp4" && matches!(&v[0].act, Act::Url(u) if u == path));
    }
    #[test]
    fn only_what_was_asked_for() {
        let mut st = state();
        st.apps[0].target = r"C:\Windows\notepad.exe".into();
        let titles = |q: &str| results(&st, q).into_iter().map(|h| h.title).collect::<Vec<_>>();
        assert_eq!(titles("app:not"), ["Notion", "Notepad"]);
        assert_eq!(titles("app:").len(), 4);
        assert_eq!((titles(".exe:note"), titles(".exe:"), titles(".ico:note")), (vec!["notepad.exe".to_string()], vec!["notepad.exe".to_string()], vec![]));
        assert!(titles("file:note").is_empty() && titles("folder:").is_empty());
        // The program is there once, also when the search for files finds it too.
        let file = |p: &str| file_hit(&smooth_platform::files::Hit { name: "x".into(), path: p.into(), folder: false });
        assert_eq!(refresh(&st, ".exe:note", &[file(r"c:\windows\NOTEPAD.exe"), file(r"C:\b.exe")]).len(), 2);
    }
    #[test]
    fn the_web_is_always_an_option() {
        assert!(results(&state(), "zzzz").iter().any(|h| matches!(&h.act, Act::Url(u) if u.contains("zzzz"))));
    }
    #[test]
    fn refresh_drops_uninstalled_apps_and_keeps_files() {
        let mut st = state();
        let mut prev = results(&st, "notep");
        prev.push(file_hit(&smooth_platform::files::Hit { name: "notes.txt".into(), path: r"C:\notes.txt".into(), folder: false }));
        st.apps.retain(|a| a.id != "notepad");
        let after = refresh(&st, "notep", &prev);
        assert!(!after.iter().any(|h| matches!(&h.act, Act::Launch(id) if id == "notepad")));
        assert!(after.iter().any(|h| matches!(&h.icon, IconRef::File(p) if p == r"C:\notes.txt")));
    }
}
