//! Settings. One TOML file; anything missing or wrong falls back to its default.
use crate::color::Color;
use crate::feeds::Town;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

macro_rules! choice {
    ($(#[$m:meta])* $n:ident { $($v:ident),+ }) => {
        $(#[$m])*
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
        #[serde(rename_all = "kebab-case")]
        pub enum $n { #[default] $($v),+ }
        impl $n { pub const ALL: &'static [$n] = &[$($n::$v),+]; }
    };
}

choice!(
    /// Where on the screen the bar is. At the left and the right it stands upright.
    Edge { Bottom, Top, Left, Right }
);
choice!(
    /// Which open apps the bar of a screen shows, when there is one on every screen. `MainAndOwn`: all of them on the
    /// main one, elsewhere those with a window there. `Own`: on each those with a window there; pins stay on the main one.
    AppsOn { Everywhere, MainAndOwn, Own }
);
choice!(
    /// When the bar leaves by itself.
    Hide { Never, Covered, Always }
);
choice!(
    /// Which news of the agents in T3 Code the pill tells: none, only when one cannot go on alone, or also when one is done.
    Agents { Off, Needed, All }
);
choice!(
    /// What the disk island tells: the space that is left, or how busy the drive is.
    DiskShows { Free, Activity }
);
choice!(
    /// The battery on the bar: the icon of Windows, a ring like the memory and the disk, or a filled one with round corners.
    BatteryLook { Classic, Ring, Rounded }
);
choice!(Glass { Live, Wallpaper, Solid });
choice!(Theme { Dark, Light, Auto });
choice!(MotionStyle { Springy, Calm });
choice!(MotionSpeed { Normal, Relaxed, Snappy });
choice!(Clock { Auto, H24, H12 });
choice!(Units { Celsius, Fahrenheit });
choice!(Size { Normal, Small, Large, Larger });
choice!(Engine { Google, DuckDuckGo, Bing, Brave });

impl Size {
    pub fn factor(self) -> f32 {
        match self {
            Size::Small => 0.88,
            Size::Normal => 1.0,
            Size::Large => 1.14,
            Size::Larger => 1.3,
        }
    }
}

impl Engine {
    pub fn url(self, q: &str) -> String {
        let base = match self {
            Engine::Google => "https://www.google.com/search?q=",
            Engine::DuckDuckGo => "https://duckduckgo.com/?q=",
            Engine::Bing => "https://www.bing.com/search?q=",
            Engine::Brave => "https://search.brave.com/search?q=",
        };
        format!("{base}{}", crate::search::encode(q))
    }
    pub fn name(self) -> &'static str {
        match self {
            Engine::Google => "Google",
            Engine::DuckDuckGo => "DuckDuckGo",
            Engine::Bing => "Bing",
            Engine::Brave => "Brave",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Island {
    Status,
    Pill,
    Apps,
    Memory,
    Cpu,
    Disk,
    Network,
    /// Whether the NVIDIA card is awake.
    Gpu,
    Github,
    ScreenTime,
    Wallpaper,
    Tray,
    ShowDesktop,
}

impl Island {
    pub const ALL: &'static [Island] = &[
        Island::Status,
        Island::Pill,
        Island::Apps,
        Island::Memory,
        Island::Cpu,
        Island::Disk,
        Island::Network,
        Island::Gpu,
        Island::Github,
        Island::ScreenTime,
        Island::Wallpaper,
        Island::Tray,
        Island::ShowDesktop,
    ];
    /// The pill and the apps are the bar itself; the rest can be switched off.
    pub fn fixed(self) -> bool {
        matches!(self, Island::Pill | Island::Apps | Island::Status)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub general: General,
    pub look: Look,
    pub bar: Bar,
    pub home: Home,
    pub weather: WeatherCfg,
    pub search: SearchCfg,
    pub alerts: Alerts,
    pub games: Games,
    pub feeds: Feeds,
    pub rates: Rates,
    pub unplugged: Unplugged,
    pub keys: Keys,
    pub record: Record,
}

/// The screen recorder.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Record {
    /// Pictures a second: 30 or 60.
    pub fps: u32,
    /// What the computer plays.
    pub sound: bool,
    pub microphone: bool,
}
impl Default for Record {
    fn default() -> Self {
        Self { fps: 60, sound: true, microphone: false }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct General {
    /// `auto`, or the code of one of the languages in `i18n`.
    pub language: String,
    pub name: String,
    /// The picture of the Windows account in Start, where there is one.
    pub account_picture: bool,
    pub size: Size,
    pub replace_taskbar: bool,
    pub win_key: bool,
    pub alt_tab: bool,
    pub media_keys: bool,
    /// The pill shows the brightness when it changes.
    pub brightness: bool,
    /// Win+V opens our list of copied things.
    pub clips_key: bool,
    /// Win+Shift+R records the screen.
    pub record_key: bool,
    /// Win+Shift+S opens our snipping tool, not the one of Windows.
    pub snip_key: bool,
    /// Three and four fingers on a precision touchpad. Not chosen: only where Windows has no gestures of its own, in Permanent mode.
    pub touchpad_gestures: Option<bool>,
    /// Folders and Win+E open the file manager in here.
    #[serde(alias = "own_apps")]
    pub own_files: bool,
    /// Typing in a folder of our file manager filters it. Otherwise it jumps to a name, as in Windows.
    pub typing_filters: bool,
    /// Ctrl+Shift+Esc and Ctrl+Alt+Del open the task manager in here.
    pub smooth_snip: Option<bool>,
    pub own_tasks: bool,
    /// Pictures in the file manager open in the viewer in here, and Windows offers it under "Open with".
    pub own_pictures: bool,
    /// Plain texts in the file manager open in the editor in here, and Windows offers it under "Open with".
    pub own_texts: bool,
    /// Command Prompt and PowerShell in the right-click menus open in the terminal in here.
    pub own_terminal: bool,
    /// Win+R opens the Run window in here. That of Windows needs Explorer.
    pub run_window: bool,
    /// Films and music in the file manager open in the player in here. Windows offers it under "Open with" either way.
    pub own_media: bool,
    /// Another task manager that opens instead of the built-in one. Empty: the built-in one.
    pub tasks_exe: String,
    /// A right click on the desktop opens the menu in here, and Ctrl+V there copies with us.
    pub own_desktop: bool,
    /// Alt+Space opens the quick search.
    pub find_key: bool,
    pub settings_key: u8,
    /// Keys chosen instead of the usual ones, as `keys::Key::Chord` has them; 0 for those.
    pub find_chord: u16,
    pub settings_chord: u16,
    pub clips_chord: u16,
    /// Besides Win+Shift+S.
    pub snip_chord: u16,
    pub clock: Clock,
    pub show_seconds: bool,
    pub uniform_clock_style: bool,
    pub clock_format: String,
    pub week_starts_monday: bool,
    /// New versions are fetched and put in place without a question.
    pub updates: bool,
    pub welcomed: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Look {
    pub theme: Theme,
    pub glass: Glass,
    /// How round the corners of islands, buttons, panels, menus and windows are, in per cent. At 0 they are square.
    pub corners: f32,
    /// 0.3 (clear) – 0.95 (nearly solid).
    pub tint: f32,
    /// `#rrggbb`; empty follows the wallpaper.
    pub accent: String,
    pub font: String,
    pub style: MotionStyle,
    pub speed: MotionSpeed,
    pub genie: bool,
    pub marquee: bool,
    pub album_colour: bool,
    /// The pill is equally wide for every song.
    pub steady_song: bool,
    pub shadow: Shadow,
}

/// What lies under the islands of the bar.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Shadow {
    /// Not chosen: only in Permanent mode, see `on`.
    pub shown: Option<bool>,
    /// All in per cent of the usual, which goes with the scale of each screen: the islands and what is under them look the
    /// same on all of them.
    pub strength: f32,
    pub size: f32,
    /// How far below them it hangs.
    pub drop: f32,
}
impl Default for Shadow {
    fn default() -> Self {
        Shadow { shown: None, strength: 100.0, size: 100.0, drop: 100.0 }
    }
}
impl Shadow {
    pub const STRENGTH: (f32, f32) = (0.0, 300.0);
    pub const SIZE: (f32, f32) = (20.0, 200.0);
    pub const DROP: (f32, f32) = (0.0, 600.0);
    /// Where on a slider with these ends a value is: the usual one stands in the middle, however far it is from each of them.
    pub fn share(v: f32, (a, b): (f32, f32)) -> f32 {
        if v <= 100.0 { (v - a) / (100.0 - a) / 2.0 } else { 0.5 + (v - 100.0) / (b - 100.0) / 2.0 }
    }
    /// The value at that place. Close to the middle it is the usual one, which would be hard to hit otherwise.
    pub fn at(share: f32, (a, b): (f32, f32)) -> f32 {
        let s = (share.clamp(0.0, 1.0) * 100.0).round() / 100.0;
        if (s - 0.5).abs() < 0.025 {
            100.0
        } else if s < 0.5 {
            a + (100.0 - a) * s * 2.0
        } else {
            100.0 + (b - 100.0) * (s - 0.5) * 2.0
        }
    }
    pub fn on(&self, permanent: bool) -> bool {
        self.shown.unwrap_or(permanent)
    }
    fn repair(&mut self) {
        let good = |v: f32, (a, b): (f32, f32), usual: f32| if v.is_finite() { v.clamp(a, b).round() } else { usual };
        self.strength = good(self.strength, Self::STRENGTH, 100.0);
        self.size = good(self.size, Self::SIZE, 100.0);
        self.drop = good(self.drop, Self::DROP, 100.0);
    }
}

/// Where an island stands: with the others in the middle, or apart from them where the bar starts or ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Stand {
    Row,
    Start,
    End,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Bar {
    pub edge: Edge,
    pub order: Vec<Island>,
    pub all_screens: bool,
    /// Each screen has islands of its own: all but those in `without`, by the place of the screen.
    pub per_screen: bool,
    pub without: BTreeMap<String, std::collections::BTreeSet<Island>>,
    /// Pointing at an app shows its windows, and pointing at one of those shows it as it is.
    pub previews: bool,
    pub peek: bool,
    /// The wheel over an app on the bar changes the volume of that app, and Ctrl+click mutes it.
    pub app_volume: bool,
    /// The wheel over the bar makes it louder downwards.
    pub wheel_reversed: bool,
    /// Only with a bar on every screen.
    pub apps_on: AppsOn,
    /// Open panels beside the bar without moving its islands. See `floats`.
    pub floating_panels: bool,
    /// Start grows out of the apps, where its button is, and not out of the pill.
    pub start_at_icon: bool,
    /// The islands stay where they are: the pill does not move, and one that grows moves only those outside of it.
    pub locked: bool,
    /// How far from the middle of the screen the pill stood when they were locked, by the place of the screen.
    pub locked_at: BTreeMap<String, f32>,
    /// The pill is no taller than the other islands.
    pub same_height: bool,
    /// Keep the pill's place in the saved order, but only show it during media playback.
    pub pill_only_playing: bool,
    pub hide: Hide,
    /// Only while the bar never hides.
    pub reserve_space: bool,
    pub work_area_gap: u8,
    /// Maximised windows keep that gap on every side of the screen, not only to the bar.
    pub gap_around: bool,
    pub edge_gap: u8,
    /// App icon size in device-independent pixels.
    pub icon_size: f32,
    pub magnify: bool,
    /// An app lights up under the pointer, as everything else does.
    pub app_glow: bool,
    pub middle_click_closes: bool,
    pub labels: bool,
    pub battery: BatteryLook,
    /// The keyboard layout stands beside the clock.
    pub layout: bool,
    pub disk: DiskShows,
    /// Where islands stand that have been told. See `stand`.
    pub stands: BTreeMap<Island, Stand>,
    /// App ids. `None` until the first change: then the taskbar's own pins are used.
    pub pins: Option<Vec<String>>,
    pub hidden_apps: Vec<String>,
    pub icons: BTreeMap<String, String>,
    /// Start is at the end of the apps that is away from the pill, out of which it opens. See `start_left`.
    pub start_far: bool,
    /// How it was said until 1.0.5, before Start went along with the pill.
    #[serde(skip_serializing)]
    start_on_left: Option<bool>,
    /// Where folders were kept before `start_pins` had them: the name of the folder of an app.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub start_folders: BTreeMap<String, String>,
    pub start_pins: Option<crate::start::StartPins>,
    /// Persistent notification icon identities, in the order they were pinned.
    pub tray_pins: Vec<String>,
    pub all_tray_icons: bool,
    /// The icons somebody has dragged, and those that were beside them, from left to right. All others come after them.
    pub tray_order: Vec<String>,
}

/// Bring `key` to the place of `other`, which makes room. Icons that are not there at the moment keep theirs.
pub fn move_key(order: &mut Vec<String>, key: &str, other: &str) {
    let at = |o: &[String], k: &str| o.iter().position(|x| x == k);
    if let (Some(from), Some(to)) = (at(order, key), at(order, other)) {
        let k = order.remove(from);
        order.insert(to, k);
    }
}

impl Bar {
    pub fn toggle_tray_pin(&mut self, key: &str) {
        if self.tray_pins.iter().any(|k| k == key) {
            self.tray_pins.retain(|k| k != key);
        } else {
            self.tray_pins.push(key.to_owned());
            if !self.order.contains(&Island::Tray) {
                let at = self.order.iter().position(|i| *i == Island::Status).unwrap_or(0);
                self.order.insert(at, Island::Tray);
            }
        }
    }
}

impl Bar {
    /// Is Start at the left end of the apps? It stays on the side of the pill, wherever that is put.
    pub fn start_left(&self) -> bool { self.pill_left() != self.start_far }
    fn pill_left(&self) -> bool {
        let line = self.in_line();
        let at = |i| line.iter().position(|o| *o == i);
        at(Island::Pill) < at(Island::Apps)
    }
    pub const ICON_SIZE_MIN: f32 = 16.0;
    pub const ICON_SIZE_MAX: f32 = 32.0;
    pub const GAP_MAX: u8 = 32;
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Home {
    pub media: bool,
    pub media_pill: bool,
    /// The wheel over the pill goes from one player to the next, and one of them can be the first.
    pub players: bool,
    /// That one, by the name Windows has for its app.
    pub player: String,
    pub timer: bool,
    pub stash: bool,
    pub todo: bool,
    pub notifications: bool,
    pub calendar: bool,
    pub focus_minutes: i64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WeatherCfg {
    pub town: Option<Town>,
    pub units: Units,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SearchCfg {
    pub engine: Engine,
    pub files: bool,
    /// The names of all files on the drives of this PC are kept in memory, instead of asking Windows for them.
    pub everywhere: bool,
    /// Ask Everything for them, where it runs.
    pub everything: bool,
    pub recent: bool,
    /// Every app below the pins in Start; without it the search still finds them.
    pub all_apps: bool,
    /// Apps that neither Start nor the search shows. They stay installed.
    pub hidden: Vec<String>,
    /// Folders beside the power button of Start. Off until they are wanted.
    pub explorer: bool,
    pub downloads: bool,
    pub documents: bool,
    pub pictures: bool,
    pub videos: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Alerts {
    pub do_not_disturb: bool,
    pub in_pill: bool,
    pub codes: bool,
    pub seconds: u32,
    pub agents: Agents,
    /// Screenshots wait in the pill for a moment, to be dragged somewhere.
    pub shots: bool,
    pub muted: Vec<String>,
    /// The pop-ups of Windows are hidden.
    pub only_here: bool,
    /// Say so when the NVIDIA card wakes up on battery.
    pub gpu: bool,
}

/// Programs that close when the charger goes, and come back with it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Unplugged {
    pub close: bool,
    /// Paths of programs.
    pub apps: Vec<String>,
    /// Programs whose windows are all minimized get less of the processor.
    pub quiet: QuietApps,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QuietApps {
    #[default]
    Off,
    Battery,
    Always,
}
impl QuietApps {
    pub fn on(self, plugged: bool) -> bool {
        self == QuietApps::Always || self == QuietApps::Battery && !plugged
    }
}

/// Shortcuts the user made.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Keys {
    pub own: Vec<OwnKey>,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct OwnKey {
    /// As in "Ctrl+Alt+T".
    pub keys: String,
    /// The id of an app, or a path.
    pub open: String,
}

/// Refresh rates of the laptop's own screen, in Hz; 0 is the highest it has.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Rates {
    /// Change it when the charger comes or goes.
    pub auto: bool,
    pub battery: u32,
    pub plugged: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Games {
    pub step_aside: bool,
    pub exes: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Feeds {
    pub github: String,
    pub calendars: Vec<String>,
    pub clipboard: bool,
}

impl Default for General {
    fn default() -> Self {
        Self {
            language: crate::i18n::AUTO.into(),
            name: String::new(),
            account_picture: true,
            size: Size::Normal,
            replace_taskbar: true,
            win_key: true,
            alt_tab: true,
            media_keys: true,
            brightness: true,
            clips_key: true,
            record_key: true,
            snip_key: true,
            touchpad_gestures: None,
            own_files: true,
            typing_filters: false,
            smooth_snip: None,
            own_tasks: true,
            own_pictures: true,
            own_texts: true,
            own_terminal: true,
            run_window: true,
            own_media: false,
            tasks_exe: String::new(),
            own_desktop: true,
            find_key: true,
            settings_key: 0,
            find_chord: 0,
            settings_chord: 0,
            clips_chord: 0,
            snip_chord: 0,
            clock: Clock::Auto,
            show_seconds: false,
            uniform_clock_style: false,
            clock_format: String::new(),
            week_starts_monday: true,
            updates: true,
            welcomed: false,
        }
    }
}
impl Default for Look {
    fn default() -> Self {
        Self {
            theme: Theme::Auto,
            glass: Glass::Live,
            corners: 100.0,
            tint: 0.62,
            accent: String::new(),
            font: String::new(),
            style: MotionStyle::Springy,
            speed: MotionSpeed::Normal,
            genie: false,
            marquee: true,
            album_colour: true,
            steady_song: false,
            shadow: Shadow::default(),
        }
    }
}
impl Bar {
    /// Whether panels open beside the bar and leave the islands where they are. Next to an upright one they always do: it
    /// is too narrow to grow into one.
    pub fn floats(&self) -> bool {
        self.floating_panels || self.edge.upright()
    }
}
impl Bar {
    /// The button for the desktop goes from the end of the row to the corner, where Windows has its own, unless it was told
    /// where to stand.
    pub fn stand(&self, i: Island) -> Stand {
        let corner = i == Island::ShowDesktop && self.order.last() == Some(&i);
        self.stands.get(&i).copied().unwrap_or(if corner { Stand::End } else { Stand::Row })
    }
    pub fn set_stand(&mut self, i: Island, to: Stand) {
        if i == Island::Pill && self.stand(i) != to {
            // Where it was held is no place for it any more.
            self.locked_at.clear();
        }
        self.stands.insert(i, to);
    }
    /// The islands as they are seen, from the start of the bar to its end.
    pub fn in_line(&self) -> Vec<Island> {
        let mut v = self.order.clone();
        v.sort_by_key(|i| match self.stand(*i) {
            Stand::Start => 0,
            Stand::Row => 1,
            Stand::End => 2,
        });
        v
    }
    /// Show an island on a screen, or not. `screens`: the places of all there are. The pill, the apps and the clock have to be
    /// on one of them.
    pub fn show_on(&mut self, screen: &str, i: Island, on: bool, screens: &[String]) {
        if on {
            self.without.get_mut(screen).map(|w| w.remove(&i));
            return;
        }
        let elsewhere = screens.iter().any(|s| s != screen && self.without.get(s).is_none_or(|w| !w.contains(&i)));
        if elsewhere || !i.fixed() {
            self.without.entry(screen.into()).or_default().insert(i);
        }
    }
    /// One of them changes places with the next in its group.
    pub fn swap(&mut self, a: Island, b: Island) {
        // Said now, as the last place says something about the button for the desktop.
        for i in [a, b] {
            self.stands.insert(i, self.stand(i));
        }
        let mut v = self.in_line();
        if let (Some(x), Some(y)) = (v.iter().position(|i| *i == a), v.iter().position(|i| *i == b)) {
            v.swap(x, y);
            self.order = v;
        }
    }
}
impl Default for Bar {
    fn default() -> Self {
        use Island::*;
        Self {
            edge: Edge::Bottom,
            order: vec![Disk, Memory, Cpu, Status, Pill, Apps],
            all_screens: true,
            per_screen: false,
            without: BTreeMap::new(),
            previews: true,
            peek: true,
            app_volume: true,
            wheel_reversed: false,
            apps_on: AppsOn::Everywhere,
            floating_panels: false,
            start_at_icon: true,
            same_height: false,
            pill_only_playing: false,
            locked: false,
            locked_at: BTreeMap::new(),
            hide: Hide::Never,
            reserve_space: true,
            work_area_gap: 8,
            gap_around: false,
            edge_gap: 8,
            icon_size: 26.0,
            magnify: true,
            app_glow: false,
            middle_click_closes: false,
            labels: true,
            battery: BatteryLook::Classic,
            layout: false,
            stands: BTreeMap::new(),
            disk: DiskShows::Free,
            pins: None,
            hidden_apps: vec![],
            icons: BTreeMap::new(),
            start_far: false,
            start_on_left: None,
            start_folders: BTreeMap::new(),
            start_pins: None,
            tray_pins: vec![],
            tray_order: vec![],
            all_tray_icons: false,
        }
    }
}
impl Default for Home {
    fn default() -> Self {
        Self { media: true, media_pill: true, players: false, player: String::new(), timer: true, stash: true, todo: true, notifications: true, calendar: true, focus_minutes: 25 }
    }
}
impl Default for WeatherCfg {
    fn default() -> Self {
        Self { town: None, units: Units::Celsius }
    }
}
impl Default for SearchCfg {
    fn default() -> Self {
        Self { engine: Engine::Google, files: true, everywhere: false, everything: false, recent: true, all_apps: true, hidden: vec![], explorer: false, downloads: false, documents: false, pictures: false, videos: false }
    }
}
impl Default for Alerts {
    fn default() -> Self {
        Self { do_not_disturb: false, in_pill: true, codes: true, seconds: 6, agents: Agents::Off, shots: true, muted: vec![], only_here: false, gpu: false }
    }
}
impl Default for Rates {
    fn default() -> Self {
        Self { auto: false, battery: 60, plugged: 0 }
    }
}
impl Default for Games {
    fn default() -> Self {
        Self { step_aside: true, exes: vec![] }
    }
}
impl Default for Feeds {
    fn default() -> Self {
        Self { github: String::new(), calendars: vec![], clipboard: true }
    }
}

impl Config {
    /// One bad value must not throw away the whole file, so each section is read on its own.
    pub fn parse(text: &str) -> Config {
        let Ok(mut t) = text.parse::<toml::Table>() else { return Config::default() };
        // An island that is no more must not cost the order of the others.
        if let Some(order) = t.get_mut("bar").and_then(|b| b.get_mut("order")).and_then(|o| o.as_array_mut()) {
            order.retain(|i| i.as_str() != Some("ai"));
        }
        fn section<T: for<'a> Deserialize<'a> + Default + Serialize>(t: &toml::Table, k: &str) -> T {
            let Some(v) = t.get(k) else { return T::default() };
            if let Ok(x) = v.clone().try_into() {
                return x;
            }
            // Drop the keys that do not parse, keep the rest.
            let mut good = toml::Table::new();
            for (key, val) in v.as_table().into_iter().flatten() {
                let mut one = toml::Table::new();
                one.insert(key.clone(), val.clone());
                if toml::Value::Table(one).try_into::<T>().is_ok() {
                    good.insert(key.clone(), val.clone());
                }
            }
            toml::Value::Table(good).try_into().unwrap_or_default()
        }
        let mut c = Config {
            general: section(&t, "general"),
            look: section(&t, "look"),
            bar: section(&t, "bar"),
            home: section(&t, "home"),
            weather: section(&t, "weather"),
            search: section(&t, "search"),
            alerts: section(&t, "alerts"),
            games: section(&t, "games"),
            feeds: section(&t, "feeds"),
            rates: section(&t, "rates"),
            unplugged: section(&t, "unplugged"),
            keys: section(&t, "keys"),
            record: section(&t, "record"),
        };
        c.repair();
        c
    }
    /// Does anything need the notifications of other programs? If not, nobody reads them.
    pub fn reads_notifications(&self) -> bool {
        self.home.notifications || self.alerts.in_pill || self.alerts.codes
    }
    pub fn repair(&mut self) {
        // A language this version does not have, from a newer one or a typo, follows the system.
        if crate::i18n::find(&self.general.language).is_none() {
            self.general.language = crate::i18n::AUTO.into();
        }
        let format = crate::bar_clock::pattern(&self.general.clock_format);
        if format != self.general.clock_format {
            self.general.clock_format = format.to_owned();
        }
        let mut seen = std::collections::HashSet::new();
        self.bar.order.retain(|i| seen.insert(*i));
        for (must, at) in [(Island::Pill, self.bar.order.len() / 2), (Island::Status, 0), (Island::Apps, usize::MAX)] {
            if !self.bar.order.contains(&must) {
                self.bar.order.insert(at.min(self.bar.order.len()), must);
            }
        }
        // Only the left was a choice; the right was simply how it came.
        if self.bar.start_on_left.take() == Some(true) {
            self.bar.start_far = !self.bar.pill_left();
        }
        self.look.tint = if self.look.tint.is_finite() { self.look.tint.clamp(0.3, 0.95) } else { 0.62 };
        if let Some(pins) = &mut self.bar.start_pins {
            pins.adopt(&std::mem::take(&mut self.bar.start_folders));
            pins.repair();
        }
        self.look.corners = if self.look.corners.is_finite() { self.look.corners.clamp(0.0, 100.0).round() } else { 100.0 };
        self.look.shadow.repair();
        self.bar.work_area_gap = self.bar.work_area_gap.min(Bar::GAP_MAX);
        self.bar.edge_gap = self.bar.edge_gap.min(Bar::GAP_MAX);
        self.bar.icon_size = if self.bar.icon_size.is_finite() { self.bar.icon_size.clamp(Bar::ICON_SIZE_MIN, Bar::ICON_SIZE_MAX).round() } else { 26.0 };
        if !matches!(self.look.accent.as_str(), "" | "windows") && Color::parse(&self.look.accent).is_none() {
            self.look.accent.clear();
        }
        self.alerts.seconds = self.alerts.seconds.clamp(2, 60);
        let mut seen = std::collections::HashSet::new();
        self.keys.own.retain(|k| !k.keys.is_empty() && !k.open.is_empty() && seen.insert(k.keys.to_lowercase()));
        self.home.focus_minutes = self.home.focus_minutes.clamp(1, 240);
    }
    /// All settings as they were at first. What somebody has put in stays: pins, folders, names, places and accounts.
    pub fn restore(&mut self) {
        let was = std::mem::take(self);
        let (g, b) = (&mut self.general, &mut self.bar);
        (g.language, g.name, g.welcomed) = (was.general.language, was.general.name, was.general.welcomed);
        (b.pins, b.hidden_apps, b.icons) = (was.bar.pins, was.bar.hidden_apps, was.bar.icons);
        (b.tray_pins, b.tray_order) = (was.bar.tray_pins, was.bar.tray_order);
        (b.start_pins, b.start_folders) = (was.bar.start_pins, was.bar.start_folders);
        self.search.hidden = was.search.hidden;
        self.weather = was.weather;
        self.alerts.muted = was.alerts.muted;
        self.games.exes = was.games.exes;
        (self.feeds.github, self.feeds.calendars) = (was.feeds.github, was.feeds.calendars);
        self.repair();
    }
    pub fn load(path: &Path) -> Config {
        let Some(t) = crate::store::read(path) else { return Config::default() };
        if t.parse::<toml::Table>().is_err() {
            // A slip made by hand would otherwise be lost for good with the next change.
            let _ = std::fs::copy(path, path.with_extension("broken.toml"));
        }
        Config::parse(&t)
    }
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        let text = toml::to_string_pretty(self).map_err(std::io::Error::other)?;
        crate::store::write_atomic(path, text.as_bytes())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn minimized_apps_are_quiet_when_asked() {
        let on = |q: QuietApps| [q.on(true), q.on(false)];
        assert_eq!([on(QuietApps::Off), on(QuietApps::Battery), on(QuietApps::Always)], [[false, false], [false, true], [true, true]]);
    }
    #[test]
    fn everything_as_at_first_but_what_is_ones_own() {
        let mut c = Config::default();
        c.general.name = "Ada".into();
        c.general.language = "pl".into();
        c.bar.pins = Some(vec!["a".into()]);
        c.feeds.github = "ada".into();
        let own = c.clone();
        c.look.shadow = Shadow { shown: Some(true), strength: 250.0, size: 40.0, drop: 350.0 };
        c.look.corners = 0.0;
        c.bar.edge = Edge::Left;
        c.general.alt_tab = false;
        assert_eq!(Config::parse(&toml::to_string_pretty(&c).unwrap()), c);
        c.restore();
        assert_eq!(c, { let mut o = own; o.repair(); o });
        assert!(!c.look.shadow.on(false) && c.look.shadow.on(true), "as it was before there was a choice");
        assert_eq!(Config::parse("[look.shadow]\nstrength = 9999\nsize = nan").look.shadow, Shadow { strength: 300.0, ..Default::default() });
    }
    #[test]
    fn the_usual_shadow_is_in_the_middle_of_its_sliders() {
        for ends in [Shadow::STRENGTH, Shadow::SIZE, Shadow::DROP] {
            assert_eq!([0.0, 0.5, 0.52, 1.0].map(|s| Shadow::at(s, ends)), [ends.0, 100.0, 100.0, ends.1]);
            for n in (0..=100).filter(|n| !(48..=52).contains(n)) {
                let s = n as f32 / 100.0;
                assert!((Shadow::share(Shadow::at(s, ends).round(), ends) - s).abs() < 0.005, "it stays where it was put: {n}");
            }
        }
    }
    #[test]
    fn start_stays_on_the_side_of_the_pill() {
        let of = |t: &str| Config::parse(&format!("[bar]\n{t}")).bar;
        let (right, left) = ("order = ['apps', 'pill', 'status']", "order = ['pill', 'apps', 'status']");
        assert!(!of(right).start_left() && of(left).start_left());
        assert!(of(&format!("{right}\nstart_far = true")).start_left() && !of(&format!("{left}\nstart_far = true")).start_left());
        // from 1.0.5
        assert!(of(&format!("{right}\nstart_on_left = true")).start_left() && of(&format!("{left}\nstart_on_left = true")).start_left());
        assert!(!of(&format!("{right}\nstart_on_left = false")).start_left() && of(&format!("{left}\nstart_on_left = false")).start_left());
        let mut c = Config::parse(&format!("[bar]\n{right}\nstart_on_left = true"));
        c.bar.order.swap(0, 1);
        let again = Config::parse(&toml::to_string_pretty(&c).unwrap());
        assert!(again == c && !again.bar.start_left());
    }
    #[test]
    fn taskbar_clock_defaults_and_round_trip() {
        let mut c = Config::parse("[general]\nclock = 'h12'");
        assert!(!c.general.show_seconds && c.general.clock_format.is_empty());
        assert!(!c.general.uniform_clock_style);
        c.general.uniform_clock_style = true;
        c.general.show_seconds = true;
        c.general.clock_format = "d/m | dddd dd mmmm | HH:nn:ss".into();
        let saved = Config::parse(&toml::to_string_pretty(&c).unwrap());
        assert_eq!(saved.general, c.general);
    }
    #[test]
    fn pill_visibility_defaults_to_always_and_remembers_the_choice() {
        let mut c = Config::parse("[bar]\nlocked = true");
        assert!(!c.bar.pill_only_playing);
        c.bar.pill_only_playing = true;
        let saved = Config::parse(&toml::to_string_pretty(&c).unwrap());
        assert_eq!(saved.bar, c.bar);
    }
    #[test]
    fn music_in_the_pill_keeps_the_old_default_and_remembers_the_choice() {
        let mut c = Config::parse("[home]\nmedia = true");
        assert!(c.home.media_pill);
        c.home.media_pill = false;
        let saved = Config::parse(&toml::to_string_pretty(&c).unwrap());
        assert!(!saved.home.media_pill);
        assert!(saved.home.media);
    }
    #[test]
    fn middle_click_keeps_the_old_default_and_remembers_the_choice() {
        let mut c = Config::parse("[bar]\nmagnify = false");
        assert!(!c.bar.middle_click_closes);
        c.bar.middle_click_closes = true;
        let saved = Config::parse(&toml::to_string_pretty(&c).unwrap());
        assert!(saved.bar.middle_click_closes);
        assert!(!saved.bar.magnify);
    }

    #[test]
    fn one_shortcut_opens_one_thing() {
        let key = |keys: &str, open: &str| OwnKey { keys: keys.into(), open: open.into() };
        let mut c = Config::default();
        c.keys.own = vec![key("Ctrl+Alt+T", "a"), key("ctrl+alt+t", "b"), key("", "c"), key("Win+J", "")];
        c.repair();
        assert_eq!(c.keys.own, [key("Ctrl+Alt+T", "a")]);
    }

    #[test]
    fn round_trip() {
        let mut c = Config::default();
        c.bar.icons.insert("app".into(), "C:\\x.png".into());
        c.weather.town = Some(Town { name: "Łódź".into(), region: "PL".into(), lat: 51.7, lon: 19.4 });
        c.bar.pins = Some(vec!["a".into()]);
        assert!(!Config::parse("[bar]\nall_screens = false").bar.floating_panels);
        c.bar.floating_panels = true;
        c.bar.locked_at.insert("-1920,0".into(), 156.5);
        assert!(!c.bar.order.contains(&Island::ShowDesktop));
        assert_eq!(c.bar.stand(Island::ShowDesktop), Stand::Row);
        c.bar.order.push(Island::ShowDesktop);
        c.unplugged = Unplugged { close: true, apps: vec!["C:/R/R.exe".into()], quiet: QuietApps::Battery };
        c.search.everywhere = true;
        c.keys.own = vec![OwnKey { keys: "Ctrl+Alt+T".into(), open: r"C:\Films".into() }];
        (c.alerts.gpu, c.rates) = (true, Rates { auto: true, battery: 120, plugged: 240 });
        assert_eq!(c.bar.stand(Island::ShowDesktop), Stand::End);
        c.bar.set_stand(Island::ShowDesktop, Stand::Start);
        c.bar.set_stand(Island::Cpu, Stand::End);
        assert_eq!((c.bar.in_line()[0], c.bar.in_line().last()), (Island::ShowDesktop, Some(&Island::Cpu)));
        assert_eq!(c.bar.stand(Island::ShowDesktop), Stand::Start);
        c.bar.order.push(Island::Gpu);
        assert_eq!(Config::parse(&toml::to_string_pretty(&c).unwrap()), c);
    }

    #[test]
    fn bar_gaps_are_independent_and_old_settings_keep_the_edge_default() {
        let old = Config::parse("[bar]\nwork_area_gap = 19");
        assert_eq!((old.bar.edge_gap, old.bar.work_area_gap), (8, 19));
        let changed = Config::parse("[bar]\nedge_gap = 24\nwork_area_gap = 0");
        assert_eq!((changed.bar.edge_gap, changed.bar.work_area_gap), (24, 0));
        assert_eq!(Config::parse("[bar]\nedge_gap = 240").bar.edge_gap, Bar::GAP_MAX);
    }

    #[test]
    fn a_dragged_icon_takes_the_place_of_another() {
        let of = |s: &str| s.split(' ').map(String::from).collect::<Vec<_>>();
        let mut o = of("a gone b c");
        move_key(&mut o, "a", "b");
        assert_eq!(o, of("gone b a c"));
        move_key(&mut o, "c", "b");
        assert_eq!(o, of("gone c b a"));
        move_key(&mut o, "c", "nobody");
        assert_eq!(o, of("gone c b a"));
        // It is one's own arrangement, so it stays when the settings are put back.
        let mut c = Config::default();
        (c.bar.tray_order, c.bar.app_glow) = (o.clone(), true);
        assert_eq!(Config::parse(&toml::to_string_pretty(&c).unwrap()), c);
        c.restore();
        assert!(c.bar.tray_order == o && !c.bar.app_glow);
    }

    #[test]
    fn tray_pins_keep_their_order_and_their_place_on_the_bar() {
        let mut c = Config::parse("[bar]\norder = [\"status\", \"pill\", \"apps\"]");
        assert!(c.bar.tray_pins.is_empty() && !c.bar.order.contains(&Island::Tray));
        c.bar.toggle_tray_pin("app:chat:1");
        c.bar.toggle_tray_pin("guid:2222");
        assert_eq!(c.bar.tray_pins, ["app:chat:1", "guid:2222"]);
        assert!(c.bar.order.windows(2).any(|pair| pair == [Island::Tray, Island::Status]));
        assert_eq!(Config::parse(&toml::to_string_pretty(&c).unwrap()), c);
        c.bar.toggle_tray_pin("app:chat:1");
        assert_eq!(c.bar.tray_pins, ["guid:2222"]);
        c.bar.order.rotate_left(1);
        c.bar.toggle_tray_pin("guid:2222");
        c.bar.toggle_tray_pin("app:chat:1");
        assert_eq!(c.bar.order.last(), Some(&Island::Tray));
        assert_eq!(c.bar.order.iter().filter(|i| **i == Island::Tray).count(), 1);
    }
    #[test]
    fn languages_round_trip() {
        for lang in ["auto", "en", "pl", "ru"] {
            let c = Config::parse(&format!("[general]\nlanguage = \"{lang}\"\n"));
            assert_eq!(Config::parse(&toml::to_string_pretty(&c).unwrap()), c);
            assert_eq!(c.general.language, lang);
        }
        assert_eq!(Config::parse("[general]\nlanguage = \"unknown\"\n").general.language, "auto");
    }
    #[test]
    fn one_bad_value_costs_one_value() {
        let c = Config::parse("[look]\ntint = \"lots\"\nglass = \"solid\"\n[general]\nname = \"Ola\"\nsize = \"gigantic\"\n[bar]\norder = [\"cpu\", \"cpu\"]\n");
        assert_eq!((c.look.glass, c.look.tint, c.general.name.as_str(), c.general.size), (Glass::Solid, 0.62, "Ola", Size::Normal));
        for must in [Island::Pill, Island::Apps, Island::Status] {
            assert_eq!(c.bar.order.iter().filter(|i| **i == must).count(), 1);
        }
        assert_eq!(Config::parse("not toml ["), Config::default());
        assert_eq!(Config::parse("[bar]\norder = [\"apps\", \"ai\", \"cpu\", \"status\", \"pill\"]").bar.order, [Island::Apps, Island::Cpu, Island::Status, Island::Pill]);
    }
    #[test]
    fn a_broken_file_is_kept() {
        let p = std::env::temp_dir().join(format!("smooth-{}.toml", std::process::id()));
        std::fs::write(&p, "[look\ntint = 0.5").unwrap();
        assert_eq!(Config::load(&p), Config::default());
        let copy = p.with_extension("broken.toml");
        assert_eq!(std::fs::read_to_string(&copy).unwrap(), "[look\ntint = 0.5");
        let _ = (std::fs::remove_file(p), std::fs::remove_file(copy));
    }
    #[test]
    fn values_are_clamped() {
        let c = Config::parse("[look]\ntint = 9.0\naccent = \"red\"\n[alerts]\nseconds = 0\n");
        assert_eq!((c.look.tint, c.look.accent.as_str(), c.alerts.seconds), (0.95, "", 2));
        assert_eq!(Config::parse("[look]\naccent = \"windows\"\n").look.accent, "windows");
    }
}
