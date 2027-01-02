//! Settings. Each page is a list of rows; every change applies at once.
use crate::install::{Helper, Reach};
use super::welcome::mark;
use crate::state::*;
use crate::ui::*;
use smooth_core::config::*;
use smooth_core::i18n::{english, own, tr};
use smooth_core::search::mentions;
use smooth_core::{rect, Rect};
use std::rc::Rc;

pub const W: f32 = 880.0;
pub const H: f32 = 620.0;
const NAV: f32 = 216.0;
const ROW_PAD: f32 = 16.0;
const CTL_PAD: f32 = 8.0;
const ROW_RADIUS: f32 = 14.0;

fn page(p: Page) -> (char, &'static str) {
    match p {
        Page::General => (g::SETTINGS, tr("General")),
        Page::Look => (g::BRUSH, tr("Appearance")),
        Page::Bar => (g::APPS, tr("Bar")),
        Page::Home => (g::HOME, tr("Home panel")),
        Page::Search => (g::SEARCH, tr("Start and search")),
        Page::Alerts => (g::BELL, tr("Notifications")),
        Page::Keys => (g::KEYBOARD, tr("Shortcuts")),
        Page::Feeds => (g::GLOBE, tr("Weather and accounts")),
        Page::Privacy => (g::SHIELD, tr("Privacy")),
        Page::About => (g::INFO, tr("About")),
    }
}

pub fn draw(ui: &mut Ui, p: Page) {
    let c = ui.c;
    let mut a = ui.p.area();
    let mut nav = a.cut_left(NAV).inset(12.0, 14.0);
    let mut top = nav.cut_top(46.0);
    top.cut_left(8.0);
    mark(ui, top.cut_left(22.0).center(20.0, 20.0));
    top.cut_left(10.0);
    ui.text(smooth_core::APP, top, 15.0, 600, c.text);
    nav.cut_top(2.0);
    ui.field(nav.cut_top(34.0), Field::Find, tr("Find a setting"), Some(g::SEARCH), 13.0);
    nav.cut_top(8.0);
    let finding = finding(ui.st);
    let step = (nav.h / Page::ALL.len() as f32).min(40.0);
    for x in Page::ALL {
        let r = nav.cut_top(step).inset(0.0, 2.0);
        let on = x == p && !finding;
        let (gl, name) = page(x);
        if on {
            ui.out.ring = Some((r, 12.0));
        }
        ui.spot(r, name, 12.0, Act::Open(What::Settings(x))).role = Role::Radio(on);
        let mut q = r.inset(11.0, 0.0);
        ui.p.icon(gl, q.cut_left(18.0), 15.0, if on { c.accent } else { c.dim });
        q.cut_left(11.0);
        ui.text(name, q, 13.0, if on { 600 } else { 400 }, c.text);
    }
    ui.p.fill(rect(a.x, a.y + 16.0, 1.0, a.h - 32.0), 0.0, c.line);
    let mut a = a.inset(26.0, 16.0);
    let mut head = a.cut_top(42.0);
    ui.icon_button(head.cut_right(34.0).center(32.0, 32.0), g::CLOSE, tr("Close"), Act::Close);
    ui.text(if finding { tr("Find a setting") } else { page(p).1 }, head, 20.0, 600, c.text);
    a.cut_top(8.0);
    a.cut_bottom(8.0);
    // Measure the page by laying it out without painting.
    let h = {
        let mut l = List { ui, a: rect(0.0, 0.0, a.w, 1e5), dry: true, viewport: None, clipped: false, find: None };
        l.fill(p);
        1e5 - l.a.h
    };
    if finding && h == 0.0 {
        return ui.empty(a, g::SEARCH, tr("Nothing found"), ui.st.draft(Field::Find));
    }
    ui.out.body = Some((a, h + 12.0));
}

pub fn body(ui: &mut Ui, p: Page) {
    body_in_view(ui, p, None);
}

pub(super) fn body_in_view(ui: &mut Ui, p: Page, viewport: Option<(f32, f32)>) {
    let a = ui.p.area();
    let mut list = List { ui, a, dry: false, viewport, clipped: false, find: None };
    list.fill(p);
    list.finish_row();
}

/// Whether something is looked for, instead of a page being shown.
pub fn finding(st: &State) -> bool {
    !st.draft(Field::Find).trim().is_empty()
}

struct List<'u, 'a, 'p> {
    ui: &'u mut Ui<'a, 'p>,
    a: Rect,
    dry: bool,
    viewport: Option<(f32, f32)>,
    clipped: bool,
    /// Set while only the rows are wanted that have to do with what is looked for.
    find: Option<Find>,
}
struct Find {
    page: Page,
    /// Its name stands above its first row already.
    named: bool,
    section: String,
}

type Pick<'x> = (&'x str, bool, Change);

impl List<'_, '_, '_> {
    fn finish_row(&mut self) {
        if std::mem::take(&mut self.clipped) { self.ui.p.unclip(); }
    }
    /// The rows of a page, or those of all pages that have to do with what is looked for.
    fn fill(&mut self, p: Page) {
        if !finding(self.ui.st) {
            return rows(self, p);
        }
        for p in Page::ALL {
            self.find = Some(Find { page: p, named: false, section: String::new() });
            rows(self, p);
        }
    }
    /// Whether this row has to do with what is looked for. Above the first one of a page goes the name of the page.
    fn wanted(&mut self, title: &str, sub: &str) -> bool {
        let Some(f) = &mut self.find else { return true };
        let (q, texts) = (self.ui.st.draft(Field::Find), [title, sub, &f.section, page(f.page).1]);
        // Those who read about a setting in English find it in every language.
        if !mentions(q, &texts) && !mentions(q, &texts.map(|t| english(t).unwrap_or(t))) {
            return false;
        }
        let p = f.page;
        if !std::mem::replace(&mut f.named, true) {
            self.a.cut_top(8.0);
            let r = self.a.cut_top(28.0);
            if !self.dry {
                let (name, c) = (page(p).1, self.ui.c);
                let w = self.ui.p.measure(name, 12.5, 600) + 30.0;
                let r = rect(r.x - 4.0, r.y, w, r.h);
                self.ui.spot(r, name, 9.0, Act::Open(What::Settings(p)));
                self.ui.text(name, r.inset(8.0, 0.0), 12.5, 600, c.dim);
                self.ui.p.icon(g::RIGHT, rect(r.right() - 20.0, r.y, 12.0, r.h), 9.0, c.dim);
            }
        }
        true
    }
    fn section(&mut self, s: &str) {
        self.finish_row();
        if let Some(f) = &mut self.find {
            f.section = s.into();
            return;
        }
        self.a.cut_top(8.0);
        let r = self.a.cut_top(28.0);
        if !self.dry {
            self.ui.text(s, r.inset(4.0, 0.0), 12.5, 600, self.ui.c.dim);
        }
    }
    /// Inline controls use the padded content area, flush-aligned near the right edge of the card.
    fn row(&mut self, title: &str, sub: &str, ctl: f32) -> Option<Rect> {
        self.card(title, sub, ctl).map(|r| rect(r.x + ROW_PAD, r.y, (r.w - ROW_PAD - CTL_PAD).max(0.0), r.h))
    }
    fn card(&mut self, title: &str, sub: &str, ctl: f32) -> Option<Rect> {
        self.finish_row();
        if !self.wanted(title, sub) {
            return None;
        }
        // Away from its page a row says where it belongs: there is music in the pill, and in the home panel.
        let section = self.find.as_ref().filter(|_| sub.is_empty()).map(|f| f.section.clone());
        let sub = section.as_deref().unwrap_or(sub);
        let r = self.a.cut_top(if sub.is_empty() { 50.0 } else { 62.0 }).inset(0.0, 3.0);
        if self.dry {
            return None;
        }
        let c = self.ui.c;
        // Preserve the row's controls for keyboard navigation while omitting
        // clipped fragments of buttons at the bottom of the viewport.
        if self.viewport.is_some_and(|(top, bottom)| r.y < top || r.bottom() > bottom) {
            self.ui.p.clip(rect(0.0, 0.0, 0.0, 0.0));
            self.clipped = true;
        }
        self.ui.p.fill(r, ROW_RADIUS, c.card);
        let q = rect(r.x + ROW_PAD, r.y, (r.w - ROW_PAD - CTL_PAD).max(0.0), r.h);
        let w = q.w - ctl - 14.0;
        if sub.is_empty() {
            self.ui.text(title, rect(q.x, q.y, w, q.h), 13.5, 400, c.text);
        } else {
            self.ui.text(title, rect(q.x, q.y + 9.0, w, 20.0), 13.5, 400, c.text);
            self.ui.text(sub, rect(q.x, q.y + 29.0, w, 18.0), 12.0, 400, c.faint);
        }
        Some(r)
    }
    fn toggle(&mut self, title: &str, sub: &str, on: bool, f: fn(&mut Config)) {
        self.switch(title, sub, on, Act::Set(Rc::new(f)));
    }
    fn switch(&mut self, title: &str, sub: &str, on: bool, act: Act) {
        if let Some(r) = self.card(title, sub, 44.0) {
            self.ui.toggle(r, CTL_PAD, ROW_RADIUS, on, title, act);
        }
    }
    fn pick(&mut self, title: &str, sub: &str, items: &[Pick]) {
        self.choose(title, sub, &items.iter().map(|(l, on, f)| (l.to_string(), *on, Act::Set(f.clone()))).collect::<Vec<_>>());
    }
    fn choose(&mut self, title: &str, sub: &str, items: &[(String, bool, Act)]) {
        let w = items.iter().map(|i| self.ui.p.measure(&i.0, 12.5, 600)).fold(0.0, f32::max) + 26.0;
        let w = (w * items.len() as f32).min((self.a.w - 2.0 * ROW_PAD) * 0.62);
        let Some(q) = self.row(title, sub, w) else { return };
        let r = rect(q.right() - w, q.cy() - 17.0, w, 34.0);
        let from = self.ui.out.spots.len();
        self.ui.segments(r, items);
        // Whoever cannot see the row hears which one it is.
        self.ui.out.spots[from..].iter_mut().for_each(|s| s.detail = title.into());
    }
    /// A choice among many, which opens as a menu under the pointer. As wide as what is chosen.
    fn select(&mut self, title: &str, sub: &str, label: &str, menu: Menu) {
        let text = self.ui.p.measure(label, 13.0, 600).ceil() + 1.0;
        let w = (text + 46.0).min((self.a.w - 2.0 * ROW_PAD) * 0.5);
        let Some(q) = self.row(title, sub, w) else { return };
        let r = rect(q.right() - w, q.cy() - 16.0, w, 32.0);
        self.ui.p.fill(r, 14.0, self.ui.c.track);
        self.ui.text(label, rect(r.x + 14.0, r.y, w - 46.0, r.h), 13.0, 600, self.ui.c.text);
        self.ui.p.icon(g::DOWN, rect(r.right() - 26.0, r.y, 12.0, r.h), 12.0, self.ui.c.dim);
        self.ui.spot(r, label, 14.0, Act::Open(What::Menu(menu))).detail = title.into();
    }
    fn button(&mut self, title: &str, sub: &str, label: &str, act: Act) {
        let w = self.ui.p.measure(label, 13.0, 600) + 32.0;
        if let Some(q) = self.row(title, sub, w) {
            self.ui.button(rect(q.right() - w, q.cy() - 16.0, w, 32.0), None, label, Kind::Normal, act).detail =
                [title, sub].iter().filter(|s| !s.is_empty()).map(|s| s.to_string()).collect::<Vec<_>>().join(", ");
        }
    }
    /// What keys of the user open, the keys, and a way to be rid of them.
    fn own_key(&mut self, open: &str, keys: &str) {
        let st = self.ui.st;
        let now = st.recording.as_ref().filter(|r| r.open == open);
        let name = crate::hotkeys::name(st, open);
        let sub = match now {
            Some(r) if !r.problem.is_empty() => own(r.problem).to_string(),
            Some(_) => own("Press the keys together. Esc stops").to_string(),
            None if open.contains(":\\") => open.to_string(),
            None => own("Opens it, or switches to it").to_string(),
        };
        let label = if now.is_some() { own("Press keys…").to_string() } else { keys.replace('+', " + ") };
        let w = self.ui.p.measure(&label, 13.0, 600) + 32.0;
        let gone = if keys.is_empty() { 0.0 } else { 38.0 };
        let Some(q) = self.row(&name, &sub, w + gone) else { return };
        let right = q.right();
        let kind = if now.is_some() { Kind::Primary } else { Kind::Normal };
        self.ui.button(rect(right - gone - w, q.cy() - 16.0, w, 32.0), None, &label, kind, Act::OwnKey(open.into())).detail = format!("{name}, {sub}");
        if gone > 0.0 {
            self.ui.icon_button(rect(right - 32.0, q.cy() - 16.0, 32.0, 32.0), g::DELETE, tr("Remove"), Act::OwnKeyGone(open.into()));
        }
    }
    fn field(&mut self, title: &str, sub: &str, f: Field, hint: &str) {
        let w = (self.a.w - 2.0 * ROW_PAD) * if f == Field::ClockFormat { 0.47 } else { 0.36 };
        if let Some(q) = self.row(title, sub, w) {
            self.ui.field(rect(q.right() - w, q.cy() - 17.0, w, 34.0), f, hint, None, 13.0);
            if let Some(s) = self.ui.out.spots.last_mut() {
                s.detail = title.into();
            }
        }
    }
    /// The clock as it will be, in a pill like the one on the bar.
    fn clock(&mut self, format: &str) {
        if self.find.is_some() {
            return;
        }
        let st = self.ui.st;
        let format = match format {
            "" => match (st.h24(), st.cfg.general.show_seconds) {
                (true, false) => "ddd d HH:nn",
                (true, true) => "ddd d HH:nn:ss",
                (false, false) => "ddd d h:nn tt",
                (false, true) => "ddd d h:nn:ss tt",
            },
            f => f,
        };
        let w = super::bar::custom_clock(st, self.ui.p.shared(), None, format, rect(0.0, 0.0, 4000.0, 36.0));
        let pill = (w + 36.0).min((self.a.w - 2.0 * ROW_PAD) * 0.72);
        let Some(q) = self.row(tr("Preview"), "", pill) else { return };
        let r = rect(q.right() - pill, q.cy() - 15.0, pill, 30.0);
        let c = self.ui.c;
        self.ui.p.fill(r, 15.0, c.track);
        self.ui.p.stroke(r, 15.0, 1.0, c.line);
        super::bar::custom_clock(st, self.ui.p.shared(), Some(self.ui), format, r.inset(18.0, 0.0));
    }
    fn gap_slider(&mut self, title: &str, gap: u8, action: Slide) {
        let Some(mut q) = self.row(title, "", 224.0) else { return; };
        let value = q.cut_right(52.0);
        q.cut_right(12.0);
        let slider = rect(q.right() - 152.0, q.cy() - 14.0, 152.0, 28.0);
        self.ui.slider(slider, f32::from(gap) / f32::from(Bar::GAP_MAX), None, title, action);
        let pixels = (f32::from(gap) * self.ui.p.scale).round() as u32;
        self.ui.right(&format!("{pixels} px"), value, 12.5, 400, self.ui.c.text);
    }

    fn note(&mut self, s: &str) {
        self.finish_row();
        if self.find.is_some() {
            return;
        }
        let w = self.a.w - 8.0;
        let h = self.ui.p.shared().measure(s, 12.5, 400, Some(w)).1;
        let r = self.a.cut_top(h + 12.0);
        if !self.dry {
            self.ui.para(s, rect(r.x + 4.0, r.y + 4.0, w, h), 12.5, self.ui.c.dim);
        }
    }
}

macro_rules! picks {
    ($cur:expr, $a:ident . $b:ident; $($label:expr => $val:expr),+ $(,)?) => {
        &[$(($label, $cur == $val, Rc::new(|c: &mut Config| c.$a.$b = $val) as Change)),+]
    };
}

pub fn island_name(i: Island) -> &'static str {
    match i {
        Island::Status => tr("Clock and status"),
        Island::Tray => tr("Tray icons"),
        Island::Pill => tr("Pill"),
        Island::Apps => tr("Apps"),
        Island::Memory => tr("Memory"),
        Island::Cpu => tr("Processor"),
        Island::Disk => tr("Disks"),
        Island::Network => tr("Network"),
        Island::Gpu => own("Graphics card"),
        Island::Github => "GitHub",
        Island::ScreenTime => tr("Screen time"),
        Island::Wallpaper => tr("Wallpaper"),
        Island::ShowDesktop => tr("Show desktop"),
    }
}

fn rows(l: &mut List, p: Page) {
    let st = l.ui.st;
    let cfg = &st.cfg;
    match p {
        Page::General => {
            let p = st.permanent;
            if p.asks() {
                l.section(tr("One more step"));
                l.note(if p.on {
                    tr("SmoothRust takes over at your next sign-in.")
                } else {
                    tr("SmoothRust Shell is off. Windows Explorer comes back with the next sign-in.")
                });
                l.button(tr("Restart"), tr("Save your work first"), tr("Restart now"), Act::Session(Session::Restart));
                l.button(tr("Sign out"), tr("Save your work first"), tr("Sign out now"), Act::Session(Session::SignOut));
                l.button(tr("Keep working"), "", tr("Later"), Act::PermanentLater);
            }
            l.section(tr("Basics"));
            let label = smooth_core::i18n::find(&cfg.general.language).map_or(tr("Auto"), |l| l.name());
            l.select(tr("Language"), "", label, Menu::Language);
            l.field(tr("What to call you"), "", Field::Name, st.user.split(' ').next().unwrap_or(""));
            l.toggle(tr("Account picture"), tr("Shown in Start instead of the first letter"), cfg.general.account_picture, |c| c.general.account_picture ^= true);
            l.pick(tr("Size"), "", picks!(cfg.general.size, general.size; tr("Small") => Size::Small, tr("Normal") => Size::Normal, tr("Large") => Size::Large, tr("Larger") => Size::Larger));
            l.pick(tr("Clock"), "", picks!(cfg.general.clock, general.clock; tr("Automatic") => Clock::Auto, tr("24 h") => Clock::H24, tr("12 h") => Clock::H12));
            l.toggle(tr("Show seconds"), "", cfg.general.show_seconds, |c| c.general.show_seconds ^= true);
            l.toggle(tr("Use the same style for date and time"), "", cfg.general.uniform_clock_style, |c| c.general.uniform_clock_style ^= true);
            let format = smooth_core::bar_clock::pattern(st.draft(Field::ClockFormat));
            l.field(tr("Custom format"), tr("Leave blank to use the clock settings above."), Field::ClockFormat, "ddd d mmm yyyy | HH:nn");
            l.clock(format);
            l.note(tr("d day, m month, y year, H hour, n minute, s second. Example: dd.mm.yyyy HH:nn:ss"));
            l.toggle(tr("Week starts on Monday"), "", cfg.general.week_starts_monday, |c| c.general.week_starts_monday ^= true);
            l.section(own("Screen recorder"));
            l.pick(own("Frames per second"), own("60 is smoother, 30 makes files half the size"), picks!(cfg.record.fps, record.fps; "30" => 30, "60" => 60));
            l.toggle(own("Record the sound"), own("What the computer plays"), cfg.record.sound, |c| c.record.sound ^= true);
            l.toggle(own("Record the microphone"), own("Your voice, and what is heard around you"), cfg.record.microphone, |c| c.record.microphone ^= true);
            l.section("Windows");
            if !p.fixed() {
                l.switch(tr("Start with Windows"), "", st.autostart, Act::Autostart(!st.autostart));
            }
            if p.fixed() {
                // The shell runs from a place of its own.
            } else if st.installed {
                l.button(tr("SmoothRust is installed"), &crate::install::home().to_string_lossy(), tr("Uninstall"), Act::Install(false));
            } else {
                l.button(tr("Install SmoothRust"), tr("Copies it to your programs and adds it to Start and to Installed apps"), tr("Install"), Act::Install(true));
            }
            l.switch(tr("SmoothRust Shell"), if p.busy { tr("Windows asks for permission") } else { tr("Stops Explorer at sign-in to save RAM and CPU") }, p.on, Act::Permanent(!p.on));
            if p.active && p.trial {
                l.button(own("Keep SmoothRust Shell"), own("Not decided yet: Explorer comes back at your next sign-in"), own("Keep it"), Act::PermanentKeep);
            }
            if p.fixed() {
                l.note(&format!("{} {}.", own("To bring Windows Explorer back at any moment, also when nothing else reacts, press"), crate::safety::KEYS));
                l.note(tr("To recover Explorer, hold left Shift + left Ctrl at sign-in, or run rollback.bat from the Smooth folder in Program Files."));
            }
            if !p.fixed() {
            l.toggle(tr("Replace the taskbar"), tr("The Windows taskbar hides while this runs"), cfg.general.replace_taskbar, |c| c.general.replace_taskbar ^= true);
            l.toggle(tr("Replace Start"), "", cfg.general.win_key, |c| c.general.win_key ^= true);
            if !cfg.general.replace_taskbar {
                l.note(tr("The bar is off. To get back here, start SmoothRust once more."));
            }
            l.toggle(tr("Replace File Explorer"), tr("Folders and Win+E open the built-in file manager"), cfg.general.own_files, |c| c.general.own_files ^= true);
            }
            if st.general().own_files {
                l.pick(tr("Typing in a folder"), "", picks!(cfg.general.typing_filters, general.typing_filters; tr("Jumps to the name") => false, tr("Filters the folder") => true));
            }
            {
                use crate::parts::Space;
                let now = crate::parts::space();
                let sub = match now {
                    Space::Both => tr("A tap keeps it open, holding shows it until you let go"),
                    Space::Hold => tr("It closes when you let go"),
                    Space::Press => tr("Press again to close it"),
                };
                let items = [(tr("Both"), Space::Both), (tr("Hold"), Space::Hold), (tr("Press"), Space::Press)].map(|(t, s)| (t.to_string(), s == now, Act::Space(s)));
                l.choose(tr("Preview with Space"), sub, &items);
            }
            l.switch(tr("Open archives here"), tr("Browse ZIP files as folders"), st.own_zip, Act::OwnZip(!st.own_zip));
            if !p.fixed() {
            let (helper, reach) = (st.helper, Reach::now(cfg.general.own_tasks, st.helper));
            let sub = match reach {
                _ if helper == Helper::Busy => own("Windows is asking for permission…"),
                Reach::Off => own("Windows' own opens"),
                Reach::Keys => own("Ours opens with Ctrl+Shift+Esc and from Start"),
                Reach::Everywhere => own("Ours opens, also with Ctrl+Alt+Del"),
            };
            let ways = [(own("Off"), Reach::Off), (own("Shortcut"), Reach::Keys), (own("Everywhere"), Reach::Everywhere)];
            l.choose(tr("Replace Task Manager"), sub, &ways.map(|(name, r)| (name.to_string(), r == reach, Act::TasksReach(r))));
            if reach == Reach::Off && helper.there() {
                l.button(own("The helper is still there"), own("Windows asks for permission to remove it"), tr("Remove"), Act::Helper(false));
            } else if helper == Helper::Older {
                l.button(own("The helper is from another version"), own("It keeps working. Windows asks for permission to update it"), own("Update"), Act::Helper(true));
            }
            l.toggle(tr("Our menu on the desktop"), tr("A right click and Ctrl+V on the desktop work as in the built-in file manager"), cfg.general.own_desktop, |c| c.general.own_desktop ^= true);
            }
            l.toggle(own("Open pictures here"), own("Pictures in the file manager open in the built-in viewer"), cfg.general.own_pictures, |c| c.general.own_pictures ^= true);
            l.toggle(own("Open texts here"), own("Plain texts in the file manager open in the built-in editor"), cfg.general.own_texts, |c| c.general.own_texts ^= true);
            l.toggle(own("Open terminals here"), own("Command Prompt and PowerShell in the right-click menus open in Smooth Terminal"), cfg.general.own_terminal, |c| c.general.own_terminal ^= true);
            l.toggle(own("Play films and music here"), own("Those in the file manager open in the built-in player"), cfg.general.own_media, |c| c.general.own_media ^= true);
            if p.fixed() || cfg.general.own_tasks {
                let other = !cfg.general.tasks_exe.is_empty();
                let name = if other { smooth_platform::util::file_stem(&cfg.general.tasks_exe) } else { tr("Choose").into() };
                let items = [(tr("Built-in").to_string(), !other, Act::Set(Rc::new(|c| c.general.tasks_exe.clear()))), (name, other, Act::ChooseTasks)];
                l.choose(tr("Task Manager"), tr("Which one opens with Ctrl+Shift+Esc and from everywhere else"), &items);
            }
            l.toggle(tr("Step aside for games"), tr("Hide the bar in full-screen games"), cfg.games.step_aside, |c| c.games.step_aside ^= true);
            l.pick(own("Quieter minimized apps"), own("They get less processor time"), picks!(cfg.unplugged.quiet, unplugged.quiet; own("Off") => QuietApps::Off, tr("On battery") => QuietApps::Battery, own("Always") => QuietApps::Always));
            if st.battery.is_some() {
                l.section(own("Apps on battery"));
                l.toggle(own("Close apps when unplugged"), own("They open again when you plug in"), cfg.unplugged.close, |c| c.unplugged.close ^= true);
                if cfg.unplugged.close {
                    for exe in &cfg.unplugged.apps {
                        let k = exe.clone();
                        l.button(&st.app_name(exe), own("Closes when unplugged"), tr("Remove"), Act::Set(Rc::new(move |c| c.unplugged.apps.retain(|x| *x != k))));
                    }
                    l.select(own("Add an app"), own("It has to be running to show up here"), own("Choose"), Menu::Unplugged);
                }
                l.section(own("Refresh rate of the laptop screen"));
                l.toggle(own("Follow the charger"), own("Changes when it is connected or removed"), cfg.rates.auto, |c| c.rates.auto ^= true);
                if cfg.rates.auto {
                    l.pick(tr("On battery"), "", picks!(cfg.rates.battery, rates.battery; "60 Hz" => 60, "120 Hz" => 120, own("Highest") => 0));
                    l.pick(tr("Plugged in"), "", picks!(cfg.rates.plugged, rates.plugged; "60 Hz" => 60, "120 Hz" => 120, own("Highest") => 0));
                }
            }
            l.section(tr("Default settings"));
            l.button(tr("Restore default settings"), tr("Your pins, folders, name, places and accounts stay"), if st.restoring { tr("Click again to restore") } else { tr("Restore") }, Act::Restore);
        }
        Page::Look => {
            l.section(tr("Glass"));
            l.pick(tr("Theme"), "", picks!(cfg.look.theme, look.theme; tr("Dark") => Theme::Dark, tr("Light") => Theme::Light, tr("Like Windows") => Theme::Auto));
            l.pick(
                tr("Background"),
                "",
                picks!(cfg.look.glass, look.glass; tr("Live") => Glass::Live, tr("Wallpaper") => Glass::Wallpaper, tr("Solid") => Glass::Solid),
            );
            if let Some(q) = l.row(tr("Tint"), "", 230.0) {
                let r = rect(q.right() - 220.0, q.cy() - 15.0, 220.0, 30.0);
                l.ui.slider(r, (cfg.look.tint - 0.3) / 0.65, None, tr("Tint"), Slide::Tint);
            }
            if let Some(mut q) = l.row(tr("Round corners"), tr("Islands, buttons, panels and windows"), 230.0) {
                let value = q.cut_right(48.0);
                let r = rect(q.right() - 172.0, q.cy() - 15.0, 172.0, 30.0);
                l.ui.slider(r, cfg.look.corners / 100.0, None, tr("Round corners"), Slide::Corners);
                l.ui.right(&super::bar::percent(cfg.look.corners / 100.0), value, 12.5, 400, l.ui.c.text);
            }
            accent(l);
            l.field(tr("Typeface"), "", Field::Font, "Segoe UI");
            l.section(tr("Shadow"));
            let (s, on) = (cfg.look.shadow, cfg.look.shadow.on(st.permanent.active));
            l.toggle(tr("Shadow under the islands"), "", on, if on { |c| c.look.shadow.shown = Some(false) } else { |c| c.look.shadow.shown = Some(true) });
            if on {
                // From nothing to the most there is, with the usual one half way.
                for (name, at, slide) in [
                    (tr("Strength"), Shadow::share(s.strength, Shadow::STRENGTH), Slide::ShadowStrength),
                    (tr("Size"), Shadow::share(s.size, Shadow::SIZE), Slide::ShadowSize),
                    (tr("Distance"), Shadow::share(s.drop, Shadow::DROP), Slide::ShadowDrop),
                ] {
                    let Some(mut q) = l.row(name, "", 230.0) else { continue };
                    let value = q.cut_right(48.0);
                    l.ui.slider(rect(q.right() - 172.0, q.cy() - 15.0, 172.0, 30.0), at, None, name, slide);
                    l.ui.right(&super::bar::percent(at), value, 12.5, 400, l.ui.c.text);
                }
            }
            l.button(tr("Default shadow"), "", tr("Reset"), Act::Set(Rc::new(|c| c.look.shadow = Shadow::default())));
            l.section(tr("Motion"));
            l.pick(tr("Character"), "", picks!(cfg.look.style, look.style; tr("Springy") => MotionStyle::Springy, tr("Calm") => MotionStyle::Calm));
            l.pick(tr("Speed"), "", picks!(cfg.look.speed, look.speed; tr("Relaxed") => MotionSpeed::Relaxed, tr("Normal") => MotionSpeed::Normal, tr("Snappy") => MotionSpeed::Snappy));
            l.toggle(tr("Genie effect"), tr("Windows fly into the bar when they are minimised"), cfg.look.genie, |c| c.look.genie ^= true);
            l.toggle(tr("Scroll long titles"), "", cfg.look.marquee, |c| c.look.marquee ^= true);
            l.toggle(tr("Same width for every song"), "", cfg.look.steady_song, |c| c.look.steady_song ^= true);
            l.toggle(tr("Colour from the album cover"), "", cfg.look.album_colour, |c| c.look.album_colour ^= true);
            if !st.look.animations {
                l.note(tr("Animation effects are switched off in Windows, so everything appears at once here too."));
            }
        }
        Page::Bar => {
            l.section(tr("Position"));
            l.pick(tr("Start"), "", picks!(cfg.bar.start_far, bar.start_far; tr("Beside the pill") => false, tr("Opposite side") => true));
            l.pick(tr("Place on the screen"), "", picks!(cfg.bar.edge, bar.edge; tr("Bottom") => Edge::Bottom, tr("Top") => Edge::Top, tr("Left") => Edge::Left, tr("Right") => Edge::Right));
            l.toggle(tr("On every screen"), "", cfg.bar.all_screens, |c| c.bar.all_screens ^= true);
            if cfg.bar.all_screens {
                l.pick(
                    tr("Open apps"),
                    tr("On the bar of each screen"),
                    picks!(cfg.bar.apps_on, bar.apps_on; tr("All") => AppsOn::Everywhere, tr("All on main") => AppsOn::MainAndOwn, tr("Only its own") => AppsOn::Own),
                );
            }
            if cfg.bar.all_screens && st.places.len() > 1 {
                l.toggle(tr("Different islands on each screen"), tr("Choose them for each screen further down"), cfg.bar.per_screen, |c| c.bar.per_screen ^= true);
            }
            l.toggle(tr("Lock the islands"), tr("They keep their places and cannot be dragged"), cfg.bar.locked, |c| c.bar.locked ^= true);
            l.toggle(tr("Show the pill only during media playback"), "", cfg.bar.pill_only_playing, |c| c.bar.pill_only_playing ^= true);
            l.toggle(tr("Same height for all islands"), tr("Otherwise the pill is a little taller"), cfg.bar.same_height, |c| c.bar.same_height ^= true);
            if cfg.bar.edge.upright() {
                l.note(tr("Beside an upright bar panels always float."));
            } else {
                l.toggle(tr("Floating panels"), tr("Open panels without moving the icons on the bar"), cfg.bar.floating_panels, |c| c.bar.floating_panels ^= true);
                if !cfg.bar.floating_panels {
                    l.toggle(own("Start opens at its icon"), own("Otherwise it opens in the middle, where the greeting is"), cfg.bar.start_at_icon, |c| c.bar.start_at_icon ^= true);
                }
            }
            l.pick(
                tr("Hide by itself"),
                tr("Touch the screen edge to bring it back"),
                picks!(cfg.bar.hide, bar.hide; tr("Never") => Hide::Never, tr("When in the way") => Hide::Covered, tr("Always") => Hide::Always),
            );
            match cfg.bar.hide {
                Hide::Never => l.toggle(tr("Keep space for the bar"), if cfg.bar.edge.upright() { tr("Maximised windows end beside it") } else { tr("Maximised windows end above it") }, cfg.bar.reserve_space, |c| c.bar.reserve_space ^= true),
                Hide::Covered => l.note(tr("The bar leaves while a window reaches it. The pill still comes out for notifications, codes and the volume.")),
                Hide::Always => l.note(tr("The pill still comes out for notifications, codes and the volume.")),
            }
            let edge_label = match cfg.bar.edge {
                Edge::Bottom => tr("Gap below the bar"),
                Edge::Top => tr("Gap above the bar"),
                _ => tr("Gap beside the bar"),
            };
            l.gap_slider(edge_label, cfg.bar.edge_gap, Slide::EdgeGap);
            l.toggle(tr("Space around maximised windows"), tr("They keep the gap on every side of the screen"), cfg.bar.gap_around, |c| c.bar.gap_around ^= true);
            if cfg.bar.hide == Hide::Never && cfg.bar.reserve_space || cfg.bar.gap_around {
                l.gap_slider(tr("Gap between the bar and windows"), cfg.bar.work_area_gap, Slide::WorkAreaGap);
            }
            l.button(tr("Bar gaps"), "", tr("Reset"), Act::Set(Rc::new(|c| {
                let defaults = Bar::default();
                c.bar.edge_gap = defaults.edge_gap;
                c.bar.work_area_gap = defaults.work_area_gap;
            })));
            l.section(tr("Islands"));
            if !cfg.bar.locked {
                l.note(tr("Drag islands along the bar to arrange them."));
            }
            l.note(tr("Hold a file over empty bar space to show the desktop."));
            l.toggle(tr("Show all app tray icons"), tr("Extra icons stay in the tray overflow"), cfg.bar.all_tray_icons, |c| {
                c.bar.all_tray_icons ^= true;
                if c.bar.all_tray_icons && !c.bar.order.contains(&Island::Tray) {
                    let at = c.bar.order.iter().position(|i| *i == Island::Status).unwrap_or(c.bar.order.len());
                    c.bar.order.insert(at, Island::Tray);
                }
            });
            l.button(tr("Tray icons"), "", tr("Choose"), Act::Open(What::Quick(Quick::Tray)));
            for i in Island::ALL.iter().copied().filter(|i| !i.fixed() && *i != Island::Tray) {
                let on = cfg.bar.order.contains(&i);
                l.switch(island_name(i), "", on, Act::Set(Rc::new(move |c| if on { c.bar.order.retain(|x| *x != i) } else { c.bar.order.push(i) })));
            }
            if cfg.bar.all_screens && cfg.bar.per_screen && st.places.len() > 1 {
                let screens: Vec<String> = st.places.iter().map(|p| p.1.clone()).collect();
                for (n, (id, place)) in st.places.iter().enumerate() {
                    let name = tr("Screen {}").replace("{}", &(n + 1).to_string());
                    l.section(&if *id == st.main { format!("{name} · {}", tr("Main screen")) } else { name });
                    for i in cfg.bar.in_line() {
                        let on = st.shows_on(*id, i);
                        let (place, screens) = (place.clone(), screens.clone());
                        l.switch(island_name(i), "", on, Act::Set(Rc::new(move |c| c.bar.show_on(&place, i, !on, &screens))));
                    }
                }
                l.note(tr("The pill, the apps and the clock have to be on one of them."));
                l.section(tr("Islands"));
            }
            l.toggle(tr("Keyboard layout"), tr("Beside the clock. A click switches to the next one"), cfg.bar.layout, |c| c.bar.layout ^= true);
            l.pick(tr("Battery icon"), "", picks!(cfg.bar.battery, bar.battery; tr("Classic") => BatteryLook::Classic, tr("Ring") => BatteryLook::Ring, tr("Rounded") => BatteryLook::Rounded));
            l.section(tr("Island order"));
            l.note(tr("An island can stand with the others in the middle, or at either end of the screen."));
            let (first, last) = if cfg.bar.edge.upright() { (tr("Top"), tr("Bottom")) } else { (tr("Left"), tr("Right")) };
            let places = [(first, Stand::Start), (tr("Middle"), Stand::Row), (last, Stand::End)];
            let w = (places.iter().map(|p| l.ui.p.measure(p.0, 12.5, 600)).fold(0.0, f32::max) + 24.0).min(96.0) * 3.0;
            let line = cfg.bar.in_line();
            for (index, &island) in line.iter().enumerate() {
                let Some(row) = l.row(island_name(island), "", w + 88.0) else { continue; };
                let stand = cfg.bar.stand(island);
                let from = l.ui.out.spots.len();
                let choices = places.map(|(name, to)| (name.to_string(), to == stand, Act::Set(Rc::new(move |c: &mut Config| c.bar.set_stand(island, to)) as _)));
                l.ui.segments(rect(row.right() - 84.0 - w, row.cy() - 16.0, w, 32.0), &choices);
                l.ui.out.spots[from..].iter_mut().for_each(|s| s.detail = island_name(island).into());
                for (offset, glyph, label, step) in [
                    (70.0, g::UP, tr("Move left"), -1isize),
                    (32.0, g::DOWN, tr("Move right"), 1isize),
                ] {
                    let Some(&neighbor) = index.checked_add_signed(step).and_then(|i| line.get(i)).filter(|n| cfg.bar.stand(**n) == stand) else { continue; };
                    let r = rect(row.right() - offset, row.cy() - 15.0, 32.0, 30.0);
                    let act = Act::Set(Rc::new(move |c| c.bar.swap(island, neighbor)));
                    l.ui.button(r, Some(glyph), "", Kind::Normal, act).detail = format!("{} · {}", island_name(island), label);
                }
            }
            if cfg.bar.order.contains(&Island::Disk) {
                l.pick(tr("On the disk island"), "", picks!(cfg.bar.disk, bar.disk; tr("Free space") => DiskShows::Free, tr("Activity") => DiskShows::Activity));
            }
            l.section(tr("Apps"));
            l.toggle(tr("Middle-click to close an app"), tr("Closes all its windows instead of opening a new one"), cfg.bar.middle_click_closes, |c| c.bar.middle_click_closes ^= true);
            if let Some(q) = l.row(tr("App icon size"), "", 250.0) {
                let size = cfg.bar.icon_size;
                let slider = rect(q.right() - 198.0, q.cy() - 14.0, 132.0, 28.0);
                let range = Bar::ICON_SIZE_MAX - Bar::ICON_SIZE_MIN;
                l.ui.slider(slider, (size - Bar::ICON_SIZE_MIN) / range, None, tr("App icon size"), Slide::IconSize);
                let color = l.ui.c.text;
                l.ui.right(&format!("{} px", size as u32), rect(q.right() - 58.0, q.y, 58.0, q.h), 12.5, 400, color);
            }
            l.toggle(tr("Window previews"), tr("Point at an app to see its windows"), cfg.bar.previews, |c| c.bar.previews ^= true);
            if cfg.bar.previews {
                l.toggle(tr("Show the whole window"), tr("While you point at its preview"), cfg.bar.peek, |c| c.bar.peek ^= true);
            }
            l.toggle(tr("Volume of each app"), tr("Scroll over an app on the bar for its own volume, Ctrl + click mutes it"), cfg.bar.app_volume, |c| c.bar.app_volume ^= true);
            l.toggle(tr("Reverse the wheel for volume"), tr("Scroll down on the bar for louder"), cfg.bar.wheel_reversed, |c| c.bar.wheel_reversed ^= true);
            l.toggle(tr("Magnify icons"), "", cfg.bar.magnify, |c| c.bar.magnify ^= true);
            l.toggle(tr("Highlight icons while pointing"), "", cfg.bar.app_glow, |c| c.bar.app_glow ^= true);
            l.toggle(tr("Show names while pointing"), "", cfg.bar.labels, |c| c.bar.labels ^= true);
            for id in &cfg.bar.hidden_apps {
                let k = id.clone();
                l.button(&st.app_name(id), tr("Hidden from the bar"), tr("Show again"), Act::Set(Rc::new(move |c| c.bar.hidden_apps.retain(|x| *x != k))));
            }
        }
        Page::Home => {
            l.section(tr("What the pill opens"));
            l.toggle(tr("Music"), "", cfg.home.media, |c| c.home.media ^= true);
            l.toggle(tr("Timer and focus"), "", cfg.home.timer, |c| c.home.timer ^= true);
            l.toggle(tr("Stash"), tr("Remembers what you copied"), cfg.home.stash, |c| c.home.stash ^= true);
            l.toggle(tr("To do"), "", cfg.home.todo, |c| c.home.todo ^= true);
            l.toggle(tr("Notifications"), "", cfg.home.notifications, |c| c.home.notifications ^= true);
            l.toggle(tr("Calendar"), "", cfg.home.calendar, |c| c.home.calendar ^= true);
            l.section(tr("Music"));
            l.toggle(tr("Show in the pill"), "", cfg.home.media_pill, |c| c.home.media_pill ^= true);
            l.toggle(tr("Switch between players"), tr("Scroll over the pill for the next one, and pin the one that comes first"), cfg.home.players, |c| c.home.players ^= true);
            l.section(tr("Focus"));
            l.pick(tr("Length"), "", picks!(cfg.home.focus_minutes, home.focus_minutes; "15" => 15, "25" => 25, "45" => 45, "60" => 60, "90" => 90));
        }
        Page::Search => {
            l.section(tr("Search"));
            l.toggle(&format!("{} ({})", tr("Quick search"), st.chord(0)), "", cfg.general.find_key, |c| c.general.find_key ^= true);
            l.pick(
                tr("Search the web with"),
                "",
                picks!(cfg.search.engine, search.engine; "Google" => Engine::Google, "DuckDuckGo" => Engine::DuckDuckGo, "Bing" => Engine::Bing, "Brave" => Engine::Brave),
            );
            l.toggle(tr("Find files"), tr("Uses the index Windows already keeps"), cfg.search.files, |c| c.search.files ^= true);
            if cfg.search.files {
                l.toggle(own("Know every file"), own("Finds files on all drives. Takes about 70 MB of memory"), cfg.search.everywhere, |c| c.search.everywhere ^= true);
                l.note(own("Type “text:” and a few words to find files that say them, also in the file manager."));
                let there = !cfg.search.everything || smooth_platform::everything::runs();
                l.toggle(tr("Find them with Everything"), tr(if there { "For those who have this program: it knows every disk" } else { "Everything does not run, so Windows is asked" }), cfg.search.everything, |c| c.search.everything ^= true);
            }
            l.section(tr("Start"));
            l.toggle(tr("Show recent files"), "", cfg.search.recent, |c| c.search.recent ^= true);
            l.toggle(tr("Show all apps"), tr("Without them only the pinned ones; search still finds everything"), cfg.search.all_apps, |c| c.search.all_apps ^= true);
            l.section(own("Hidden apps"));
            let label = if st.hiding { own("Done") } else { own("Choose…") };
            l.button(own("Hide apps"), own("Start and search leave them out. They stay installed"), label, Act::ChooseHidden);
            if st.hiding {
                l.section(own("Shown in Start and search"));
            }
            for a in st.apps.iter().filter(|a| st.hiding || st.hides(&a.id)) {
                if st.hiding {
                    l.switch(&a.name, "", !st.hides(&a.id), Act::HideStart(a.id.clone(), !st.hides(&a.id)));
                } else {
                    l.button(&a.name, "", tr("Show again"), Act::HideStart(a.id.clone(), false));
                }
            }
            l.section(tr("Shortcuts in Start"));
            l.toggle(tr("File Explorer"), "", cfg.search.explorer, |c| c.search.explorer ^= true);
            l.toggle(tr("Downloads"), "", cfg.search.downloads, |c| c.search.downloads ^= true);
            l.toggle(tr("Documents"), "", cfg.search.documents, |c| c.search.documents ^= true);
            l.toggle(tr("Pictures"), "", cfg.search.pictures, |c| c.search.pictures ^= true);
            l.toggle(tr("Videos"), "", cfg.search.videos, |c| c.search.videos ^= true);
            l.section(tr("Good to know"));
            l.note(tr("Type a sum to calculate it, “timer 10” to start a timer, “yt”, “gh”, “wiki” or “maps” and a few words to search there."));
            l.note(tr("Put “app:”, “file:”, “folder:” or an ending such as “.pdf:” before the words to find only those."));
        }
        Page::Alerts => {
            l.section(tr("Notifications"));
            l.button(tr("Windows notifications"), tr("Manage banners for individual apps, including Snipping Tool"), tr("Open Windows settings"), Act::Url("ms-settings:notifications".into()));
            l.toggle(tr("Do not disturb"), tr("New ones wait quietly in the home panel"), cfg.alerts.do_not_disturb, |c| c.alerts.do_not_disturb ^= true);
            let a = (cfg.alerts.in_pill, cfg.alerts.in_pill && cfg.alerts.only_here);
            let sub = match a {
                (false, _) => own("In the pop-ups of Windows"),
                (_, false) => own("In the pill and in the pop-ups of Windows"),
                _ => own("In the pill. Calls and alarms still pop up"),
            };
            let ways = [("Windows", (false, false)), (own("Both"), (true, false)), (own("Pill"), (true, true))];
            l.choose(own("Show new ones"), sub, &ways.map(|(name, w)| (name.to_string(), a == w, Act::Set(Rc::new(move |c| (c.alerts.in_pill, c.alerts.only_here) = w)))));
            l.pick(tr("For how long"), "", picks!(cfg.alerts.seconds, alerts.seconds; tr("4 s") => 4, tr("6 s") => 6, tr("10 s") => 10, tr("20 s") => 20));
            l.toggle(tr("Offer login codes"), tr("A code from a message is one click from the clipboard"), cfg.alerts.codes, |c| c.alerts.codes ^= true);
            l.toggle(tr("Screenshots"), tr("They wait in the pill for a moment, to be dragged where you need them"), cfg.alerts.shots, |c| c.alerts.shots ^= true);
            l.toggle(own("Graphics card wakes on battery"), own("At most every five minutes"), cfg.alerts.gpu, |c| c.alerts.gpu ^= true);
            l.section("T3 Code");
            l.pick(
                tr("Agents"),
                if st.t3().is_some() { tr("The pill tells, a click opens the thread") } else { tr("T3 Code is not on this computer") },
                picks!(cfg.alerts.agents, alerts.agents; tr("Off") => Agents::Off, tr("When needed") => Agents::Needed, tr("Also when done") => Agents::All),
            );
            if !cfg.alerts.muted.is_empty() || st.notes_denied {
                l.section(tr("From other programs"));
            }
            for id in &cfg.alerts.muted {
                let k = id.clone();
                l.button(&st.app_name(id), tr("Muted"), tr("Unmute"), Act::Set(Rc::new(move |c| c.alerts.muted.retain(|x| *x != k))));
            }
            if st.notes_denied {
                l.button(tr("Windows is not sharing notifications"), tr("Allow access in Windows settings"), tr("Open settings"), Act::Url("ms-settings:privacy-notifications".into()));
            }
        }
        Page::Keys => {
            l.section(tr("Your own shortcuts"));
            for (i, name) in [tr("Quick search"), tr("Settings"), tr("What you copied"), tr("Screenshot")].into_iter().enumerate() {
                let keys = if st.rebinding == Some(i) { tr("Press the new keys…").to_string() } else { st.chord(i) };
                l.button(name, "", &keys, Act::Rebind(i));
            }
            l.note(tr("Click one and press the new keys. Backspace brings back the usual ones, Esc keeps what is there."));
            l.section(own("For your apps and folders"));
            let new = st.recording.iter().filter(|r| cfg.keys.own.iter().all(|k| k.open != r.open)).map(|r| (r.open.as_str(), ""));
            for (open, keys) in new.chain(cfg.keys.own.iter().map(|k| (k.open.as_str(), k.keys.as_str()))) {
                l.own_key(open, keys);
            }
            l.button(own("Add a folder"), "", own("Choose"), Act::OwnKeyFor(true));
            l.button(own("Add a file or program"), "", own("Choose"), Act::OwnKeyFor(false));
            l.note(own("For an app, right-click it in Start or on the bar and choose “Keyboard shortcut…”. Your shortcuts go before those inside a program, and rest while a game fills the screen."));
            l.section(tr("Taken over from Windows"));
            l.toggle(tr("Windows key"), tr("Start, Win+1–9, Win+A, Win+N, Win+B, Win+S"), cfg.general.win_key, |c| c.general.win_key ^= true);
            l.toggle("Alt+Tab", tr("Live window switcher; type to filter, Del closes"), cfg.general.alt_tab, |c| c.general.alt_tab ^= true);
            let gestures = cfg.general.touchpad_gestures.unwrap_or(st.permanent.active);
            l.toggle(
                tr("Touchpad gestures"),
                tr("3-finger & 4-finger swipes and taps for windows, desktop, search and panels"),
                gestures,
                if gestures { |c| c.general.touchpad_gestures = Some(false) } else { |c| c.general.touchpad_gestures = Some(true) },
            );
            l.button(tr("Touchpad window switching"), tr("Advanced gestures: swipe Ctrl+Alt+Tab (Shift to reverse), tap Win+S"), tr("Open touchpad settings"), Act::Url("ms-settings:devices-touchpad".into()));
            l.toggle(&st.chord(0), tr("Quick search in the middle of the screen, in any program"), cfg.general.find_key, |c| c.general.find_key ^= true);
            l.toggle(tr("Volume keys"), tr("The pill shows the volume instead of the Windows bubble"), cfg.general.media_keys, |c| c.general.media_keys ^= true);
            l.toggle(tr("Brightness"), tr("The pill shows it when it changes"), cfg.general.brightness, |c| c.general.brightness ^= true);
            l.toggle(
                &st.chord(2),
                if cfg.feeds.clipboard { tr("What you copied, with pictures and a search") } else { tr("Needs “Remember what I copy”, under Privacy") },
                cfg.general.clips_key,
                |c| c.general.clips_key ^= true,
            );
            l.toggle("Win+Shift+S", if cfg.general.snip_key { own("A picture of the screen, with our own tool") } else { own("The Snipping Tool of Windows opens") }, cfg.general.snip_key, |c| c.general.snip_key ^= true);
            l.toggle("Win+R", tr("Win+R opens ours instead of the one of Windows"), cfg.general.run_window, |c| c.general.run_window ^= true);
            l.toggle("Win+Shift+R", own("Record the screen; once more to stop"), cfg.general.record_key, |c| c.general.record_key ^= true);
            l.section(tr("All shortcuts"));
            for (k, t) in [
                ("Win", tr("Start and search")),
                (st.chord(0).replace('+', " + ").as_str(), tr("Quick search")),
                ("Win + 1…9", tr("Open or switch to an app on the bar")),
                ("Win + Shift + 1…9", tr("New window of that app")),
                ("Win + A", tr("Quick settings")),
                ("Win + N", tr("Notifications")),
                ("Win + B", tr("Apps in the background")),
                (st.chord(2).replace('+', " + ").as_str(), tr("What you copied")),
                (st.chord(3).replace('+', " + ").as_str(), tr("Screenshot")),
                ("Win + Ctrl + V", tr("Sound")),
                ("Alt + Tab", tr("Switch windows")),
                ("Ctrl + ↵", tr("Open a result as administrator")),
                ("Esc", tr("Close")),
            ] {
                if let Some(q) = l.row(t, "", 190.0) {
                    let w = l.ui.p.measure(k, 12.5, 600) + 20.0;
                    let r = rect(q.right() - w, q.cy() - 13.0, w, 26.0);
                    l.ui.p.fill(r, 8.0, l.ui.c.track);
                    l.ui.center(k, r, 12.5, 600, l.ui.c.dim);
                }
            }
            l.note(tr("While a window that runs as administrator is in front, Windows keeps these keys to itself."));
        }
        Page::Feeds => {
            l.section(tr("Weather"));
            match &cfg.weather.town {
                Some(t) => l.button(&t.name, &t.region, tr("Remove"), Act::Set(Rc::new(|c| c.weather.town = None))),
                None => {
                    l.field(tr("Town"), tr("Weather comes from Open-Meteo once you choose one"), Field::Town, tr("Search for a town"));
                    for t in st.towns.iter().take(6) {
                        l.button(&t.name, &t.region, tr("Choose"), Act::Town(t.clone()));
                    }
                }
            }
            l.pick(tr("Units"), "", picks!(cfg.weather.units, weather.units; "°C" => Units::Celsius, "°F" => Units::Fahrenheit));
            l.section(tr("Calendars"));
            for (i, u) in cfg.feeds.calendars.iter().enumerate() {
                l.button(
                    &short_url(u),
                    tr("Refreshes every half hour"),
                    tr("Remove"),
                    Act::Set(Rc::new(move |c| {
                        if i < c.feeds.calendars.len() {
                            c.feeds.calendars.remove(i);
                        }
                    })),
                );
            }
            l.field(tr("Add a calendar"), tr("Private .ics address from Google, Outlook or Apple"), Field::Calendar, "https://…");
            l.section(tr("Accounts"));
            l.field("GitHub", tr("Shows public contributions of this user"), Field::Github, tr("User name"));
        }
        Page::Privacy => {
            l.section(tr("What stays here"));
            l.note(tr("There is no account and no tracking. Notes, clipboard and screen time live in one folder on this PC and are never sent anywhere."));
            l.note(tr("Login codes are forgotten when SmoothRust closes, unless you pin one. Notifications are only read while the home panel, the pill or login codes need them."));
            l.toggle(tr("Remember what I copy"), tr("Passwords from password managers are always skipped"), cfg.feeds.clipboard, |c| c.feeds.clipboard ^= true);
            l.section(tr("What goes online"));
            l.note(tr("Only what you switch on: weather (Open-Meteo), calendars at the addresses you add, public contributions from GitHub. Web searches open in your browser."));
            l.note(tr("Auto-update asks GitHub for new versions. Nothing about you is sent. It can be switched off under About."));
            l.button(tr("Your data"), "", tr("Open folder"), Act::Url(smooth_platform::util::data_dir().to_string_lossy().into_owned()));
        }
        Page::About => {
            l.section(smooth_core::APP);
            let ready = matches!(st.update, crate::update::Stage::Ready(_));
            let version = format!("{} {}", tr("Version"), env!("CARGO_PKG_VERSION"));
            l.button(&version, &st.update.text(cfg.general.updates), if ready { tr("Install now") } else { tr("Check now") }, Act::Update);
            l.toggle(tr("Auto-update"), if smooth_core::release::PERSONAL { own("Tells you about new versions. Your own build is never replaced") } else { tr("New versions install themselves while you are away") }, cfg.general.updates, |c| c.general.updates ^= true);
            l.note(tr("Free software under the GPL 3.0 licence. An independent project, not connected with Microsoft."));
            if !st.permanent.fixed() {
                l.button(tr("Quit"), tr("The Windows taskbar comes back at once"), tr("Quit"), Act::Quit);
            }
        }
    }
}

fn accent(l: &mut List) {
    let st = l.ui.st;
    let cur = st.cfg.look.accent.clone();
    let Some(q) = l.row(tr("Accent"), tr("Automatic follows the wallpaper"), 321.0) else { return };
    let c = l.ui.c;
    let choices = ["", "windows", "#7aa2f7", "#a78bfa", "#f472b6", "#fb7185", "#fb923c", "#facc15", "#4ade80", "#2dd4bf"];
    let mut x = q.right();
    for hex in choices.iter().rev() {
        let r = rect(x - 28.0, q.cy() - 13.0, 26.0, 26.0);
        x -= 31.0;
        let letter = match *hex {
            "" => "A",
            "windows" => "W",
            _ => "",
        };
        let own = st.look.accent.filter(|_| *hex == "windows").map(|c| smooth_core::color::readable(smooth_core::color::rgb(c)));
        let col = own.or(smooth_core::color::Color::parse(hex)).unwrap_or(st.accent);
        l.ui.p.circle(r.cx(), r.cy(), 10.0, col);
        if !letter.is_empty() {
            l.ui.center(letter, r, 11.0, 600, smooth_core::color::rgb(0x101014));
        }
        if *hex == cur {
            l.ui.p.ring(r.cx(), r.cy(), 12.6, 1.8, 1.0, c.text, c.text);
        }
        let v = hex.to_string();
        let name = match *hex {
            "" => tr("Automatic"),
            "windows" => tr("As in Windows"),
            _ => hex,
        };
        l.ui.spot(r, name, 13.0, Act::Set(Rc::new(move |c| c.look.accent = v.clone()))).role = Role::Radio(*hex == cur);
    }
}

fn short_url(u: &str) -> String {
    let host = u.split("//").nth(1).unwrap_or(u).split('/').next().unwrap_or(u);
    format!("{host}/…")
}
