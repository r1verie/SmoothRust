//! The bar: the islands and the pill at rest.
use crate::state::*;
use crate::ui::*;
use smooth_compose::painter::Shared;
use smooth_compose::Align;
use smooth_core::agents::Phase;
use smooth_core::bar_clock::Section;
use smooth_core::color::{Color, Palette};
use smooth_core::config::{BatteryLook, DiskShows, Edge, Island};
use smooth_core::date::{countdown, minutes, Date};
use smooth_core::feeds::Sky;
use smooth_core::i18n::{plural, span, own, tr, weekday_short};
use smooth_core::{rect, Rect};

pub const H: f32 = 40.0;
pub const PILL_H: f32 = 46.0;
/// How high the pill is when it lies still: a little more than the others, unless all are to be the same.
pub fn pill_h(st: &State) -> f32 {
    if st.cfg.bar.same_height { H } else { PILL_H }
}
pub const SLOT: f32 = 42.0;
/// The sprite of the mark, among those of the apps.
const START: &str = "start:";
/// The picture of a screenshot in the pill.
const SHOT_H: f32 = 34.0;
const SHOT_GAP: f32 = 6.0;
/// The same on both sides of it: to the end of the pill, and to its text.
const SHOT_SIDE: f32 = 10.0;
pub const SHOT_ROUND: f32 = 10.0;
pub const CODE_SIZE: (f32, f32) = (400.0, 196.0);

/// Lays things out along the bar: from left to right, or `down`. Without a painter it only measures.
struct Flow<'u, 'a, 'p> {
    ui: Option<&'u mut Ui<'a, 'p>>,
    sh: &'u Shared,
    c: Palette,
    /// How far it has got, and how thick the island is.
    x: f32,
    h: f32,
    down: bool,
    /// How far from the top it begins, where it is only a part of something.
    y: f32,
    /// Whether apps without room are counted, and not only hinted at.
    counts: bool,
}
impl<'a, 'p> Flow<'_, 'a, 'p> {
    /// An island that runs down is as wide as others are high, so texts have a line each.
    fn new<'u>(ui: Option<&'u mut Ui<'a, 'p>>, sh: &'u Shared, st: &State, i: Island) -> Flow<'u, 'a, 'p> {
        let down = st.cfg.bar.edge.upright() && (i != Island::Pill || !st.pill_lies());
        let h = match i {
            Island::Pill if down => pill_h(st),
            Island::Pill => pill_height(st),
            _ => H,
        };
        Flow { ui, sh, c: st.pal, x: 0.0, h, down, y: 0.0, counts: false }
    }
    fn size(&self) -> (f32, f32) {
        if self.down {
            (self.h, self.x.ceil())
        } else {
            (self.x.ceil(), self.h)
        }
    }
    /// All from there to here, but not the outermost `side` of it.
    fn since(&self, from: f32, side: f32) -> Rect {
        if self.down {
            rect(side, from, self.h - 2.0 * side, self.x - from)
        } else {
            rect(from, side, self.x - from, self.h - 2.0 * side)
        }
    }
    fn wide(&self, s: &str, size: f32, weight: u16) -> f32 {
        self.sh.measure(s, size, weight, None).0
    }
    /// How wide a line on an upright bar may be.
    fn room(&self) -> f32 {
        self.h - 12.0
    }
    /// A number with its unit: on an upright bar each has a line.
    fn number(&mut self, s: &str, size: f32, weight: u16, col: Color) {
        let (n, unit) = s.rsplit_once(' ').unwrap_or((s, ""));
        self.text(n, size, weight, col);
        if !unit.is_empty() {
            let dim = self.c.dim;
            self.text(unit, 10.0, 400, dim);
        }
    }
    /// Between a sign and its number. They are closer below each other.
    fn step(&mut self, w: f32) {
        self.x += if self.down { 2.0 } else { w };
    }
    fn add(&mut self, w: f32, f: impl FnOnce(&mut Ui<'a, 'p>, Rect)) {
        let r = if self.down { rect(0.0, self.x, self.h, w) } else { rect(self.x, self.y, w, self.h) };
        if let Some(ui) = &mut self.ui {
            f(ui, r);
        }
        self.x += w;
    }
    fn gap(&mut self, w: f32) {
        self.x += w;
    }
    fn text(&mut self, s: &str, size: f32, weight: u16, col: Color) {
        self.sized(s, s, size, weight, col);
    }
    /// Text in the space `like` would take, so that the island does not twitch with every digit.
    fn sized(&mut self, s: &str, like: &str, size: f32, weight: u16, col: Color) {
        let w = self.wide(s, size, weight).max(self.wide(like, size, weight));
        if self.down {
            // Smaller, if it has to be: clear of the edges, and of the round ends.
            let size = (size * (self.room() / w.max(1.0)).min(1.0) * 4.0).floor().max(28.0) / 4.0;
            return self.add((size.max(11.0) * 1.2).ceil(), |ui, r| ui.center(s, r, size, weight, col));
        }
        let w = w.ceil() + 1.0;
        self.add(w, |ui, r| ui.text(s, on_line(r, size), size, weight, col));
    }
    fn icon(&mut self, glyph: char, size: f32, col: Color) {
        self.add(size + 2.0, |ui, r| ui.p.icon_mid(glyph, r, size, col));
    }
    /// The weather. What is seen of it stands as high as the figures beside it.
    fn sky(&mut self, glyph: &str) {
        const SIZE: f32 = 13.0;
        let w = if self.down { 17.0 } else { self.sh.measure(glyph, SIZE, 400, None).0.ceil() + 1.0 };
        self.add(w, |ui, r| ui.p.sign(glyph, r, SIZE));
    }
}

/// The size of what matters most on the bar. Words of all sizes stand on the line of this one.
const TEXT: f32 = 13.5;
/// The place for text of this size, so that figures of the size `TEXT` have as much room above as below them. Centred by
/// its line, text sits too low, for that leaves room for the tails of letters, and every size sits differently.
fn on_line(r: Rect, size: f32) -> Rect {
    // Of the size of Segoe UI: how far the foot of the letters lies below the middle of the line, and half of their height.
    const FOOT: f32 = 0.414;
    const HALF: f32 = 0.35;
    r.offset(0.0, HALF * size.max(TEXT) - FOOT * size)
}

fn clock_style(st: &State, section: Section) -> (u16, Color) {
    match section {
        Section::Date if !st.cfg.general.uniform_clock_style => (400, st.pal.dim),
        _ => (600, st.pal.text),
    }
}

/// Measure and draw the same styled sections on the bar and in the live settings preview.
pub(super) fn custom_clock(st: &State, sh: &Shared, ui: Option<&Ui>, format: &str, mut area: Rect) -> f32 {
    use smooth_core::bar_clock::{display, sections};
    let start = area.x;
    for (kind, pattern) in sections(format) {
        if area.w <= 0.0 {
            break;
        }
        let (weight, color) = clock_style(st, kind);
        // Reserve two digits even for unpadded seconds. Measure trailing separators too.
        let sample = display(st.now - st.now.rem_euclid(60) + 58, st.h24(), false, pattern);
        let r = area.cut_left(sh.measure(&sample, TEXT, weight, None).0.ceil() + 1.0);
        if let Some(ui) = ui {
            ui.text(&st.bar_clock(pattern), on_line(r, TEXT), TEXT, weight, color);
        }
    }
    area.x - start
}

pub fn size(st: &State, sh: &Shared, ctx: Ctx, i: Island) -> (f32, f32) {
    let mut f = Flow::new(None, sh, st, i);
    island(&mut f, st, ctx, i);
    f.size()
}
/// How much of an upright bar the pill keeps, also while it lies there and says something else.
pub fn pill_slot(st: &State, sh: &Shared) -> f32 {
    let mut f = Flow { ui: None, sh, c: st.pal, x: 0.0, h: pill_h(st), down: true, y: 0.0, counts: false };
    brief(&mut f, st, if st.pill_lies() { st.pill_rest() } else { st.pill() });
    f.x.ceil()
}
pub fn pill_height(st: &State) -> f32 {
    match st.pill() {
        Pill::Toast => 62.0,
        _ => pill_h(st),
    }
}
/// How wide the pill is when it has nothing to say. On a locked bar that much is always kept for it.
pub fn rest(st: &State, sh: &Shared) -> f32 {
    if st.cfg.bar.edge.upright() {
        return pill_h(st);
    }
    let mut f = Flow { ui: None, sh, c: st.pal, x: 0.0, h: pill_h(st), down: false, y: 0.0, counts: false };
    idle(&mut f, st);
    f.x.ceil()
}
pub fn draw(ui: &mut Ui, i: Island) {
    let (st, ctx) = (ui.st, ui.ctx);
    let sh = ui.p.shared();
    ui.bar = true;
    if let Some(whole) = whole(st, i) {
        let a = ui.p.area();
        let s = ui.spot(a, &whole.0, a.h.min(a.w) / 2.0, whole.1);
        s.alt = Act::Open(What::Menu(Menu::Bar));
        // A pill does not turn grey under the pointer.
        s.glow = None;
        s.detail = detail(st, i);
        s.take = st.shot.map(|s| s.id).filter(|_| i == Island::Pill && st.pill() == Pill::Shot);
        // Without words on it, it says them when pointed at.
        s.tip = match i {
            Island::ShowDesktop => Some(s.label.clone()),
            // On an upright bar there is only room for the most important number.
            Island::Pill if st.cfg.bar.edge.upright() && !st.pill_lies() => Some(if st.pill() == Pill::Idle { greeting(st) } else { s.label.clone() }),
            _ if st.cfg.bar.edge.upright() && i != Island::Pill => Some([s.label.as_str(), &s.detail].join(" · ").trim_end_matches(" · ").into()),
            _ => None,
        };
    }
    island(&mut Flow::new(Some(ui), sh, st, i), st, ctx, i);
}

/// What an island says, in words.
fn detail(st: &State, i: Island) -> String {
    let s = &st.stats;
    match i {
        Island::Memory if s.mem_total > 0 => format!("{}, {}", percent(s.mem_used as f32 / s.mem_total as f32), bytes(s.mem_used)),
        Island::Cpu => percent(s.cpu),
        Island::Disk => s.disks.first().map_or(String::new(), |d| match st.cfg.bar.disk {
            DiskShows::Free => format!("{}: {}", d.letter, tr("{} free").replace("{}", &bytes(d.free))),
            DiskShows::Activity => format!("{}: {}", d.letter, tr("{} active").replace("{}", &percent(d.busy))),
        }),
        Island::Network => format!("{} {}, {} {}", tr("Download"), speed(s.down), tr("Upload"), speed(s.up)),
        Island::Gpu => gpu_state(st),
        Island::ScreenTime => span(st.screen.total(Date::of(st.now))),
        _ => String::new(),
    }
}

/// All that the pill of a slow number shows: while this stays the same, there is nothing to paint.
/// `None` for the rest, which move all the time or have more to show than a number.
pub fn figures(st: &State, i: Island) -> Option<(String, i32)> {
    // Finer than one pixel of the ring.
    let part = |a: u64, b: u64| if b > 0 { (a as f64 / b as f64 * 200.0).round() as i32 } else { 0 };
    let s = &st.stats;
    match i {
        Island::Memory => Some((format!("{} {} {}", percent(s.mem_used as f32 / s.mem_total.max(1) as f32), bytes(s.mem_used), bytes(s.mem_total)), part(s.mem_used, s.mem_total))),
        Island::Disk if st.cfg.bar.disk == DiskShows::Free => s.disks.first().map(|d| (format!("{} {}", d.letter, bytes(d.free)), part(d.free, d.total))),
        _ => None,
    }
}

/// Islands that are one big button: what they are called and what they open.
fn whole(st: &State, i: Island) -> Option<(String, Act)> {
    let w = |s: &'static str| Some((tr(s).to_string(), Act::Toggle(What::Widget(i))));
    match i {
        Island::Pill => Some(match st.pill() {
            Pill::Toast => {
                let t = st.toast.as_ref()?;
                (
                    format!("{}: {}. {}", t.note.app, t.note.title, t.note.body),
                    match &t.to {
                        To::Sender => Act::NoteOpen(t.note.id),
                        To::Thread(id) => Act::Agent(id.clone()),
                    },
                )
            }
            Pill::Agents => match st.busy_agents()[..] {
                [a] => (format!("{}: {}", a.title, doing(a.phase)), Act::Agent(a.id.clone())),
                _ => ("T3 Code".into(), st.t3().map_or(Act::Toggle(What::Home), |a| Act::App(a.id.clone()))),
            },
            Pill::Shot => (super::clips::shot_name(st).into(), Act::Open(What::Shot)),
            Pill::Code => (format!("{}: {}", tr("Copy"), st.code.as_ref()?.digits), Act::CopyCode),
            Pill::Media => (st.track.as_ref().map(|t| format!("{} – {}", t.title, t.artist))?, Act::Toggle(What::Home)),
            _ => (tr("Home").to_string(), Act::Toggle(What::Home)),
        }),
        Island::Memory => w("Memory"),
        Island::Cpu => w("Processor"),
        Island::Disk => w("Disks"),
        Island::Network => w("Network"),
        Island::Gpu => Some((own("Graphics card").into(), Act::Toggle(What::Widget(i)))),
        Island::Github => w("GitHub"),
        Island::ScreenTime => w("Screen time"),
        Island::Wallpaper => w("Wallpaper"),
        Island::ShowDesktop => Some((super::settings::island_name(i).into(), Act::ShowDesktop)),
        Island::Status | Island::Apps | Island::Tray => None,
    }
}

pub fn percent(v: f32) -> String {
    smooth_core::i18n::percent((v.clamp(0.0, 1.0) * 100.0).round() as u32)
}
pub fn load_color(c: &Palette, v: f32) -> Color {
    if v > 0.92 {
        c.bad
    } else if v > 0.8 {
        c.warn
    } else {
        c.accent
    }
}
pub fn speed(v: f64) -> String {
    format!("{}{}", bytes(v as u64), tr("/s"))
}

/// Who uses it, or else whether it is awake: it can be so without anyone using it.
pub fn gpu_state(st: &State) -> String {
    match &st.gpu {
        Some(g) if g.awake && g.apps.len() == 1 => own("1 app").into(),
        Some(g) if g.awake && !g.apps.is_empty() => own("{} apps").replace("{}", &g.apps.len().to_string()),
        Some(g) if g.awake => own("awake").into(),
        Some(_) => own("asleep").into(),
        None => own("not found").into(),
    }
}
/// Awake is fine on mains and costs hours on battery.
pub fn gpu_color(st: &State, c: &Palette) -> Color {
    match &st.gpu {
        Some(g) if g.awake && st.battery.is_some_and(|b| !b.plugged) => c.warn,
        Some(g) if g.awake => c.good,
        _ => c.faint,
    }
}

fn gauge(f: &mut Flow, v: f32, glyph: char) {
    let c = f.c;
    f.add(24.0, |ui, r| {
        ui.p.ring(r.cx(), r.cy(), 11.0, 2.4, v, load_color(&c, v), c.track);
        ui.p.icon_mid(glyph, r, 10.0, c.dim);
    });
}

pub fn sky_glyph(s: Sky, day: bool) -> &'static str {
    match s {
        Sky::Clear if day => "☀️",
        Sky::Clear => "🌙",
        Sky::Partly if day => "⛅",
        Sky::Partly | Sky::Cloudy => "☁️",
        Sky::Fog => "🌫️",
        Sky::Rain => "🌧️",
        Sky::Snow => "🌨️",
        Sky::Storm => "⛈️",
    }
}
pub fn degrees(st: &State, t: f32) -> String {
    let t = if st.cfg.weather.units == smooth_core::config::Units::Fahrenheit { t * 1.8 + 32.0 } else { t };
    format!("{}°", t.round() as i32)
}
pub fn net_glyph(st: &State) -> char {
    let n = &st.net;
    if n.name.is_empty() {
        g::OFFLINE
    } else if n.wireless {
        g::WIFI[n.bars.min(4) as usize]
    } else {
        g::ETHERNET
    }
}
pub fn volume_glyph(st: &State) -> char {
    let s = &st.sound;
    match (s.volume * 100.0) as u32 {
        _ if s.muted => g::MUTE,
        0 => g::VOLUME[0],
        1..=33 => g::VOLUME[1],
        34..=66 => g::VOLUME[2],
        _ => g::VOLUME[3],
    }
}
/// How wide each look of the battery is, and how far from it its figure stands.
fn battery_room(look: BatteryLook) -> (f32, f32) {
    match look {
        BatteryLook::Classic => (17.0, 3.0),
        BatteryLook::Ring => (15.0, 5.0),
        BatteryLook::Rounded => (20.5, 4.5),
    }
}
/// How full the battery is, in the look that is chosen: see `BatteryLook`. On the cable there is a bolt in it.
pub fn battery(ui: &Ui, r: Rect, b: &smooth_platform::power::Battery) {
    let c = ui.c;
    let look = ui.st.cfg.bar.battery;
    if look == BatteryLook::Classic {
        let i = (b.percent as usize + 5) / 10;
        let glyph = if b.plugged { g::CHARGING[i.min(10)] } else { g::BATTERY[i.min(10)] };
        return ui.p.icon_mid(glyph, r, r.w.min(18.0), if b.percent <= 10 && !b.plugged { c.bad } else { c.text });
    }
    let col = match b.percent {
        _ if b.plugged => c.good,
        0..=10 => c.bad,
        11..=20 => c.warn,
        _ => c.text,
    };
    if look == BatteryLook::Rounded {
        let q = r.center(20.5, 10.0);
        let body = rect(q.x, q.y, 18.0, q.h);
        // Never so little that nothing of it is seen, and only all of it when it is full.
        let full = match b.percent {
            100.. => 1.0,
            p => (f32::from(p) / 100.0).clamp(0.1, 0.94),
        };
        let rest = c.text.alpha(0.32);
        ui.p.fill_gradient(body, 3.4, &[(0.0, col), (full, col), (full, rest), (1.0, rest)], true);
        ui.p.fill(rect(body.right() + 1.0, q.cy() - 1.75, 1.5, 3.5), 0.75, rest);
        if b.plugged {
            let (x, y) = (body.cx(), body.cy());
            let bolt = [(1.4, -5.3), (-3.4, 0.8), (-0.3, 0.8), (-1.4, 5.3), (3.4, -0.8), (0.3, -0.8)].map(|p| (x + p.0, y + p.1));
            ui.p.cut(&bolt, 3.0);
            ui.p.polygon(&bolt, 0.8, c.text);
        }
        return;
    }
    let q = r.center(15.0, 15.0);
    ui.p.ring(q.cx(), q.cy(), 6.5, 2.0, f32::from(b.percent.min(100)) / 100.0, col, c.track);
    if b.plugged {
        ui.p.icon_mid(g::BOLT, q, 7.5, col);
    }
}

fn pinned_tray(st: &State) -> impl Iterator<Item = usize> + '_ {
    st.cfg.bar.tray_pins.iter().filter_map(|key| st.tray.iter().position(|t| t.available() && t.pin_key == *key))
}

/// The pinned icons, and how many of them have room on the bar.
fn room_for_tray(st: &State, ctx: Ctx) -> (Vec<usize>, usize) {
    let mut pins: Vec<_> = pinned_tray(st).collect();
    if st.cfg.bar.all_tray_icons {
        let pinned = pins.clone();
        pins.extend(st.tray.iter().enumerate().filter_map(|(i, icon)| {
            (icon.image.is_some() && !icon.of_windows() && !pinned.contains(&i)).then_some(i)
        }));
    }
    st.sort_tray(&mut pins);
    let slots = ((st.cfg.bar.edge.turn((ctx.w, ctx.h)).0 * 0.18 / 32.0) as usize).max(2);
    let visible = if pins.len() > slots { slots - 1 } else { pins.len() };
    (pins, visible)
}
/// All icons in the order they are shown in: on the bar, then in the list.
pub fn tray_line(st: &State, ctx: Ctx) -> Vec<String> {
    let mut all = room_for_tray(st, ctx).0;
    all.extend(super::quick::background(st, ctx));
    let mut keys: Vec<String> = vec![];
    for k in all.into_iter().map(|i| st.tray_key(i)) {
        if !keys.contains(&k) { keys.push(k) }
    }
    keys
}
/// The icons that are to be seen on the bar itself.
pub(super) fn tray_on_bar(st: &State, ctx: Ctx) -> Vec<usize> {
    if !st.cfg.bar.order.contains(&Island::Tray) {
        return vec![];
    }
    let (mut pins, visible) = room_for_tray(st, ctx);
    pins.truncate(visible);
    pins
}

/// The middle of a slot, so long along the bar and so deep.
fn cell(slot: Rect, edge: Edge, long: f32, deep: f32) -> Rect {
    let (w, h) = edge.turn((long, deep));
    slot.center(w, h)
}
fn tray(f: &mut Flow, st: &State, ctx: Ctx) {
    let (pins, visible) = room_for_tray(st, ctx);
    if pins.is_empty() {
        return;
    }
    f.gap(5.0);
    for &i in &pins[..visible] {
        f.add(32.0, |ui, r| super::quick::tray_icon(ui, i, r.center(28.0, 28.0)));
    }
    if visible < pins.len() {
        f.add(36.0, |ui, r| {
            let q = cell(r, st.cfg.bar.edge, 36.0, 32.0);
            ui.center(&format!("+{}", pins.len() - visible), q, 12.0, 600, ui.c.dim);
            let s = ui.spot(q, tr("In the background"), 11.0, Act::Open(What::Quick(Quick::Main)));
            s.alt = Act::Open(What::Menu(Menu::Bar));
        });
    }
    f.gap(5.0);
}

fn island(f: &mut Flow, st: &State, ctx: Ctx, i: Island) {
    let c = f.c;
    let day = Date::of(st.now);
    match i {
        Island::Pill if f.down => return brief(f, st, st.pill()),
        Island::Pill => return pill(f, st),
        Island::Apps => return apps(f, st, ctx),
        Island::Tray => return tray(f, st, ctx),
        Island::ShowDesktop => return f.add(H, |ui, r| ui.p.icon_mid(g::SCREEN, r, 18.0, c.text)),
        Island::Status => {
            f.gap(4.0);
            let chunk = |f: &mut Flow, label: &str, detail: String, act: Act, draw: &mut dyn FnMut(&mut Flow)| {
                let from = f.x;
                // The clickable area goes under what is drawn, so reserve it first.
                let side = if f.down { 7.0 } else { 9.0 };
                f.gap(side);
                draw(f);
                f.gap(side);
                let r = f.since(from, if f.down { 2.0 } else { 4.0 });
                if let Some(ui) = &mut f.ui {
                    let s = ui.spot(r, label, 16.0, act);
                    s.alt = Act::Open(What::Menu(Menu::Bar));
                    s.detail = detail;
                }
            };
            if let Some(w) = &st.weather {
                chunk(f, tr("Weather"), degrees(st, w.temp), Act::Toggle(What::Weather), &mut |f| {
                    f.sky(sky_glyph(w.sky, w.day));
                    f.step(5.0);
                    let says = degrees(st, w.temp);
                    // The number stands in the middle, and its sign hangs beside it.
                    f.text(&if f.down && !says.starts_with('-') { format!("\u{2009}{says}") } else { says }, TEXT, 600, c.text);
                });
            }
            if let Some(l) = &st.layout {
                chunk(f, tr("Keyboard layout"), l.name.clone(), Act::NextLayout, &mut |f| f.text(&l.code, if f.down { 11.0 } else { TEXT }, 600, c.text));
            }
            let now = format!("{}, {}", if st.net.name.is_empty() { tr("Not connected") } else { &st.net.name }, percent(st.sound.volume));
            chunk(f, tr("Quick settings"), now, Act::Toggle(What::Quick(Quick::Main)), &mut |f| {
                if !st.in_use.microphone.is_empty() {
                    f.icon(g::MIC, 13.0, c.warn);
                    f.gap(7.0);
                }
                if !st.in_use.camera.is_empty() {
                    f.icon(g::CAMERA, 13.0, c.good);
                    f.gap(7.0);
                }
                f.icon(net_glyph(st), 15.0, if st.net.online { c.text } else { c.dim });
                f.gap(8.0);
                f.icon(volume_glyph(st), 15.0, if st.sound.muted { c.dim } else { c.text });
                if let Some(b) = &st.battery {
                    f.gap(8.0);
                    let (wide, gap) = battery_room(st.cfg.bar.battery);
                    f.add(if f.down { 15.0 } else { wide }, |ui, r| battery(ui, r.center(wide, r.h), b));
                    f.step(gap);
                    f.text(&smooth_core::i18n::percent(b.percent), if f.down { 11.0 } else { TEXT }, 400, c.dim);
                }
            });
            let g = &st.cfg.general;
            let time = st.bar_clock(&g.clock_format);
            let custom = !g.clock_format.is_empty();
            let detail = if custom { time.clone() } else { smooth_core::i18n::long_date(day) + ", " + &time };
            chunk(f, tr("Home"), detail, Act::Toggle(What::Home), &mut |f| {
                if f.down {
                    return lines(f, st, &st.bar_clock(""), &[weekday_short(day.weekday()), &day.d.to_string()]);
                }
                if !custom {
                    let (weight, color) = clock_style(st, Section::Date);
                    f.text(&format!("{} {}", weekday_short(day.weekday()), day.d), TEXT, weight, color);
                    f.gap(7.0);
                    // All figures are equally wide, so it only ever moves with the hour. Room for a second figure
                    // of the hour would be a hole on the right for most of the day.
                    f.text(&time, TEXT, 600, c.text);
                } else {
                    // Leave room for the other islands, even with a very long pattern.
                    let area = rect(f.x, 0.0, ctx.w * 0.4, f.h);
                    f.x += custom_clock(st, f.sh, f.ui.as_deref(), &g.clock_format, area);
                }
            });
            f.gap(4.0);
            return;
        }
        _ => {}
    }
    if f.down {
        f.gap(8.0);
        meter_down(f, st, i, day);
        return f.gap(9.0);
    }
    f.gap(10.0);
    match i {
        Island::Memory => {
            let s = &st.stats;
            let v = if s.mem_total > 0 { s.mem_used as f32 / s.mem_total as f32 } else { 0.0 };
            gauge(f, v, g::MEMORY);
            f.gap(8.0);
            f.sized(&percent(v), "88%", TEXT, 600, c.text);
            f.gap(6.0);
            f.sized(&bytes(s.mem_used), &bytes(s.mem_total), TEXT, 400, c.dim);
        }
        Island::Cpu => {
            let v = st.stats.cpu;
            f.icon(g::CPU, 15.0, c.dim);
            f.gap(7.0);
            f.sized(&percent(v), "88%", TEXT, 600, c.text);
            f.gap(8.0);
            f.add(52.0, |ui, r| {
                let mut h: Vec<f32> = st.cpu.iter().copied().collect();
                while h.len() < 30 {
                    h.insert(0, 0.0);
                }
                ui.p.chart(rect(r.x, 11.0, r.w, r.h - 22.0), &h[h.len() - 30..], 1.6, load_color(&c, v), true);
            });
        }
        Island::Disk => {
            let d = st.stats.disks.first().cloned().unwrap_or_default();
            match st.cfg.bar.disk {
                DiskShows::Free => {
                    let v = if d.total > 0 { 1.0 - d.free as f32 / d.total as f32 } else { 0.0 };
                    gauge(f, v, g::DISK);
                    f.gap(8.0);
                    f.text(&bytes(d.free), TEXT, 600, c.text);
                    f.gap(5.0);
                    f.text(tr("free"), TEXT, 400, c.dim);
                }
                DiskShows::Activity => {
                    gauge(f, d.busy, g::DISK);
                    f.gap(8.0);
                    f.sized(&percent(d.busy), "88%", TEXT, 600, c.text);
                }
            }
        }
        Island::Network => {
            // One above the other, each in the colour of its line.
            let ways = [('↓', st.stats.down, c.accent), ('↑', st.stats.up, c.good)];
            const SIZE: f32 = 12.0;
            let w = ways.iter().map(|w| f.wide(&speed(w.1), SIZE, 600)).fold(f.wide("88.8 MB/s", SIZE, 600), f32::max).ceil() + 1.0;
            f.add(14.0 + w, |ui, r| {
                for (i, (glyph, v, col)) in ways.iter().enumerate() {
                    let row = rect(r.x, r.cy() - 15.0 + 15.0 * i as f32, r.w, 15.0);
                    ui.text(&glyph.to_string(), rect(row.x, row.y, 12.0, row.h), SIZE, 600, *col);
                    ui.text(&speed(*v), rect(row.x + 14.0, row.y, row.w - 14.0, row.h), SIZE, 600, c.text);
                }
            });
            f.gap(6.0);
            f.add(64.0, |ui, r| {
                const LAST: usize = 30;
                let last: Vec<(f32, f32)> = st.traffic.iter().skip(st.traffic.len().saturating_sub(LAST)).map(|t| (t.0, t.1)).collect();
                let peak = last.iter().flat_map(|t| [t.0, t.1]).fold(8.0 * 1024.0, f32::max);
                let a = rect(r.x, r.cy() - 11.0, r.w, 22.0);
                // What is sent lies on top, or it would be lost behind the rest.
                for down in [true, false] {
                    let mut h = vec![0.0; LAST - last.len()];
                    h.extend(last.iter().map(|t| if down { t.0 } else { t.1 } / peak));
                    ui.p.chart(a, &h, 1.6, if down { c.accent } else { c.good }, true);
                }
            });
        }
        Island::Gpu => {
            let light = gpu_color(st, &c);
            f.add(10.0, |ui, r| ui.p.circle(r.cx(), r.cy(), 4.5, light));
            f.gap(8.0);
            f.text(st.gpu.as_ref().map_or("GPU", |g| &g.name), 13.0, 600, c.text);
            f.gap(6.0);
            f.sized(&gpu_state(st), own("asleep"), 12.5, 400, c.dim);
        }
        Island::Github => {
            let today = st.github.iter().find(|d| d.0 == day).map_or(0, |d| d.2);
            f.icon(g::CODE, 14.0, c.dim);
            f.gap(8.0);
            f.text(&today.to_string(), TEXT, 600, c.text);
            f.gap(5.0);
            f.text(tr("today"), TEXT, 400, c.dim);
            f.gap(9.0);
            for i in (0..7).rev() {
                let level = st.github.iter().find(|d| d.0 == day.add(-i)).map_or(0, |d| d.1);
                f.add(10.0, |ui, r| ui.p.fill(r.center(10.0, 10.0), 3.0, level_color(&c, level)));
                f.gap(if i > 0 { 3.0 } else { 0.0 });
            }
        }
        Island::ScreenTime => {
            for (id, _) in st.screen.top(day, 3) {
                f.add(20.0, |ui, r| ui.picture(&IconRef::App(id), r.center(20.0, 20.0)));
                f.gap(3.0);
            }
            f.gap(5.0);
            f.text(&span(st.screen.total(day)), TEXT, 600, c.text);
        }
        Island::Wallpaper => {
            f.x = 5.0;
            f.add(74.0, |ui, r| {
                let r = r.inset(0.0, 5.0);
                match &st.wallpaper {
                    Some(b) => ui.p.image(b, r, r.h / 2.0, 1.0),
                    None => ui.p.fill(r, r.h / 2.0, c.track),
                }
            });
            f.gap(5.0);
            return;
        }
        _ => {}
    }
    f.gap(14.0);
}

/// The same on an upright bar: a sign, and the number that matters most below it.
fn meter_down(f: &mut Flow, st: &State, i: Island, day: Date) {
    let (c, s) = (f.c, &st.stats);
    let part = |a: u64, b: u64| if b > 0 { a as f32 / b as f32 } else { 0.0 };
    let short = |f: &mut Flow, v: f32, glyph: char, says: &str, like: &str| {
        gauge(f, v, glyph);
        f.step(0.0);
        f.sized(says, like, 13.0, 600, c.text);
    };
    match i {
        Island::Memory => {
            let v = part(s.mem_used, s.mem_total);
            short(f, v, g::MEMORY, &percent(v), "88%");
        }
        Island::Cpu => short(f, s.cpu, g::CPU, &percent(s.cpu), "88%"),
        Island::Disk => {
            let d = s.disks.first().cloned().unwrap_or_default();
            match st.cfg.bar.disk {
                DiskShows::Free => {
                    gauge(f, if d.total > 0 { 1.0 - part(d.free, d.total) } else { 0.0 }, g::DISK);
                    f.step(0.0);
                    f.number(&bytes(d.free), 13.0, 600, c.text);
                }
                DiskShows::Activity => short(f, d.busy, g::DISK, &percent(d.busy), "88%"),
            }
        }
        // The unit has a line of its own.
        Island::Network => {
            for (way, v) in [('↑', s.up), ('↓', s.down)] {
                let says = speed(v);
                let (n, unit) = says.rsplit_once(' ').unwrap_or((&says, ""));
                let size = (12.0 * ((f.room() - 8.0) / f.wide(n, 12.0, 600)).min(1.0) * 4.0).floor() / 4.0;
                let w = f.wide(n, size, 600).ceil() + 1.0;
                f.gap(if way == '↓' { 4.0 } else { 1.0 });
                f.add(14.0, |ui, r| {
                    let mut l = r.center(w + 9.0, r.h);
                    ui.text(&way.to_string(), l.cut_left(9.0), 11.0, 600, c.accent);
                    ui.text(n, l, size, 600, c.text);
                });
                f.text(unit, 10.0, 400, c.dim);
            }
        }
        Island::Github => {
            let today = st.github.iter().find(|d| d.0 == day).map_or(0, |d| d.2);
            f.icon(g::CODE, 14.0, c.dim);
            f.step(0.0);
            f.text(&today.to_string(), TEXT, 600, c.text);
        }
        Island::ScreenTime => {
            for (id, _) in st.screen.top(day, 3) {
                f.add(20.0, |ui, r| ui.picture(&IconRef::App(id), r.center(20.0, 20.0)));
                f.gap(3.0);
            }
            // The hours, and the minutes below them.
            let all = span(st.screen.total(day));
            for (n, two) in all.split(' ').collect::<Vec<_>>().chunks(2).enumerate() {
                f.text(&two.join(" "), if n == 0 { 12.0 } else { 11.0 }, if n == 0 { 600 } else { 400 }, if n == 0 { c.text } else { c.dim });
            }
        }
        Island::Wallpaper => f.add(30.0, |ui, r| {
            let r = r.center(30.0, 30.0);
            match &st.wallpaper {
                Some(b) => ui.p.image(b, r, 15.0, 1.0),
                None => ui.p.fill(r, 15.0, c.track),
            }
        }),
        _ => {}
    }
}

/// Seconds since 1970 in UTC; the state keeps local time.
pub fn utc(_: &State) -> i64 {
    smooth_platform::util::now()
}
pub fn level_color(c: &Palette, level: u8) -> Color {
    match level {
        0 => c.track,
        n => c.accent.alpha([0.35, 0.55, 0.78, 1.0][(n as usize - 1).min(3)]),
    }
}

/// The apps as they are on the bar, along the edge of Start. They stand at the side that does not move when it grows, so
/// each of them stays where it was.
pub fn apps_under_start(ui: &mut Ui, r: Rect) {
    let (st, sh) = (ui.st, ui.p.shared());
    let ctx = Ctx { apps: smooth_core::layout::fit_apps(st.tasks_on(ui.ctx.monitor).len(), SLOT, 10.0 + SLOT, r.w).min(ui.ctx.apps), ..ui.ctx };
    let x = (r.w - size(st, sh, ctx, Island::Apps).0) * crate::layout::hold(st, Island::Apps);
    let bar = std::mem::replace(&mut ui.bar, true);
    apps(&mut Flow { ui: Some(&mut *ui), sh, c: st.pal, x: r.x + x, h: r.h, down: false, y: r.y, counts: true }, st, ctx);
    ui.bar = bar;
}

fn apps(f: &mut Flow, st: &State, ctx: Ctx) {
    let c = f.c;
    let icon = st.cfg.bar.icon_size;
    let edge = st.cfg.bar.edge;
    f.gap(5.0);
    let start = |f: &mut Flow| {
        f.add(SLOT, |ui, r| {
            let a = cell(r, edge, 36.0, 32.0);
            ui.out.sprites.push(Sprite { key: START.into(), r: a.center(icon, icon), draw: Drawn::Mark, magnify: true });
            let s = ui.spot(a, tr("Start"), 11.0, Act::Toggle(What::Start));
            s.alt = Act::Open(What::Menu(Menu::Power));
            s.glow = s.glow.filter(|_| st.cfg.bar.app_glow);
            s.pic = Some(START.into());
        });
    };
    let show_start = st.permanent.active || st.cfg.general.win_key;
    if show_start && st.cfg.bar.start_left() { start(f); }
    let tasks = st.tasks_on(ctx.monitor);
    let n = tasks.len().min(ctx.apps);
    for t in &tasks[..n] {
        f.add(SLOT, |ui, r| {
            let name = st.app_name(&t.id);
            let on = t.windows.contains(&st.active);
            let alert = st.alert(t);
            let open = if t.windows.is_empty() { String::new() } else { format!(", {}", plural(t.windows.len() as u64, "window", "windows")) };
            let s = ui.spot(cell(r, edge, 38.0, 34.0), &format!("{name}{open}"), 11.0, Act::App(t.id.clone()));
            s.alt = Act::Open(What::Menu(Menu::App(t.id.clone())));
            s.glow = s.glow.filter(|_| st.cfg.bar.app_glow);
            s.tip = Some(name.clone());
            s.drag = Some(t.id.clone());
            s.pic = s.drag.clone();
            // A little away from the mark below it. On an upright bar it stands in line with all the others, unless it is
            // so large that it would lie on the mark.
            let (dx, dy) = if edge.upright() { edge.inward((7.0 - (H - icon) / 2.0).max(0.0)) } else { (0.0, -1.0) };
            let icon = rect(r.cx() - icon / 2.0 + dx, r.cy() - icon / 2.0 + dy, icon, icon);
            let key = st.cfg.bar.icons.get(&t.id).unwrap_or(&t.id);
            let draw = match ui.st.icon(key) {
                Some(b) => Drawn::Icon(b, 1.0),
                None => Drawn::Letter(name),
            };
            ui.out.sprites.push(Sprite { key: t.id.clone(), r: icon, draw, magnify: true });
            if !t.windows.is_empty() {
                let w = if on {
                    16.0
                } else if t.windows.len() > 1 {
                    9.0
                } else {
                    4.0
                };
                let col = if alert {
                    c.warn
                } else if on {
                    c.accent
                } else {
                    c.faint
                };
                ui.out.sprites.push(Sprite { key: format!("dot:{}", t.id), r: mark(r, edge, w), draw: Drawn::Dot(col), magnify: false });
            }
        });
    }
    if n < tasks.len() {
        let counts = f.counts;
        f.add(SLOT, |ui, r| {
            let alert = tasks[n..].iter().any(|t| st.alert(t));
            let col = if alert { c.warn } else { c.dim };
            if counts {
                ui.center(&format!("+{}", tasks.len() - n), r, 12.0, 600, col);
            } else {
                ui.p.icon_mid(g::MORE, r, 16.0, col);
            }
            let s = ui.spot(cell(r, edge, 36.0, 32.0), tr("More apps"), 11.0, Act::Toggle(What::Widget(Island::Apps)));
            s.alt = Act::Open(What::Menu(Menu::Bar));
        });
    }
    if show_start && !st.cfg.bar.start_left() { start(f); }
    f.gap(5.0);
}

/// The place of a mark of that length for an app.
fn mark(r: Rect, edge: Edge, len: f32) -> Rect {
    match edge {
        Edge::Bottom | Edge::Top => rect(r.cx() - len / 2.0, r.bottom() - 6.0, len, 3.4),
        Edge::Left => rect(r.x + 2.6, r.cy() - len / 2.0, 3.4, len),
        Edge::Right => rect(r.right() - 6.0, r.cy() - len / 2.0, 3.4, len),
    }
}

/// What an agent is up to.
pub fn doing(p: Phase) -> &'static str {
    match p {
        Phase::Question => tr("Waiting for your answer"),
        Phase::Approval => tr("Waiting for your permission"),
        Phase::Failed => tr("Stopped by an error"),
        Phase::Done => tr("Finished"),
        Phase::Working | Phase::Idle => tr("At work"),
    }
}
pub fn greeting(st: &State) -> String {
    let hello = match minutes(st.now) / 60 {
        5..=11 => tr("Good morning"),
        12..=17 => tr("Good afternoon"),
        18..=22 => tr("Good evening"),
        _ => tr("Good night"),
    };
    let name = if st.cfg.general.name.is_empty() { st.user.split(' ').next().unwrap_or("") } else { &st.cfg.general.name };
    if name.is_empty() {
        hello.into()
    } else {
        format!("{hello}, {name}")
    }
}
/// The colour of the album cover, if that is wanted and there is one.
pub fn music_color(st: &State) -> Color {
    st.cover.as_ref().and_then(|c| c.2).filter(|_| st.cfg.look.album_colour).unwrap_or(st.pal.accent)
}

/// Where the picture of a screenshot sits in the pill.
pub fn shot_place(st: &State) -> Option<Rect> {
    let p = st.stash.get(st.shot?.id)?.picture?;
    // Never too close to the edges above and below.
    let high = SHOT_H.min(pill_h(st) - 2.0 * SHOT_GAP);
    if st.cfg.bar.edge.upright() {
        let h = (high * p.h as f32 / p.w.max(1) as f32).clamp(high * 0.6, high).round();
        return Some(rect((pill_h(st) - high) / 2.0, SHOT_GAP + 2.0, high, h));
    }
    let w = (high * p.w as f32 / p.h.max(1) as f32).clamp(high, 64.0).round();
    Some(rect(SHOT_SIDE, (pill_h(st) - high) / 2.0, w, high))
}

/// A name and what belongs to it below, both in the pill.
fn two_lines(r: Rect) -> (Rect, Rect) {
    let top = (r.h - 34.0) / 2.0;
    (rect(r.x, top, r.w, 18.0), rect(r.x, top + 17.0, r.w, 16.0))
}
fn idle(f: &mut Flow, st: &State) {
    let c = f.c;
    f.gap(18.0);
    f.add(8.0, |ui, r| ui.p.circle(r.cx(), r.cy() + 1.0, 3.5, c.accent));
    f.gap(9.0);
    f.text(&greeting(st), TEXT, 600, c.text);
    f.gap(20.0);
}
fn pill(f: &mut Flow, st: &State) {
    let c = f.c;
    match st.pill() {
        Pill::Idle => idle(f, st),
        Pill::Agents => {
            let list = st.busy_agents();
            let Some(a) = list.first() else { return };
            let waits = a.phase.waits();
            f.gap(11.0);
            f.add(26.0, |ui, r| match st.t3() {
                Some(a) => ui.picture(&IconRef::App(a.id.clone()), r.center(26.0, 26.0)),
                None => ui.p.icon_mid(g::CODE, r, 16.0, c.dim),
            });
            f.gap(10.0);
            let n = list.len() as u64;
            let title = match n {
                1 => a.title.clone(),
                _ if waits => plural(n, "agent waits for you", "agents wait for you"),
                _ => plural(n, "agent at work", "agents at work"),
            };
            let w = f.sh.measure(&title, 13.0, 600, None).0.ceil() + 2.0;
            f.add(w.clamp(60.0, 230.0), |ui, r| {
                if n > 1 {
                    return ui.text(&title, on_line(r, 13.0), 13.0, 600, if waits { c.warn } else { c.text });
                }
                ui.text(&title, two_lines(r).0, 13.0, 600, c.text);
                ui.text(doing(a.phase), two_lines(r).1, 11.5, 400, if waits { c.warn } else { c.dim });
            });
            f.gap(18.0);
        }
        Pill::Media => {
            let Some(t) = &st.track else { return };
            f.gap(8.0);
            f.add(30.0, |ui, r| {
                let r = r.center(30.0, 30.0);
                match &st.cover {
                    Some(k) => ui.p.image(&k.1, r, 9.0, 1.0),
                    None => ui.picture(&IconRef::App(t.app.clone()), r),
                }
            });
            f.gap(10.0);
            let w = f.sh.measure(&t.title, 13.0, 600, None).0.max(f.sh.measure(&t.artist, 11.5, 400, None).0).ceil() + 2.0;
            let shown = if st.cfg.look.steady_song { 210.0 } else { w.clamp(60.0, 210.0) };
            f.add(shown, |ui, r| {
                let full = ui.p.measure(&t.title, 13.0, 600);
                let (title, artist) = if t.artist.is_empty() { (r, None) } else { (two_lines(r).0, Some(two_lines(r).1)) };
                let style = Ui::style(13.0, 600, c.text, Align::Left);
                if full > r.w && st.cfg.look.marquee && st.look.animations {
                    ui.out.marquee = Some((title, t.title.clone(), style));
                } else {
                    ui.p.text(&t.title, title, style);
                }
                if let Some(a) = artist {
                    ui.text(&t.artist, a, 11.5, 400, c.dim);
                }
            });
            f.gap(14.0);
            f.add(26.0, |ui, r| ui.out.wave = Some((r.center(26.0, 20.0), music_color(st))));
            f.gap(16.0);
        }
        Pill::Timer => {
            let Some(t) = &st.timer else { return };
            let left = t.left().as_secs_f32();
            f.gap(10.0);
            f.add(28.0, |ui, r| {
                ui.p.ring(r.cx(), r.cy(), 12.0, 3.0, left / t.total.max(1) as f32, c.accent, c.track);
                ui.p.icon_mid(if t.focus { g::FOCUS } else { g::TIMER }, r, 11.0, c.dim);
            });
            f.gap(10.0);
            f.sized(&countdown(left.ceil() as i64), &countdown(t.total), 15.0, 600, c.text);
            f.gap(8.0);
            f.text(
                if t.paused.is_some() {
                    tr("Paused")
                } else if t.focus {
                    tr("Focus")
                } else {
                    tr("Timer")
                },
                12.5,
                400,
                c.dim,
            );
            f.gap(10.0);
            f.add(30.0, |ui, r| {
                let r = r.center(30.0, 30.0);
                let (gl, l) = if t.paused.is_some() { (g::PLAY, tr("Resume")) } else { (g::PAUSE, tr("Pause")) };
                ui.icon_button(r, gl, l, Act::TimerPause);
            });
            f.gap(4.0);
            f.add(30.0, |ui, r| {
                ui.icon_button(r.center(30.0, 30.0), g::CLOSE, tr("End"), Act::TimerStop);
            });
            f.gap(8.0);
        }
        Pill::Record => {
            use crate::record::Stage;
            let Some(r) = &st.rec else { return };
            f.gap(18.0);
            let light = if r.stage == Stage::Running { c.bad } else { c.faint };
            f.add(10.0, |ui, r| ui.p.circle(r.cx(), r.cy(), 5.0, light));
            f.gap(10.0);
            let words = match r.stage {
                Stage::Starting => own("Starting…"),
                Stage::Saving => own("Saving…"),
                Stage::Running | Stage::Paused => "",
            };
            if words.is_empty() {
                let t = countdown(r.time().as_secs() as i64);
                let like: String = t.chars().map(|c| if c.is_ascii_digit() { '8' } else { c }).collect();
                f.sized(&t, &like, 15.0, 600, c.text);
                f.gap(8.0);
                f.text(if r.stage == Stage::Paused { tr("Paused") } else { own("Recording") }, 12.5, 400, c.dim);
                f.gap(10.0);
                let paused = r.stage == Stage::Paused;
                f.add(30.0, |ui, r| {
                    let (gl, l) = if paused { (g::PLAY, tr("Resume")) } else { (g::PAUSE, tr("Pause")) };
                    ui.icon_button(r.center(30.0, 30.0), gl, l, Act::RecordPause);
                });
                f.gap(6.0);
            } else {
                f.text(words, 13.5, 600, c.text);
                f.gap(10.0);
            }
            if r.stage == Stage::Saving {
                return f.gap(8.0);
            }
            f.add(30.0, |ui, r| {
                let r = r.center(30.0, 30.0);
                ui.p.fill(r.center(11.0, 11.0), 2.5, c.bad);
                ui.spot(r, own("Stop recording"), r.h / 2.0, Act::RecordStop);
            });
            f.gap(9.0);
        }
        Pill::Toast => {
            let Some(Toast { note: n, .. }) = &st.toast else { return };
            f.gap(16.0);
            f.add(32.0, |ui, r| match smooth_core::color::Color::parse(&n.body) {
                _ if !n.aumid.is_empty() || n.face.is_some() => ui.sender(n, r.center(34.0, 34.0)),
                Some(picked) => ui.p.fill(r.center(30.0, 30.0), 9.0, picked),
                None if n.app == smooth_core::APP => super::welcome::drops(ui, r.center(26.0, 26.0)),
                None => ui.p.icon_mid(g::BELL, r, 20.0, c.dim),
            });
            f.gap(13.0);
            let body = n.body.replace('\n', " · ");
            let w = f.sh.measure(&n.title, 13.5, 600, None).0.max(f.sh.measure(&body, 12.5, 400, None).0).clamp(150.0, 330.0).ceil() + 2.0;
            f.add(w, |ui, r| {
                ui.text(if n.title.is_empty() { &n.app } else { &n.title }, rect(r.x, 11.0, r.w, 20.0), 13.5, 600, c.text);
                ui.text(if body.is_empty() { &n.app } else { &body }, rect(r.x, 31.0, r.w, 18.0), 12.5, 400, c.dim);
            });
            f.gap(8.0);
            f.add(30.0, |ui, r| {
                ui.icon_button(r.center(28.0, 28.0), g::CLOSE, tr("Dismiss"), Act::NoteDismiss(n.id));
            });
            f.gap(12.0);
        }
        Pill::Shot => {
            let Some((shot, item, place)) = st.shot.and_then(|s| Some((s, st.stash.get(s.id)?, shot_place(st)?))) else { return };
            f.gap(place.x);
            f.add(place.w, |ui, r| {
                let r = r.center(place.w, place.h);
                match item.face().and_then(|p| st.icon(&format!("{}{p}", crate::icons::BIG))) {
                    Some(b) if !shot.away => {
                        ui.p.image(&b, r, SHOT_ROUND, 1.0);
                        ui.p.stroke(r, SHOT_ROUND, 1.0, c.line);
                    }
                    // Its place, until it is there.
                    _ => ui.p.fill(r, SHOT_ROUND, c.track),
                }
            });
            f.gap(SHOT_SIDE);
            let (title, sub) = (super::clips::shot_name(st), tr("Drag it anywhere"));
            let w = f.sh.measure(title, 13.0, 600, None).0.max(f.sh.measure(sub, 11.5, 400, None).0).ceil() + 2.0;
            f.add(w, |ui, r| {
                ui.text(title, two_lines(r).0, 13.0, 600, c.text);
                ui.text(sub, two_lines(r).1, 11.5, 400, c.dim);
            });
            f.gap(20.0);
        }
        Pill::Code => {
            let Some(k) = &st.code else { return };
            f.gap(18.0);
            f.icon(g::KEY, 13.0, c.dim);
            f.gap(9.0);
            f.text(&spaced(&k.digits), TEXT, 600, c.text);
            f.gap(10.0);
            f.icon(if k.copied { g::CHECK } else { g::COPY }, 13.0, if k.copied { c.good } else { c.dim });
            f.gap(18.0);
        }
        Pill::Volume => {
            // The wheel or Ctrl+click on an app's button shows that app's own volume for a moment, instead of the master's.
            let louder = st.louder.as_ref().filter(|_| st.brightness_hint.is_none());
            let v = if let Some(hint) = st.brightness_hint {
                hint
            } else if let Some((_, volume, muted)) = louder {
                if *muted { 0.0 } else { *volume }
            } else if st.sound.muted {
                0.0
            } else {
                st.sound.volume
            };
            // The keys go in steps of ten; the line glides from one to the next.
            let long = if st.brightness_hint.is_some() { st.brightness_shown } else { v };
            f.gap(16.0);
            match louder {
                Some((id, _, _)) => f.add(18.0, |ui, r| ui.picture(&IconRef::App(id.clone()), r.center(18.0, 18.0))),
                None => f.icon(if st.brightness_hint.is_some() { g::SUN } else { volume_glyph(st) }, 16.0, c.text),
            };
            f.gap(12.0);
            f.add(130.0, |ui, r| {
                if st.brightness_hint.is_none() && louder.is_none() {
                    let hit = r.center(r.w, 26.0);
                    let spot = ui.spot(hit, tr("Volume"), 8.0, Act::Slide(Slide::Volume));
                    spot.glow = None;
                    spot.role = Role::Slider;
                    spot.value = v;
                }
                let b = rect(r.x, r.cy() - 3.0, r.w, 6.0);
                ui.p.fill(b, 3.0, c.track);
                ui.p.fill(rect(b.x, b.y, (b.w * long).max(if long > 0.0 { 6.0 } else { 0.0 }), b.h), 3.0, c.accent);
            });
            f.gap(12.0);
            if let Some((_, _, true)) = louder {
                f.sized(&tr("Muted").to_string(), "100%", TEXT, 600, c.text);
            } else {
                f.sized(&percent(v), "100%", TEXT, 600, c.text);
            }
            f.gap(16.0);
        }
        Pill::Next(start, title) => {
            let min = (start - st.now + 59) / 60;
            f.gap(16.0);
            f.icon(g::CALENDAR, 15.0, c.accent);
            f.gap(10.0);
            let w = f.sh.measure(&title, 13.0, 600, None).0.min(210.0).ceil() + 1.0;
            f.add(w, |ui, r| ui.text(&title, on_line(r, 13.0), 13.0, 600, c.text));
            f.gap(8.0);
            f.text(&if min > 0 { tr("in {}").replace("{}", &format!("{min} {}", tr("min"))) } else { tr("now").to_string() }, 13.0, 400, c.dim);
            f.gap(18.0);
        }
    }
}

/// What goes on for longer on an upright bar, where there is room for a sign and a number below it.
fn brief(f: &mut Flow, st: &State, what: Pill) {
    let c = f.c;
    match what {
        Pill::Agents => {
            let list = st.busy_agents();
            let waits = list.first().is_some_and(|a| a.phase.waits());
            f.gap(10.0);
            f.add(26.0, |ui, r| match st.t3() {
                Some(a) => ui.picture(&IconRef::App(a.id.clone()), r.center(26.0, 26.0)),
                None => ui.p.icon_mid(g::CODE, r, 16.0, c.dim),
            });
            f.gap(3.0);
            f.text(&list.len().to_string(), 13.0, 600, if waits { c.warn } else { c.text });
            f.gap(8.0);
        }
        Pill::Media => {
            let Some(t) = &st.track else { return };
            f.gap(8.0);
            f.add(30.0, |ui, r| {
                let r = r.center(30.0, 30.0);
                match &st.cover {
                    Some(k) => ui.p.image(&k.1, r, 9.0, 1.0),
                    None => ui.picture(&IconRef::App(t.app.clone()), r),
                }
            });
            f.gap(6.0);
            f.add(18.0, |ui, r| ui.out.wave = Some((r.center(26.0, 18.0), music_color(st))));
            f.gap(9.0);
        }
        Pill::Timer => {
            let Some(t) = &st.timer else { return };
            let left = t.left().as_secs_f32();
            f.gap(9.0);
            f.add(28.0, |ui, r| {
                ui.p.ring(r.cx(), r.cy(), 12.0, 3.0, left / t.total.max(1) as f32, c.accent, c.track);
                ui.p.icon_mid(if t.paused.is_some() { g::PAUSE } else if t.focus { g::FOCUS } else { g::TIMER }, r, 11.0, c.dim);
            });
            f.gap(2.0);
            f.sized(&countdown(left.ceil() as i64), &countdown(t.total), 12.5, 600, c.text);
            f.gap(9.0);
        }
        Pill::Next(start, _) => {
            let min = (start - st.now + 59) / 60;
            f.gap(10.0);
            f.icon(g::CALENDAR, 15.0, c.accent);
            f.gap(2.0);
            f.text(&if min > 0 { min.to_string() } else { tr("now").to_string() }, 13.0, 600, c.text);
            f.text(if min > 0 { tr("min") } else { "" }, 10.5, 400, c.dim);
            f.gap(8.0);
        }
        Pill::Code => {
            let Some(k) = &st.code else { return };
            f.gap(12.0);
            f.icon(g::KEY, 13.0, c.dim);
            f.gap(4.0);
            for part in spaced(&k.digits).split([' ', '-']) {
                f.text(part, 15.0, 600, c.text);
            }
            f.gap(6.0);
            f.icon(if k.copied { g::CHECK } else { g::COPY }, 13.0, if k.copied { c.good } else { c.dim });
            f.gap(12.0);
        }
        Pill::Volume => {
            let bright = st.brightness_hint;
            let louder = st.louder.as_ref().filter(|_| bright.is_none());
            let v = if let Some(hint) = bright {
                hint
            } else if let Some((_, volume, muted)) = louder {
                if *muted { 0.0 } else { *volume }
            } else if st.sound.muted {
                0.0
            } else {
                st.sound.volume
            };
            let full = if bright.is_some() { st.brightness_shown } else { v };
            f.gap(9.0);
            f.add(30.0, |ui, r| {
                ui.p.ring(r.cx(), r.cy(), 13.5, 2.8, full, c.accent, c.track);
                match louder {
                    Some((id, _, _)) => ui.picture(&IconRef::App(id.clone()), r.center(22.0, 22.0)),
                    None => ui.p.icon_mid(if bright.is_some() { g::SUN } else { volume_glyph(st) }, r, 13.0, c.text),
                }
            });
            f.gap(2.0);
            if let Some((_, _, true)) = louder {
                f.sized(&tr("Muted").to_string(), "100%", 12.5, 600, c.text);
            } else {
                f.sized(&percent(v), "100%", 12.5, 600, c.text);
            }
            f.gap(9.0);
        }
        Pill::Shot => {
            let Some((shot, item, place)) = st.shot.and_then(|s| Some((s, st.stash.get(s.id)?, shot_place(st)?))) else { return };
            f.gap(place.y);
            f.add(place.h, |ui, r| {
                let r = r.center(place.w, place.h);
                match item.face().and_then(|p| st.icon(&format!("{}{p}", crate::icons::BIG))) {
                    Some(b) if !shot.away => {
                        ui.p.image(&b, r, SHOT_ROUND, 1.0);
                        ui.p.stroke(r, SHOT_ROUND, 1.0, c.line);
                    }
                    // Its place, until it is there.
                    _ => ui.p.fill(r, SHOT_ROUND, c.track),
                }
            });
            f.gap(5.0);
            f.icon(g::CAMERA, 13.0, c.dim);
            f.gap(11.0);
        }
        // A notification lies down to be read, and otherwise there is nothing to tell.
        _ => f.add(pill_h(st), |ui, r| ui.p.circle(r.cx(), r.cy(), 3.5, c.accent)),
    }
}
/// The clock of an upright bar: the hours close above the minutes, large and always with two figures, and then the rest.
fn lines(f: &mut Flow, st: &State, time: &str, date: &[&str]) {
    let c = f.c;
    let (figures, rest) = clock_lines(time);
    for n in &figures {
        f.add(18.0, |ui, r| ui.center(n, r, 18.0, 600, c.text));
    }
    for part in &rest {
        f.text(part, 11.0, 400, c.dim);
    }
    f.gap(4.0);
    let (weight, color) = clock_style(st, Section::Date);
    for part in date {
        f.text(part, 11.5, weight, color);
    }
}

/// `4:16:09 PM` → `04` and `16`, then `09` and `PM`.
fn clock_lines(time: &str) -> (Vec<String>, Vec<String>) {
    let mut figures: Vec<String> = time.split(|c: char| !c.is_ascii_digit()).filter(|n| !n.is_empty()).map(|n| format!("{n:0>2}")).collect();
    let mut rest = figures.split_off(figures.len().min(2));
    rest.extend(Some(time.chars().filter(|c| c.is_alphabetic()).collect::<String>()).filter(|h| !h.is_empty()));
    (figures, rest)
}

/// `482913` → `482 913`.
pub fn spaced(d: &str) -> String {
    let n = d.chars().count();
    if n < 5 || d.contains(['-', ' ']) {
        return d.into();
    }
    d.chars().take(n / 2).chain([' ']).chain(d.chars().skip(n / 2)).collect()
}

/// A one-time code from a notification.
pub fn code(ui: &mut Ui) {
    let Some(k) = &ui.st.code else { return };
    let c = ui.c;
    let mut a = ui.p.area().inset(22.0, 20.0);
    let mut head = a.cut_top(22.0);
    ui.icon_button(head.cut_right(24.0), g::CLOSE, tr("Close"), Act::Close);
    ui.p.icon_mid(g::KEY, head.cut_left(18.0), 14.0, c.dim);
    head.cut_left(8.0);
    ui.text(&tr("Code from {}").replace("{}", &k.from), head, 13.0, 400, c.dim);
    a.cut_top(16.0);
    let row = a.cut_top(60.0);
    let n = k.digits.chars().count();
    let half = if n >= 5 { n / 2 } else { n };
    let (w, gap, mid) = (((row.w - 16.0) / n as f32 - 6.0).min(48.0), 6.0, 14.0);
    let total = n as f32 * w + (n as f32 - 1.0) * gap + if half < n { mid - gap } else { 0.0 };
    let mut x = row.cx() - total / 2.0;
    for (i, ch) in k.digits.chars().enumerate() {
        let r = rect(x, row.y, w, row.h);
        ui.p.fill(r, 13.0, if k.copied { c.good.alpha(0.22) } else { c.card });
        ui.center(&ch.to_string(), r, 28.0, 600, if k.copied { c.good } else { c.text });
        x += w + if i + 1 == half { mid } else { gap };
    }
    let b = a.cut_bottom(38.0);
    let (gl, l) = if k.copied { (g::CHECK, tr("Copied")) } else { (g::COPY, tr("Copy")) };
    ui.button(b, Some(gl), l, if k.copied { Kind::Normal } else { Kind::Primary }, Act::CopyCode);
}

#[cfg(test)]
mod tests {
    #[test]
    fn show_desktop_is_a_button_without_a_panel() {
        use super::*;
        let look = smooth_platform::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None };
        let st = State::new(Default::default(), look);
        assert!(matches!(whole(&st, Island::ShowDesktop), Some((_, Act::ShowDesktop))));
    }

    #[test]
    fn date_can_match_the_time_in_either_theme() {
        use super::*;
        for dark in [true, false] {
            let look = smooth_platform::util::SystemLook { dark, transparency: true, animations: true, h24: true, language: "en", accent: None };
            let mut st = State::new(Default::default(), look);
            st.pal = Palette::new(dark, st.accent, st.cfg.look.tint);
            let time = clock_style(&st, Section::Time);
            assert_eq!(time, (600, st.pal.text));
            assert_eq!(clock_style(&st, Section::Date), (400, st.pal.dim));
            st.cfg.general.uniform_clock_style = true;
            assert_eq!(clock_style(&st, Section::Date), time);
            assert_eq!(clock_style(&st, Section::Time), time);
        }
    }

    #[test]
    fn the_upright_clock_has_two_figures_in_a_line() {
        for (time, first, then) in [("16:29", "16 29", ""), ("4:16 AM", "04 16", "AM"), ("4:16:09 PM", "04 16", "09 PM"), ("16.29", "16 29", "")] {
            let (figures, rest) = super::clock_lines(time);
            assert_eq!((figures.join(" ").as_str(), rest.join(" ").as_str()), (first, then));
        }
    }
    #[test]
    fn codes_are_split_in_half() {
        assert_eq!(super::spaced("482913"), "482 913");
        assert_eq!(super::spaced("1234"), "1234");
        assert_eq!(super::spaced("AB-12-CD"), "AB-12-CD");
    }
}
