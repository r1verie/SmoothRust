//! Everything the interface can show, and everything it can ask for.
use smooth_compose::Bitmap;
use smooth_core::start::{Folder, StartPins, Tile};
use smooth_core::agents::{Agent, Phase};
use smooth_core::color::{Color, Palette};
use smooth_core::config::{Agents, AppsOn, Config, Island};
use smooth_core::date::{minutes, Date};
use smooth_core::edit::TextBox;
use smooth_core::feeds::{Town, Weather};
use smooth_core::ics::Event;
use smooth_core::stash::{Sort, Stash};
use smooth_core::store::{OwnEvent, ScreenTime, Todo};
use smooth_core::tasks::Task;
use smooth_platform as os;
use smooth_platform::image::Pixels;
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Something that can be shown in a piece of glass.
#[derive(Clone, Debug, PartialEq)]
pub enum What {
    Island(Island),
    Home,
    Start,
    /// One of its folders, open above it.
    StartFolder(u32),
    /// The quick search in the upper part of the screen.
    Find,
    Run,
    Code,
    /// What was copied, to choose from.
    Clips,
    /// The screenshot that was just taken.
    Shot,
    /// A new version, and what is new in it.
    Switcher,
    Quick(Quick),
    Widget(Island),
    Weather,
    /// The windows of one app.
    Windows(String),
    /// One of them, taken from there by the pointer.
    Carried(isize),
    Menu(Menu),
    Tip(String),
    Settings(Page),
    Welcome(u8),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Quick {
    Main,
    Tray,
    Wifi,
    Bluetooth,
    Sound,
    Power,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Menu {
    App(String),
    StartApp(String),
    StartFolder(u32),
    /// Asks first: many uninstallers do not.
    Uninstall(String),
    File(String),
    Bar,
    /// The languages to choose from.
    Language,
    /// Programs that run, to choose one that closes on battery.
    Unplugged,
    Power,
    Stash(u64),
    /// A program that may have nothing but its icon in the notification area.
    Tray(Option<u32>, String),
    /// A paired device, by its name.
    Bluetooth(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    General,
    Look,
    Bar,
    Home,
    Search,
    Alerts,
    Keys,
    Feeds,
    Privacy,
    About,
}
impl Page {
    pub const ALL: [Page; 10] = [Page::General, Page::Look, Page::Bar, Page::Home, Page::Search, Page::Alerts, Page::Keys, Page::Feeds, Page::Privacy, Page::About];
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tab {
    #[default]
    Stash,
    Todo,
    Notes,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Field {
    FolderName,
    Search,
    Todo,
    Agenda,
    WifiPassword,
    Town,
    Github,
    Calendar,
    Name,
    ClockFormat,
    Font,
    Filter,
    /// The search in what was copied.
    Clips,
    /// The search in the settings.
    Find,
    Run,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Slide {
    Volume,
    Brightness(isize),
    App(String),
    Seek,
    Tint,
    Corners,
    IconSize,
    WorkAreaGap,
    EdgeGap,
    ShadowStrength,
    ShadowSize,
    ShadowDrop,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Session {
    Lock,
    Sleep,
    SignOut,
    Restart,
    ShutDown,
}

/// A change to the settings.
pub type Change = Rc<dyn Fn(&mut Config)>;

/// What happens when something is clicked.
#[derive(Clone)]
pub enum Act {
    None,
    Open(What),
    Toggle(What),
    Close,
    App(String),
    Windows(String),
    Launch(String),
    Admin(String),
    NewWindow(String),
    Pin(String),
    Unpin(String),
    StartPin(String, bool),
    StartTile(Tile),
    EditFolder(u32),
    Ungroup(u32),
    /// Put an app into a folder, or into a new one together with another.
    Group(String, Tile),
    MoveOut(u32, String),
    Uninstall(String),
    HideApp(String),
    /// Leave an app out of Start and the search, or let it in again.
    HideStart(String, bool),
    /// The list of all apps in the settings, to hide some.
    ChooseHidden,
    ChooseIcon(String),
    /// Another task manager.
    ChooseTasks,
    ResetIcon(String),
    CloseApp(String),
    EndTask(String),
    EndProcess(u32),
    Window(isize),
    ShowDesktop,
    /// Type with the next keyboard layout.
    NextLayout,
    Folder(os::util::Folder),
    CloseWindow(isize),
    OpenPlayer,
    Media(os::media::Cmd),
    /// This player comes before all others, or none does.
    FirstPlayer(String),
    /// Wait for the new keys of a shortcut, see `State::rebinding`.
    Rebind(usize),
    Timer(i64),
    /// So many seconds more or less on the timer about to be started.
    TimerPick(i64),
    /// Show or hide the hours, minutes and seconds of that timer.
    TimerExact,
    /// Set how long focus lasts, or be done with it.
    FocusLength,
    /// A column of those, in steps of so many seconds: the wheel turns it.
    TimerUnit(i64),
    Focus,
    TimerPause,
    TimerStop,
    /// Record a whole screen, or an area that is asked for. Ends a recording that runs.
    Record(bool),
    /// Take a picture of the screen.
    Snip,
    RecordPause,
    RecordStop,
    Tab(Tab),
    /// Copy it and put it where the user was writing.
    Paste(u64),
    StashCopy(u64),
    StashPin(u64),
    StashDelete(u64),
    /// A recording and its file, which goes to the Recycle Bin.
    FilmDelete(u64),
    /// Set up the helper with the rights of an administrator, or take it away.
    Helper(bool),
    TasksReach(crate::install::Reach),
    StashClear,
    Sort(Sort),
    /// Draw on a picture.
    Edit(String),
    TodoDone(usize),
    TodoDelete(usize),
    NoteOpen(u32),
    /// Show a thread of T3 Code.
    Agent(String),
    NoteDismiss(u32),
    NotesClear,
    CopyCode,
    Day(Date),
    Month,
    EventDelete(usize),
    Field(Field),
    Submit(Field),
    Slide(Slide),
    Result(usize),
    /// Look for this inside files.
    Inside(String),
    Session(Session),
    Wifi(bool),
    RefreshWifi,
    Bluetooth(bool),
    /// Connect the paired audio device of this name, or let it go.
    Link(String, bool),
    /// Play through this connected device.
    Prefer(String),
    Connect(String, bool),
    Disconnect,
    Output(String),
    Mixer,
    Mute,
    MuteApp(String, bool),
    Mode(os::power::Mode),
    Plan(u128),
    /// A screen and its new refresh rate.
    Rate(isize, u32),
    Tray(usize),
    TrayMenu(usize),
    Wallpaper(String),
    ScreenDay(i64),
    Url(String),
    /// A line as for the Run window, and whether as administrator.
    Run(String, bool),
    /// What stands in the Run window, or stood there before. `true`: as administrator.
    RunLine(String, bool),
    /// What was typed there before.
    RunList,
    /// Look for the file.
    RunBrowse,
    /// Choose the keys that open this app or path, or forget them.
    OwnKey(String),
    OwnKeyGone(String),
    /// Look for a folder, or a file, to open with keys.
    OwnKeyFor(bool),
    /// Our file manager and task manager, or those of Windows.
    Files,
    Tasks,
    Reveal(String),
    Copy(String),
    Town(Town),
    Set(Change),
    Autostart(bool),
    /// Copy the program to the user's programs and go on from there, or remove that copy.
    Install(bool),
    /// All settings as they were at first.
    Restore,
    /// Be the shell of Windows from the next sign-in on, or not any more.
    Permanent(bool),
    PermanentLater,
    PermanentKeep,
    Space(crate::parts::Space),
    /// Archives open in the built-in file manager, or in the program Windows has for them.
    OwnZip(bool),
    /// Ends what runs in the background for nothing.
    Clean,
    ColorPicker,
    /// Look for a new version, or put the one that is ready in place.
    Update,
    Quit,
    RestartExplorer,
}

#[derive(Clone, Debug, PartialEq)]
pub enum IconRef {
    Glyph(char),
    App(String),
    File(String),
}

#[derive(Clone)]
pub struct Hit {
    pub title: String,
    pub sub: String,
    pub icon: IconRef,
    pub act: Act,
    pub kind: &'static str,
    /// Further things to do: glyph, name, action.
    pub more: Vec<(char, &'static str, Act)>,
    pub score: i32,
}

#[derive(Clone, Debug)]
pub struct Timer {
    pub total: i64,
    pub ends: Instant,
    pub paused: Option<Duration>,
    pub focus: bool,
}
impl Timer {
    pub fn left(&self) -> Duration {
        self.paused.unwrap_or_else(|| self.ends.saturating_duration_since(Instant::now()))
    }
}

/// Something the pill says for a few seconds.
#[derive(Clone, Debug)]
pub struct Toast {
    pub note: os::notify::Note,
    pub until: Instant,
    /// Where a click leads.
    pub to: To,
}
#[derive(Clone, Debug, PartialEq)]
pub enum To {
    /// Whoever sent it.
    Sender,
    /// A thread of T3 Code.
    Thread(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Code {
    pub digits: String,
    pub from: String,
    pub copied: bool,
    pub until: Instant,
}

/// A screenshot the pill has on offer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shot {
    pub id: u64,
    pub until: Instant,
    /// Its picture is still on the way there.
    pub away: bool,
}

/// What the pill is showing while closed; the first that applies.
#[derive(Clone, Debug, PartialEq)]
pub enum Pill {
    /// Agents that wait or work, when there is nothing else to tell.
    Agents,
    Volume,
    Record,
    Toast,
    Shot,
    Code,
    Timer,
    Media,
    /// When it starts, and its title.
    Next(i64, String),
    Idle,
}
impl Pill {
    /// Whether it has sentences to tell. Everything else fits on an upright bar, one thing below the other.
    fn has_words(&self) -> bool {
        matches!(self, Pill::Toast)
    }
}

pub struct State {
    pub cfg: Config,
    pub look: os::util::SystemLook,
    pub pal: Palette,
    /// Taken from the wallpaper.
    pub accent: Color,
    /// Local time in seconds.
    pub now: i64,
    pub user: String,

    pub apps: Vec<os::apps::App>,
    pub wins: Vec<os::wins::Win>,
    /// Window → app id.
    pub owner: HashMap<isize, String>,
    pub names: HashMap<String, String>,
    pub active: isize,
    pub attention: HashSet<isize>,
    pub tasks: Vec<Task>,
    pub order: Vec<String>,
    /// While an icon of the tray is dragged: how they stand at the moment. See `Bar::tray_order`.
    pub tray_drag: Option<Vec<String>>,
    pub taskbar_pins: Vec<String>,
    /// The same pins as Windows keeps them.
    pub shortcuts: Vec<smooth_core::tasks::Shortcut>,
    pub icons: RefCell<HashMap<String, Option<Rc<Bitmap>>>>,
    pub wanted: RefCell<HashSet<String>>,

    /// The program behind a player, as long as we run: it can be started again after its window was closed.
    pub player_files: HashMap<String, String>,
    pub track: Option<os::media::Track>,
    pub players: Vec<os::media::Player>,
    pub cover: Option<(Arc<Pixels>, Rc<Bitmap>, Option<Color>)>,
    pub levels: [f32; os::audio::BANDS],
    pub sound: os::audio::Sound,
    pub mixer: bool,
    /// The app whose own volume was just changed from its button, how loud it is, and whether it is muted.
    pub louder: Option<(String, f32, bool)>,
    /// The player that was just paused, or told to play, in the search. Its line stays and offers the opposite.
    pub pressed: Option<u64>,
    /// Seconds the timer of the home panel would run.
    pub timer_pick: i64,
    pub timer_exact: bool,
    /// The timer card sets the length of focus.
    pub focus_set: bool,
    pub net: os::net::Net,
    pub battery: Option<os::power::Battery>,
    pub screens: Vec<os::power::Screen>,
    pub mode: Option<os::power::Mode>,
    pub plans: Vec<os::power::Plan>,
    pub rates: Vec<os::refresh::Rates>,
    /// Programs that run and could close on battery, by path. Asked for when the settings show them.
    pub running: Vec<String>,
    pub gpu: Option<os::gpu::Gpu>,
    /// Local time at which it was first seen as it is, and how often it was seen waking up.
    pub gpu_since: i64,
    pub gpu_wakes: u32,
    pub in_use: os::privacy::InUse,
    /// What is typed with now, if the bar shows it.
    pub layout: Option<os::layout::Layout>,

    pub stats: os::stats::Stats,
    pub cpu: VecDeque<f32>,
    pub traffic: VecDeque<(f32, f32)>,
    pub top: Vec<os::stats::Process>,

    pub notes: Vec<os::notify::Note>,
    pub notes_denied: bool,
    pub toast: Option<Toast>,
    /// The threads of T3 Code, once they are known.
    pub agents: Option<Vec<Agent>>,
    pub code: Option<Code>,
    pub shot: Option<Shot>,
    pub brightness_hint: Option<f32>,
    /// How long its line is right now, on the way there.
    pub brightness_shown: f32,
    /// The letter that was typed last: its field, its place at the end of the text, and a number of its own.
    pub typed: Option<(Field, usize, u32)>,
    pub volume_until: Option<Instant>,
    pub tray: Vec<os::tray::Icon>,

    pub weather: Option<Weather>,
    pub towns: Vec<Town>,
    pub events: Vec<Event>,
    pub own: Vec<OwnEvent>,
    pub todos: Vec<Todo>,
    pub stash: Stash,
    pub screen: ScreenTime,
    pub github: Vec<(Date, u8, u32)>,
    pub wallpaper: Option<Rc<Bitmap>>,
    pub wallpapers: Vec<String>,
    pub recent: Vec<(String, String)>,
    pub timer: Option<Timer>,
    /// The recording of the screen.
    pub rec: Option<crate::record::Rec>,

    // The interface itself.
    pub tab: Tab,
    pub day: Date,
    pub month: bool,
    /// The folder that is open over Start.
    pub start_folder: Option<u32>,
    /// A pin of Start on the pointer.
    pub pin_drag: Option<smooth_core::start::Drag>,
    pub drafts: BTreeMap<Field, TextBox>,
    pub field: Option<Field>,
    pub results: Vec<Hit>,
    /// What the list of copied things shows, and which part of them.
    pub clips: Vec<u64>,
    pub sort: Sort,
    /// Which of them, in search, in that list and in the switcher.
    pub selected: usize,
    pub screen_day: i64,
    pub wifi_ask: Option<String>,
    pub switch: Vec<isize>,
    pub monitor: isize,
    /// The main one of the screens with a bar.
    pub main: isize,
    /// How far from the middle of its screen the pill of a locked bar stands.
    pub held: Vec<(isize, f32)>,
    /// The screens with a bar, and what they are known by in the settings.
    pub places: Vec<(isize, String)>,
    /// The next keys are the new ones for this shortcut: 0 the quick search, 1 the settings, 2 what was copied.
    pub rebinding: Option<usize>,
    /// The lines of the Run window, the newest first, and whether they are to be seen.
    pub ran: Vec<String>,
    pub ran_open: bool,
    /// The settings list all apps, to hide some of them.
    pub hiding: bool,
    /// The default settings were asked for once. The second click does it.
    pub restoring: bool,
    pub autostart: bool,
    pub helper: crate::install::Helper,
    /// This is the copy that `--install` made.
    pub installed: bool,
    pub permanent: Permanent,
    pub own_zip: bool,
    pub recording: Option<crate::hotkeys::Recording>,
    /// Cleaning up (`None`), or the memory that gave.
    pub freed: Option<Option<u64>>,
    pub update: crate::update::Stage,
}

/// SmoothRust instead of Explorer, for good.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Permanent {
    /// Set up in Windows.
    pub on: bool,
    /// So it is in this session. That follows with the next sign-in.
    pub active: bool,
    /// Windows is asking for permission, or it is being done.
    pub busy: bool,
    /// The question to sign out has been put off.
    pub later: bool,
    /// Nobody has said yet that it is to stay: Explorer comes back with the next sign-in.
    pub trial: bool,
}
impl Permanent {
    /// What makes no sense without Explorer is not shown: to quit, to start with Windows, and to take its place in parts.
    pub fn fixed(self) -> bool {
        self.on || self.active
    }
    pub fn asks(self) -> bool {
        self.on != self.active && !self.busy && !self.later
    }
}

impl State {
    /// The settings as they count: without Explorer there is nobody else for its work.
    pub fn general(&self) -> smooth_core::config::General {
        let g = self.cfg.general.clone();
        if self.permanent.active { smooth_core::config::General { replace_taskbar: true, own_files: true, own_tasks: true, own_desktop: false, ..g } } else { g }
    }
    /// What to call the user: the name from the settings, else the one Windows knows.
    pub fn name(&self) -> &str {
        Some(self.cfg.general.name.trim()).filter(|n| !n.is_empty()).unwrap_or(&self.user)
    }
    pub fn new(cfg: Config, look: os::util::SystemLook) -> State {
        let accent = smooth_core::color::rgb(0x7aa2f7);
        let now = os::util::local_now();
        State {
            pal: Palette::new(true, accent, cfg.look.tint),
            cfg,
            look,
            accent,
            now,
            user: String::new(),
            apps: vec![],
            wins: vec![],
            owner: Default::default(),
            names: Default::default(),
            active: 0,
            attention: Default::default(),
            agents: None,
            tasks: vec![],
            order: vec![],
            tray_drag: None,
            taskbar_pins: vec![],
            shortcuts: vec![],
            icons: Default::default(),
            wanted: Default::default(),
            track: None,
            player_files: HashMap::new(),
            players: vec![],
            cover: None,
            levels: Default::default(),
            sound: Default::default(),
            mixer: false,
            louder: None,
            pressed: None,
            timer_pick: 600,
            timer_exact: false,
            focus_set: false,
            net: Default::default(),
            battery: None,
            screens: vec![],
            mode: None,
            plans: vec![],
            rates: vec![],
            running: vec![],
            gpu: None,
            gpu_since: now,
            gpu_wakes: 0,
            in_use: Default::default(),
            layout: None,
            stats: Default::default(),
            cpu: Default::default(),
            traffic: Default::default(),
            top: vec![],
            notes: vec![],
            notes_denied: false,
            toast: None,
            code: None,
            shot: None,
            brightness_hint: None,
            brightness_shown: 0.0,
            typed: None,
            volume_until: None,
            tray: vec![],
            weather: None,
            towns: vec![],
            events: vec![],
            own: vec![],
            todos: vec![],
            stash: Default::default(),
            screen: Default::default(),
            github: vec![],
            wallpaper: None,
            wallpapers: vec![],
            recent: vec![],
            timer: None,
            rec: None,
            tab: Tab::Stash,
            day: Date::of(now),
            month: false,
            start_folder: None,
            pin_drag: None,
            drafts: Default::default(),
            field: None,
            results: vec![],
            clips: vec![],
            sort: Sort::All,
            selected: 0,
            screen_day: 0,
            wifi_ask: None,
            switch: vec![],
            monitor: 0,
            main: 0,
            held: vec![],
            places: vec![],
            rebinding: None,
            ran: vec![],
            ran_open: false,
            hiding: false,
            restoring: false,
            autostart: false,
            helper: Default::default(),
            installed: false,
            permanent: Permanent::default(),
            own_zip: true,
            recording: None,
            freed: None,
            update: Default::default(),
        }
    }
    pub fn today(&self) -> Date {
        Date::of(self.now)
    }
    pub fn h24(&self) -> bool {
        use smooth_core::config::Clock;
        match self.cfg.general.clock {
            Clock::Auto => self.look.h24,
            Clock::H24 => true,
            Clock::H12 => false,
        }
    }
    pub fn clock(&self, minutes: i64) -> String {
        smooth_core::date::clock(minutes, self.h24())
    }
    pub fn bar_clock(&self, format: &str) -> String {
        smooth_core::bar_clock::display(self.now, self.h24(), self.cfg.general.show_seconds, format)
    }
    pub fn draft(&self, f: Field) -> &str {
        self.drafts.get(&f).map_or("", |t| t.text.as_str())
    }
    /// Which of the listed clips to begin with: the one copied last. Those kept for good stand above
    /// it. In a search the best is always the first.
    pub fn newest(&self) -> usize {
        let kept = |id: &u64| self.stash.get(*id).is_some_and(|i| i.pinned);
        self.clips.iter().position(|id| !kept(id)).filter(|_| self.draft(Field::Clips).trim().is_empty()).unwrap_or(0)
    }
    /// The picture for an app or file, or nothing yet; a missing one is asked for.
    pub fn icon(&self, key: &str) -> Option<Rc<Bitmap>> {
        let icons = self.icons.borrow();
        match icons.get(key) {
            Some(i) => i.clone(),
            None => {
                self.wanted.borrow_mut().insert(key.to_string());
                None
            }
        }
    }
    /// The app behind a notification. Some programs send theirs under a name of their own.
    pub fn sender(&self, n: &os::notify::Note) -> String {
        let (id, name) = (&n.aumid, &n.app);
        let under = |a: &str| id.strip_prefix(a).is_some_and(|r| r.starts_with('.'));
        let app = self.apps.iter().find(|a| a.id == *id).or_else(|| self.apps.iter().filter(|a| under(&a.id)).max_by_key(|a| a.id.len()));
        app.or_else(|| self.apps.iter().find(|a| !name.is_empty() && a.name == *name)).map_or(id, |a| &a.id).clone()
    }
    pub fn app_name(&self, id: &str) -> String {
        if let Some(a) = self.app(id) {
            return a.name.clone();
        }
        self.names.get(id).cloned().unwrap_or_else(|| os::util::file_stem(id))
    }
    /// The app that starts this file, given only by its name.
    pub fn program(&self, name: &str) -> Option<String> {
        let same = |p: &str| p.contains('\\') && p.rsplit('\\').next().is_some_and(|f| f.eq_ignore_ascii_case(name));
        self.apps.iter().find(|a| same(&a.target)).map(|a| a.id.clone())
    }
    /// The user wants this app neither in Start nor in the search.
    pub fn hides(&self, id: &str) -> bool {
        self.cfg.search.hidden.iter().any(|h| h == id)
    }
    /// A hidden app is not to be found by its file either, nor by a shortcut to it.
    pub fn hides_file(&self, path: &str) -> bool {
        if self.cfg.search.hidden.is_empty() {
            return false;
        }
        let at = std::path::Path::new(path);
        let link = at.extension().is_some_and(|e| e.eq_ignore_ascii_case("lnk") || e.eq_ignore_ascii_case("url"));
        let name = at.file_stem().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
        self.apps.iter().filter(|a| self.hides(&a.id)).any(|a| a.target.eq_ignore_ascii_case(path) || link && a.name.to_lowercase() == name)
    }
    /// What Start and the search show.
    pub fn apps_shown(&self) -> impl Iterator<Item = &smooth_platform::apps::App> {
        self.apps.iter().filter(|a| !self.hides(&a.id))
    }
    pub fn app(&self, id: &str) -> Option<&os::apps::App> {
        self.apps.iter().find(|a| a.id == id)
    }
    pub fn pins(&self) -> &[String] {
        self.cfg.bar.pins.as_deref().unwrap_or(&self.taskbar_pins)
    }
    /// What is pinned in Start: the user's choice, or else the pins of the taskbar.
    pub fn start_pins(&self) -> StartPins {
        self.cfg.bar.start_pins.clone().unwrap_or_else(|| {
            let mut pins = StartPins::from_bar(self.pins());
            pins.adopt(&self.cfg.bar.start_folders);
            pins
        })
    }
    pub fn start_folder(&self) -> Option<Folder> {
        self.start_pins().folder(self.start_folder?).cloned()
    }
    /// Whether the bar of a screen leaves out what is on the others.
    fn own_only(&self, monitor: isize) -> bool {
        let b = &self.cfg.bar;
        b.all_screens && (b.apps_on == AppsOn::Own || b.apps_on == AppsOn::MainAndOwn && monitor != self.main)
    }
    /// The app buttons of one screen.
    pub fn tasks_on(&self, monitor: isize) -> Vec<Task> {
        if !self.own_only(monitor) {
            return self.tasks.clone();
        }
        smooth_core::tasks::only(&self.tasks, monitor == self.main, |h| self.wins.iter().any(|w| w.hwnd == h && w.monitor == monitor))
    }
    /// Whether an island is shown on a screen, where each has its own.
    pub fn shows_on(&self, monitor: isize, i: smooth_core::config::Island) -> bool {
        let b = &self.cfg.bar;
        if !b.per_screen || !b.all_screens || self.places.len() < 2 {
            return true;
        }
        let on = |p: &(isize, String)| b.without.get(&p.1).is_none_or(|w| !w.contains(&i));
        // The screen it was on may have been unplugged.
        let nowhere = i.fixed() && !self.places.iter().any(on);
        self.places.iter().find(|p| p.0 == monitor).is_none_or(on) || nowhere && self.places[0].0 == monitor
    }
    /// What an icon of the tray is called in `Bar::tray_order`. Two of the same program have the same key.
    pub fn tray_key(&self, i: usize) -> String {
        let key = &self.tray[i].pin_key;
        match self.tray[..i].iter().filter(|t| t.pin_key == *key).count() {
            0 => key.clone(),
            n => format!("{key}#{n}"),
        }
    }
    /// Put icons of the tray into the order that was chosen for them. Those that were never moved stay as they are, at the end.
    pub fn sort_tray(&self, icons: &mut [usize]) {
        let order = self.tray_drag.as_ref().unwrap_or(&self.cfg.bar.tray_order);
        if !order.is_empty() {
            icons.sort_by_cached_key(|i| { let k = self.tray_key(*i); order.iter().position(|o| *o == k).unwrap_or(usize::MAX) });
        }
    }
    /// The keys of a shortcut, see `rebinding`.
    pub fn chord(&self, i: usize) -> String {
        let g = &self.cfg.general;
        match ([g.find_chord, g.settings_chord, g.clips_chord, g.snip_chord][i], i, g.settings_key) {
            (0, 0, _) => "Alt+Space".into(),
            (0, 1, 0) => smooth_core::i18n::tr("Off").into(),
            (0, 1, k) => (if k == 1 { "Win+I" } else { "Win+Shift+I" }).into(),
            (0, 3, _) => "Win+Shift+S".into(),
            (0, ..) => "Win+V".into(),
            (c, ..) => os::keys::chord_name(c),
        }
    }
    /// The app of a player, or what it calls itself.
    pub fn player_name(&self, app: &str) -> String {
        let file = |p: &str| p.rsplit('\\').next().unwrap_or(p).to_lowercase();
        let its = |w: &&os::wins::Win| w.aumid.eq_ignore_ascii_case(app) || !w.exe.is_empty() && file(&w.exe) == file(app);
        match self.wins.iter().find(its).and_then(|w| self.owner.get(&w.hwnd)) {
            Some(id) => self.app_name(id),
            None => self.program(app).map_or_else(|| self.app_name(app), |id| self.app_name(&id)),
        }
    }
    /// The windows an app button of that screen stands for, front to back. If they are all elsewhere, those.
    pub fn windows_on(&self, id: &str, monitor: isize) -> Vec<&os::wins::Win> {
        let all: Vec<_> = self.wins.iter().filter(|w| self.owner.get(&w.hwnd).is_some_and(|o| o == id)).collect();
        let own: Vec<_> = all.iter().copied().filter(|w| w.monitor == monitor).collect();
        if own.is_empty() || !self.own_only(monitor) {
            all
        } else {
            own
        }
    }
    /// Whether the pill of an upright bar lies down over the windows, for something that has to be read.
    pub fn pill_lies(&self) -> bool {
        self.cfg.bar.edge.upright() && self.pill().has_words()
    }
    /// Visibility follows playback, independently of what a timer or a notification puts in the pill.
    pub fn pill_visible(&self) -> bool {
        !self.cfg.bar.pill_only_playing || self.track.as_ref().is_some_and(|t| t.playing)
    }
    pub fn pill(&self) -> Pill {
        self.pill_of(true)
    }
    /// What goes on for longer, under whatever has just come in.
    pub fn pill_rest(&self) -> Pill {
        self.pill_of(false)
    }
    fn pill_of(&self, passing: bool) -> Pill {
        let now = Instant::now();
        let toast = self.toast.as_ref().map(|t| t.until).filter(|t| *t > now);
        let shot = self.shot.map(|s| s.until).filter(|t| *t > now);
        if !passing {
            return self.lasting();
        }
        if self.volume_until.is_some_and(|t| t > now) {
            Pill::Volume
        } else if self.rec.is_some() {
            // Its buttons stay where they are, and messages out of the picture.
            Pill::Record
        } else if shot.is_some() && shot > toast {
            // Of these two whichever came last.
            Pill::Shot
        } else if toast.is_some() {
            Pill::Toast
        } else if self.code.as_ref().is_some_and(|c| c.until > now) {
            Pill::Code
        } else {
            self.lasting()
        }
    }
    fn lasting(&self) -> Pill {
        if self.timer.is_some() {
            Pill::Timer
        } else if self.cfg.home.media_pill && self.track.as_ref().is_some_and(|t| t.playing) {
            Pill::Media
        } else if let Some((start, title)) = self.next_event() {
            Pill::Next(start, title.into())
        } else if !self.busy_agents().is_empty() {
            Pill::Agents
        } else if self.cfg.home.media_pill && self.track.is_some() {
            Pill::Media
        } else {
            Pill::Idle
        }
    }
    /// T3 Code, if it is installed.
    pub fn t3(&self) -> Option<&os::apps::App> {
        self.apps.iter().find(|a| a.name.starts_with("T3 Code"))
    }
    /// The agents that wait for the user, or else those at work, if that is of interest.
    pub fn busy_agents(&self) -> Vec<&Agent> {
        let all = || self.agents.iter().flatten();
        let waiting: Vec<_> = all().filter(|a| a.phase.waits()).collect();
        if waiting.is_empty() && self.cfg.alerts.agents == Agents::All {
            all().filter(|a| a.phase == Phase::Working).collect()
        } else {
            waiting
        }
    }
    /// Does a program want the user?
    pub fn alert(&self, t: &Task) -> bool {
        t.windows.iter().any(|w| self.attention.contains(w)) || !t.windows.is_empty() && self.t3().is_some_and(|a| a.id == t.id) && self.agents.iter().flatten().any(|a| a.phase.waits())
    }
    /// The first event starting within the hour, own ones included.
    fn next_event(&self) -> Option<(i64, &str)> {
        let events = self.events.iter().filter(|e| !e.all_day).map(|e| (e.start, e.title.as_str()));
        // Without a time they are kept at midnight.
        let own = self.own.iter().filter(|e| minutes(e.start) != 0).map(|e| (e.start, e.title.as_str()));
        events.chain(own).filter(|e| (self.now - 300..=self.now + 3600).contains(&e.0)).min_by_key(|e| e.0)
    }
    /// Events of one day, own ones included, in order: start, end, title, place, index of an own event.
    pub fn agenda(&self, day: Date) -> Vec<(i64, i64, String, String, Option<usize>)> {
        let (a, b) = (day.at(0), day.add(1).at(0));
        let mut v: Vec<_> = self
            .events
            .iter()
            .filter(|e| e.start < b && e.end.max(e.start + 1) > a)
            .map(|e| (if e.all_day { a } else { e.start }, if e.all_day { b } else { e.end }, e.title.clone(), e.place.clone(), None))
            .collect();
        v.extend(self.own.iter().enumerate().filter(|(_, e)| e.start >= a && e.start < b).map(|(i, e)| (e.start, e.start, e.title.clone(), String::new(), Some(i))));
        v.sort_by(|a, b| a.0.cmp(&b.0).then(a.2.cmp(&b.2)));
        v
    }
    pub fn unread(&self) -> usize {
        self.notes.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn each_screen_has_islands_of_its_own() {
        let mut st = State::new(Config::default(), os::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None });
        let (pill, cpu) = (Island::Pill, Island::Cpu);
        let two = ["0,0".to_string(), "-1920,0".to_string()];
        st.places = vec![(1, two[0].clone()), (2, two[1].clone())];
        st.cfg.bar.all_screens = true;
        st.cfg.bar.show_on(&two[1], pill, false, &two);
        st.cfg.bar.show_on(&two[0], pill, false, &two); // it has to be somewhere
        for s in &two {
            st.cfg.bar.show_on(s, cpu, false, &two);
        }
        let seen = |st: &State| [1, 2].map(|m| (st.shows_on(m, pill), st.shows_on(m, cpu)));
        assert_eq!(seen(&st), [(true, true); 2], "off until somebody wants it");
        st.cfg.bar.per_screen = true;
        assert_eq!(seen(&st), [(true, false), (false, false)]);
        // The screen with the pill is gone, another one is there.
        st.cfg.bar.show_on("0,1080", pill, false, &[two[0].clone(), "0,1080".into()]);
        st.places = vec![(2, two[1].clone()), (3, "0,1080".into())];
        assert!(st.shows_on(2, pill) && !st.shows_on(3, pill));
        st.places.truncate(1);
        assert!(st.shows_on(2, pill) && st.shows_on(2, cpu), "one screen shows all");
        let file = std::env::temp_dir().join(format!("smooth-screens-{}.toml", std::process::id()));
        st.cfg.save(&file).unwrap();
        assert_eq!(Config::load(&file).bar.without, st.cfg.bar.without);
        let _ = std::fs::remove_file(file);
    }
    #[test]
    fn music_can_be_hidden_from_the_pill_without_hiding_the_player() {
        let mut st = State::new(Config::default(), os::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None });
        st.track = Some(os::media::Track {
            app: "player".into(),
            title: "Song".into(),
            artist: "Artist".into(),
            cover: None,
            playing: true,
            position: 0.0,
            duration: 60.0,
            at: Instant::now(),
            can_next: true,
            can_prev: true,
            can_seek: true,
            sources: 1,
        });
        assert_eq!(st.pill(), Pill::Media);
        st.cfg.home.media_pill = false;
        assert_eq!(st.pill(), Pill::Idle);
        assert!(st.cfg.home.media && st.track.is_some());
        st.track.as_mut().unwrap().playing = false;
        assert_eq!(st.pill(), Pill::Idle);
        st.cfg.home.media_pill = true;
        assert_eq!(st.pill(), Pill::Media);
        st.cfg.home.media = false;
        assert_eq!(st.pill(), Pill::Media);

        st.now = Date::new(2026, 12, 24).at(14 * 60);
        st.events = vec![Event { title: "Call".into(), place: String::new(), start: st.now + 1800, end: st.now + 3600, all_day: false }];
        assert_eq!(st.pill(), Pill::Next(st.now + 1800, "Call".into()));
        st.track.as_mut().unwrap().playing = true;
        assert_eq!(st.pill(), Pill::Media);
        st.cfg.home.media_pill = false;
        assert_eq!(st.pill(), Pill::Next(st.now + 1800, "Call".into()));
        st.volume_until = Some(Instant::now() + std::time::Duration::from_secs(60));
        assert_eq!(st.pill(), Pill::Volume);
    }

    #[test]
    fn the_chosen_name_goes_before_that_of_windows() {
        let mut st = State::new(Config::default(), os::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None });
        st.user = "Ada Nowak".into();
        assert_eq!(st.name(), "Ada Nowak");
        st.cfg.general.name = "Ola".into();
        assert_eq!(st.name(), "Ola");
    }
    #[test]
    fn a_second_screen_shows_what_is_on_it() {
        let mut st = State::new(Config::default(), os::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None });
        st.main = 1;
        for (hwnd, id, monitor) in [(10, "a", 1), (11, "a", 2), (12, "b", 1)] {
            st.wins.push(os::wins::Win { hwnd, title: "x".into(), aumid: id.into(), exe: String::new(), pid: 1, minimized: false, monitor });
            st.owner.insert(hwnd, id.into());
        }
        let task = |id: &str, windows: &[isize], pinned| Task { id: id.into(), windows: windows.to_vec(), pinned };
        st.tasks = vec![task("pin", &[], true), task("a", &[10, 11], false), task("b", &[12], false)];
        let shown = |st: &State, m| st.tasks_on(m).iter().map(|t| format!("{}{}", t.id, t.windows.len())).collect::<Vec<_>>().join(" ");
        let windows = |st: &State, id, m| st.windows_on(id, m).iter().map(|w| w.hwnd).collect::<Vec<_>>();
        assert_eq!((shown(&st, 1), shown(&st, 2)), ("pin0 a2 b1".into(), "pin0 a2 b1".into()));
        st.cfg.bar.apps_on = AppsOn::MainAndOwn;
        assert_eq!((shown(&st, 1), shown(&st, 2)), ("pin0 a2 b1".into(), "a1".into()));
        assert_eq!((windows(&st, "a", 1), windows(&st, "a", 2)), (vec![10, 11], vec![11]));
        assert_eq!(windows(&st, "b", 2), [12], "better the one elsewhere than a second one");
        st.cfg.bar.apps_on = AppsOn::Own;
        assert_eq!((shown(&st, 1), shown(&st, 2)), ("pin0 a1 b1".into(), "a1".into()));
        // With a single bar nothing may go missing.
        st.cfg.bar.all_screens = false;
        assert_eq!(shown(&st, 1), "pin0 a2 b1");
    }
    #[test]
    fn a_holiday_lasts_all_day() {
        let mut st = State::new(Config::default(), os::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None });
        let d = Date::new(2026, 12, 24);
        st.events = vec![Event { title: "Holiday".into(), place: String::new(), start: d.at(0), end: d.add(2).at(0), all_day: true }];
        for day in [d, d.add(1)] {
            let v = st.agenda(day);
            assert_eq!((v.len(), v[0].0, v[0].1), (1, day.at(0), day.add(1).at(0)));
        }
        assert!(st.agenda(d.add(2)).is_empty());
    }
    #[test]
    fn the_pill_shows_events_of_your_own() {
        let mut st = State::new(Config::default(), os::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None });
        let d = Date::new(2026, 12, 24);
        let own = |title: &str, start| OwnEvent { title: title.into(), start };
        st.now = d.at(14 * 60 + 30);
        st.own = vec![own("Later", d.at(16 * 60)), own("Dentist", d.at(15 * 60))];
        assert_eq!(st.pill(), Pill::Next(d.at(15 * 60), "Dentist".into()));
        st.events = vec![Event { title: "Call".into(), place: String::new(), start: d.at(14 * 60 + 45), end: d.at(15 * 60), all_day: false }];
        assert_eq!(st.pill(), Pill::Next(d.at(14 * 60 + 45), "Call".into()));
        // One without a time is kept at midnight, and does not start then.
        st.now = d.at(23 * 60 + 30);
        st.own = vec![own("Birthday", d.add(1).at(0))];
        assert_eq!(st.next_event(), None);
    }
}
