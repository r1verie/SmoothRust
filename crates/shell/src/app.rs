//! The program: one thread that waits, hears what happened, changes the state and repaints
//! what the change touched. Between events it sleeps.
use crate::icons::FACE;
use crate::jobs::{self, Link, Loader, Msg, StatsAsk};
use crate::overlay::{in_the_middle, Overlay, Panel, Scene, Shown, Side, Slot};
use crate::state::*;
use crate::surface::{Place, Poke, LEAP};
use crate::update::{Answer, Stage};
use crate::views::topic;
use crate::win::{self, Call, Ev};
use smooth_compose::{Bitmap, Gfx};
use smooth_core::agents::{Agent, Phase};
use smooth_core::color::{Color, Palette};
use smooth_core::config::{Agents, Config, DiskShows, Glass, Hide, Island, MotionSpeed, MotionStyle, Theme};
use smooth_core::edit::TextBox;
use smooth_core::i18n::{own, tr};
use smooth_core::release::{Memory, Release, Version};
use smooth_core::stash::StashKind;
use smooth_core::store;
use smooth_core::tray_menu::{self, Foreground, MenuFocus};
use smooth_core::{rect, Rect};
use smooth_motion::{Motion, Speed, Style};
use smooth_platform as os;
use smooth_platform::{audio, keys, media, net, notify, power, shell, taskbar, tray, util, wins};
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::mpsc::{Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows::core::Result;
use windows::Win32::System::WinRT::*;
use windows::Win32::UI::WindowsAndMessaging::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum DragTarget {
    Window(isize),
    Desktop(isize),
    /// Start opens on that screen, for what is dragged to be dropped in it.
    Start(isize),
}

/// How long a panel takes to open: as long as its spring moves it by more than a pixel or so.
const OPENS: Duration = Duration::from_millis(450);
/// How long a window has to be in front before the bar says so.
const SETTLES: Duration = Duration::from_millis(130);

/// Things that happen at a time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tick {
    /// The window in front has been there for a moment.
    Front,
    /// A screenshot is being taken while something is open.
    Snipped,
    /// A pin of Start rests on another one.
    StartGroup,
    Minute,
    BarClock,
    /// The brightness in the pill is on its way.
    Glide,
    Second,
    Stats,
    /// Something the pill shows has run out.
    Pill,
    Windows,
    /// Is anything covering a screen?
    Look,
    /// Another keyboard layout, or another window that has one of its own.
    Layout,
    Cover,
    /// The bar has been on screen for a moment.
    Drawn,
    Tip,
    /// The pointer left a preview.
    Unhover,
    Snip,
    DragStrip,
    DragActivate,
    /// Nothing has come of what was started.
    Passing,
    /// Put what was chosen where the user was writing.
    Paste,
    /// The picture of a screenshot reaches the pill.
    Land,
    /// What is being dragged hangs straight again.
    Level,
    Reveal,
    /// Is the window on the pointer still wanted there?
    Haul,
    /// The pointer has rested on the preview of a window.
    Peek,
    /// Nobody was sure about the default settings.
    Restoring,
    /// It has faded.
    Peeked,
    /// Esc closed something. Is it let go?
    HandBack,
    /// Nobody pressed the new keys of a shortcut.
    Record,
    /// Icons of what is being started hop again.
    Hop,
    Switcher,
    /// A plus or a minus is being held down.
    Repeat,
    Apps,
    Files,
    Towns,
    Rescan,
    Weather,
    Calendars,
    Github,
    Agents,
    /// The charger came or went, and stayed that way for a moment.
    Charger,
    /// Is there a new version?
    Update,
    /// The new version waits for nobody to be here.
    Swap,
    /// What an update has left behind can go.
    Clean,
    Save,
    Restyle,
    Display,
    Trim,
    /// The second click of a double click on a tray icon did not come.
    TrayClick,
    /// Give a tray app time to take focus or finish exiting.
    TrayMenu,
}

struct TrayMenu {
    window: isize,
    pid: u32,
    input: isize,
    focus: MenuFocus,
}

/// After this many failures the taskbar comes back while we keep trying.
const GIVE_BACK: u32 = 3;
/// How long a login code is offered.
const CODE: Duration = Duration::from_secs(45);
/// How long what was opened does not give way to a window that comes to the front by itself.
const STAYS: Duration = Duration::from_millis(1500);
/// How often to look for a new version, in milliseconds.
const LOOK: u64 = 6 * 3600 * 1000;
/// Whoever has not touched anything for so many seconds is away.
const AWAY: u32 = 120;
/// The card may wake every minute. Nobody wants to hear that every minute.
const GPU_AGAIN: Duration = Duration::from_secs(300);
/// How long the charger has to stay in or out before programs close or open: a loose plug must not do it.
const CHARGER: u64 = 5000;

/// What must be written to disk.
#[derive(Default)]
pub struct Unsaved {
    pub config: bool,
    pub todos: bool,
    pub own: bool,
    pub stash: bool,
    pub screen: bool,
}

/// Something is being started. Until its window comes, the keyboard stays where it was, and that may be
/// with us. Windows lets the new window have it only sometimes: not after the next key, and that is
/// already the release of Enter; and not if a program hands the work to a copy that is running, as browsers do.
struct Passing {
    /// Who had the keyboard at the start, and who gets it back if nothing comes.
    holder: isize,
    before: isize,
    /// The windows that were open then.
    known: Vec<isize>,
}

pub struct Services {
    pub audio: Sender<audio::Cmd>,
    pub media: Sender<media::Cmd>,
    pub net: Sender<net::Cmd>,
    /// While something needs them.
    pub notes: Option<Sender<notify::Cmd>>,
    pub light: Sender<power::Cmd>,
    pub power: Sender<power::Pick>,
    pub rates: Sender<os::refresh::Cmd>,
    pub gpu: Sender<bool>,
    pub stats: Sender<StatsAsk>,
    pub clips: Sender<()>,
    pub loader: Loader,
}
impl Services {
    pub fn notes(&self, c: notify::Cmd) {
        if let Some(to) = &self.notes {
            let _ = to.send(c);
        }
    }
}

/// How it was started.
#[derive(Clone, Copy, Default)]
pub struct Run {
    /// Beside the Windows taskbar: no keys taken, nothing hidden.
    pub trial: bool,
    /// Never take the keyboard; for automatic checks.
    pub hands_off: bool,
    /// Only on these screens: the first is bit 0. None of them means whatever the settings say.
    pub screens: u32,
}

pub struct App {
    pub gfx: Rc<Gfx>,
    pub st: State,
    pub motion: Motion,
    /// What the Run window begins with, after a file was looked for.
    pub run_text: Option<String>,
    pub run: Run,
    pub link: Link,
    rx: Receiver<Msg>,
    /// When the hungriest programs were last asked for.
    top_at: Option<Instant>,
    host: isize,
    pub to: Services,
    pub screens: Vec<Overlay>,
    /// The computer has slept since the screens were set up.
    woke: bool,
    /// The window that has just come to the front, and when.
    fronting: Option<(isize, Instant)>,
    pub shown: Shown,
    pub dirty: u32,
    /// The panel that was painted last, and until when it is still opening.
    seen: Option<std::mem::Discriminant<What>>,
    opening: Option<Instant>,
    /// When Win+E was answered, and when Win alone has opened Start.
    pub filed: Option<Instant>,
    pub tapped: Option<Instant>,
    /// The last click into a text field: where, when, and which of a row it was.
    pub text_click: Option<(Field, Instant, f32, u8)>,
    timers: Vec<(Tick, Instant)>,
    /// Where the recorder listens. Without it, it finishes its file and ends.
    pub recorder: Option<std::process::ChildStdin>,
    /// Which one it is, and the one in which the user is still choosing.
    pub recorder_id: u32,
    pub selector: Option<(u32, std::process::ChildStdin)>,
    pub unsaved: Unsaved,
    lister: wins::Lister,
    walls: HashMap<isize, Rc<Bitmap>>,
    /// How full each limit was at the last look: account, limit, length.
    /// When T3 Code last wrote something.
    agents_at: Option<(u64, std::time::SystemTime)>,
    // The pointer and the keyboard.
    pub hover: Option<(isize, Slot, Option<Place>)>,
    /// The window in which the pointer is over the row of the apps.
    pub over_apps: Option<isize>,
    /// Where it is, on which input window.
    pub pointer: Option<(isize, f32, f32)>,
    /// Where the last event had it, on the desktop.
    pub last: (i32, i32),
    pub(crate) drag_target: Option<DragTarget>,
    /// Cursor position when the switcher opened; hover selection waits until it moves.
    pub switch_cursor: Option<(i32, i32)>,
    /// Parts of a wheel step not used yet.
    pub turned: i32,
    /// The app whose volume the wheel changes, the window and the place the pointer was in, and when. The pill that shows it
    /// moves the others along, and the next step is not meant for whichever is there now.
    pub(crate) wheeled: Option<(String, isize, (i32, i32), Instant)>,
    pub repeat: Option<(i64, u32)>,
    pub grab: crate::input::Grab,
    pub focus_tray: bool,
    pub focus: Option<(isize, Slot, Place)>,
    /// What the place with the focus is called.
    pub focus_name: String,
    /// The last key pressed what has the focus, so the letter it makes is not for the field.
    pub key_used: bool,
    /// The panel was opened by pointing, so it leaves with the pointer and never takes the keyboard.
    pub soft: bool,
    /// When a panel or a menu was opened last, and how often it has taken the keyboard back since.
    opened: (Instant, u8),
    /// Whose keyboard it was before a panel took it.
    pub before: isize,
    active: bool,
    tray_menu: Option<TrayMenu>,
    passing: Option<Passing>,
    // The world outside.
    /// Screens covered by something that is full screen, and those where a window reaches the bar.
    pub covered: Vec<isize>,
    reached: Vec<isize>,
    /// The screen where the pointer called the bar back.
    pub revealed: Option<isize>,
    pub game: bool,
    visible: bool,
    /// The player whose sound moves the bars.
    listening: Option<String>,
    heard: Heard,
    used: (String, i64),
    /// The last notification shown, and when.
    said: (String, Instant),
    /// When the pill last told that the card woke up.
    gpu_said: Option<Instant>,
    /// Whether it was plugged in when programs were last closed or opened for it.
    charger: Option<bool>,
    /// There while minimized programs are kept quiet.
    calm: Option<winrust_common::calm::Quiet>,
    /// There while the names of all files are kept for the search.
    names: Option<winrust_common::names::Names>,
    gpu_watched: bool,
    /// How many times in a row the screens could not be set up.
    failed: u32,
    pub tray_click: Option<(usize, Instant)>,
    /// Apps being started, how many windows each had before, and how many hops are left.
    starting: Vec<(String, usize, u32)>,
    /// The window of what was started comes out of there.
    /// The window that is shown above all others, see `peek`.
    pub peeking: Option<crate::peek::Peek>,
    /// Our window that still has the keyboard, and the one that gets it back once Esc is let go.
    handing: Option<(isize, isize)>,
    /// Those that fade.
    pub peeked: Vec<crate::peek::Peek>,
    pub opening_out: Option<crate::goals::Start>,
    pub switch_all: Vec<isize>,
    // What was copied; see `clips`.
    pub pasting: Option<crate::clips::Pasting>,
    pub flight: Option<crate::clips::Flight>,
    pub shots: smooth_core::stash::ShotOffers,
    /// What Windows shows the volume in, and whether the pill does it instead.
    bubble: (isize, smooth_core::bubble::Bubble),
    /// The last version of a screenshot that is being drawn on.
    pub sketch: Option<u64>,
    /// What is being dragged into another program.
    pub taking: Option<crate::clips::Taking>,
    /// What takes a screenshot was in front the last time anyone looked.
    snipping: bool,
    /// Bring what is selected into view after the next painting.
    pub reveal: bool,
    /// It is the first of another list: no gliding there.
    pub from_top: bool,
    apps_at: Option<Instant>,
    /// How long to wait before each further look at them, the next one last.
    apps_again: Vec<u64>,
    /// The pins the order of the apps was made for.
    pins_were: Vec<String>,
    /// About updates, from one run to the next.
    memory: Memory,
    /// The new version, and whether somebody asked for it.
    release: Option<Release>,
    asked: bool,
    quit: bool,
}

pub fn file(name: &str) -> PathBuf {
    util::data_dir().join(name)
}

fn power_source_changed(before: Option<power::Battery>, after: Option<power::Battery>) -> bool {
    before.map(|b| (b.plugged, b.saver)) != after.map(|b| (b.plugged, b.saver))
}

impl App {
    pub fn new(run: Run) -> Result<App> {
        let _ = std::fs::create_dir_all(util::data_dir());
        let cfg = Config::load(&file("config.toml"));
        let look = util::system_look();
        util::mark("settings read");
        win::register()?;
        let host = win::host()?;
        util::mark("host window");
        let (link, rx) = Link::new(host);
        let gfx = Gfx::new()?;
        gfx.shared.set_family(&cfg.look.font);
        util::mark("graphics");
        let mut st = State::new(cfg, look);
        st.user = util::user_name();
        st.todos = store::load(&file("todos.json"));
        st.own = store::load(&file("events.json"));
        st.stash = store::load(&file("stash.json"));
        st.screen = store::load(&file("screen.json"));
        st.battery = power::battery();
        if !run.trial && !run.hands_off {
            if !shell::active() {
                crate::install::hurry_autostart();
            }
            keys::HOST.store(host, Relaxed);
            crate::gentle::start();
            util::after_go(crate::install::keys_run);
        }
        // The settings look themselves. At sign-in Windows takes its time to answer.
        if !st.cfg.general.welcomed {
            st.autostart = crate::install::autostart();
        }
        st.installed = crate::install::installed();
        st.permanent = Permanent { on: crate::permanent::chosen(), active: shell::active(), ..Default::default() };
        let loader = Loader::new(&link);
        *media::FIRST.lock().unwrap() = st.cfg.home.players.then(|| st.cfg.home.player.clone()).unwrap_or_default();
        let to = util::after_go(|| Services {
            audio: audio::start(link.post(Msg::Sound)),
            media: media::start(link.post(Msg::Track), link.post(Msg::Players)),
            net: net::start(link.post(Msg::Net)),
            notes: st.cfg.reads_notifications().then(|| notify::start(link.post(Msg::Notes), file("dismissed.txt"))),
            light: power::brightness(link.post(Msg::Screens)),
            power: power::schemes(link.post(Msg::Schemes)),
            rates: os::refresh::start(link.post(Msg::Rates)),
            gpu: os::gpu::start(link.post(Msg::Gpu)),
            stats: jobs::stats(&link),
            clips: jobs::clips(&link),
            loader,
        });
        let mut a = App {
            gfx,
            st,
            motion: Motion::default(),
            run_text: None,
            run,
            link,
            rx,
            host,
            to,
            screens: vec![],
            woke: false,
            fronting: None,
            shown: Shown::default(),
            dirty: topic::ALL,
            seen: None,
            opening: None,
            filed: None,
            tapped: None,
            text_click: None,
            timers: vec![],
            recorder: None,
            recorder_id: 0,
            selector: None,
            unsaved: Unsaved::default(),
            lister: wins::Lister::default(),
            walls: HashMap::new(),
            agents_at: None,
            hover: None,
            over_apps: None,
            top_at: None,
            pointer: None,
            last: (0, 0),
            drag_target: None,
            switch_cursor: None,
            key_used: false,
            turned: 0,
            wheeled: None,
            repeat: None,
            grab: crate::input::Grab::None,
            focus_tray: false,
            focus: None,
            focus_name: String::new(),
            soft: false,
            opened: (Instant::now(), 0),
            before: 0,
            passing: None,
            active: false,
            tray_menu: None,
            covered: vec![],
            reached: vec![],
            revealed: None,
            game: false,
            visible: true,
            listening: None,
            heard: Heard::default(),
            used: (String::new(), util::now()),
            said: (String::new(), Instant::now()),
            gpu_said: None,
            charger: None,
            calm: None,
            names: None,
            gpu_watched: false,
            failed: 0,
            tray_click: None,
            starting: vec![],
            peeking: None,
            handing: None,
            peeked: vec![],
            opening_out: None,
            switch_all: vec![],
            pasting: None,
            flight: None,
            shots: Default::default(),
            bubble: Default::default(),
            sketch: None,
            taking: None,
            snipping: false,
            reveal: false,
            from_top: false,
            apps_at: None,
            apps_again: vec![],
            pins_were: vec![],
            memory: Memory::default(),
            release: None,
            asked: false,
            quit: false,
        };
        a.tidy();
        if a.st.stash.forget_codes() {
            a.unsaved.stash = true;
            a.after(Tick::Save, 1000);
        }
        a.look();
        a.windows();
        a.build()?;
        // take_over reserves space after asking Explorer to hide its bar. Reserving it
        // in build would queue a strip helper per screen ahead of that request.
        a.take_over();
        win::ready(host);
        util::go();
        if shell::active() {
            shell::hotkeys(a.link.post(Msg::Key));
        }
        // Everything else arrives while the bar is already there.
        wins::watch(a.link.post(Msg::Windows));
        os::privacy::watch(a.link.post(Msg::InUse));
        os::apps::watch(a.link.post(|()| Msg::AppsChanged));
        os::wallpaper::watch(a.link.post(|()| Msg::OtherWallpaper));
        a.refresh_apps();
        a.wallpaper();
        a.power();
        a.auto_rate();
        a.calm();
        a.names();
        // At sign-in the other programs are still starting. Later, whoever opened one on battery wants it.
        if wins::signed_in_for().is_none_or(|s| s < 180) {
            a.after(Tick::Charger, 45_000);
        } else {
            a.charger = a.st.battery.map(|b| b.plugged).filter(|p| !p);
            a.after(Tick::Charger, 5000);
        }
        let now = Instant::now();
        // Starting takes more memory than running.
        a.after(Tick::Trim, 30_000);
        jobs::held(&a.link);
        for t in [Tick::Minute, Tick::Weather, Tick::Calendars, Tick::Github, Tick::Agents, Tick::Look] {
            a.at(t, now);
        }
        if !run.hands_off {
            if !a.st.cfg.general.welcomed {
                a.open(What::Welcome(0), None, None);
            }
            a.remember_version();
        }
        Ok(a)
    }

    // Time.

    /// Do this at `when`; an earlier appointment is kept.
    pub fn at(&mut self, t: Tick, when: Instant) {
        match self.timers.iter_mut().find(|x| x.0 == t) {
            Some(x) => x.1 = x.1.min(when),
            None => self.timers.push((t, when)),
        }
    }
    pub fn after(&mut self, t: Tick, ms: u64) {
        self.at(t, Instant::now() + Duration::from_millis(ms));
    }
    /// Do this `ms` from now, however often it was asked for before.
    pub fn later(&mut self, t: Tick, ms: u64) {
        self.cancel(t);
        self.after(t, ms);
    }
    pub fn cancel(&mut self, t: Tick) {
        self.timers.retain(|x| x.0 != t);
    }
    pub fn waiting(&self, t: Tick) -> bool {
        self.timers.iter().any(|x| x.0 == t)
    }

    pub fn main_loop(&mut self) {
        let mut first = true;
        while !self.quit {
            let next = self.settle();
            if std::mem::take(&mut first) {
                util::mark("first picture");
                // It is on its way to the screen.
                self.after(Tick::Drawn, 250);
                let _ = std::fs::write(file("start.txt"), util::marks());
            }
            // The compositor sends what was changed from inside `GetMessageW`. Waiting in any
            // other way, however similar, leaves its changes lying around until something else happens.
            unsafe {
                let mut m = MSG::default();
                let due = next.is_some_and(|t| t <= Instant::now());
                if !due {
                    let ms = next.map_or(60_000, |t| t.saturating_duration_since(Instant::now()).as_millis().min(60_000) as u32 + 1);
                    // WM_TIMER rounds short deadlines up. During a live glass spring
                    // pace its HWND with DWM, still entering GetMessage for composition.
                    if self.screens.iter().any(|s| s.frost_moving)
                        && windows::Win32::Graphics::Dwm::DwmFlush().is_ok() {
                        win::nudge(self.host);
                    } else {
                        SetTimer(Some(util::hwnd(self.host)), 1, ms, None);
                    }
                    if !GetMessageW(&mut m, None, 0, 0).as_bool() {
                        self.quit = true;
                    }
                    // Without this the key that wakes us up types nothing.
                    let _ = TranslateMessage(&m);
                    DispatchMessageW(&m);
                }
                while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                    if m.message == WM_QUIT {
                        self.quit = true;
                    }
                    let _ = TranslateMessage(&m);
                    DispatchMessageW(&m);
                }
            }
            while let Some(e) = win::next() {
                self.event(e);
            }
            self.link.awake();
            while let Ok(m) = self.rx.try_recv() {
                self.message(m);
            }
            let now = Instant::now();
            let due: Vec<Tick> = self.timers.iter().filter(|t| t.1 <= now).map(|t| t.0).collect();
            for t in due {
                self.cancel(t);
                self.tick(t);
            }
        }
        self.leave();
    }

    /// Repaint what changed and find out when something happens next.
    fn settle(&mut self) -> Option<Instant> {
        // News waits until a panel is open. In the middle of that the panel would be painted anew, and with another height
        // everything in it would jump.
        self.opening = self.opening.filter(|t| Instant::now() < *t);
        let waits = self.opening.filter(|_| self.dirty != 0 && self.dirty & !topic::NEWS == 0);
        if self.dirty != 0 && waits.is_none() {
            self.aside();
            self.sync_bar_clock();
            let dirty = std::mem::take(&mut self.dirty);
            self.refresh(dirty);
            self.rehover();
            let seen = self.panel().map(std::mem::discriminant);
            if self.seen != seen {
                self.seen = seen;
                self.opening = seen.filter(|_| !self.motion.reduced).map(|_| Instant::now() + OPENS);
            }
        }
        let now = Instant::now();
        let mut next = None::<Instant>;
        for s in &mut self.screens {
            if let Some(t) = s.tick(now) {
                next = Some(next.map_or(t, |n| n.min(t)));
            }
        }
        self.timers.iter().map(|t| t.1).chain(next).chain(waits).min()
    }

    /// Sync before painting a newly revealed bar. The countdown has its own, unrelated phase.
    fn sync_bar_clock(&mut self) {
        use smooth_core::bar_clock::{pattern, shows_seconds};
        let g = &self.st.cfg.general;
        let bar = self.visible && !self.game && self.screens.iter().any(|s| s.side == Side::Here);
        let preview = self.visible && self.panel() == Some(&What::Settings(Page::General));
        let needed = bar && shows_seconds(&g.clock_format, g.show_seconds)
            || preview && shows_seconds(pattern(self.st.draft(Field::ClockFormat)), g.show_seconds);
        if !needed {
            if self.waiting(Tick::BarClock) {
                self.cancel(Tick::BarClock);
            }
        } else if !self.waiting(Tick::BarClock) {
            // Read both the second and its fraction from the same sample. Late wakes never accumulate.
            let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
            self.st.now = util::to_local(now.as_secs() as i64);
            self.after(Tick::BarClock, 1000 - u64::from(now.subsec_millis()));
            self.dirty |= topic::BAR_CLOCK;
        }
    }

    fn refresh(&mut self, dirty: u32) {
        let mut failed = false;
        let turning = |t: Instant| t.elapsed() < crate::input::WHEELED || self.st.volume_until.is_some_and(|u| u > Instant::now());
        self.shown.still = self.wheeled.as_ref().filter(|w| turning(w.3)).and_then(|w| self.screens.iter().find(|s| s.input == w.1)).map(|s| s.m.id);
        for s in &mut self.screens {
            failed |= s.refresh(&self.st, self.motion, &self.shown, dirty).is_err();
        }
        // The graphics device can be taken away at any time: a driver update, a crash, sleep.
        if failed && self.gfx.recover() {
            for s in &mut self.screens {
                s.recover_thumbs();
            }
            self.restyle();
            for s in &mut self.screens {
                let _ = s.refresh(&self.st, self.motion, &self.shown, topic::ALL);
            }
        }
        let wanted: Vec<String> = self.st.wanted.borrow_mut().drain().collect();
        self.take_off();
        let from_top = std::mem::take(&mut self.from_top);
        if std::mem::take(&mut self.reveal) {
            if let Some((n, slot)) = self.front() {
                let _ = self.screens[n].with(&self.st, self.motion, slot, |cx, s| {
                    let what = s.what.clone();
                    s.page.reveal(cx, &what, !from_top)
                });
            }
        }
        if !wanted.is_empty() {
            self.thin_out();
        }
        for k in wanted {
            // Remember that it is on its way, or it would be asked for with every repaint.
            if self.st.icons.borrow_mut().insert(k.clone(), None).is_none() {
                let window = self.st.tasks.iter().find(|t| t.id == k).and_then(|t| t.windows.first().copied());
                self.to.loader.load(k, window);
            }
        }
        self.tell_goals();
        crate::goals::front(self.st.active);
        self.check_focus();
        self.demand();
        crate::uia::publish(self);
    }

    /// Start and stop whatever costs something, depending on what is on show.
    fn demand(&mut self) {
        let bar = self.visible && !self.game && self.screens.iter().any(|s| s.side == Side::Here);
        let widget = match self.shown.panel.as_ref().map(|p| &p.what) {
            Some(What::Widget(i)) => Some(*i),
            _ => None,
        };
        power::WATCHED.store(matches!(self.shown.panel.as_ref().map(|p| &p.what), Some(What::Quick(_))), Relaxed);
        let measured = |i: &Island| matches!(i, Island::Memory | Island::Cpu | Island::Disk | Island::Network);
        let stats = widget.is_some_and(|i| measured(&i)) || bar && self.st.cfg.bar.order.iter().any(measured);
        if stats && !self.waiting(Tick::Stats) {
            // Real numbers as soon as possible: the processor's load needs two looks.
            self.after(
                Tick::Stats,
                if self.st.cpu.len() < 2 || widget.is_some() && self.st.top.iter().all(|p| p.cpu == 0.0) {
                    250
                } else if widget.is_some() {
                    1000
                } else if util::idle_seconds() > 45 {
                    4000
                } else {
                    2000
                },
            );
        } else if !stats {
            self.cancel(Tick::Stats);
        }
        let unplugged = self.st.battery.is_some_and(|b| !b.plugged);
        let gpu = widget == Some(Island::Gpu) || bar && self.st.cfg.bar.order.contains(&Island::Gpu) || self.visible && !self.game && unplugged && self.st.cfg.alerts.gpu;
        if gpu != self.gpu_watched {
            self.gpu_watched = gpu;
            let _ = self.to.gpu.send(gpu);
        }
        // The second hand: a running timer, or a song that is being looked at.
        let home = self.shown.panel.as_ref().is_some_and(|p| p.what == What::Home);
        let playing = self.st.track.as_ref().is_some_and(|t| t.playing);
        let running = self.st.timer.as_ref().filter(|t| t.paused.is_none()).map(|t| t.left());
        if let Some(left) = running {
            let ms = left.subsec_millis() as u64 + 2;
            self.after(Tick::Second, if ms > 990 || left.is_zero() { 1 } else { ms });
        } else if home && playing {
            self.after(Tick::Second, 1000);
        }
        if let Some(r) = self.st.rec.as_ref().filter(|r| r.stage == crate::record::Stage::Running) {
            self.after(Tick::Second, 1002 - r.time().subsec_millis() as u64);
        }
        // When does what the pill shows run out?
        let now = Instant::now();
        let ends = [self.st.volume_until, self.st.toast.as_ref().map(|t| t.until), self.st.code.as_ref().map(|c| c.until), self.st.shot.map(|s| s.until)];
        if let Some(t) = ends.into_iter().flatten().filter(|t| *t > now).min() {
            self.cancel(Tick::Pill);
            self.at(Tick::Pill, t);
        }
        let dance = self.visible && !self.game && playing && !self.motion.reduced && self.screens.iter().any(|s| s.has_wave());
        let player = self.st.track.as_ref().filter(|_| dance).map(|t| t.app.clone());
        if player != self.listening {
            self.listening = player.clone();
            if let Some(app) = player {
                audio::listen(app, self.link.post(Msg::Levels));
            } else {
                audio::stop_listening();
                let half = std::mem::take(&mut self.st.levels).map(|v| v / 2.0);
                let time = if self.motion.reduced { Duration::from_millis(1) } else { Duration::from_millis(250) };
                for s in &self.screens {
                    s.levels(&[half, [0.0; 5]], time);
                }
            }
        }
    }

    fn tick(&mut self, t: Tick) {
        match t {
            Tick::Minute => {
                self.st.now = util::local_now();
                self.dirty |= topic::CLOCK | topic::AGENDA;
                self.power();
                self.screen_time();
                self.after(Tick::Minute, (60 - self.st.now.rem_euclid(60)) as u64 * 1000 + 20);
            }
            Tick::BarClock => self.dirty |= topic::BAR_CLOCK,
            Tick::Glide => {
                let Some(to) = self.st.brightness_hint else { return };
                let left = to - self.st.brightness_shown;
                if left.abs() < 0.004 || self.motion.reduced {
                    self.st.brightness_shown = to;
                } else {
                    self.st.brightness_shown += left * 0.22;
                    self.after(Tick::Glide, 8);
                }
                self.dirty |= topic::PILL;
            }
            Tick::Second => {
                if self.st.timer.as_ref().is_some_and(|t| t.paused.is_none() && t.left().is_zero()) {
                    self.timer_done();
                }
                self.dirty |= topic::TIMER | if self.shown.panel.as_ref().is_some_and(|p| p.what == What::Home) { topic::MEDIA } else { 0 };
            }
            Tick::Stats => {
                let open = self.top_shown().is_some();
                // Now and then also when nobody looks, so that a panel never opens empty. The load of a
                // program needs two looks.
                let old = self.top_at.is_none_or(|t| t.elapsed() > Duration::from_secs(30)) || self.st.cpu.len() < 2;
                if open || old {
                    self.top_at = Some(Instant::now());
                }
                let widget = match self.shown.panel.as_ref().map(|p| &p.what) {
                    Some(What::Widget(i)) => Some(*i),
                    _ => None,
                };
                let bar = self.visible && !self.game && self.screens.iter().any(|s| s.side == Side::Here);
                let disk_bar = bar && self.st.cfg.bar.order.contains(&Island::Disk);
                let ask = StatsAsk {
                    network: widget == Some(Island::Network) || bar && self.st.cfg.bar.order.contains(&Island::Network),
                    disks: widget == Some(Island::Disk) || disk_bar,
                    disk_activity: widget == Some(Island::Disk) || disk_bar && self.st.cfg.bar.disk == DiskShows::Activity,
                    top: open || old,
                };
                let _ = self.to.stats.send(ask);
            }
            Tick::Pill => {
                let now = Instant::now();
                if self.st.toast.as_ref().is_some_and(|t| t.until <= now) {
                    self.st.toast = None;
                }
                if self.st.code.as_ref().is_some_and(|c| c.until <= now) {
                    self.st.code = None;
                    if self.soft && self.panel() == Some(&What::Code) {
                        self.close(false);
                    }
                }
                self.shot_expires();
                self.dirty |= topic::PILL | topic::NOTES;
            }
            Tick::Paste => self.go_on_pasting(),
            Tick::Land => self.land(),
            Tick::Level => self.level(),
            Tick::Front => self.activated(),
            Tick::Windows => {
                self.windows();
                self.look_around();
            }
            Tick::Passing => {
                if let Some(p) = self.passing.take() {
                    let ours = self.screens.iter().any(|s| s.input == p.holder);
                    if ours && wins::foreground() == p.holder && self.shown.panel.is_none() && wins::exists(p.before) {
                        wins::activate(p.before);
                    }
                }
            }
            Tick::Haul => self.haul(),
            Tick::Look => {
                self.look_around();
                crate::goals::front(self.st.active);
                self.layout();
                self.after(Tick::Look, 2000);
            }
            Tick::Layout => self.layout(),
            Tick::Cover => taskbar::cover_again(),
            Tick::Drawn => {
                taskbar::drawn();
                if !self.off() {
                    self.reserve();
                }
            }
            Tick::Tip => self.show_tip(),
            Tick::Peek => self.peek(self.pointed()),
            Tick::Restoring => {
                self.st.restoring = false;
                self.dirty |= topic::VIEW;
            }
            Tick::Peeked => self.peeked.clear(),
            Tick::HandBack => self.hand_back(),
            Tick::Record => self.chorded(None),
            Tick::StartGroup => self.arm_start_group(),
            Tick::Snip => crate::snip::start(self),
            Tick::DragStrip => {
                let held = unsafe { windows_sys::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState(1) < 0 };
                let pt = if held { self.pointer() } else { (0,0) };
                for screen in &mut self.screens {
                    let (l,t,r,b) = screen.area(&self.st);
                    screen.drag_strip(&self.st, held && !self.game && (l..r).contains(&pt.0) && (t..b).contains(&pt.1));
                }
                if held {
                    self.after(Tick::DragStrip, 75);
                } else {
                    jobs::FOLLOWED.store(false, std::sync::atomic::Ordering::SeqCst);
                }
            }
            Tick::DragActivate => {
                match self.drag_target {
                    Some(DragTarget::Window(window)) => wins::activate(window),
                    Some(DragTarget::Desktop(monitor)) => {
                        self.close(false);
                        self.windows();
                        for w in self.st.wins.iter().filter(|w| w.monitor == monitor && !w.minimized) {
                            wins::minimize(w.hwnd);
                        }
                    }
                    Some(DragTarget::Start(monitor)) if !matches!(self.panel(), Some(What::Start)) => {
                        let from = self.place_for(&What::Start, monitor).unwrap_or(rect(0.0, 0.0, 0.0, 0.0));
                        self.close(false);
                        self.prepare(&What::Start);
                        // The keyboard stays with the program it is dragged from.
                        self.set_field(None);
                        self.open_soft(What::Start, monitor, from);
                    }
                    Some(DragTarget::Start(_)) | None => {}
                }
            }
            Tick::Unhover => {
                if left_alone(self.soft, self.shown.menu.is_some()) {
                    self.close(false);
                }
            }
            Tick::Reveal => {
                if self.game { return; }
                if let Some(s) = self.screens.iter().filter(|_| !self.off()).find(|s| s.side != Side::Here && !self.covered.contains(&s.m.id) && self.at_edge(s)) {
                    self.revealed = Some(s.m.id);
                    self.look_around();
                }
            }
            Tick::Hop => self.hop(),
            Tick::Switcher => self.open_switcher(),
            Tick::Repeat => self.repeat(),
            Tick::Apps => {
                self.apps_at = None;
                self.refresh_apps();
                if let Some(ms) = self.apps_again.pop() {
                    self.after(Tick::Apps, ms);
                }
            }
            Tick::Files => {
                let q = self.st.draft(Field::Search).trim().to_string();
                if self.st.cfg.search.files && q.chars().count() >= 2 {
                    jobs::files(&self.link, q, self.st.cfg.search.everything);
                }
            }
            Tick::Towns => {
                let q = self.st.draft(Field::Town).trim().to_string();
                if q.chars().count() >= 2 {
                    jobs::towns(&self.link, &q);
                }
            }
            Tick::Rescan => {
                let cmd = match self.panel() {
                    Some(What::Quick(Quick::Wifi)) => net::Cmd::Scan,
                    Some(What::Quick(Quick::Bluetooth)) => net::Cmd::Devices,
                    _ => return,
                };
                // Networks have to be looked for again; Windows says by itself when a Bluetooth device changes.
                let again = matches!(cmd, net::Cmd::Scan);
                let _ = self.to.net.send(cmd);
                if again {
                    self.after(Tick::Rescan, 10_000);
                }
            }
            Tick::Weather => {
                if let Some(t) = &self.st.cfg.weather.town {
                    jobs::weather(&self.link, t);
                    self.after(Tick::Weather, 30 * 60_000);
                }
            }
            Tick::Calendars => {
                let urls = self.st.cfg.feeds.calendars.clone();
                if !urls.is_empty() {
                    jobs::calendars(&self.link, urls);
                    self.after(Tick::Calendars, 30 * 60_000);
                }
            }
            Tick::Charger => self.charger(),
            Tick::Github => {
                if !self.st.cfg.feeds.github.is_empty() {
                    jobs::github(&self.link, &self.st.cfg.feeds.github);
                    self.after(Tick::Github, 60 * 60_000);
                }
            }
            Tick::Agents if self.st.cfg.alerts.agents != Agents::Off => {
                let now = smooth_platform::agents::root().and_then(|r| smooth_platform::agents::stamp(&r));
                if now != self.agents_at {
                    self.agents_at = now;
                    jobs::agents(&self.link);
                }
                self.after(Tick::Agents, 2000);
            }
            Tick::Agents => {
                (self.agents_at, self.st.agents) = (None, None);
                self.dirty |= topic::APPS | topic::PILL;
            }
            Tick::Update => {
                if self.st.cfg.general.updates {
                    self.look_for_update(false);
                    self.after(Tick::Update, LOOK);
                }
            }
            Tick::Swap => self.swap_when_away(),
            Tick::Clean => {
                let failed = !self.memory.failed.is_empty();
                util::thread("clean", move || crate::update::clean(failed));
            }
            Tick::Save => self.save(),
            Tick::Restyle => self.restyle(),
            Tick::Display => {
                self.rebuild();
                self.auto_rate();
                let _ = self.to.rates.send(os::refresh::Cmd::Look);
            }
            Tick::Trim => {
                let _ = std::fs::write(file("start.txt"), util::marks());
                if self.shown.panel.is_none() {
                    self.thin_out();
                    // Preview thumbnails are backed by the stash on disk. Keep the current shot only.
                    let active = self.st.shot.and_then(|s| self.st.stash.get(s.id)?.face());
                    self.st.icons.borrow_mut().retain(|key, _| {
                        key.strip_prefix("preview:").is_none_or(|path| Some(path) == active)
                    });
                    for b in self.st.icons.borrow().values().flatten().chain(self.walls.values()).chain(&self.st.wallpaper) {
                        b.pack();
                    }
                    for wall in self.walls.values().chain(&self.st.wallpaper) {
                        wall.release_upload();
                    }
                    self.gfx.trim();
                    util::give_back();
                }
            }
            Tick::TrayClick => {
                self.tray_click = None;
                let ours = self.screens.iter().any(|s| s.input == wins::foreground());
                if !ours && !self.soft && self.tray_menu.is_none() && self.panel().is_some_and(|p| matches!(p, What::Quick(_))) {
                    self.close(false);
                }
            }
            Tick::TrayMenu => self.tray_foreground(true),
            Tick::Snipped => self.snip_ended(),
        }
    }

    // What the system says.

    /// The keyboard has gone from this window of ours to another program.
    fn left(&mut self, h: isize) {
        let here = |p: &Option<Panel>| p.as_ref().is_some_and(|p| self.screen(p.monitor).is_none_or(|s| s.input == h));
        // What is in the middle of the screen is a window of its own, and stays next to the others.
        if !self.soft && here(&self.shown.panel) && !self.panel().is_some_and(|p| in_the_middle(p) && *p != What::Find) {
            return self.close(false);
        }
        if here(&self.shown.menu) {
            self.close_menu();
        }
        if matches!(self.panel(), Some(What::Settings(_) | What::Welcome(_))) {
            // What is typed now goes elsewhere.
            self.set_field(None);
        }
    }
    /// Is the picture taken? Then either the keyboard is back at what is open, or that closes.
    fn snip_ended(&mut self) {
        let front = wins::foreground();
        let taking = wins::is_screenshot_tool(front);
        if self.snipping && !taking {
            keys::snip_over();
        }
        self.snipping = taking;
        if front == 0 || wins::screenshot_in_progress() {
            self.after(Tick::Snipped, 80);
        } else if !self.screens.iter().any(|s| s.input == front) {
            for h in self.screens.iter().map(|s| s.input).collect::<Vec<_>>() {
                self.left(h);
            }
        }
    }
    fn event(&mut self, e: Ev) {
        match e {
            Ev::Active(h, on) => {
                if !self.screens.iter().any(|s| s.input == h) {
                    return;
                }
                self.active = on;
                if self.tray_menu.is_some() {
                    self.tray_foreground(false);
                    return;
                }
                // Leave Start and Settings visible and let the clipping UI take focus.
                if !on && wins::screenshot_in_progress() {
                    // Windows says this once. Whoever goes on in another program afterwards has left what is open.
                    self.after(Tick::Snipped, 80);
                    return;
                }
                // The first click on an icon may bring its program forward; the second one still needs the icon.
                if !on && self.tray_click.is_some() {
                    return;
                }
                // Clicking anywhere else closes what is open. If it is on another screen, the keyboard has only gone there.
                let here = |p: &Option<Panel>| p.as_ref().is_some_and(|p| self.screen(p.monitor).is_none_or(|s| s.input == h));
                // A program that is just starting puts its window in front by itself. Nobody chose to leave what was opened a
                // moment ago, so it stays. Some programs try more than once.
                if !on && !self.soft && !self.run.hands_off && (here(&self.shown.panel) || here(&self.shown.menu)) && self.opened.0.elapsed() < STAYS && self.opened.1 < 6 && !win::left_by_hand() {
                    self.opened.1 += 1;
                    win::focus(h);
                    return;
                }
                if !on {
                    self.left(h);
                }
            }
            Ev::Shell(code, h) => self.shell(code, h),
            Ev::Clipboard => {
                if self.st.cfg.feeds.clipboard {
                    let _ = self.to.clips.send(());
                }
            }
            Ev::Settings(what) => {
                // SPI_SETDESKWALLPAPER
                if what == 0x14 {
                    self.wallpaper();
                }
                let look = util::system_look();
                if look != self.st.look {
                    self.st.look = look;
                    self.look();
                    self.restyle();
                    self.wallpaper();
                }
                self.after(Tick::Display, 400);
            }
            Ev::Display => self.after(Tick::Display, 400),
            Ev::Resumed => {
                self.woke = true;
                self.after(Tick::Display, 800);
                self.after(Tick::Minute, 0);
                for t in [Tick::Weather, Tick::Calendars, Tick::Github] {
                    self.later(t, 8000);
                }
                let _ = self.to.net.send(net::Cmd::Refresh);
                self.power();
                self.refresh_power();
                self.auto_rate();
                self.calm();
                self.later(Tick::Charger, CHARGER);
            }
            Ev::Visible(on) => {
                self.screen_time();
                self.visible = on;
                self.dirty |= topic::CLOCK;
            }
            Ev::Power => {
                if self.power() {
                    self.refresh_power();
                    self.auto_rate();
                    self.calm();
                    self.later(Tick::Charger, CHARGER);
                }
            }
            // Without Explorer it is our own tray that says so. Our strips are as they were, and every change of them
            // makes all programs lay out their windows again.
            Ev::Explorer if shell::active() => {}
            Ev::Explorer => {
                // A new taskbar knows nothing about the old one, nor about our strips.
                if !self.run.trial {
                    taskbar::cover_again();
                }
                for s in &mut self.screens {
                    s.forget_strip();
                }
                self.reserve();
                self.after(Tick::Cover, 1500);
            }
            Ev::Strip => {
                for s in &mut self.screens {
                    s.check_strip(&self.st);
                }
            }
            Ev::Leaving(h) => crate::goals::leave(h, false),
            Ev::Ending => {
                self.screen_time();
                self.save();
                self.record_stop();
            }
            Ev::Call(Call::Quit) => self.quit(),
            Ev::Drive(letter) => self.say(tr("A drive is ready"), &format!("{letter}:\\")),
            Ev::Above(k) => {
                if matches!(k, keys::Key::Switch(_)) {
                    keys::SWITCHING.store(true, Relaxed);
                }
                self.key(k);
            }
            Ev::Call(Call::Show) => self.open(What::Settings(Page::General), None, None),
            Ev::Drop(h, files, text) => self.dropped(h, files, text),
            Ev::Drag(h, at, app) => self.dragged(h, at, app),
            Ev::Ask(h, n, a) => self.asked(h, n, a),
            e => self.input(e),
        }
    }

    fn shell(&mut self, code: u32, h: isize) {
        const ACTIVATED: [u32; 2] = [4, 0x8004];
        const FLASH: u32 = 0x8006;
        if code == FLASH && self.pass_to(h) {
            return;
        }
        if code == FLASH {
            if h != self.st.active && self.st.attention.insert(h) {
                self.dirty |= topic::APPS;
                if let Some(id) = self.st.owner.get(&h).cloned() {
                    self.poke(&id, Poke::Hop(LEAP));
                }
            }
            return;
        }
        // `HSHELL_LANGUAGE` is 8.
        if self.st.cfg.bar.layout && (code == 8 || ACTIVATED.contains(&code)) {
            self.after(Tick::Layout, 30);
        }
        if ACTIVATED.contains(&code) {
            self.activated();
            for s in &self.screens {
                // A tray app's own popup must be free to appear over Quick settings.
                if !self.tray_menu.as_ref().is_some_and(|menu| menu.input == s.input) && s.beneath() {
                    s.raise();
                }
            }
        }
        self.after(Tick::Windows, 40);
    }
    /// Something is about to be started: its window is to have the keyboard.
    pub fn expect(&mut self) {
        let known = self.st.wins.iter().filter(|w| !w.minimized).map(|w| w.hwnd).collect();
        let holder = wins::foreground();
        self.passing = Some(Passing { holder, before: self.before, known });
        // Started from the bar, the keyboard is with another program, where somebody may go on typing.
        let ours = self.screens.iter().any(|s| s.input == holder);
        self.later(Tick::Passing, if ours { 15_000 } else { 5000 });
        wins::let_forward();
    }
    /// This is the window that was started, or one that wants to come forward and may not.
    fn pass_to(&mut self, h: isize) -> bool {
        let Some(p) = self.passing.take() else { return false };
        self.cancel(Tick::Passing);
        // Somebody else has the keyboard by now, most likely the right one.
        let still = wins::foreground() == p.holder && h != p.holder;
        if still {
            wins::activate(h);
        }
        still
    }
    /// Let the icon of an app feel something, wherever it can be seen.
    pub fn poke(&mut self, id: &str, p: Poke) {
        for s in self.screens.iter_mut().filter(|s| s.side == Side::Here) {
            let _ = s.with(&self.st, self.motion, Slot::Bar(Island::Apps), |cx, s| if matches!(s.what, What::Island(_) | What::Start) { s.page.poke(cx, id, p) } else { Ok(()) });
        }
    }
    /// The icon hops until the app has a new window, or it takes too long.
    pub fn starts(&mut self, id: &str) {
        let had = self.open_windows(id);
        self.starting.retain(|s| s.0 != id);
        // An app that is open already may only come to the front.
        self.starting.push((id.into(), had, if had > 0 { 2 } else { 8 }));
        self.later(Tick::Hop, 0);
    }
    fn open_windows(&self, id: &str) -> usize {
        self.st.tasks.iter().find(|t| t.id == id).map_or(0, |t| t.windows.len())
    }
    fn hop(&mut self) {
        let mut list = std::mem::take(&mut self.starting);
        list.retain_mut(|(id, had, left)| {
            let on = *left > 0 && self.open_windows(id) <= *had;
            if on {
                *left -= 1;
                self.poke(id, Poke::Hop(LEAP));
            }
            on
        });
        self.starting = list;
        let time = self.motion.hop();
        if !self.starting.is_empty() && !time.is_zero() {
            self.after(Tick::Hop, time.as_millis() as u64 + 40);
        }
    }
    /// Another window came to the front.
    /// Programs that work the computer for somebody bring a window to the front for the blink of an eye and put the one
    /// before back. The bar would flicker along, so it follows a little later, unless it was the bar that was used.
    fn settles(&mut self, h: isize) -> bool {
        if self.hover.is_some() || self.shown.panel.is_some() {
            return true;
        }
        let since = match self.fronting {
            Some((w, t)) if w == h => t.elapsed(),
            _ => {
                self.fronting = Some((h, Instant::now()));
                Duration::ZERO
            }
        };
        if since < SETTLES {
            self.after(Tick::Front, (SETTLES - since).as_millis() as u64 + 1);
        }
        since >= SETTLES
    }
    /// What is typed with now. Windows tells nobody when that changes, so this is asked whenever it may have.
    pub(crate) fn layout(&mut self) {
        let now = if self.st.cfg.bar.layout { os::layout::of(self.typed_into()).or(self.st.layout.take()) } else { None };
        if self.st.layout != now {
            self.dirty |= topic::PRIVACY;
        }
        self.st.layout = now;
    }
    /// The window that has the keyboard, or had it before one of ours.
    fn typed_into(&self) -> isize {
        let h = wins::foreground();
        if self.screens.iter().any(|s| s.input == h) || h == 0 { self.st.active } else { h }
    }
    /// The next keyboard layout. `say`: by its keys, and nothing else shows which one it is.
    pub(crate) fn next_layout(&mut self, back: bool, say: bool) {
        let Some(l) = os::layout::next(self.typed_into(), back) else { return };
        if say && !self.st.cfg.bar.layout {
            self.say(&l.code, &l.name);
            if let Some(t) = &mut self.st.toast {
                t.until = Instant::now() + Duration::from_millis(1500);
            }
        }
        self.after(Tick::Layout, 80);
    }
    fn activated(&mut self) {
        let h = wins::root_owner(wins::foreground());
        if self.screens.iter().any(|s| s.input == h) || h == 0 {
            return;
        }
        if self.st.active != h && self.st.active != 0 && !self.settles(h) {
            return;
        }
        self.fronting = None;
        if self.st.active != h {
            self.screen_time();
            self.st.active = h;
            self.st.attention.remove(&h);
            self.dirty |= topic::APPS;
        }
        self.used.0 = self.st.owner.get(&h).cloned().unwrap_or_default();
    }

    pub fn message(&mut self, m: Msg) {
        let st = &mut self.st;
        match m {
            Msg::Key(k) => self.key(k),
            Msg::Gesture(g) => self.gesture(g),
            Msg::Players(players) => {
                st.players = players;
                self.dirty |= topic::PLAYERS;
                // What can be done with them may be on the screen right now.
                if st.results.iter().any(|h| matches!(h.act, Act::Media(_))) {
                    self.refresh_search();
                    self.dirty |= topic::SEARCH;
                }
            }
            Msg::Track(t) => {
                self.heard.track = t;
                self.tune();
            }
            Msg::Levels(v) => {
                let playing = st.track.as_ref().is_some_and(|t| t.playing);
                let Some(v) = active_levels(self.listening.is_some(), playing, v) else { return };
                st.levels = v[1];
                let flat = v[1] == [0.0; os::audio::BANDS];
                for s in self.screens.iter().filter(|s| flat || s.has_wave()) {
                    s.levels(&v, Duration::from_millis(80));
                }
            }
            Msg::Sound(mut s) => {
                // The wheel or Ctrl+click on an app's button: which app of the bar it is, how loud, and whether it is muted.
                let louder = s.stepped.take().and_then(|(exe, v, muted)| {
                    let id = st.owner.get(&st.wins.iter().find(|w| w.exe == exe)?.hwnd)?.clone();
                    Some((id, v, muted))
                });
                // While a slider is being dragged it knows better.
                let mine = matches!(&self.grab, crate::input::Grab::Slide(Slide::Volume | Slide::App(_), ..));
                if !mine && st.sound != s {
                    let turned = st.sound.device == s.device && (st.sound.volume, st.sound.muted) != (s.volume, s.muted);
                    st.sound = s;
                    self.dirty |= topic::SOUND;
                    if turned && self.bubble.1.volume(Instant::now()) {
                        self.instead_of_bubble();
                    }
                }
                if let Some(louder) = louder {
                    self.volume_shown();
                    self.st.louder = Some(louder);
                }
            }
            Msg::Net(n) => {
                if st.net != n {
                    st.net = n;
                    self.dirty |= topic::NET;
                }
            }
            Msg::Screens(v) => {
                if !matches!(&self.grab, crate::input::Grab::Slide(Slide::Brightness(_), ..)) {
                    let changed = v.iter().find_map(|s| st.screens.iter().find(|old| old.monitor == s.monitor && (old.level - s.level).abs() >= 0.009).map(|old| (old.level, s.level)));
                    if let Some((from, to)) = changed.filter(|_| st.cfg.general.brightness) {
                        if st.brightness_hint.is_none() || st.pill() != Pill::Volume {
                            st.brightness_shown = from;
                        }
                        st.brightness_hint = Some(to);
                        self.timers.retain(|t| t.0 != Tick::Glide);
                        self.timers.push((Tick::Glide, Instant::now()));
                        st.volume_until = Some(Instant::now() + Duration::from_millis(1500));
                        self.dirty |= topic::PILL;
                    }
                    st.screens = v;
                    self.dirty |= topic::SOUND;
                }
            }
            Msg::Schemes((mode, plans)) => {
                if (st.mode, &st.plans) != (mode, &plans) {
                    (st.mode, st.plans) = (mode, plans);
                    self.dirty |= topic::POWER;
                }
            }
            Msg::Rates(v) => {
                if st.rates != v {
                    st.rates = v;
                    self.dirty |= topic::POWER;
                }
            }
            Msg::Gpu(g) => self.gpu(g),
            Msg::Running(v) => {
                for exe in &v {
                    st.icon(exe);
                }
                st.running = v;
                self.dirty |= topic::ALL;
            }
            Msg::Unplugged(c) => {
                let names = |v: &[String]| v.iter().map(|e| self.st.app_name(e)).collect::<Vec<_>>().join(", ");
                let (closed, stayed) = (names(&c.closed), names(&c.stayed));
                let quiet = self.quiet();
                if !stayed.is_empty() {
                    self.say(&own("Still open: {}").replace("{}", &stayed), own("It may be asking about something unsaved"));
                } else if !closed.is_empty() && !quiet {
                    self.say(&own("Closed on battery: {}").replace("{}", &closed), own("Opens again when you plug in"));
                }
            }
            Msg::InUse(v) => {
                st.in_use = v;
                self.dirty |= topic::PRIVACY;
            }
            Msg::Notes(e) => self.notes(e),
            Msg::Banner => self.to.notes(notify::Cmd::Look),
            Msg::Told(id, heard) => self.told(&id, heard),
            Msg::Tray(e) => self.tray(e),
            Msg::Windows(wins::Change::List) => self.after(Tick::Windows, 40),
            Msg::Windows(wins::Change::Opened(h)) => self.opened_out(h),
            Msg::Windows(wins::Change::Minimised(h)) => {
                crate::goals::advance();
                // Where Windows shows no animation of its own, it does not ask for the place either.
                if st.wins.iter().any(|w| w.hwnd == h && !w.minimized) {
                    crate::goals::minimised(h);
                }
                self.after(Tick::Windows, 40);
            }
            Msg::Windows(wins::Change::Foreground) => {
                self.tray_foreground(false);
                if self.game {
                    self.after(Tick::Windows, 40);
                }
            }
            Msg::Windows(wins::Change::Moved) => {
                self.look_under();
                self.after(Tick::Look, 60);
            }
            Msg::Windows(wins::Change::Bubble(h)) => {
                self.bubble.0 = h;
                if self.bubble.1.window(Instant::now()) {
                    self.instead_of_bubble();
                }
            }
            Msg::Windows(wins::Change::Taskbar) => {
                if !self.run.trial {
                    taskbar::cover();
                    self.after(Tick::Cover, 300);
                }
            }
            Msg::Release(a) => self.answered(a),
            Msg::Fetched(done) => {
                st.update = done.map_or_else(Stage::Failed, Stage::Ready);
                self.dirty |= topic::VIEW;
                self.after(Tick::Swap, 0);
            }
            Msg::Swapped(Ok(())) => self.quit(),
            Msg::Permanent(done) => self.permanent_done(done),
            Msg::Autostart(ended) => {
                st.autostart = !ended;
                self.dirty |= topic::VIEW;
                if !ended {
                    self.say(tr("Start with Windows"), tr("That did not work"));
                }
            }
            Msg::Swapped(Err(e)) => {
                st.update = Stage::Failed(e);
                self.dirty |= topic::VIEW;
            }
            Msg::Freed(n) => {
                st.freed = Some(Some(n));
                self.dirty |= topic::STATS;
            }
            Msg::Top(t) => {
                st.top = t;
                // Their pictures too, for when the panel opens. An open one asks for those it shows.
                if self.shown.panel.is_none() {
                    for p in &st.top {
                        st.icon(&p.exe);
                    }
                }
                self.sort_top();
                self.dirty |= topic::STATS;
            }
            Msg::Stats(s, top) => {
                if let Some(t) = top {
                    self.message(Msg::Top(t));
                }
                let st = &mut self.st;
                st.cpu.push_back(s.cpu);
                st.traffic.push_back((s.down as f32, s.up as f32));
                while st.cpu.len() > 60 {
                    st.cpu.pop_front();
                }
                while st.traffic.len() > 60 {
                    st.traffic.pop_front();
                }
                st.stats = s;
                self.dirty |= topic::STATS;
            }
            Msg::Copied(c) => self.copied(c),
            Msg::Recorder(id, news, small) => self.recorder_says(id, news, small),
            Msg::Snipped(c, name) => self.snipped(c, &name),
            Msg::FilmGone(id, gone) => self.film_gone(id, gone),
            Msg::Helper(h) => {
                self.st.helper = h;
                self.dirty |= topic::VIEW;
            }
            Msg::Dragged => self.drag_on(),
            Msg::Held => self.tick(Tick::DragStrip),
            Msg::Taken(yes) => self.taken(yes),
            Msg::Icon(k, p) => {
                // Whatever is still in use will be asked for again.
                if st.icons.borrow().len() > 500 {
                    st.icons.borrow_mut().retain(|k, _| k.starts_with("tray:"));
                }
                st.icons.borrow_mut().insert(k, p.map(|p| Bitmap::new(p.w, p.h, p.bgra)));
                self.dirty |= topic::ICONS;
            }
            Msg::Apps(mut v) => {
                // Ours are found under the names of those they stand in for, unless there is none or one was pinned.
                let ours = crate::parts::apps().into_iter().enumerate();
                let ours: Vec<_> = ours.filter(|(i, a)| crate::parts::stands_for(*i, &v).is_none() || st.pins().contains(&a.id)).map(|(_, a)| a).collect();
                v.extend(ours);
                v.sort_by_cached_key(|a| a.name.to_lowercase());
                if st.apps == v {
                    return;
                }
                let gone: Vec<String> = st.apps.iter().map(|a| a.id.clone()).filter(|id| !v.iter().any(|a| a.id == *id)).collect();
                if !gone.is_empty() {
                    let mut icons = st.icons.borrow_mut();
                    for id in &gone {
                        icons.remove(id);
                    }
                    self.dirty |= topic::ICONS;
                }
                st.apps = v;
                jobs::keep_icons(st.apps.iter().map(|a| a.id.clone()).collect());
                self.mend_pins();
                self.windows();
                self.refresh_search();
                self.dirty |= topic::APPS | topic::SEARCH;
            }
            Msg::AppsChanged => {
                self.apps_changed(1200);
            }
            Msg::Uninstalled(_, name, Err(e)) => self.say(&format!("{}: {name}", tr("That did not work")), &e),
            Msg::Uninstalled(id, name, Ok(())) => {
                st.apps.retain(|a| a.id != id);
                st.icons.borrow_mut().remove(&id);
                let start = st.cfg.bar.start_pins.clone().filter(|v| v.contains(&id));
                let bar = Some(st.pins().to_vec()).filter(|v| v.contains(&id));
                if start.is_some() || bar.is_some() {
                    let bar = bar.map(|v| v.into_iter().filter(|p| *p != id).collect::<Vec<_>>());
                    let start = start.map(|mut v| {
                        v.set_pin(&id, false);
                        v
                    });
                    self.set(|c| {
                        c.bar.start_pins = start.or(c.bar.start_pins.take());
                        c.bar.pins = bar.or(c.bar.pins.take());
                    });
                }
                self.windows();
                self.refresh_search();
                self.dirty |= topic::APPS | topic::SEARCH | topic::ICONS;
                // Its shortcut may go a moment later, so rescan once it has settled.
                self.apps_changed(2000);
                self.say(&tr("{} is uninstalled").replace("{}", &name), "");
            }
            Msg::Pinned(v, to, others) => {
                let apps: Vec<(&str, &str)> = st.apps.iter().map(|a| (a.id.as_str(), a.target.as_str())).collect();
                let ids: Vec<String> = v.iter().map(|s| smooth_core::tasks::id_of(s, &apps)).collect();
                self.pin_dropped(ids, to);
                if !others.is_empty() {
                    self.keep(smooth_core::stash::StashKind::Files(others));
                }
            }
            Msg::Pins(v) => {
                st.taskbar_pins = v.iter().map(|p| p.id.clone()).collect();
                st.shortcuts = v;
                self.mend_pins();
                self.windows();
            }
            Msg::Name(exe, name) => {
                st.names.insert(exe, name);
                self.dirty |= topic::APPS | topic::STATS;
            }
            Msg::Recent(v) => {
                st.recent = v;
                self.dirty |= topic::SEARCH;
            }
            Msg::Files(q, v) => {
                if st.draft(Field::Search).trim() == q {
                    let path = smooth_platform::files::typed_path(&q).is_some();
                    st.results.retain(|h| !path && !matches!(h.icon, IconRef::File(_)));
                    let more = crate::search::programs(st, &q).into_iter().chain(v.iter().filter(|f| !st.hides_file(&f.path)).map(crate::search::file_hit)).collect::<Vec<_>>();
                    crate::search::join(&mut st.results, more);
                    crate::search::sort(&mut st.results);
                    self.dirty |= topic::SEARCH;
                }
            }
            Msg::Inside(q, v, done) => {
                if st.draft(Field::Search).trim() == q {
                    let wait = if done { vec![] } else { crate::search::results(st, &q) };
                    st.results = v.iter().filter(|f| !st.hides_file(&f.path)).map(crate::search::file_hit).chain(wait).collect();
                    st.selected = st.selected.min(st.results.len().saturating_sub(1));
                    self.dirty |= topic::SEARCH;
                }
            }
            Msg::Weather(w) => match w {
                Some(w) => {
                    st.weather = Some(w);
                    self.dirty |= topic::WEATHER;
                }
                // Perhaps there is no network yet.
                None => self.later(Tick::Weather, 60_000),
            },
            Msg::Towns(v) => {
                st.towns = v;
                self.dirty |= topic::VIEW;
            }
            Msg::Events(v) => {
                st.events = v;
                self.dirty |= topic::AGENDA;
            }
            Msg::Github(v) => {
                st.github = v;
                self.dirty |= topic::GITHUB;
            }
            Msg::Agents(now) => {
                if now != st.agents {
                    self.agents(now);
                }
            }
            Msg::Wallpaper(small, accent, blurred) => {
                st.wallpaper = Some(Bitmap::new(small.w, small.h, small.bgra));
                self.walls = blurred.into_iter().map(|(id, p)| (id, Bitmap::new(p.w, p.h, p.bgra))).collect();
                let accent = accent.unwrap_or(smooth_core::color::rgb(0x7aa2f7));
                let glass = !self.walls.is_empty();
                if accent != st.accent || glass {
                    st.accent = accent;
                    self.look();
                    self.restyle();
                } else if !self.run.trial {
                    crate::parts::share_accent(st.pal.accent);
                }
                self.dirty |= topic::WALL;
            }
            Msg::OtherWallpaper => self.wallpaper(),
            Msg::Wallpapers(v) => {
                st.wallpapers = v;
                self.dirty |= topic::WALL;
            }
            Msg::ChosenTarget(path) => self.record(path),
            Msg::ChosenIcon(id, path) => self.set(move |c| {
                c.bar.icons.insert(id.clone(), path.clone());
            }),
            Msg::ChosenRun(text) => {
                self.run_text = Some(text);
                self.open(What::Run, None, None);
            }
            Msg::ChosenTasks(path) => self.set(move |c| c.general.tasks_exe.clone_from(&path)),
            Msg::Refused(id, why) => {
                let name = self.st.app_name(&id);
                self.say(&name, &why);
            }
            Msg::Picked(p) => self.picked(p),
        }
    }

    /// Show what is being played, unless its window was closed and it went silent: many players live on without one.
    fn tune(&mut self) {
        let now = Instant::now();
        let source = self.heard.track.as_ref().map(|t| t.app.clone()).unwrap_or_default();
        let st = &mut self.st;
        let its = |w: &&wins::Win| w.aumid.eq_ignore_ascii_case(&source) || w.exe.rsplit('\\').next().is_some_and(|f| f.eq_ignore_ascii_case(&source));
        let window = st.wins.iter().find(its).filter(|_| !source.is_empty());
        if let Some(w) = window {
            if !w.exe.is_empty() {
                st.player_files.insert(source.clone(), w.exe.clone());
            }
            self.heard.windows.insert(source.clone(), w.hwnd);
        }
        let last = self.heard.windows.get(&source).copied();
        let open = window.is_some() || last.is_some_and(wins::elsewhere);
        // Of others it cannot be told which window is theirs.
        let known = last.is_some() || source.contains('!') || source.to_lowercase().ends_with(".exe");
        let playing = self.heard.track.as_ref().is_some_and(|t| t.playing);
        let t = self.heard.track.clone().filter(|_| self.heard.stay.shown(&source, playing, open || !known, now));
        if t.is_none() && self.heard.track.is_some() && self.heard.passed != source {
            // Rather one that does play.
            self.heard.passed = source;
            if st.players.iter().any(|p| p.playing) {
                let _ = self.to.media.send(os::media::Cmd::Other);
            }
        } else if t.is_some() {
            self.heard.passed.clear();
        }
        let st = &mut self.st;
        if st.track == t {
            return;
        }
        match t.as_ref().and_then(|t| t.cover.clone()) {
            Some(p) => {
                if !st.cover.as_ref().is_some_and(|c| std::sync::Arc::ptr_eq(&c.0, &p)) {
                    let tint = smooth_core::color::accent(&p.rgba());
                    st.cover = Some((p.clone(), Bitmap::new(p.w, p.h, p.bgra.clone()), tint));
                }
            }
            None => st.cover = None,
        }
        st.track = t;
        self.dirty |= topic::MEDIA;
    }

    // The desktop around.

    /// Everything about how it looks: language, colours, motion.
    pub fn look(&mut self) {
        let (cfg, sys) = (&self.st.cfg, self.st.look);
        smooth_core::i18n::set_language(smooth_core::i18n::resolve(&cfg.general.language, sys.language));
        smooth_core::i18n::set_typed(&util::typed_languages());
        self.gfx.shared.set_locale(smooth_core::i18n::tag());
        let dark = match cfg.look.theme {
            Theme::Dark => true,
            Theme::Light => false,
            Theme::Auto => sys.dark,
        };
        let accent = match cfg.look.accent.as_str() {
            "windows" => sys.accent.map(|c| smooth_core::color::readable(smooth_core::color::rgb(c))),
            c => Color::parse(c),
        };
        let accent = accent.unwrap_or(self.st.accent);
        self.motion = Motion {
            style: if cfg.look.style == MotionStyle::Calm { Style::Calm } else { Style::Springy },
            speed: match cfg.look.speed {
                MotionSpeed::Relaxed => Speed::Relaxed,
                MotionSpeed::Normal => Speed::Normal,
                MotionSpeed::Snappy => Speed::Snappy,
            },
            reduced: !sys.animations,
        };
        self.st.pal = Palette::new(dark, accent, cfg.look.tint);
        smooth_compose::painter::set_corners(cfg.look.corners / 100.0);
        // Until the wallpaper has been looked at, its colour is only a guess.
        if !self.run.trial && (self.st.wallpaper.is_some() || !cfg.look.accent.is_empty()) {
            crate::parts::share_accent(self.st.pal.accent);
        }
    }
    /// Without transparency in Windows there is nothing to blur.
    fn solid(&self) -> bool {
        !self.st.look.transparency || self.st.cfg.look.glass == Glass::Solid
    }
    fn wallpaper_glass(&self) -> bool {
        self.st.cfg.look.glass == Glass::Wallpaper || (self.st.cfg.look.glass == Glass::Live && !util::win11())
    }
    pub fn restyle(&mut self) {
        let solid = self.solid();
        let use_wall = self.wallpaper_glass();
        for s in &mut self.screens {
            let wall = self.walls.get(&s.m.id);
            let _ = s.restyle(&self.st, self.motion, solid, wall, !use_wall);
        }
        self.dirty = topic::ALL;
    }
    pub fn wallpaper(&self) {
        // Live glass needs it too, for the bar.
        let v = if self.st.cfg.look.glass != Glass::Solid { self.screens.iter().map(|s| (s.m.id, s.m.x, s.m.y, s.m.w, s.m.h)).collect() } else { vec![] };
        let main = self.screens.first().map_or((0, 0), |s| (s.m.x + s.m.w / 2, s.m.y + s.m.h / 2));
        jobs::wallpaper(&self.link, main, v);
    }

    fn monitors(&self) -> Vec<util::Monitor> {
        let all = util::monitors();
        match self.run.screens {
            0 if self.st.cfg.bar.all_screens => all,
            0 => all.into_iter().take(1).collect(),
            bits => all.into_iter().enumerate().filter(|(n, _)| bits >> n & 1 == 1).map(|m| m.1).collect(),
        }
    }
    fn build(&mut self) -> Result<()> {
        self.screens.clear();
        for m in self.monitors() {
            self.screens.push(Overlay::new(&self.gfx, &self.st, &m)?);
        }
        for s in &self.screens {
            crate::drop::accept(s.input);
        }
        self.st.monitor = self.screens.first().map_or(0, |s| s.m.id);
        self.st.main = self.st.monitor;
        self.hold();
        let px = if self.screens.iter().any(|s| s.scale > 1.55) { 96 } else { 64 };
        if crate::icons::SIZE.swap(px, Relaxed) != px {
            self.st.icons.borrow_mut().retain(|k, _| k.starts_with("tray:"));
        }
        self.restyle();
        // Both take a while to answer, and the panel that shows them should open complete.
        let _ = self.to.light.send(power::Cmd::Refresh);
        let _ = self.to.power.send(power::Pick::Refresh);
        Ok(())
    }
    /// Where the pill of each screen stands on a locked bar.
    fn hold(&mut self) {
        self.st.places = self.screens.iter().map(|s| (s.m.id, s.m.place())).collect();
        let at = &self.st.cfg.bar.locked_at;
        self.st.held = self.screens.iter().filter_map(|s| Some((s.m.id, *at.get(&s.m.place())?))).collect();
    }
    /// Screens came, went or changed size.
    fn rebuild(&mut self) {
        // While the computer sleeps, screens may go and come back, and Windows squeezes what we show into the one it has
        // meanwhile. It does not say so, and afterwards everything looks the same from here.
        if std::mem::take(&mut self.woke) || self.screens.iter().any(Overlay::misplaced) {
            return self.start_over();
        }
        let same = {
            let now = self.monitors();
            now.len() == self.screens.len() && now.iter().zip(&self.screens).all(|(a, b)| *a == b.m)
        };
        if same {
            if self.gfx.recover() {
                for s in &mut self.screens {
                    s.recover_thumbs();
                }
                self.restyle();
            } else {
                for s in &mut self.screens {
                    s.check_thumbs();
                }
            }
            for s in &mut self.screens {
                s.check_strip(&self.st);
            }
            return;
        }
        self.start_over();
    }
    pub fn start_over(&mut self) {
        (self.shown, self.hover, self.pointer, self.focus, self.switch_cursor) = (Shown::default(), None, None, None, None);
        self.grab = crate::input::Grab::None;
        self.gfx.recover();
        if self.build().is_ok() {
            if self.failed >= GIVE_BACK {
                self.take_over();
            } else {
                self.reserve();
            }
            self.failed = 0;
        } else {
            self.after(Tick::Display, 2000);
            self.failed += 1;
            if self.failed == GIVE_BACK && !self.run.trial {
                // Nothing to show, so nobody should have to do without the real one.
                keys::stop();
                os::touchpad::stop();
                tray::stop();
                if shell::active() {
                    // There is no other one here. Whoever started us sees to it that Explorer comes back.
                    std::process::exit(crate::guard::PANIC as i32);
                }
                taskbar::give_back(Duration::ZERO);
            }
        }
        self.wallpaper();
        self.look_around();
    }

    /// Something other than the keys has changed the volume, and Windows is about to say so.
    fn instead_of_bubble(&mut self) {
        // Whoever leaves the volume keys to Windows wants its bubble, and in a game nothing of ours is in the way.
        if keys::VOLUME.load(Relaxed) && !self.game {
            wins::hide_bubble(self.bubble.0);
            self.volume_shown();
        }
    }
    pub fn take_keys(&self) {
        let g = &self.st.general();
        let on = !self.run.trial && !self.game;
        // Start can stay enabled while Explorer owns the taskbar.
        let win = g.win_key;
        let win_only = !self.run.trial && self.game && win;
        let snip = on && g.smooth_snip.unwrap_or(self.st.permanent.active);
        let own = [g.find_chord * g.find_key as u16, g.settings_chord, g.clips_chord * (g.clips_key && self.st.cfg.feeds.clipboard) as u16, g.snip_chord];
        for (now, new) in keys::CHORDS.iter().zip(own) {
            now.store(if on { new as u32 } else { 0 }, Relaxed);
        }
        keys::SETTINGS_KEY.store(if on && g.settings_chord == 0 { g.settings_key as u32 } else { 0 }, Relaxed);
        keys::SMOOTH_SNIP.store(snip, Relaxed);
        let layouts = on && self.st.permanent.active;
        keys::LAYOUTS.store(layouts, Relaxed);
        keys::LAYOUT_SHOWN.store(self.st.cfg.bar.layout, Relaxed);
        keys::WIN_ONLY.store(win_only, Relaxed);
        keys::WIN.store(on && win, Relaxed);
        let alt_tab = !self.run.trial && g.alt_tab;
        keys::ALT_TAB.store(alt_tab, Relaxed);
        keys::VOLUME.store(on && g.media_keys, Relaxed);
        // The list of Windows does the job when ours has nothing to show.
        let clips = g.clips_key && self.st.cfg.feeds.clipboard;
        keys::CLIPS.store(on && clips && g.clips_chord == 0, Relaxed);
        keys::NOTES.store(on && self.st.cfg.home.notifications, Relaxed);
        keys::FILES.store(on && g.own_files, Relaxed);
        keys::TASKS.store(on && g.own_tasks, Relaxed);
        keys::FIND.store(on && g.find_key && g.find_chord == 0, Relaxed);
        keys::RECORDER.store(on && g.record_key, Relaxed);
        keys::RUN.store(on && g.run_window, Relaxed);
        keys::SNIPPER.store(on && g.snip_key, Relaxed);
        // The permanent list handles WM_CONTEXTMENU and Space itself.
        let explorer_desk = on && g.own_desktop && !self.st.permanent.active;
        keys::DESK.store(explorer_desk && !self.game, Relaxed);
        let own = if on { crate::hotkeys::codes(&self.st.cfg.keys.own) } else { vec![] };
        let own_keys = !own.is_empty() || self.st.recording.is_some();
        keys::set_own(own);
        if explorer_desk {
            crate::parts::desktop_soon();
            // Refresh Windows' live desktop layout while Explorer still owns the desktop.
            util::thread("win-layout", || { rust_explorer::capture_windows_layout(); });
        }
        if snip || layouts || self.st.cfg.bar.layout || win_only || alt_tab || own_keys || on && (win || g.media_keys || clips || g.own_files || g.own_tasks || g.own_desktop || g.find_key || g.record_key || g.run_window || g.snip_key || g.settings_key != 0 || g.settings_chord != 0 || g.snip_chord != 0) {
            keys::start(self.link.post(Msg::Key));
        } else {
            keys::stop();
        }
        let gestures = on && g.touchpad_gestures.unwrap_or(self.st.permanent.active);
        os::touchpad::ENABLED.store(gestures, Relaxed);
        if gestures {
            os::touchpad::start(self.link.post(Msg::Gesture));
        } else {
            os::touchpad::stop();
        }
        self.mind_banners();
    }
    /// The pop-ups of Windows go only while the pill shows the same.
    fn mind_banners(&self) {
        let c = &self.st.cfg;
        let ours = !self.run.trial && !self.run.hands_off && !self.off() && !self.game;
        let on = ours && c.alerts.only_here && c.alerts.in_pill && c.reads_notifications() && !self.st.notes_denied;
        os::banners::only_in_pill(on, || self.link.post(|()| Msg::Banner));
    }
    /// Hide the taskbar, take the keys: whatever the settings say.
    pub fn take_over(&mut self) {
        self.take_keys();
        let g = &self.st.general();
        let on = !self.run.trial;
        if on {
            crate::parts::offer(g.own_pictures, g.own_texts, true);
        }
        if self.st.permanent.active {
            // Everything else is ours already, and there is no Explorer to ask.
            crate::instead::wish(self.host, true);
            crate::parts::take_rest();
            tray::start(self.link.post(Msg::Tray));
            return self.reserve();
        }
        if on {
            crate::instead::wish(self.host, g.own_tasks);
        }
        if on && g.own_files {
            crate::parts::take_folders();
        } else if on {
            crate::parts::give_folders();
        }
        if on && g.replace_taskbar {
            taskbar::hide();
            self.after(Tick::Cover, 500);
            tray::start(self.link.post(Msg::Tray));
        } else if on {
            tray::stop();
            taskbar::give_back(Duration::ZERO);
            self.st.tray.clear();
        }
        self.reserve();
    }
    /// The taskbar of Windows is wanted, not ours. Everything that does not need a bar works as before.
    pub fn off(&self) -> bool {
        !self.st.general().replace_taskbar && !self.run.trial
    }
    /// Keep maximised windows off the bar, or keep an eye on whether they reach it.
    fn reserve(&mut self) {
        if !taskbar::is_drawn() {
            return;
        }
        let c = &self.st.cfg;
        // Live glass shows the wallpaper while nothing else is behind the bar, so it has to know at once when something is.
        wins::DRAGS.store(c.bar.hide == Hide::Never && c.look.glass == Glass::Live, Relaxed);
        wins::FOLLOW.store(c.bar.hide == Hide::Covered, Relaxed);
        let on = self.st.general().replace_taskbar && !self.run.trial;
        for s in &mut self.screens {
            s.reserve(&self.st, on);
        }
    }

    pub fn refresh_apps(&mut self) {
        if self.apps_at.is_none_or(|t| t.elapsed().as_secs() > 600) {
            self.apps_at = Some(Instant::now());
            jobs::apps(&self.link);
        }
    }
    /// Look at the apps again in `ms`, and twice more: Windows takes some seconds to put a new shortcut into its own
    /// list, or to drop one, and does not say when it has.
    fn apps_changed(&mut self, ms: u64) {
        self.apps_at = None;
        self.apps_again = vec![10_000, 4000];
        self.later(Tick::Apps, ms);
    }
    pub(crate) fn refresh_search(&mut self) {
        if !matches!(self.panel(), Some(What::Start | What::Find)) {
            return;
        }
        let q = self.st.draft(Field::Search).to_string();
        if q.trim().is_empty() {
            return;
        }
        self.st.results = crate::search::refresh(&self.st, &q, &self.st.results);
        self.st.selected = self.st.selected.min(self.st.results.len().saturating_sub(1));
    }

    /// Exchange pins that cannot be started for the apps they stand for.
    fn mend_pins(&mut self) {
        let st = &mut self.st;
        let apps: Vec<(&str, &str)> = st.apps.iter().map(|a| (a.id.as_str(), a.target.as_str())).collect();
        let mend = |v: &[String]| smooth_core::tasks::mend(v, &st.shortcuts, &apps);
        let bar = st.cfg.bar.pins.as_deref().map(mend);
        let mut start = st.cfg.bar.start_pins.clone();
        if let Some(start) = &mut start {
            start.mend(|id| mend(&[id.to_string()]).pop().unwrap_or_else(|| id.to_string()));
        }
        st.taskbar_pins = mend(&st.taskbar_pins);
        self.set(|c| (c.bar.pins, c.bar.start_pins) = (bar, start));
    }

    /// Read the list of windows and match them with apps.
    pub fn windows(&mut self) {
        let list = self.lister.list();
        let st = &mut self.st;
        let apps: Vec<(&str, &str)> = st.apps.iter().map(|a| (a.id.as_str(), a.target.as_str())).collect();
        let mut owner = HashMap::new();
        let pinned = |id: &str| st.pins().iter().any(|p| p == id);
        for w in &list {
            let own = smooth_core::tasks::own_shortcut(&w.aumid, &st.shortcuts, &apps).map(str::to_string);
            let app = || smooth_core::tasks::match_app(&w.aumid, &w.exe, &apps).map(|i| st.apps[i].id.clone());
            // Our file manager and task manager show as those of Windows, for they are opened by them.
            let own_part = || {
                let part = crate::parts::window(w.hwnd, &w.exe)?;
                let id = crate::parts::IDS[part];
                Some(crate::parts::stands_for(part, &st.apps).filter(|_| !pinned(id)).unwrap_or(id).to_string())
            };
            let id = own_part().or(own).or_else(app).unwrap_or_else(|| {
                // A pinned program that is not in the app list goes by its path.
                if !w.exe.is_empty() {
                    w.exe.clone()
                } else {
                    w.aumid.clone()
                }
            });
            owner.insert(w.hwnd, id);
        }
        let pairs: Vec<(isize, String)> = list.iter().map(|w| (w.hwnd, owner[&w.hwnd].clone())).collect();
        let pins = st.pins().to_vec();
        if st.cfg.bar.pins.is_none() && self.pins_were != pins {
            // The taskbar's pins arrive after the first look at the windows, and again with better ids. An arrangement
            // of one's own is in the settings.
            smooth_core::tasks::pins_first(&mut st.order, &pins);
            self.pins_were.clone_from(&pins);
        }
        let tasks = smooth_core::tasks::arrange(&mut st.order, &pins, &pairs, &st.cfg.bar.hidden_apps);
        for id in owner.values() {
            if id.contains(":\\") && !st.apps.iter().any(|a| a.id == *id) && !st.names.contains_key(id) {
                st.names.insert(id.clone(), util::file_stem(id));
                jobs::describe(&self.link, id.clone());
            }
        }
        for t in smooth_core::tasks::opened(&st.tasks, &tasks).filter(|t| t.id.contains(":\\") && st.icons.borrow().contains_key(&t.id)) {
            // Its picture was looked for while there was no window to ask.
            self.to.loader.load(t.id.clone(), t.windows.first().copied());
        }
        if tasks != st.tasks || list != st.wins {
            self.dirty |= topic::APPS;
        }
        st.attention.retain(|h| owner.contains_key(h));
        let folder = !st.wins.is_empty() && list.iter().any(|w| !st.wins.iter().any(|o| o.hwnd == w.hwnd) && crate::parts::window(w.hwnd, &w.exe) == Some(0));
        (st.wins, st.owner, st.tasks) = (list, owner, tasks);
        // Some programs keep the E of Win+E to themselves. Then all we hear is Win, alone; the folder that opens next tells what was meant.
        let tapped = self.tapped.is_some_and(|t| t.elapsed() < Duration::from_millis(1500));
        if folder && tapped && self.panel() == Some(&What::Start) && self.st.draft(Field::Search).is_empty() {
            self.close(false);
        }
        self.tune();
        self.activated();
        // The last window of the app that is being looked at is gone, so there is nothing to look at.
        if matches!(self.panel(), Some(What::Windows(id)) if !self.st.owner.values().any(|o| o == id)) {
            self.close(!self.soft);
        }
        if let Some(p) = &self.passing {
            if let Some(h) = self.st.wins.iter().find(|w| !w.minimized && !p.known.contains(&w.hwnd)).map(|w| w.hwnd) {
                self.pass_to(h);
            }
        }
    }

    /// Step aside on screens where something covers everything; respect the Start and switcher preferences in games.
    pub fn look_around(&mut self) {
        let foreground = wins::foreground();
        // Start takes focus from the game. Keep checking the window it will return to.
        let front = match self.handing {
            Some((mine, to)) if mine == foreground => to,
            _ if self.game && self.panel().is_some() && self.before != 0 && self.screens.iter().any(|s| s.input == foreground) => self.before,
            _ => foreground,
        };
        // What is full screen stays so while a panel of ours has the keyboard, also with a small window of another app above it.
        let below = Some(self.before).filter(|w| *w != 0 && self.panel().is_some() && self.screens.iter().any(|s| s.input == foreground));
        let mut covered: Vec<isize> = vec![];
        self.reached.clear();
        for s in &self.screens {
            let reaches = |w: &wins::Win| !w.minimized && wins::reaches(w.hwnd, s.m.id, s.area(&self.st));
            if self.st.cfg.bar.hide == Hide::Covered && self.st.wins.iter().any(reaches) {
                self.reached.push(s.m.id);
            }
            // What is in front on that screen decides, not only what has the keyboard.
            let top = self.st.wins.iter().find(|w| w.monitor == s.m.id && !w.minimized).map(|w| w.hwnd);
            if [Some(front), top, below].into_iter().flatten().any(|h| wins::fullscreen(h) == Some(s.m.id)) {
                covered.push(s.m.id);
            }
        }
        self.look_under();
        let front_is_game = !covered.is_empty() && {
            let exe = self.st.wins.iter().find(|w| w.hwnd == front).map(|w| w.exe.to_lowercase()).unwrap_or_default();
            let known = exe.contains("\\steamapps\\common\\") || self.st.cfg.games.exes.iter().any(|e| exe.ends_with(&e.to_lowercase())) || wins::listed_game(&exe);
            wins::fullscreen(front).is_some() && known || wins::game_running()
        };
        let front_is_shell_overlay = (self.game && !front_is_game && wins::shell_overlay(front)) || wins::screenshot_in_progress();
        let game = if wins::screenshot_in_progress() {
            self.game
        } else {
            step_aside_game(self.st.cfg.games.step_aside, self.game, !covered.is_empty(), front_is_game, front_is_shell_overlay)
        };
        if game != self.game {
            self.game = game;
            if game {
                self.cancel(Tick::Reveal);
                self.revealed = None;
                self.cancel(Tick::DragActivate);
                self.drag_target = None;
                self.close(false);
                self.take_keys();
            } else {
                self.take_over();
            }
            for s in &self.screens {
                s.vanish(game);
            }
            self.dirty |= topic::CLOCK;
        }
        if let Some(m) = self.revealed {
            // Shown by the pointer at the edge; hidden again once the pointer is elsewhere.
            let near = !covered.contains(&m) && self.screens.iter().any(|s| s.m.id == m && self.near(s));
            let busy = self.shown.panel.is_some() || self.shown.menu.is_some() || !matches!(self.grab, crate::input::Grab::None) || self.in_tray_menu();
            if !near && !busy {
                self.revealed = None;
            } else {
                self.after(Tick::Look, 400);
            }
        }
        self.covered = covered;
        // The settings stay open next to other windows, but not on top of a video.
        if !wins::screenshot_in_progress() && self.shown.panel.as_ref().is_some_and(|p| matches!(p.what, What::Settings(_)) && wins::fullscreen(front) == Some(p.monitor)) {
            self.close(false);
        }
        self.aside();
    }
    /// Which islands have a window behind them? Live glass shows that, and otherwise the wallpaper.
    fn look_under(&mut self) {
        for s in &mut self.screens {
            let part = s.pills(&self.st);
            if s.lie_under(self.st.wins.iter().filter(|w| !w.minimized).filter_map(|w| wins::reach(w.hwnd, s.m.id, part)).collect()) {
                self.dirty |= topic::CLOCK;
            }
        }
    }
    /// Show as much of the bar on each screen as is wanted there.
    pub fn aside(&mut self) {
        for n in 0..self.screens.len() {
            let id = self.screens[n].m.id;
            let full = self.off() || self.covered.contains(&id) || self.game && self.covered.is_empty();
            self.screens[n].keep_off(&self.st, full);
            let s = &self.screens[n];
            let away = full || self.st.cfg.bar.hide == Hide::Always || self.reached.contains(&id);
            // It does not leave from under the pointer, except for something that is full screen.
            if away && !full && s.side == Side::Here && self.revealed.is_none() && self.near(s) {
                self.revealed = Some(id);
                self.after(Tick::Look, 400);
            }
            let s = &self.screens[n];
            let panel = self.shown.panel.as_ref().filter(|p| p.monitor == id).map(|p| {
                in_the_middle(&p.what) || self.off() && p.what == What::Start
            });
            let cargo = self.shown.cargo.as_ref().is_some_and(|c| s.concerns(c)) || self.taking.as_ref().is_some_and(|t| s.touches(t.size, t.at));
            let menu = self.shown.menu.as_ref().is_some_and(|p| p.monitor == id);
            // A screenshot preview can float above the pill while the other islands stay hidden.
            let shot = panel.is_some() && self.panel() == Some(&What::Shot);
            // Nor does the pill, while it is pointed at.
            let pointed = s.side == Side::Pill && matches!(self.hover, Some((w, Slot::Bar(Island::Pill), _)) if w == s.input);
            let guarded = self.game && full;
            let side = Side::of(Scene {
                away,
                revealed: !full && self.revealed == Some(id),
                used: panel == Some(false) && !shot || panel.is_none() && menu,
                middle: panel == Some(true) || cargo || self.shown.picker.as_ref().is_some_and(|p| p.monitor == id),
                news: !guarded && (shot || self.st.pill_visible() && (pointed || self.news(full))),
            });
            if s.side != side {
                let from = self.along(&self.screens[n]);
                self.screens[n].step_aside(&self.st, self.motion, side, from);
                self.dirty |= topic::CLOCK;
            }
            if pointed {
                self.after(Tick::Look, 400);
            }
        }
    }
    /// Has the pill something to say that is worth coming out for? Over a video only the volume is.
    fn news(&self, full: bool) -> bool {
        let (st, now) = (&self.st, Instant::now());
        let secs = Duration::from_secs(st.cfg.alerts.seconds as u64);
        // A code is offered for longer than anyone wants the pill in the way.
        let code = st.code.as_ref().is_some_and(|c| c.until > now && (c.copied || c.until - now + secs > CODE));
        let shot = st.shot.is_some_and(|s| s.until > now);
        st.volume_until.is_some_and(|t| t > now) || !full && (shot || st.toast.as_ref().is_some_and(|t| t.until > now) || code)
    }
    /// Where the pointer is on the desktop. Automatic checks only pretend to have one.
    pub fn pointer(&self) -> (i32, i32) {
        if self.run.hands_off {
            self.last
        } else {
            util::cursor()
        }
    }
    /// How far the pointer is from the edge the bar is at, if it is on that screen.
    pub fn depth(&self, s: &Overlay) -> Option<i32> {
        let (x, y) = self.pointer();
        (util::monitor_at(x, y) == s.m.id).then(|| s.depth(x, y))
    }
    /// Where along the bar the pointer is, if it is on that screen.
    fn along(&self, s: &Overlay) -> Option<f32> {
        let (x, y) = self.pointer();
        (util::monitor_at(x, y) == s.m.id).then(|| s.along(x, y))
    }
    pub fn at_edge(&self, s: &Overlay) -> bool {
        self.depth(s).is_some_and(|d| (d as f32) <= (6.0 * s.scale).max(4.0))
    }
    fn near(&self, s: &Overlay) -> bool {
        self.depth(s).is_some_and(|d| (d as f32) < 80.0 * s.scale)
    }

    fn power(&mut self) -> bool {
        let before = self.st.battery;
        let b = power::battery();
        if b != before {
            self.st.battery = b;
            self.dirty |= topic::POWER;
        }
        power_source_changed(before, b)
    }
    /// The refresh rate of the laptop's own screen follows the charger, if it should.
    fn auto_rate(&mut self) {
        let r = &self.st.cfg.rates;
        if let Some(b) = self.st.battery.filter(|_| r.auto && !self.run.hands_off) {
            let _ = self.to.rates.send(os::refresh::Cmd::Auto { plugged: b.plugged, battery: r.battery, mains: r.plugged });
        }
    }
    /// Programs whose windows are all minimized get less of the processor, if they should. One without a battery is plugged in.
    fn calm(&mut self) {
        let on = self.st.cfg.unplugged.quiet.on(self.st.battery.is_none_or(|b| b.plugged)) && !self.run.trial && !self.run.hands_off;
        if on != self.calm.is_some() {
            self.calm = on.then(|| winrust_common::calm::Quiet::start(audio::sounding)).flatten();
        }
    }
    /// The names of all files, if the search should know them. Without that they are not left lying about either.
    fn names(&mut self) {
        if !self.st.cfg.search.files && !self.run.trial && !self.run.hands_off {
            winrust_common::content::forget();
        }
        let on = self.st.cfg.search.files && self.st.cfg.search.everywhere && !self.run.trial && !self.run.hands_off;
        if on != self.names.is_some() {
            self.names = on.then(|| winrust_common::names::Names::start(&os::stats::fixed(), &util::data_dir())).flatten();
            if !on {
                winrust_common::names::forget(&util::data_dir());
            }
        }
    }
    /// Chosen programs close when the charger goes and come back with it. One that is opened on battery stays.
    fn charger(&mut self) {
        let Some(b) = self.st.battery.filter(|_| !self.run.trial && !self.run.hands_off) else { return };
        let u = &self.st.cfg.unplugged;
        if self.charger.replace(b.plugged) == Some(b.plugged) {
            return;
        }
        if b.plugged {
            jobs::plugged();
        } else if u.close && !u.apps.is_empty() {
            jobs::unplugged(&self.link, u.apps.clone());
        }
    }
    fn gpu(&mut self, g: Option<os::gpu::Gpu>) {
        let was = std::mem::replace(&mut self.st.gpu, g);
        // It can also be about the programs that use it.
        if was.as_ref().map(|g| g.awake) != self.st.gpu.as_ref().map(|g| g.awake) {
            self.st.gpu_since = util::local_now();
        }
        for exe in self.st.gpu.iter().flat_map(|g| &g.apps) {
            self.st.icon(exe);
        }
        self.dirty |= topic::POWER;
        let Some(name) = self.st.gpu.as_ref().filter(|g| g.awake && was.is_some_and(|w| !w.awake)).map(|g| g.name.clone()) else { return };
        self.st.gpu_wakes += 1;
        let battery = self.st.battery.is_some_and(|b| !b.plugged);
        if self.st.cfg.alerts.gpu && battery && !self.quiet() && self.gpu_said.is_none_or(|t| t.elapsed() > GPU_AGAIN) {
            self.gpu_said = Some(Instant::now());
            self.say(&own("{} woke up").replace("{}", &name), own("It uses the battery until it sleeps again"));
        }
    }
    fn refresh_power(&mut self) {
        let _ = self.to.power.send(power::Pick::Refresh);
        let _ = self.to.light.send(power::Cmd::Refresh);
    }
    /// Give the time since the last look to the app that was in front, unless nobody was there.
    fn screen_time(&mut self) {
        let now = util::now();
        let secs = now - self.used.1;
        self.used.1 = now;
        if self.visible && (1..=300).contains(&secs) && util::idle_seconds() < 180 && !self.used.0.is_empty() {
            let id = self.used.0.clone();
            self.st.screen.add(self.st.today(), &id, secs);
            self.unsaved.screen = true;
            self.after(Tick::Save, 60_000);
            self.dirty |= topic::SCREEN;
        }
    }

    // Panels.

    pub fn panel(&self) -> Option<&What> {
        self.shown.panel.as_ref().map(|p| &p.what)
    }
    /// The screen to open something on when nobody said which.
    pub fn here(&self) -> isize {
        let (x, y) = util::cursor();
        let m = util::monitor_at(x, y);
        if self.screens.iter().any(|s| s.m.id == m) {
            m
        } else {
            self.st.monitor
        }
    }
    pub fn screen(&self, id: isize) -> Option<&Overlay> {
        self.screens.iter().find(|s| s.m.id == id)
    }

    /// What a panel belongs to that nobody clicked for.
    fn place_for(&self, what: &What, monitor: isize) -> Option<Rect> {
        let apart = crate::overlay::floats(&self.st, what);
        let owner = crate::overlay::panel_owner(&self.st, what);
        let island = match what {
            What::Widget(i) => *i,
            What::Weather | What::Quick(_) => Island::Status,
            What::Start if apart || owner == Some(Island::Apps) => Island::Apps,
            What::Windows(_) => Island::Apps,
            _ => Island::Pill,
        };
        let s = self.screen(monitor)?;
        if !apart {
            return s.island(island).or_else(|| s.island(Island::Pill)).or_else(|| s.bar.first().map(|b| b.1.rect));
        }
        // Keyboard shortcuts and deeper Quick settings pages use the same button as a click.
        let target = if matches!(what, What::Quick(_)) { &What::Quick(Quick::Main) } else { what };
        let bar = s.surface(Slot::Bar(island)).or_else(|| s.surface(Slot::Bar(Island::Pill))).or_else(|| s.bar.first().map(|b| &b.1))?;
        let button = bar.page.out.spots.iter().find(|b| matches!(&b.act, Act::Toggle(w) if w == target));
        Some(button.map_or(bar.rect, |b| b.r.offset(bar.rect.x, bar.rect.y)))
    }
    /// Open a panel. `from`: what it belongs to; found out when not given.
    pub fn open(&mut self, what: What, monitor: Option<isize>, from: Option<Rect>) {
        self.clear_tray_menu();
        if what == What::Settings(Page::General) {
            // The question may have been answered in its own window meanwhile.
            self.st.permanent.trial = self.st.permanent.active && crate::permanent::trial() != crate::permanent::Trial::Kept;
        }
        if what == What::Settings(Page::General) && !self.run.hands_off {
            jobs::running(&self.link);
        }
        self.close_menu();
        self.cancel(Tick::Unhover);
        // A screen that has just lost its bar cannot show anything.
        let monitor = monitor.filter(|m| self.screen(*m).is_some()).unwrap_or_else(|| match &self.shown.panel {
            Some(p) => p.monitor,
            None => self.here(),
        });
        let mut from = from.or_else(|| self.place_for(&what, monitor));
        // Start or another panel of the bar closes for it, and what it belongs to goes back to its place.
        if crate::overlay::grows_from(&self.st, &what).is_none() && self.shown.panel.as_ref().is_some_and(|p| p.monitor == monitor && crate::overlay::grows_from(&self.st, &p.what).is_some()) {
            let island = match &what {
                What::Widget(i) => Some(*i),
                What::Weather => Some(Island::Status),
                What::Windows(_) => Some(Island::Apps),
                _ => None,
            };
            if let (Some(r), Some(i), Some(s)) = (from.as_mut(), island, self.screen(monitor)) {
                let (dx, dy) = s.way_back(&self.st, i);
                (r.x, r.y) = (r.x + dx, r.y + dy);
            }
        }
        if self.game && matches!(what, What::Start | What::Switcher) {
            if let Some(screen) = self.screen(monitor) {
                screen.vanish(false);
            }
        }
        let fresh = self.panel() != Some(&what);
        if matches!(what, What::Settings(_)) {
            self.st.drafts.remove(&Field::Find);
        }
        let was = std::mem::take(&mut self.soft);
        self.clear_tray_menu();
        self.take_handing();
        self.just_opened();
        self.shown.panel = Some(Panel { what: what.clone(), monitor, from: from.unwrap_or(rect(0.0, 0.0, 0.0, 0.0)) });
        self.passing = None;
        self.shown.tip = None;
        self.st.monitor = monitor;
        self.show_focus(None);
        self.set_field(None);
        if fresh {
            self.switch_cursor = matches!(what, What::Switcher).then(|| self.pointer());
        }
        if fresh || was {
            self.prepare(&what);
        }
        self.dirty |= topic::VIEW;
        // A game can keep recentering the pointer until it loses foreground focus.
        let switcher = what == What::Switcher;
        if !self.run.hands_off && (!switcher || self.game || wins::fullscreen(wins::foreground()).is_some() || win::cursor_confined()) {
            if let Some(h) = self.screen(monitor).map(|s| s.input) {
                let front = wins::foreground();
                if front != h {
                    if !self.screens.iter().any(|s| s.input == front) {
                        self.before = front;
                    }
                    win::focus(h);
                }
                if switcher && wins::foreground() == h {
                    win::release_cursor();
                    self.switch_cursor = Some(self.pointer());
                }
            }
        }
    }
    fn just_opened(&mut self) {
        self.opened = (Instant::now(), 0);
        // Forget the click that opened it.
        win::left_by_hand();
    }
    /// Open by pointing: no keyboard, and it leaves with the pointer.
    pub fn open_soft(&mut self, what: What, monitor: isize, from: Rect) {
        self.shown.panel = Some(Panel { what, monitor, from });
        self.sort_top();
        self.shown.tip = None;
        self.soft = true;
        self.dirty |= topic::VIEW;
    }
    /// Have ready what a panel is going to show.
    fn prepare(&mut self, w: &What) {
        jobs::end_files();
        self.st.mixer = false;
        let watch = matches!(w, What::Quick(Quick::Sound));
        let _ = self.to.audio.send(audio::Cmd::Watch(watch));
        match w {
            What::Start => {
                self.st.start_folder = None;
                self.st.pin_drag = None;
                if self.st.cfg.search.files && self.names.is_none() {
                    smooth_platform::files::warm();
                }
                self.st.drafts.insert(Field::Search, TextBox::default());
                (self.st.results, self.st.selected) = (vec![], 0);
                self.set_field(Some(Field::Search));
                self.refresh_apps();
                // Also those further down, so that they are there before anyone gets to them.
                for a in &self.st.apps {
                    self.st.icon(&a.id);
                }
                if self.st.cfg.search.recent {
                    jobs::recent(&self.link);
                }
            }
            What::Find => {
                if self.st.cfg.search.files && self.names.is_none() {
                    smooth_platform::files::warm();
                }
                self.st.drafts.insert(Field::Search, TextBox::default());
                (self.st.results, self.st.selected) = (vec![], 0);
                self.set_field(Some(Field::Search));
                self.refresh_apps();
            }
            What::Clips => self.open_clips(),
            What::Run => {
                // The last one stands there and is replaced by what is typed, as in the window of Windows.
                self.st.ran = os::ran::lines();
                self.st.ran_open = false;
                let text = self.run_text.take().or_else(|| self.st.ran.first().cloned()).unwrap_or_default();
                let mut line = TextBox::new(&text);
                line.select_all();
                self.st.drafts.insert(Field::Run, line);
                self.set_field(Some(Field::Run));
            }
            What::Home => {
                self.st.day = self.st.today();
                self.st.now = util::local_now();
            }
            What::Quick(q) => {
                let _ = self.to.power.send(power::Pick::Refresh);
                let _ = self.to.light.send(power::Cmd::Refresh);
                let _ = self.to.rates.send(os::refresh::Cmd::Look);
                match q {
                    Quick::Wifi | Quick::Bluetooth => {
                        self.forget_password();
                        self.after(Tick::Rescan, 0);
                    }
                    Quick::Main => {
                        let _ = self.to.net.send(net::Cmd::Refresh);
                    }
                    _ => {}
                }
            }
            What::Widget(Island::Wallpaper) => jobs::wallpapers(&self.link),
            What::Widget(Island::ScreenTime) => {
                self.st.screen_day = 0;
                self.screen_time();
            }
            What::Widget(Island::Memory | Island::Cpu | Island::Disk | Island::Network) => {
                self.st.freed = self.st.freed.filter(|f| f.is_none());
                // The last list is better than an empty panel while the new one is measured.
                self.sort_top();
                self.later(Tick::Stats, 0);
            }
            What::Settings(_) => {
                let c = &self.st.cfg;
                for (f, t) in [(Field::Name, &c.general.name), (Field::ClockFormat, &c.general.clock_format), (Field::Font, &c.look.font), (Field::Github, &c.feeds.github)] {
                    self.st.drafts.insert(f, TextBox::new(t));
                }
                self.st.autostart = crate::install::autostart();
                self.st.own_zip = crate::parts::own_zip();
                if self.st.helper != crate::install::Helper::Busy {
                    jobs::helper(&self.link, None);
                }
            }
            _ => {}
        }
    }
    /// Which list of programs is open: by memory, or by load.
    fn top_shown(&self) -> Option<bool> {
        match self.shown.panel.as_ref().map(|p| &p.what) {
            Some(What::Widget(Island::Memory)) => Some(true),
            Some(What::Widget(Island::Cpu)) => Some(false),
            _ => None,
        }
    }
    fn sort_top(&mut self) {
        match self.top_shown() {
            Some(false) => self.st.top.sort_by(|a, b| b.cpu.total_cmp(&a.cpu).then(b.memory.cmp(&a.memory))),
            _ => self.st.top.sort_by_key(|p| std::cmp::Reverse(p.memory)),
        }
    }
    /// Close what is open. `back`: return the keyboard to whoever had it.
    pub fn close(&mut self, back: bool) {
        self.stop_recording();
        self.clear_tray_menu();
        self.close_menu();
        self.peek(None);
        self.chorded(None);
        self.shown.tip = None;
        let Some(p) = self.shown.panel.take() else { return };
        jobs::end_files();
        if p.what == What::Switcher {
            self.clear_switch();
        }
        self.commit_field();
        self.set_field(None);
        self.st.start_folder = None;
        self.forget_password();
        if matches!(p.what, What::Welcome(_)) && !self.st.cfg.general.welcomed {
            self.set(|c| c.general.welcomed = true);
        }
        let _ = self.to.audio.send(audio::Cmd::Watch(false));
        self.show_focus(None);
        self.soft = false;
        self.cancel(Tick::Unhover);
        self.switch_cursor = None;
        self.dirty |= topic::VIEW;
        self.later(Tick::Trim, 5000);
        let mine = wins::foreground();
        if back && self.before != 0 && self.screens.iter().any(|s| s.input == mine) {
            // The window that was in front may be the one that was just closed.
            let next = Some(self.before).filter(|w| wins::exists(*w)).or_else(|| self.st.wins.iter().find(|w| !w.minimized && wins::exists(w.hwnd)).map(|w| w.hwnd));
            if let Some(w) = next {
                // The rest of the key that closed it, its repeats and its release, is not meant for that window: Esc would
                // end the full screen of a video there.
                if util::down(windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE) {
                    self.handing = Some((mine, w));
                    self.before = 0;
                    return self.later(Tick::HandBack, 8);
                }
                wins::activate(w);
            }
        }
        self.before = 0;
        if self.game {
            if let Some(screen) = self.screen(p.monitor) {
                screen.vanish(true);
            }
        }
    }
    fn hand_back(&mut self) {
        let Some((mine, to)) = self.handing else { return };
        let still = wins::foreground() == mine;
        if still && util::down(windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE) {
            return self.later(Tick::HandBack, 8);
        }
        self.handing = None;
        if self.shown.panel.is_some() || self.shown.menu.is_some() {
            return;
        }
        if still {
            wins::activate(to);
        }
        if self.game {
            self.screens.iter().filter(|s| s.input == mine).for_each(|s| s.vanish(true));
        }
    }
    /// Something else opens before Esc is let go: it is the one to give the keyboard back later.
    fn take_handing(&mut self) {
        if let Some((_, to)) = self.handing.take() {
            self.before = to;
        }
    }
    pub fn forget_password(&mut self) {
        self.st.wifi_ask = None;
        self.st.drafts.remove(&Field::WifiPassword);
    }
    pub fn close_menu(&mut self) {
        if self.shown.menu.take().is_some() {
            if self.soft {
                // What it belonged to waited for it. The pointer may still be there, or on its way back.
                self.after(Tick::Unhover, 1200);
            }
            self.show_focus(None);
            self.dirty |= topic::VIEW;
        }
    }
    pub fn open_menu(&mut self, what: What, monitor: isize, x: f32, y: f32) {
        self.clear_tray_menu();
        self.shown.tip = None;
        self.cancel(Tick::Tip);
        self.show_focus(None);
        self.take_handing();
        self.just_opened();
        self.shown.menu = Some(Panel { what, monitor, from: rect(x, y, 0.0, 0.0) });
        self.dirty |= topic::VIEW;
        if !self.run.hands_off {
            if let Some(h) = self.screen(monitor).map(|s| s.input) {
                if wins::foreground() != h {
                    self.before = wins::foreground();
                    win::focus(h);
                }
            }
        }
    }
    /// Whether this is already open, in any of its variants.
    pub fn is_open(&self, w: &What, monitor: isize) -> bool {
        self.shown.panel.as_ref().is_some_and(|p| p.monitor == monitor && (p.what == *w || matches!((&p.what, w), (What::Quick(_), What::Quick(_)))))
    }

    // Things that happen to the user.

    fn notes(&mut self, e: notify::Event) {
        if self.to.notes.is_none() {
            // Read before they were switched off.
            return;
        }
        match e {
            notify::Event::Denied => {
                self.st.notes_denied = true;
                self.mind_banners();
            }
            notify::Event::All(v, new) => {
                if std::mem::take(&mut self.st.notes_denied) {
                    self.mind_banners();
                }
                self.st.notes = v;
                // Pictures of people go when their messages do.
                let notes = &self.st.notes;
                self.st.icons.borrow_mut().retain(|k, _| k.strip_prefix(FACE).is_none_or(|p| notes.iter().any(|n| n.face.as_ref().is_some_and(|f| f.path == p))));
                let fresh: Vec<_> = self.st.notes.iter().filter(|n| new.contains(&n.id) && !self.st.cfg.alerts.muted.contains(&n.aumid)).cloned().collect();
                for n in fresh.into_iter().rev() {
                    self.toast(n);
                }
            }
        }
        self.dirty |= topic::NOTES;
    }
    pub fn quiet(&self) -> bool {
        self.st.cfg.alerts.do_not_disturb || self.st.timer.as_ref().is_some_and(|t| t.focus && t.paused.is_none())
    }
    /// Let the pill say something.
    pub fn toast(&mut self, n: notify::Note) {
        // The same thing said twice: by a program and by the phone, or as a balloon that Windows
        // turns into a notification.
        let text = format!("{}\n{}", n.title, n.body);
        let again = self.said.0 == text && self.said.1.elapsed() < Duration::from_secs(4);
        self.said = (text, Instant::now());
        if again || self.told_by_shot(&n.aumid) {
            return;
        }
        // The agents of T3 Code are told about by `agents`, which knows the thread.
        if self.st.cfg.alerts.agents != Agents::Off && self.st.t3().is_some_and(|a| a.id == self.st.sender(&n)) {
            return;
        }
        let secs = Duration::from_secs(self.st.cfg.alerts.seconds as u64);
        if self.st.cfg.alerts.codes {
            if let Some(d) = smooth_core::codes::find(&format!("{}\n{}", n.title, n.body)) {
                let from = if n.title.is_empty() { n.app.clone() } else { n.title.clone() };
                self.keep(StashKind::Code { code: d.clone(), from: from.clone() });
                self.st.code = Some(Code { digits: d, from, copied: false, until: Instant::now() + CODE });
                self.dirty |= topic::PILL;
                return;
            }
        }
        if self.st.cfg.alerts.in_pill && !self.quiet() {
            self.st.toast = Some(Toast { note: n, until: Instant::now() + secs, to: To::Sender });
            self.dirty |= topic::NOTES;
        }
    }
    /// A message of our own.
    pub fn say(&mut self, title: &str, body: &str) {
        let n = notify::Note { id: 0, app: smooth_core::APP.into(), aumid: String::new(), title: title.into(), body: body.into(), at: util::now(), face: None, click: None };
        self.st.toast = Some(Toast { note: n, until: Instant::now() + Duration::from_secs(self.st.cfg.alerts.seconds as u64), to: To::Sender });
        crate::uia::announce(self, &format!("{title} {body}"));
        self.dirty |= topic::NOTES;
    }
    /// Whether the tray icons are shown in a panel, which has the keyboard. On the bar they leave it where it is.
    fn tray_in_panel(&self) -> bool {
        self.panel() == Some(&What::Quick(Quick::Main))
    }
    /// A tray app can only take focus for its menu if the foreground app grants it. Until the menu is gone the bar stays
    /// below it.
    pub fn begin_tray_menu(&mut self, input: isize, window: isize, pid: u32) {
        if pid == 0 || self.run.hands_off {
            return;
        }
        let panel = self.tray_in_panel();
        if panel && wins::foreground() != input {
            win::focus(input);
        }
        self.tray_menu = Some(TrayMenu { window, pid, input, focus: MenuFocus::Waiting });
        // On the bar nothing waits to be closed, so a slow program may take its time.
        self.later(Tick::TrayMenu, if panel { 500 } else { 3000 });
    }

    pub fn resume_tray_input(&mut self, input: isize) {
        if !self.run.hands_off && self.tray_in_panel() && self.tray_menu.as_ref().is_some_and(|menu| menu.input == input) && wins::foreground() != input {
            win::focus(input);
        }
    }

    /// Is the menu of a tray icon open, or about to be? The bar does not leave from under it.
    fn in_tray_menu(&self) -> bool {
        self.tray_menu.as_ref().is_some_and(|m| matches!(m.focus, MenuFocus::Waiting) || wins::menu_of(m.pid, |h| self.st.wins.iter().any(|w| w.hwnd == h)))
    }
    fn clear_tray_menu(&mut self) {
        self.tray_menu = None;
        self.cancel(Tick::TrayMenu);
    }

    fn tray_foreground(&mut self, settled: bool) {
        let Some(menu) = &mut self.tray_menu else { return };
        let front = wins::foreground();
        let foreground = if front == menu.input {
            Foreground::Panel
        } else if wins::pid(util::hwnd(front)) == menu.pid {
            Foreground::Owner
        } else {
            Foreground::Elsewhere
        };
        match menu.focus.change(foreground, settled, wins::exists(menu.window)) {
            tray_menu::Action::KeepWaiting => {}
            tray_menu::Action::TrackOwner => {
                menu.focus = MenuFocus::App;
                self.cancel(Tick::TrayMenu);
            }
            tray_menu::Action::WaitForExit => self.later(Tick::TrayMenu, 120),
            tray_menu::Action::Clear => self.clear_tray_menu(),
            tray_menu::Action::Close => self.close(false),
            tray_menu::Action::Restore => {
                let input = menu.input;
                self.clear_tray_menu();
                if self.tray_in_panel() {
                    win::focus(input);
                }
            }
        }
    }

    fn tray(&mut self, e: tray::Event) {
        match e {
            tray::Event::Icons(v) => {
                let mut icons = self.st.icons.borrow_mut();
                for i in v.len()..self.st.tray.len() {
                    icons.remove(&format!("tray:{i}"));
                }
                // Some programs animate their icon: only that one is made again.
                let same = |a: &tray::Icon, b: &tray::Icon| match (&a.image, &b.image) {
                    (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                    (a, b) => a.is_none() && b.is_none(),
                };
                for (i, t) in v.iter().enumerate() {
                    let key = format!("tray:{i}");
                    if !icons.contains_key(&key) || !self.st.tray.get(i).is_some_and(|o| same(o, t)) {
                        icons.insert(key, t.image.as_ref().map(|p| Bitmap::new(p.w, p.h, p.bgra.clone())));
                    }
                }
                drop(icons);
                // Out of sight it can change without anything being painted.
                let seen = |t: &tray::Icon| self.shown.panel.is_some() || self.shown.tip.is_some() || self.st.cfg.bar.all_tray_icons || self.st.cfg.bar.tray_pins.contains(&t.pin_key);
                let news = v.len() != self.st.tray.len() || v.iter().zip(&self.st.tray).any(|(a, b)| a != b && (seen(a) || a.available() != b.available() || a.pin_key != b.pin_key));
                self.st.tray = v;
                if news {
                    self.dirty |= topic::TRAY;
                }
            }
            tray::Event::Balloon { hwnd, title, body } => {
                let exe = self.st.tray.iter().find(|i| i.hwnd == hwnd).and_then(|i| util::process_path(tray::owner_pid(i))).unwrap_or_default();
                let id = self.st.apps.iter().find(|a| a.target.eq_ignore_ascii_case(&exe)).map_or(exe, |a| a.id.clone());
                if !self.st.cfg.alerts.muted.contains(&id) {
                    let app = self.st.app_name(&id);
                    self.toast(notify::Note { id: 0, app, aumid: id, title, body, at: util::now(), face: None, click: None });
                }
            }
        }
    }
    /// Agents have moved on. What matters most is told, unless the user is looking at T3 Code anyway.
    fn agents(&mut self, now: Option<Vec<Agent>>) {
        let was = std::mem::replace(&mut self.st.agents, now);
        self.dirty |= topic::APPS | topic::PILL;
        let (Some(was), Some(now)) = (was, &self.st.agents) else { return };
        let mut news = smooth_core::agents::news(&was, now);
        news.retain(|a| a.phase.wanted(self.st.cfg.alerts.agents));
        let Some(a) = news.into_iter().max_by_key(|a| (a.phase.waits(), a.phase == Phase::Failed)).cloned() else { return };
        let app = self.st.t3().map_or(String::new(), |a| a.id.clone());
        let looking = !app.is_empty() && self.st.owner.get(&self.st.active) == Some(&app);
        if looking || self.quiet() {
            return;
        }
        let body = [crate::views::bar::doing(a.phase), a.project.as_str()].into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join(" · ");
        self.say(&a.title, &body);
        if let Some(t) = &mut self.st.toast {
            (t.note.app, t.note.aumid, t.to) = ("T3 Code".into(), app, To::Thread(a.id));
        }
    }
    fn timer_done(&mut self) {
        let Some(t) = self.st.timer.take() else { return };
        unsafe {
            let _ = windows::Win32::System::Diagnostics::Debug::MessageBeep(MB_ICONASTERISK);
        }
        let len = smooth_core::i18n::exact(t.total);
        self.say(if t.focus { tr("Focus is over") } else { tr("Time is up") }, &len);
        self.dirty |= topic::TIMER;
    }

    // Updates.

    /// The first moments of this copy. There is no hurry to look for the next one, and maybe no network yet.
    fn remember_version(&mut self) {
        self.memory = store::load(&crate::update::memory_file());
        let was = self.memory.clone();
        if self.memory.begin(Version::own()) {
            crate::install::updated();
        }
        if self.memory != was {
            let _ = store::save(&crate::update::memory_file(), &self.memory);
        }
        self.after(Tick::Clean, 45_000);
        self.after(Tick::Update, 60_000);
    }
    fn look_for_update(&mut self, asked: bool) {
        self.asked |= asked;
        if !self.st.update.busy() && !matches!(self.st.update, Stage::Ready(_)) {
            self.st.update = Stage::Looking;
            self.dirty |= topic::VIEW;
            crate::update::look(&self.link);
        }
    }
    fn answered(&mut self, a: Answer) {
        // Whoever asks may try one again that did not start before.
        let asked = std::mem::take(&mut self.asked);
        let own = Version::own();
        self.st.update = match a {
            Answer::Newest(r) if smooth_core::release::PERSONAL && r.version > own => Stage::Upstream(r.version),
            Answer::Newest(r) if self.memory.wants(own, &r) || asked && r.version > own => {
                crate::update::fetch(&self.link, r.clone());
                Stage::Fetching(self.release.insert(r).version)
            }
            Answer::Newest(_) | Answer::Nothing => Stage::Newest,
            Answer::Silence => {
                if self.st.cfg.general.updates {
                    self.later(Tick::Update, 30 * 60_000);
                }
                Stage::Silence
            }
        };
        self.dirty |= topic::VIEW;
    }
    /// The button in the settings.
    pub fn update_now(&mut self) {
        if matches!(self.st.update, Stage::Ready(_)) {
            self.swap();
        } else {
            self.look_for_update(true);
        }
    }
    /// The bar is gone for a moment while the versions change places. Nobody should have to see that.
    fn swap_when_away(&mut self) {
        if !matches!(self.st.update, Stage::Ready(_)) || !self.st.cfg.general.updates {
            return;
        }
        let idle = util::idle_seconds();
        let busy = self.game || !self.covered.is_empty() || self.shown.panel.is_some() || self.shown.menu.is_some() || self.st.timer.is_some();
        if idle < AWAY {
            self.after(Tick::Swap, (AWAY - idle) as u64 * 1000);
        } else if busy {
            self.after(Tick::Swap, 30_000);
        } else {
            self.swap();
        }
    }
    fn swap(&mut self) {
        if let Some(r) = self.release.clone() {
            self.st.update = Stage::Swapping;
            self.dirty |= topic::VIEW;
            crate::update::swap(&self.link, r, self.run.trial);
        }
    }

    // Settings and files.

    pub(crate) fn set_tint(&mut self, tint: f32) {
        let tint = tint.clamp(0.3, 0.95);
        if (self.st.cfg.look.tint - tint).abs() < 0.0001 { return; }
        self.st.cfg.look.tint = tint;
        self.st.pal = Palette::new(self.st.pal.dark, self.st.pal.accent, tint);
        self.unsaved.config = true;
        self.after(Tick::Save, 400);
        let mut refresh = false;
        for screen in &mut self.screens {
            refresh |= screen.retint(&self.st, self.motion).is_err();
        }
        if refresh { self.after(Tick::Restyle, 25); }
    }

    /// Change the settings and do whatever follows from the change.
    pub fn set(&mut self, f: impl FnOnce(&mut Config)) {
        let was = self.st.cfg.clone();
        f(&mut self.st.cfg);
        self.st.cfg.repair();
        if self.st.cfg.bar.locked && !was.bar.locked {
            // Locked, they stay exactly where they are.
            for s in &self.screens {
                if let Some(x) = s.pill() {
                    self.st.cfg.bar.locked_at.insert(s.m.place(), x);
                }
            }
            self.hold();
        }
        if was.bar.edge.upright() != self.st.cfg.bar.edge.upright() {
            // Those are places on a bar of another length.
            self.st.cfg.bar.locked_at.clear();
            self.hold();
        }
        let now = self.st.cfg.clone();
        if was == now {
            return;
        }
        self.unsaved.config = true;
        self.after(Tick::Save, 400);
        if was.general.typing_filters != now.general.typing_filters {
            self.save();
            crate::parts::restyle();
        }
        if was.look != now.look || was.general.language != now.general.language {
            if was.look.font != now.look.font {
                self.gfx.shared.set_family(&now.look.font);
            }
            // The windows of the parts read the settings themselves, so these have to be written first.
            let square = |c: &Config| crate::parts::square(&c.look);
            if was.look.theme != now.look.theme || square(&was) != square(&now) || was.general.language != now.general.language {
                self.save();
                crate::parts::restyle();
            }
            self.look();
            if was.look.glass != now.look.glass {
                self.wallpaper();
            }
            self.after(Tick::Restyle, 25);
        }
        if was.general.size != now.general.size || was.bar.edge != now.bar.edge || was.bar.all_screens != now.bar.all_screens {
            let open = self.shown.panel.clone();
            self.start_over();
            // Stay in the settings while trying things out.
            if let Some(p) = open {
                self.open(p.what, Some(p.monitor), None);
            }
        }
        let g = |c: &Config| {
            let g = &c.general;
            ((g.own_files, g.own_tasks, g.own_desktop, g.own_pictures, g.own_texts, g.smooth_snip, (g.settings_key, g.settings_chord, g.find_chord, g.clips_chord, g.snip_chord), g.touchpad_gestures), (g.find_key, g.record_key, g.run_window), g.replace_taskbar, g.win_key, g.alt_tab, g.media_keys, g.clips_key && c.feeds.clipboard, c.home.notifications, c.bar.reserve_space, c.bar.hide)
        };
        if was.keys != now.keys {
            self.take_keys();
        }
        if g(&was) != g(&now) {
            self.take_over();
            self.look_around();
        } else if was.bar.work_area_gap != now.bar.work_area_gap || was.bar.gap_around != now.bar.gap_around || was.bar.edge_gap != now.bar.edge_gap {
            self.reserve();
        }
        if was.bar.layout != now.bar.layout {
            self.take_keys();
            self.layout();
        }
        if !now.alerts.shots || !now.feeds.clipboard {
            self.drop_shot();
        }
        if was.weather.town != now.weather.town {
            self.st.weather = None;
            self.st.towns.clear();
            self.later(Tick::Weather, 0);
        }
        if was.feeds.calendars != now.feeds.calendars {
            self.st.events.clear();
            self.later(Tick::Calendars, 0);
        }
        if now.reads_notifications() != self.to.notes.is_some() {
            self.to.notes = now.reads_notifications().then(|| notify::start(self.link.post(Msg::Notes), file("dismissed.txt")));
            self.st.notes.clear();
            self.st.notes_denied = false;
        }
        self.mind_banners();
        if now.general.updates && !was.general.updates {
            self.later(Tick::Update, 0);
            self.after(Tick::Swap, 0);
        }
        if was.rates != now.rates {
            let _ = self.to.rates.send(os::refresh::Cmd::Forget);
            self.auto_rate();
        }
        if was.search != now.search {
            self.names();
        }
        if was.unplugged.quiet != now.unplugged.quiet {
            self.calm();
        }
        if was.unplugged.close && !now.unplugged.close && !self.run.trial && !self.run.hands_off {
            jobs::plugged();
        }
        if was.alerts.agents != now.alerts.agents {
            self.after(Tick::Agents, 0);
        }
        if was.feeds.github != now.feeds.github {
            self.st.github.clear();
            self.later(Tick::Github, 0);
        }
        if was.bar.pins != now.bar.pins || was.bar.hidden_apps != now.bar.hidden_apps {
            self.windows();
        }
        if was.search.hidden != now.search.hidden {
            self.refresh_search();
        }
        if was.bar.pins != now.bar.pins || was.bar.start_pins != now.bar.start_pins {
            crate::search::pins_changed(&mut self.st);
        }
        if (was.bar.order != now.bar.order || was.bar.disk != now.bar.disk) && now.bar.order.contains(&Island::Disk) {
            self.later(Tick::Stats, 0);
        }
        if (was.home.players, &was.home.player) != (now.home.players, &now.home.player) {
            *media::FIRST.lock().unwrap() = now.home.players.then(|| now.home.player.clone()).unwrap_or_default();
            let _ = self.to.media.send(media::Cmd::First);
        }
        if was.bar.icons != now.bar.icons || was.bar.magnify != now.bar.magnify || was.bar.icon_size != now.bar.icon_size {
            self.after(Tick::Restyle, 0);
        }
        self.dirty = topic::ALL;
    }

    pub fn save(&mut self) {
        let u = std::mem::take(&mut self.unsaved);
        let st = &self.st;
        let mut ok = true;
        if u.config {
            ok &= st.cfg.save(&file("config.toml")).is_ok();
        }
        if u.todos {
            ok &= store::save(&file("todos.json"), &st.todos).is_ok();
        }
        if u.own {
            ok &= store::save(&file("events.json"), &st.own).is_ok();
        }
        if u.stash {
            ok &= store::save(&file("stash.json"), &st.stash).is_ok();
        }
        if u.screen {
            ok &= store::save(&file("screen.json"), &st.screen).is_ok();
        }
        if !ok {
            // The disk may be full or busy; what is not written yet is not forgotten.
            self.unsaved = u;
            self.later(Tick::Save, 30_000);
        }
    }

    pub fn quit(&mut self) {
        self.quit = true;
    }
    fn leave(&mut self) {
        self.screen_time();
        self.save();
        self.calm = None;
        audio::stop_listening();
        keys::stop();
        os::touchpad::stop();
        tray::stop();
        self.screens.clear();
        if !self.run.trial && !self.st.permanent.active {
            crate::parts::give_folders();
            taskbar::give_back(Duration::from_secs(2));
        }
    }

    // For the parts of the program that live in other files.

    pub fn link_host(&self) -> isize {
        self.host
    }
    /// Whose keyboard it was before a panel took it, or 0.
    pub fn before(&self) -> isize {
        self.before
    }
}

/// Whether Smooth should step aside for a game.
/// While already stepped aside, keep hands off as long as a native Windows shell overlay (Start
/// menu, Search, Task View) holds foreground focus so a second `Win` press closes the native menu
/// instead of opening Smooth's bar and Start menu underneath it.
fn step_aside_game(enabled: bool, was_game: bool, covered: bool, front_is_game: bool, front_is_shell_overlay: bool) -> bool {
    enabled && (covered && front_is_game || was_game && front_is_shell_overlay)
}

/// Start the interface and stay in it until the end.
pub fn start(run: Run) -> Result<()> {
    unsafe { RoInitialize(RO_INIT_SINGLETHREADED)? };
    // Animations need it for as long as the thread runs.
    let _queue =
        unsafe { CreateDispatcherQueueController(DispatcherQueueOptions { dwSize: size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_STA })? };
    // For dragging things onto the bar.
    unsafe { windows::Win32::System::Ole::OleInitialize(None)? };
    util::mark("threads and dragging");
    App::new(run)?.main_loop();
    Ok(())
}

/// The player Windows tells of, shown or not.
#[derive(Default)]
struct Heard {
    track: Option<os::media::Track>,
    stay: Stay,
    /// The last window of each player.
    windows: HashMap<String, isize>,
    /// The hidden one another was already looked for.
    passed: String,
}
/// Whether a player stays in sight. Closing the window of a film ends it; music that goes on without a window
/// was sent to the background, and may be paused there.
#[derive(Default)]
struct Stay {
    app: String,
    alone: Option<Instant>,
    kept: bool,
}
impl Stay {
    fn shown(&mut self, app: &str, playing: bool, open: bool, now: Instant) -> bool {
        if self.app != app {
            *self = Stay { app: app.into(), ..Stay::default() };
        }
        if open {
            (self.alone, self.kept) = (None, false);
        } else if playing {
            self.alone.get_or_insert(now);
        } else if let Some(t) = self.alone.take() {
            // Players take a moment to fall silent after their window is gone.
            self.kept |= now.duration_since(t) > Duration::from_secs(5);
        }
        open || playing || self.kept
    }
}

fn active_levels(listening: bool, playing: bool, incoming: os::audio::Levels) -> Option<os::audio::Levels> {
    (listening && playing).then_some(incoming)
}

/// Whether what opened by pointing at it closes now that the pointer has left. Its menu lies beside it: whoever goes there
/// has not left.
fn left_alone(soft: bool, menu: bool) -> bool {
    soft && !menu
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_card_stays_while_its_menu_is_open() {
        assert!(left_alone(true, false));
        assert!(!left_alone(true, true));
        // What was opened with a click never goes because the pointer left.
        assert!(!left_alone(false, false) && !left_alone(false, true));
    }

    #[test]
    fn a_player_goes_with_its_window() {
        let (t, s) = (Instant::now(), Duration::from_secs(1));
        let mut a = Stay::default();
        assert!(a.shown("film", true, true, t) && a.shown("film", false, true, t));
        // Closed while paused, and closed while playing.
        assert!(!a.shown("film", false, false, t));
        assert!(a.shown("film", true, true, t) && a.shown("film", true, false, t) && !a.shown("film", false, false, t + s));
        // Music in the background can be paused and played on.
        assert!(a.shown("music", true, false, t) && a.shown("music", false, false, t + s * 60) && a.shown("music", false, false, t + s * 90));
        assert!(a.shown("music", true, false, t + s * 91) && a.shown("music", false, false, t + s * 92));
        assert!(a.shown("music", false, true, t) && !a.shown("music", false, false, t));
    }
    #[test]
    fn step_aside_survives_native_start_menu_until_focus_leaves() {
        // Enter game mode when a fullscreen game covers a screen.
        assert!(step_aside_game(true, false, true, true, false));
        // Native Start opens over a borderless fullscreen game (still covered) -> stay stepped aside.
        assert!(step_aside_game(true, true, true, false, true));
        // Native Start opens after an exclusive fullscreen game minimizes (not covered) -> stay stepped aside.
        assert!(step_aside_game(true, true, false, false, true));
        // Focus leaves native Start for the desktop or a regular app -> exit game mode.
        assert!(!step_aside_game(true, true, false, false, false));
        assert!(!step_aside_game(true, true, true, false, false));
        // Native Start opened outside a game (or over a non-game fullscreen video) -> never enter game mode.
        assert!(!step_aside_game(true, false, false, false, true));
        assert!(!step_aside_game(true, false, true, false, true));
        // Disabling the setting exits game mode immediately even while native Start is open.
        assert!(!step_aside_game(false, true, true, true, false));
        assert!(!step_aside_game(false, true, true, false, true));
    }
    #[test]
    fn stale_levels_after_pause_are_ignored() {
        let live = [[0.1, 0.2, 0.3, 0.4, 0.5]; 2];
        assert_eq!(active_levels(true, true, live), Some(live));
        assert_eq!(active_levels(false, false, live), None);
        assert_eq!(active_levels(true, false, live), None);
        assert_eq!(active_levels(false, true, live), None);
    }
    fn bat(percent: u8, charging: bool, plugged: bool, saver: bool, minutes: Option<u32>) -> power::Battery {
        power::Battery { percent, charging, plugged, saver, minutes }
    }

    #[test]
    fn power_source_changed_tracks_ac_saver_and_presence() {
        let dc = Some(bat(80, false, false, false, Some(240)));
        let ac = Some(bat(80, false, true, false, Some(240)));
        assert!(power_source_changed(dc, ac));
        assert!(power_source_changed(ac, dc));

        let dc_saver = Some(bat(80, false, false, true, Some(240)));
        assert!(power_source_changed(dc, dc_saver));
        assert!(power_source_changed(dc_saver, dc));

        assert!(power_source_changed(None, dc));
        assert!(power_source_changed(dc, None));
    }

    #[test]
    fn power_source_changed_ignores_level_charging_or_none() {
        let base = Some(bat(80, false, false, false, Some(240)));
        assert!(!power_source_changed(base, Some(bat(79, false, false, false, Some(240)))));
        assert!(!power_source_changed(base, Some(bat(80, false, false, false, Some(230)))));
        assert!(!power_source_changed(base, Some(bat(80, true, false, false, Some(240)))));
        assert!(!power_source_changed(base, Some(bat(81, true, false, false, None))));
        assert!(!power_source_changed(None, None));
    }
}
