//! One screen: its two windows, the islands and whatever is open above them.
use crate::clips::Flight;
use crate::layout;
use crate::state::*;
use crate::surface::{px, Cx, Place, Surface};
use crate::ui::{Ctx, Spot};
use crate::views;
use crate::win;
use smooth_compose::parts::{Frame, Lens};
use smooth_compose::play::{Away, Carrier, Held, Touch};
use smooth_compose::{Backdrop, Bitmap, Coming, Gfx, GlassStyle, Layer, Path, Shape, Thumbs};
use smooth_core::config::{Edge, Hide, Island, Stand};
use smooth_core::layout::Seat;
use smooth_core::{rect, Rect};
use smooth_motion::Motion;
use smooth_platform::taskbar::{strip_rect, Strip};
use smooth_platform::util::Monitor;
use smooth_platform::wins::{self, Landing};
use std::rc::Rc;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::System::WinRT::Composition::ICompositorDesktopInterop;
use windows::UI::Composition::Desktop::DesktopWindowTarget;
use windows::UI::Composition::*;

/// Something open on a screen.
#[derive(Clone, Debug, PartialEq)]
pub struct Panel {
    pub what: What,
    pub monitor: isize,
    /// What it belongs to: an island, a button, the point of a click.
    pub from: Rect,
}

/// A window taken from the bar by its picture, on its way to another place.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cargo {
    pub win: isize,
    /// The pointer, on the desktop, and where on the picture it holds it, in units of the interface.
    pub at: (i32, i32),
    pub grip: (f32, f32),
    /// The part of the desktop where letting go puts it back.
    pub home: Rect,
    /// Where it goes when it is let go now, if anywhere.
    pub to: Option<Landing>,
}

/// The same glass, only `part` as wide.
fn narrow(s: Shape, part: f32) -> Shape {
    let w = (s.rect.w * part).max(s.radius * 2.0);
    Shape { rect: rect(s.rect.cx() - w / 2.0, s.rect.y, w, s.rect.h), ..s }
}
/// Move the islands of the group of the apps along the bar until the apps begin at `at` again, as far as there is room.
fn keep_still(places: &mut [(Island, Rect)], edge: Edge, screen: (f32, f32), at: f32, with: impl Fn(Island) -> bool) {
    let ends = |r: Rect| { let s = edge.seat(screen, r); (s.at, s.end()) };
    let Some(now) = places.iter().find(|p| p.0 == Island::Apps).map(|p| ends(p.1).0) else { return };
    let (lo, hi) = places.iter().filter(|p| with(p.0)).map(|p| ends(p.1)).fold((f32::MAX, f32::MIN), |a, e| (a.0.min(e.0), a.1.max(e.1)));
    let (mut low, mut high) = (layout::MARGIN, edge.turn(screen).0 - layout::MARGIN);
    for (a, b) in places.iter().filter(|p| !with(p.0)).map(|p| ends(p.1)) {
        if b <= lo { low = low.max(b + layout::GAP) } else { high = high.min(a - layout::GAP) }
    }
    let by = (at - now).min((high - hi).max(0.0)).max((low - lo).min(0.0));
    places.iter_mut().filter(|p| with(p.0)).for_each(|p| p.1 = edge.slide(p.1, ends(p.1).0 + by));
}
/// Which island a panel grows out of, if it does.
pub fn grows_from(st: &State, w: &What) -> Option<Island> {
    if floats(st, w) || matches!(w, What::Start) && !st.general().replace_taskbar {
        None
    } else {
        panel_owner(st, w)
    }
}
/// Whether the apps stay to be seen along the edge of Start, because it grows out of them. Else the one that is looked for
/// would be gone as soon as Start is called, and over a game there is no other way to it.
pub fn apps_stay(st: &State) -> bool {
    grows_from(st, &What::Start) == Some(Island::Apps)
}
/// Whether a panel that could grow out of the bar opens above its button instead.
pub fn floats(st: &State, w: &What) -> bool {
    st.cfg.bar.floats() && panel_owner(st, w).is_some()
}

/// The island that normally expands, even when the panel is set to float.
pub fn panel_owner(st: &State, w: &What) -> Option<Island> {
    match w {
        // The apps turn into Start, which has its button among them.
        What::Start if st.cfg.bar.start_at_icon => Some(Island::Apps),
        What::Home | What::Start | What::Code | What::Clips | What::Shot => Some(Island::Pill),
        What::Quick(_) => Some(Island::Status),
        _ => None,
    }
}
/// The panel of one thing in the bar, such as the memory or the weather.
pub fn tile(w: &What) -> bool {
    matches!(w, What::Weather | What::Widget(_))
}
/// The panel of one thing in the bar comes out of that, as others do out of their island. Beside an upright bar all of them do.
fn springs(st: &State, w: &What) -> bool {
    tile(w) || *w == What::Run || st.cfg.bar.edge.upright() && panel_owner(st, w).is_some()
}
pub fn in_the_middle(w: &What) -> bool {
    matches!(w, What::Settings(_) | What::Welcome(_) | What::Switcher | What::Find)
}

/// How long an island takes to turn from the picture of the wallpaper to what is really behind it, and back.
const FADE: Duration = Duration::from_millis(160);
/// A panel that stands turns so slowly from the picture of what is behind it to the blur of Windows that nobody sees it.
const SETTLE: Duration = Duration::from_millis(500);
/// How deep a panel is when it begins to come out of what was clicked.
const SPROUT: f32 = 26.0;
/// How long the islands need at most to come over the edge.
const ARRIVE: Duration = Duration::from_millis(700);
/// Does one of these windows lie under an island at `r`, on the screen that begins at `corner`?
fn covers(wins: &[(i32, i32, i32, i32)], corner: (i32, i32), scale: f32, r: Rect) -> bool {
    let r = px(r, scale).offset(corner.0 as f32, corner.1 as f32);
    wins.iter().any(|w| (w.0 as f32) < r.right() && w.2 as f32 > r.x && (w.1 as f32) < r.bottom() && w.3 as f32 > r.y)
}

/// What the Run window opens out of: the part of it next to that point.
fn bud(r: Rect, (x, y): (f32, f32)) -> Rect {
    let (w, h) = (r.w * 0.72, (r.h * 0.3).max(36.0).min(r.h));
    rect((x - w / 2.0).clamp(r.x, r.right() - w), (y - h / 2.0).clamp(r.y, r.bottom() - h), w, h)
}

/// How much of the bar a screen shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Here,
    /// Only the pill, because it has something to say.
    Pill,
    /// Nothing of it, but there is a panel in the middle of the screen.
    Panel,
    /// Nothing at all, and the window is gone too.
    Gone,
}

/// What decides about that.
#[derive(Clone, Copy, Debug, Default)]
pub struct Scene {
    /// The bar is not wanted right now.
    pub away: bool,
    /// The pointer called it back.
    pub revealed: bool,
    /// Something belonging to the bar is open.
    pub used: bool,
    pub middle: bool,
    pub news: bool,
}
impl Side {
    pub fn of(s: Scene) -> Side {
        match s {
            _ if !s.away || s.revealed || s.used => Side::Here,
            _ if s.news => Side::Pill,
            _ if s.middle => Side::Panel,
            _ => Side::Gone,
        }
    }
    pub fn shows(self, i: Island) -> bool {
        match self {
            Side::Here => true,
            Side::Pill => i == Island::Pill,
            Side::Panel | Side::Gone => false,
        }
    }
}

#[derive(Default, Clone)]
pub struct Shown {
    pub settings_pos: Option<(f32, f32)>,
    pub panel: Option<Panel>,
    pub menu: Option<Panel>,
    pub tip: Option<Panel>,
    /// The colour preview outlives hover and the bar itself.
    pub picker: Option<Panel>,
    /// An island under the pointer while it is being dragged, and the pointer's place.
    pub held: Option<(Island, f32)>,
    /// On this screen the wheel turns an app: it stays under the pointer, however wide the pill gets.
    pub still: Option<isize>,
    pub cargo: Option<Cargo>,
}

/// The layers of a screen, from the top.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slot {
    Menu,
    Sheet,
    Pop,
    Bar(Island),
}

pub struct Overlay {
    /// Where its bar is. A bar at another edge is a new overlay.
    pub edge: Edge,
    pub m: Monitor,
    pub scale: f32,
    pub ctx: Ctx,
    pub show: isize,
    pub input: isize,
    pub input_bounds: (i32, i32, i32, i32),
    gfx: Rc<Gfx>,
    _target: DesktopWindowTarget,
    /// The islands, and what opens above them.
    bars: ContainerVisual,
    panels: ContainerVisual,
    touch: Touch,
    style: GlassStyle,
    wall: Option<Layer>,
    pub(crate) frost_moving: bool,
    /// Of which glass, where, and the window with the blur beneath it.
    frost: Vec<(usize, [i32;5], Option<win::Frost>)>,
    /// Those nothing needs any more, and until when they stay, see `spend`.
    spent: Vec<(Instant, win::Frost)>,
    frame_layer: Option<Layer>,
    panel_frame: Option<Rc<Bitmap>>,
    /// The screen as it was before a panel opened, and where the panel is that the picture was made for.
    panel_screen: Option<(smooth_platform::image::Pixels, Option<Rect>)>,
    lens: Lens,
    thumbs: Thumbs,
    strip: Option<Strip>,
    strip_at: Option<Instant>,
    pub bar: Vec<(Island, Surface)>,
    /// What takes each of them over the edge and back.
    carriers: Vec<(Island, Carrier)>,
    pop: Option<Surface>,
    sheet: Option<Surface>,
    /// What the panel beside an upright bar came out of, and goes back into.
    origin: Option<Shape>,
    menu: Option<Surface>,
    tip: Option<Surface>,
    /// The picture under the pointer, and the outline and the shade of the place the window goes to.
    cargo: Option<Surface>,
    target: Option<[Frame; 2]>,
    leaving: Vec<(Surface, Option<Carrier>)>,
    /// Drag previews fading out after a drop, and when to remove them.
    fading_drags: Vec<(ContainerVisual, Instant)>,
    /// Only one screenshot can own the pill. Fading clipboard drags are independent.
    shot_flight: Option<ContainerVisual>,
    /// What is being dragged out of the stash.
    held: Option<Held>,
    drag_strip: bool,
    region: Vec<(i32, i32, i32, i32, i32)>,
    /// The islands cast a shadow.
    shaded: bool,
    /// How dense the colour of panels is.
    tint: f32,
    pub side: Side,
    /// The pill is out without the others, so it takes the middle of the screen.
    alone: bool,
    /// What was out of sight goes to its new place unseen.
    unseen: bool,
    /// Something is full screen here, and the edge belongs to it.
    kept_off: bool,
    /// The windows behind the bar, as a game in full screen is under what is in front of it: `left, top, right, bottom`.
    under: Vec<(i32, i32, i32, i32)>,
    /// When the islands have come back over the edge. Until then nothing can lie beneath them.
    arrived: Instant,
    hide_at: Option<Instant>,
}

impl Overlay {
    pub fn new(gfx: &Rc<Gfx>, st: &State, m: &Monitor) -> Result<Overlay> {
        let (show, input) = win::pair(m.x, m.y, m.w, m.h)?;
        Self::inside(gfx, st, m, show, input).inspect_err(|_| {
            win::destroy(input);
            win::destroy(show);
        })
    }
    fn inside(gfx: &Rc<Gfx>, st: &State, m: &Monitor, show: isize, input: isize) -> Result<Overlay> {
        let scale = m.scale * st.cfg.general.size.factor();
        let c = &gfx.compositor;
        // Not the topmost layer: live pictures of windows go above it.
        let target = unsafe { c.cast::<ICompositorDesktopInterop>()?.CreateDesktopWindowTarget(smooth_platform::util::hwnd(show), false)? };
        let root = c.CreateContainerVisual()?;
        target.SetRoot(&root)?;
        let (bars, panels) = (c.CreateContainerVisual()?, c.CreateContainerVisual()?);
        let glow = st.pal.accent;
        let touch = Touch::new(gfx, st.cfg.bar.edge.turn((620.0 * scale, 150.0 * scale)), glow.alpha(0.55))?;
        root.Children()?.InsertAtTop(&touch.visual)?;
        root.Children()?.InsertAtTop(&bars)?;
        root.Children()?.InsertAtTop(&panels)?;
        let o = Overlay {
            edge: st.cfg.bar.edge,
            ctx: Ctx { apps: 0, monitor: m.id, w: m.w as f32 / scale, h: m.h as f32 / scale },
            m: m.clone(),
            scale,
            show,
            input,
            input_bounds: (0, 0, 1, 1),
            gfx: gfx.clone(),
            _target: target,
            bars,
            panels,
            touch,
            style: GlassStyle::new(gfx, Backdrop::Solid, scale, Self::shadow(st), Self::under(st))?,
            wall: None,
            frost_moving: false,
            frost: Vec::new(),
            frame_layer: None,
            spent: vec![],
            panel_frame: None,
            panel_screen: None,
            lens: Lens::new(gfx)?,
            thumbs: Thumbs::new(show),
            strip: None,
            strip_at: None,
            bar: vec![],
            carriers: vec![],
            pop: None,
            sheet: None,
            origin: None,
            menu: None,
            tip: None,
            cargo: None,
            target: None,
            leaving: vec![],
            fading_drags: vec![],
            shot_flight: None,
            held: None,
            drag_strip: false,
            region: vec![],
            side: Side::Here,
            shaded: false,
            tint: Self::tint(st),
            alone: false,
            unseen: false,
            kept_off: false,
            under: vec![],
            arrived: Instant::now(),
            hide_at: None,
        };
        win::visible(show, true);
        win::visible(input, true);
        Ok(o)
    }
    fn shadow(st: &State) -> f32 {
        if st.pal.dark {
            0.45
        } else {
            0.25
        }
    }
    fn tint(st: &State) -> f32 {
        (st.pal.tint.0.a + st.pal.tint.1.a) / 2.0
    }
    fn under(st: &State) -> smooth_compose::Under {
        let s = st.cfg.look.shadow;
        smooth_compose::Under { strength: s.strength / 100.0, size: s.size / 100.0, drop: s.drop / 100.0 }
    }
    /// Pixels of the window as units of the interface.
    pub fn point(&self, x: i32, y: i32) -> (f32, f32) {
        (x as f32 / self.scale, y as f32 / self.scale)
    }
    /// Where that is as the bar sees it.
    fn seat(&self, r: Rect) -> Seat {
        self.edge.seat((self.ctx.w, self.ctx.h), r)
    }
    /// How far along the bar a point of the desktop is, in units of the interface.
    pub fn along(&self, sx: i32, sy: i32) -> f32 {
        self.edge.turn(self.desktop_point(sx, sy)).0
    }
    /// How many pixels a point of the desktop is away from the edge the bar is at.
    pub fn depth(&self, sx: i32, sy: i32) -> i32 {
        self.edge.seat((self.m.w as f32, self.m.h as f32), rect((sx - self.m.x) as f32, (sy - self.m.y) as f32, 0.0, 0.0)).off as i32
    }
    /// Pixels of the desktop as units of the interface on this screen.
    pub fn desktop_point(&self, sx: i32, sy: i32) -> (f32, f32) {
        self.point(sx - self.m.x, sy - self.m.y)
    }

    /// Glass made of a blurred picture of the wallpaper; `None` for live blur or a plain colour.
    pub fn restyle(&mut self, st: &State, motion: Motion, solid: bool, wall: Option<&Rc<Bitmap>>, live: bool) -> Result<()> {
        let mut still = None;
        if !live || solid || !st.permanent.active { self.clear_frost(); }
        self.frame_layer = None;
        if !live || solid || !st.permanent.active { self.panel_frame = None; }

        let backdrop = match wall {
            _ if solid => Backdrop::Solid,
            Some(b) => {
                let l = self.gfx.layer()?;
                l.paint(b.w as f32, b.h as f32, 1.0, |p| p.image(b, p.area(), 0.0, 1.0))?;
                l.stretch()?;
                let brush = l.brush().cast()?;
                self.wall = Some(l);
                if live {
                    still = Some(brush);
                    Backdrop::Live
                } else {
                    Backdrop::Wallpaper(brush)
                }
            }
            None if live => Backdrop::Live,
            None => Backdrop::Solid,
        };
        self.style = GlassStyle::new(&self.gfx, backdrop, self.scale, Self::shadow(st), Self::under(st))?;
        self.style.still = still;
        self.tint = Self::tint(st);
        self.shaded = st.cfg.look.shadow.on(st.permanent.active);
        self.style.limited_host = st.permanent.active && live && !solid;
        if self.style.limited_host {
            let frame = self.gfx.layer()?;
            if let Some(b) = self.panel_frame.as_ref().or(wall) {
                frame.paint(b.w as f32, b.h as f32, 1.0, |p| p.image(b, p.area(), 0.0, 1.0))?;
            } else {
                frame.paint(1.0, 1.0, 1.0, |_| {})?;
            }
            frame.stretch()?;
            self.style.frame = Some(frame.brush().cast()?);
            self.frame_layer = Some(frame);
        }
        let cx = Cx { gfx: &self.gfx, st, motion, ctx: self.ctx, scale: self.scale, lens: &self.lens };
        for s in self.bar.iter_mut().map(|b| &mut b.1).chain([&mut self.pop, &mut self.sheet, &mut self.menu, &mut self.tip, &mut self.cargo].into_iter().flatten()) {
            s.redo(&cx, &self.style)?;
        }
        self.target = None;
        Ok(())
    }

    pub fn retint(&mut self, st: &State, motion: Motion) -> Result<()> {
        self.tint = Self::tint(st);
        let cx = Cx { gfx: &self.gfx, st, motion, ctx: self.ctx, scale: self.scale, lens: &self.lens };
        for surface in self.bar.iter_mut().map(|(_, surface)| surface)
            .chain([&mut self.pop, &mut self.sheet, &mut self.menu, &mut self.tip, &mut self.cargo].into_iter().flatten()) {
            surface.retint(&cx)?;
        }
        Ok(())
    }

    /// Keep maximised windows off the bar.
    pub fn reserve(&mut self, st: &State, on: bool) {
        let (deep, gap) = self.kept_free(st);
        if !on || deep + gap == 0 {
            self.strip = None;
            self.strip_at = None;
            return;
        }
        self.strip.get_or_insert_with(|| Strip::new(self.show, win::STRIP)).set(&self.m, self.edge, deep, gap);
        self.strip_at = Some(Instant::now());
    }
    /// How much maximised windows leave free at the edge of the bar, and at the others.
    fn kept_free(&self, st: &State) -> (i32, i32) {
        let bar = &st.cfg.bar;
        let px = |v: f32| (v * self.scale).round() as i32;
        let gap = if bar.gap_around { px(f32::from(bar.work_area_gap)) } else { 0 };
        (if bar.reserve_space && bar.hide == Hide::Never { px(layout::reserved_depth(st)) } else { gap }, gap)
    }
    /// Re-apply the reserved strip if Explorer dropped it from this screen's work area.
    pub fn check_strip(&mut self, st: &State) {
        if self.strip.is_none() || self.strip_at.is_some_and(|t| t.elapsed() < Duration::from_secs(1)) {
            return;
        }
        let (deep, gap) = self.kept_free(st);
        if smooth_platform::taskbar::work_area(self.m.id).is_some_and(|w| smooth_platform::taskbar::uncovered(w, &self.m, self.edge, deep, gap)) {
            self.reserve(st, true);
        }
    }
    /// The part of the monitor the bar needs, down to the edge: `left, top, right, bottom`.
    pub fn area(&self, st: &State) -> (i32, i32, i32, i32) {
        let r = strip_rect(&self.m, self.edge, (layout::bar_depth(st) * self.scale).round() as i32);
        (r.left, r.top, r.right, r.bottom)
    }
    /// Has Windows moved our window away from its screen, or given it another size?
    pub fn misplaced(&self) -> bool {
        win::place_of(self.show).is_some_and(|p| p != (self.m.x, self.m.y, self.m.w, self.m.h))
    }
    /// Where the pills are. The inner edge of `area` is left out: a maximised window may hang a little into it.
    pub fn pills(&self, st: &State) -> (i32, i32, i32, i32) {
        let r = strip_rect(&self.m, self.edge, (layout::bar_depth(st) * self.scale).round() as i32 - (10.0 * self.scale).round() as i32);
        (r.left, r.top, r.right, r.bottom)
    }
    pub fn forget_strip(&mut self) {
        self.strip = None;
        self.strip_at = None;
    }

    /// How far `island` still has to go once the panel that grew out of the bar is gone: Start pushes the others apart.
    pub fn way_back(&self, st: &State, island: Island) -> (f32, f32) {
        let mut ctx = self.ctx;
        let home = layout::islands(st, &self.gfx.shared, &mut ctx, None).into_iter().find(|p| p.0 == island).map(|p| p.1);
        match (self.bar.iter().find(|b| b.0 == island), home) {
            (Some((_, s)), Some(r)) if matches!(s.what, What::Island(_)) => (r.cx() - s.rect.cx(), r.cy() - s.rect.cy()),
            _ => (0.0, 0.0),
        }
    }

    /// Bring everything on this screen in line with the state.
    pub fn refresh(&mut self, st: &State, motion: Motion, shown: &Shown, dirty: u32) -> Result<()> {
        let sh = self.gfx.shared.clone();
        let mine = |p: &Option<Panel>| p.clone().filter(|p| p.monitor == self.m.id);
        let (panel, menu, tip) = (mine(&shown.panel), mine(&shown.menu), mine(&shown.picker).or_else(|| mine(&shown.tip)));
        // Reuse the screen-aligned glass texture while switching between panels.
        // Never sample again while our own panel is in the frame.
        let needs_frame = self.style.limited_host && (panel.is_some() || menu.is_some() || tip.is_some());
        if !needs_frame {
            (self.panel_frame, self.panel_screen) = (None, None);
        } else if self.panel_screen.is_none() {
            self.panel_screen = win::panel_background(self.m.x, self.m.y, self.m.w, self.m.h).map(|p| (p, None));
        }
        let grown = panel.as_ref().and_then(|p| Some((grows_from(st, &p.what).filter(|i| st.shows_on(self.m.id, *i))?, views::size(st, &sh, self.ctx, &p.what))));
        let mut places = layout::islands(st, &sh, &mut self.ctx, grown);
        // Adding a pin changes the width of the whole bar. Keep the switches under the pointer.
        if matches!(panel.as_ref().map(|p| &p.what), Some(What::Quick(Quick::Tray))) {
            let old = self.surface(Slot::Bar(Island::Status)).filter(|s| s.what == What::Quick(Quick::Tray));
            if let (Some(old), Some((_, new))) = (old, places.iter().find(|p| p.0 == Island::Status)) {
                let dx = old.rect.x - new.x;
                places.retain_mut(|(i, r)| {
                    // Those at the ends of the bar do not move with the others.
                    if st.cfg.bar.stand(*i) == st.cfg.bar.stand(Island::Status) {
                        r.x += dx;
                    }
                    *i == Island::Status || (r.x >= layout::MARGIN && r.right() <= self.ctx.w - layout::MARGIN)
                });
            }
        }
        if shown.still == Some(self.m.id) && grown.is_none() {
            if let Some(old) = self.surface(Slot::Bar(Island::Apps)).map(|s| self.seat(s.rect)) {
                keep_still(&mut places, self.edge, (self.ctx.w, self.ctx.h), old.at, |i| st.cfg.bar.stand(i) == st.cfg.bar.stand(Island::Apps));
            }
        }
        if self.alone && st.cfg.bar.stand(Island::Pill) == Stand::Row {
            if let Some(p) = places.iter_mut().find(|p| p.0 == Island::Pill) {
                let (all, len) = (self.edge.turn((self.ctx.w, self.ctx.h)).0, self.edge.turn((p.1.w, p.1.h)).0);
                p.1 = self.edge.slide(p.1, ((all - len) / 2.0).round());
            }
        }
        if let Some((i, x)) = shown.held {
            if let Some(p) = places.iter_mut().find(|p| p.0 == i) {
                p.1 = self.edge.slide(p.1, x - self.edge.turn((p.1.w, p.1.h)).0 / 2.0);
            }
        }
        // What floats: at most one popover, one sheet, one menu, one tooltip.
        let floating = |p: &Option<Panel>, sheet: bool| p.clone().filter(|p| grown.is_none() && in_the_middle(&p.what) == sheet);
        let ctx = self.ctx;
        let side = self.edge;
        let apps = places.iter().find(|i| i.0 == Island::Apps && st.cfg.bar.magnify).map(|i| i.1);
        let rect_of = |p: &Panel| {
            let s = views::size(st, &sh, ctx, &p.what);
            match &p.what {
                What::Weather if !side.upright() => {
                    let anchor = places.iter().find(|i| i.0 == Island::Status).map_or(p.from, |(_,r)| {
                        let mut a = p.from;
                        a.x = r.x + 4.0;
                        a.y = r.y;
                        a
                    });
                    layout::above(st, ctx, anchor, s, 10.0)
                }
                What::Find => layout::upper(ctx, s),
                What::Run => layout::corner(st, ctx, s),
                What::StartFolder(_) => p.from.center(s.0, s.1),
                What::Settings(_) => {
                    let mut r = layout::middle(ctx, s);
                    if let Some((x,y)) = shown.settings_pos {
                        r.x = x.round().clamp(0., (ctx.w - r.w).max(0.));
                        r.y = y.round().clamp(0., (ctx.h - r.h).max(0.));
                    }
                    r
                }
                w if in_the_middle(w) => layout::middle(ctx, s),
                What::Menu(_) => layout::at(st, ctx, p.from.x, p.from.y, s),
                // Magnified apps reach above the bar.
                What::Tip(_) => layout::above(st, ctx, p.from, s, if apps.is_some_and(|a| a.contains(p.from.cx(), p.from.cy())) { 19.0 } else { 9.0 }),
                w if panel_owner(st, w).is_some_and(|i| floats(st, w) || !st.shows_on(ctx.monitor, i)) => layout::popover(st, ctx, p.from, s),
                _ => layout::above(st, ctx, p.from, s, 10.0),
            }
        };
        // The blur of Windows takes its place once the panel stands, and is not to be seen coming.
        if let (Some(layer), Some((all, made))) = (&self.frame_layer, &mut self.panel_screen) {
            let to = match grown {
                Some((i, _)) => places.iter().find(|p| p.0 == i).map(|p| p.1),
                None => panel.as_ref().filter(|p| springs(st, &p.what)).map(&rect_of),
            };
            if self.panel_frame.is_none() || to.is_some() && *made != to {
                let at = to.map_or([0.0; 4], |r| [r.x, r.y, r.w, r.h].map(|v| v * self.scale));
                let frame = win::behind(all, self.m.w, at);
                let b = Bitmap::new(frame.w, frame.h, frame.bgra);
                layer.paint(b.w as f32, b.h as f32, 1.0, |p| p.image(&b, p.area(), 0.0, 1.0))?;
                b.release_upload();
                (self.panel_frame, *made) = (Some(b), to);
            }
        }
        let edge = self.edge.anchor();
        let screen = (self.ctx.w, self.ctx.h);
        let cx = Cx { gfx: &self.gfx, st, motion, ctx: self.ctx, scale: self.scale, lens: &self.lens };
        let size = (self.m.w as f32, self.m.h as f32);
        let first = self.bar.is_empty();
        // Windows keep off a bar that never hides, so mostly only the wallpaper is behind it.
        let clear = st.cfg.bar.hide == Hide::Never && self.side == Side::Here && !self.alone;
        let (under, corner, k) = (self.under.clone(), (self.m.x, self.m.y), self.scale);
        let calm = |w: &What, r: Rect| clear && matches!(w, What::Island(_)) && !covers(&under, corner, k, r);
        let unseen = std::mem::take(&mut self.unseen);

        let mut old = std::mem::take(&mut self.bar);
        for (i, r) in &places {
            let what = panel.as_ref().map(|p| &p.what).filter(|_| grown.is_some_and(|(owner, _)| owner == *i)).cloned().unwrap_or(What::Island(*i));
            match old.iter().position(|b| b.0 == *i) {
                Some(k) => {
                    let (_, mut s) = old.remove(k);
                    let held = shown.held.is_some_and(|h| h.0 == *i);
                    let opens = matches!(s.what, What::Island(_)) && !matches!(what, What::Island(_));
                    let closes = !matches!(s.what, What::Island(_)) && matches!(what, What::Island(_));
                    // Growing swings a little, going back does not: also when what comes next does not grow out of the bar,
                    // like the settings. A pill that swings is too low for its text for a moment.
                    let spring = match panel {
                        _ if held || unseen => None,
                        _ if closes || grown.is_none() && r.w <= s.rect.w && r.h <= s.rect.h => motion.retreat(),
                        _ => motion.panel(),
                    };
                    if *i == Island::Apps {
                        s.stand(side, layout::hold(st, *i), what == What::Start && apps_stay(st))?;
                    }
                    s.update(&cx, &what, *r, dirty, spring)?;
                    // Opening, it has the colours of the panel at once. Closing, it waits
                    // until it is small again, or the wallpaper would flash up in all of the panel.
                    let on = calm(&what, *r);
                    let (time, delay) = match on {
                        true if !first => (motion.content_in() * 3, motion.content_in()),
                        // A window has come under it.
                        false if !opens && !first && matches!(what, What::Island(_)) => (FADE, Duration::ZERO),
                        _ => (Duration::ZERO, Duration::ZERO),
                    };
                    s.glass.calm(on, time, delay)?;
                    s.glass.wake(!matches!(what, What::Island(_)))?;
                    s.turning |= opens || closes;
                    if opens || held {
                        s.glass.lift(0.0, motion.feedback())?;
                        // Panels lie above the other islands.
                        if let Some((_, c)) = self.carriers.iter().find(|c| c.0 == *i) {
                            self.bars.Children()?.Remove(&c.visual)?;
                            self.bars.Children()?.InsertAtTop(&c.visual)?;
                        }
                    }
                    if *i == Island::Apps {
                        s.page.turn(&cx, panel.as_ref().is_some_and(|p| p.what == What::Start))?;
                    }
                    self.bar.push((*i, s));
                }
                None => {
                    let s = Surface::new(&cx, &self.style, size, &what, *r, edge, false)?;
                    // The pills of the bar cast no shadow.
                    s.glass.flat()?;
                    s.glass.calm(calm(&what, *r), Duration::ZERO, Duration::ZERO)?;
                    let c = Carrier::new(&self.gfx, &s.glass)?;
                    self.bars.Children()?.InsertAtTop(&c.visual)?;
                    if first || !self.side.shows(*i) {
                        c.stow()?;
                        s.glass.show()?;
                    } else {
                        s.glass.pop_in(px(*r, self.scale).center_point(), motion.popover())?;
                    }
                    self.carriers.push((*i, c));
                    self.bar.push((*i, s));
                }
            }
        }
        for (i, s) in old {
            s.glass.pop_out(motion.popover())?;
            let c = self.carriers.iter().position(|c| c.0 == i).map(|k| self.carriers.remove(k).1);
            self.leaving.push((s, c));
        }

        if first {
            self.carry(st, motion, None, |i| self.side.shows(i).then_some(true));
        }
        let cx = Cx { gfx: &self.gfx, st, motion, ctx: self.ctx, scale: self.scale, lens: &self.lens };

        // Start stays where it is, and an open folder lies on it.
        let mut sheet = floating(&panel, true);
        let mut folder_icon = None;
        if let Some(p) = panel.as_ref().filter(|p| p.what == What::Start) {
            if let Some(f) = st.start_folder() {
                let from = grown.and_then(|(i, _)| places.iter().find(|x| x.0 == i)).map_or_else(|| rect_of(p), |x| x.1);
                sheet = Some(Panel { what: What::StartFolder(f.id), monitor: p.monitor, from });
            }
            // One that closes is no longer in the state, but still here.
            let change = sheet.as_ref().map(|p| &p.what).xor(self.sheet.as_ref().map(|s| &s.what));
            if let Some(What::StartFolder(id)) = change {
                folder_icon = self.surface(grown.map_or(Slot::Pop, |(i, _)| Slot::Bar(i))).and_then(|s| s.folder_icon(*id, self.scale));
            }
        }
        let under = [&self.pop, &self.sheet].into_iter().flatten().map(|s| s.rect).collect::<Vec<_>>();
        // The line of the quick search stays, and the list grows down from it.
        let middle = (0.5, if panel.as_ref().is_some_and(|p| p.what == What::Find) { 0.0 } else { 0.5 });
        let slots = [(&mut self.pop, floating(&panel, false), edge), (&mut self.sheet, sheet, middle), (&mut self.menu, menu, (0.0, 0.0)), (&mut self.tip, tip, edge)];
        let mut opened = None;
        let lower: Vec<Rect> = self.bar.iter().map(|b| b.1.rect).chain(under).collect();
        // One that changes into another goes back to where that belongs.
        // That of a tile begins right above it and as wide, and never lies on the bar.
        let origin = panel.as_ref().filter(|p| grown.is_none() && springs(st, &p.what)).map(|p| {
            if p.what == What::Run {
                // Out of its own corner, where the Start button of Windows was.
                let r = rect_of(p);
                let part = bud(r, (r.x, r.bottom()));
                return Shape { rect: px(part, self.scale), radius: views::radius(&p.what, part) * self.scale };
            }
            if !tile(&p.what) {
                return Shape { rect: px(p.from, self.scale), radius: p.from.w.min(p.from.h) / 2.0 * self.scale };
            }
            let (own, all) = (side.seat(screen, p.from), side.seat(screen, rect_of(p)));
            let len = own.len.min(all.len);
            let r = side.place(screen, Seat { at: (own.middle() - len / 2.0).clamp(all.at, all.end() - len), len, off: all.off, deep: SPROUT.min(all.deep) });
            Shape { rect: px(r, self.scale), radius: r.w.min(r.h) / 2.0 * self.scale }
        });
        let back = self.origin.take();
        self.origin = origin;
        for (slot, want, anchor) in slots {
            match (slot.as_mut(), want) {
                (Some(s), Some(p)) => {
                    let r = rect_of(&p);
                    let jump = matches!(p.what, What::Menu(_)) && s.what != p.what;
                    // From one app to the next the pointer is waiting for the pictures.
                    let quick = s.what == p.what || matches!((&s.what, &p.what), (What::Windows(_), What::Windows(_)));
                    let spring = if jump || matches!(p.what, What::Settings(_)) && shown.settings_pos.is_some() {
                        None
                    } else if s.what == What::Find && p.what == What::Find {
                        // Critically damped (no overshoot) so typing in Quick Search never bounces wildly.
                        motion.panel().map(|sp| smooth_motion::Spring::new(sp.omega.max(20.0), 1.0))
                    } else {
                        motion.follow().filter(|_| quick).or(motion.panel())
                    };
                    if p.what == What::Run && r != s.rect {
                        // Its list opens: on the way the picture of what is behind it, as when it came.
                        s.turning = s.grown;
                    }
                    s.update(&cx, &p.what, r, dirty, spring)?;
                }
                (None, Some(p)) => {
                    // A menu blurs what is under it, and that must not be the menu before it.
                    if matches!(p.what, What::Menu(_)) {
                        for (s, _) in self.leaving.iter().filter(|l| matches!(l.0.what, What::Menu(_))) {
                            s.glass.hide()?;
                        }
                    }
                    let r = rect_of(&p);
                    let over = matches!(p.what, What::StartFolder(_)) || matches!(p.what, What::Menu(_)) && lower.iter().any(|b| b.x < r.right() && r.x < b.right() && b.y < r.bottom() && r.y < b.bottom());
                    let mut s = Surface::new(&cx, &self.style, size, &p.what, r, anchor, over)?;
                    self.panels.Children()?.InsertAtTop(&s.glass.root)?;
                    let at = match &p.what {
                        What::Menu(_) => (p.from.x, p.from.y),
                        w if in_the_middle(w) => (r.cx(), r.cy()),
                        What::StartFolder(_) => folder_icon.map_or((r.cx(), r.cy()), |i| (i.rect.cx() / self.scale, i.rect.cy() / self.scale)),
                        _ => {
                            // The side towards the bar, right next to what it belongs to.
                            let foot = side.place(screen, Seat { at: side.seat(screen, p.from).middle(), len: 0.0, off: side.seat(screen, r).off, deep: 0.0 });
                            (foot.x, foot.y)
                        }
                    };
                    let time = motion.popover().mul_f32(match p.what {
                        What::Widget(_) => 1.65,
                        What::Switcher | What::Find => 0.85,
                        What::Menu(_) | What::Tip(_) => 1.0,
                        What::Windows(_) => 1.85,
                        _ => 1.4,
                    });
                    let from = (at.0 * self.scale, at.1 * self.scale);
                    s.glass.wake(true)?;
                    if self.style.limited_host && springs(st, &p.what) { s.grow(&cx, origin, time)?; }
                    else if self.style.limited_host { s.glass.live_in(from, time)?; }
                    else if matches!(p.what, What::StartFolder(_)) { s.unfold(&cx, folder_icon, motion.popover())?; }
                    else if springs(st, &p.what) { s.unfold(&cx, origin, motion.popover())?; }
                    else { s.glass.pop_in(from, time)?; }
                    // The line of the quick search opens to both sides.
                    if let Some(spring) = motion.panel().filter(|_| p.what == What::Find) {
                        let full = s.glass.target();
                        s.glass.move_to(narrow(full, 0.5), None)?;
                        s.glass.move_to(full, Some(smooth_motion::Spring::new(spring.omega, 1.0)))?;
                    }
                    if !s.page.out.thumbs.is_empty() {
                        opened = Some(Coming { wait: Duration::ZERO, time, zoom: Some((from, 0.93, time)), out: Duration::ZERO });
                    }
                    *slot = Some(s);
                }
                (Some(_), None) => {
                    let mut s = slot.take().unwrap();
                    if s.what == What::Find && motion.retreat().is_some() {
                        s.glass.move_to(narrow(s.glass.target(), 0.7), motion.retreat())?;
                    }
                    if matches!(s.what, What::StartFolder(_)) {
                        s.fold(motion, folder_icon)?;
                    } else if springs(st, &s.what) {
                        s.fold(motion, back)?;
                    } else {
                        // With the pictures of windows that are on it.
                        s.glass.pop_out(motion.popover().mul_f32(if s.page.out.thumbs.is_empty() { 0.8 } else { 1.0 }))?;
                    }
                    self.leaving.push((s, None));
                }
                (None, None) => {}
            }
        }
        self.haul(st, motion, shown.cargo.as_ref(), dirty)?;
        if self.cargo.is_none() {
            self.pictures(motion, opened);
        }
        self.mask(st);
        Ok(())
    }

    /// The picture of a carried window, if any of it is on this screen.
    fn card(&self, c: &Cargo) -> Option<Rect> {
        let (x, y) = self.point(c.at.0 - self.m.x, c.at.1 - self.m.y);
        let (w, h) = views::widgets::PREVIEW;
        let r = rect(x - c.grip.0, y - c.grip.1, w, h);
        (r.right() > 0.0 && r.x < self.ctx.w && r.bottom() > 0.0 && r.y < self.ctx.h).then_some(r)
    }
    pub fn concerns(&self, c: &Cargo) -> bool {
        c.to.is_some_and(|l| l.monitor == self.m.id) || self.card(c).is_some()
    }
    /// The pointer moves with a window, or without one again. Screens next to each other each show
    /// their part of the picture.
    pub fn haul(&mut self, st: &State, motion: Motion, cargo: Option<&Cargo>, dirty: u32) -> Result<()> {
        if cargo.is_none() && self.cargo.is_none() && self.target.is_none() {
            return Ok(());
        }
        let cx = Cx { gfx: &self.gfx, st, motion, ctx: self.ctx, scale: self.scale, lens: &self.lens };
        let size = (self.m.w as f32, self.m.h as f32);
        let card = cargo.and_then(|c| Some((What::Carried(c.win), self.card(c)?)));
        match (self.cargo.as_mut(), &card) {
            (Some(s), Some((what, r))) => s.update(&cx, what, *r, dirty, None)?,
            (None, Some((what, r))) => {
                // At once: it takes the place of what the pointer was on.
                let s = Surface::new(&cx, &self.style, size, what, *r, (0.0, 0.0), false)?;
                self.panels.Children()?.InsertAtTop(&s.glass.root)?;
                s.glass.show()?;
                self.cargo = Some(s);
            }
            (Some(_), None) => {
                let s = self.cargo.take().unwrap();
                s.glass.pop_out(motion.popover())?;
                self.leaving.push((s, None));
                self.thumbs.clear();
            }
            (None, None) => {}
        }
        if self.cargo.is_some() {
            let list = self.wanted_pictures();
            self.thumbs.show(&list, 9.0 * self.scale, Coming::default(), &Path::default());
        }

        let k = self.scale;
        let to = cargo.and_then(|c| c.to).filter(|l| l.monitor == self.m.id).map(|l| l.seen.offset(-self.m.x as f32, -self.m.y as f32).inset(3.0 * k, 3.0 * k));
        match (to, &self.target) {
            (Some(to), t) => {
                if t.is_none() {
                    let accent = st.pal.accent;
                    let f = [Frame::new(&self.gfx, size, (2.0 * k).round(), accent)?, Frame::new(&self.gfx, size, 0.0, accent.alpha(0.12))?];
                    for f in &f {
                        self.panels.Children()?.InsertAtBottom(&f.visual)?;
                    }
                    self.target = Some(f);
                }
                for f in self.target.iter().flatten() {
                    // It opens out of the picture.
                    if let (None, Some((_, r))) = (f.at(), &card) {
                        f.go(px(*r, k), 15.0 * k, None, motion.popover())?;
                    }
                    f.go(to, 11.0 * k, motion.follow(), motion.popover())?;
                }
            }
            (None, Some(t)) => {
                for f in t {
                    f.hide(motion.popover())?;
                }
            }
            (None, None) => {}
        }
        Ok(())
    }
    /// The open popover and what is between it and the edge, on the desktop.
    pub fn nest(&self) -> Option<Rect> {
        let s = self.seat(self.pop.as_ref()?.rect);
        let r = self.edge.place((self.ctx.w, self.ctx.h), Seat { off: 0.0, deep: s.far(), ..s });
        Some(px(r, self.scale).offset(self.m.x as f32, self.m.y as f32))
    }
    /// After a reset of the display or the graphics: pictures on a new device, at once.
    pub fn recover_thumbs(&mut self) {
        self.thumbs.recover();
        let list = self.wanted_pictures();
        if !list.is_empty() {
            self.thumbs.show(&list, 9.0 * self.scale, Coming::default(), &Path::default());
        }
    }
    pub fn check_thumbs(&mut self) {
        if !self.thumbs.healthy() {
            self.recover_thumbs();
        }
    }
    /// Live pictures of windows belong to the compositor, not to our glass, so they are placed by hand.
    /// They come with the glass that `opened`, or with the new page of one that was there.
    fn pictures(&mut self, motion: Motion, opened: Option<Coming>) {
        let list = self.wanted_pictures();
        if list.is_empty() {
            // With the glass, or with the page that was on it.
            let stays = self.pop.is_some() || self.sheet.is_some();
            let (time, size) = if stays { (motion.content_out(), None) } else { (motion.popover(), Some(0.96)) };
            self.thumbs.leave(time, size);
        } else {
            let on = [&self.sheet, &self.pop].into_iter().flatten().find(|s| !s.page.out.thumbs.is_empty());
            let path = on.map(|s| s.path(Instant::now())).unwrap_or_default();
            // Like a page: see `Surface::update`.
            let (out, into) = (motion.content_out(), motion.content_in());
            let page = Coming { wait: out / 2, time: into, zoom: Some((path.to, 0.95, into * 3)), out };
            self.thumbs.show(&list, 9.0 * self.scale, opened.unwrap_or(page), &path);
        }
    }
    fn wanted_pictures(&self) -> Vec<(isize, Rect)> {
        let k = self.scale;
        [&self.sheet, &self.pop, &self.cargo].into_iter().flatten().flat_map(|s| s.page.out.thumbs.iter().map(move |(h, r)| (*h, px(r.offset(s.rect.x, s.rect.y), k)))).collect()
    }

    pub fn drag_strip(&mut self, st: &State, on: bool) {
        if self.drag_strip != on {
            self.drag_strip = on;
            self.mask(st);
        }
    }

    /// Take clicks exactly where there is glass.
    fn mask(&mut self, st: &State) {
        let k = self.scale;
        let mut v: Vec<_> = vec![];
        if self.side != Side::Here && !self.kept_off {
            // A thread at the edge brings the bar back.
            let strip = (2.0 * k).round().max(2.0) as i32;
            let r = strip_rect(&self.m, self.edge, strip);
            v.push((r.left - self.m.x, r.top - self.m.y, r.right - self.m.x, r.bottom - self.m.y, 0));
        }
        if self.drag_strip && self.side == Side::Here && !self.kept_off && !self.bar.is_empty() {
            let (l, t, r, b) = self.pills(st);
            v.push((l - self.m.x, t - self.m.y, r - self.m.x, b - self.m.y, 0));
        }
        let resting: Vec<Rect> = self.bar.iter().filter(|b| self.side.shows(b.0) && matches!(b.1.what, What::Island(_))).map(|b| self.to_the_edge(b.1.rect)).collect();
        for r in resting.into_iter().chain(self.apps_row(st).map(|r| self.to_the_edge(r))) {
            let r = px(r, k);
            v.push((r.x as i32, r.y as i32, r.right() as i32, r.bottom() as i32, 0));
        }
        for s in self.bar.iter().filter(|b| self.side.shows(b.0)).map(|b| &b.1).chain([&self.pop, &self.sheet, &self.menu].into_iter().flatten()) {
            let r = px(s.rect, k);
            let box_r = (r.x as i32, r.y as i32, r.right() as i32, r.bottom() as i32, (views::radius(&s.what, s.rect) * k) as i32);
            v.push(box_r);
        }
        let lists = self.bar.iter().map(|b| &b.1).chain([&self.pop, &self.sheet, &self.menu].into_iter().flatten()).filter_map(|s| Some(px(s.page.list()?.offset(s.rect.x, s.rect.y), k)));
        win::lists(self.input, lists.map(|r| windows::Win32::Foundation::RECT { left: self.m.x + r.x as i32, top: self.m.y + r.y as i32, right: self.m.x + r.right() as i32, bottom: self.m.y + r.bottom() as i32 }).collect());
        if v != self.region {
            let bounds = smooth_core::layout::input_bounds(&v, self.m.w, self.m.h);
            if bounds != self.input_bounds {
                win::place(self.input, self.m.x + bounds.0, self.m.y + bounds.1, bounds.2, bounds.3);
                self.input_bounds = bounds;
            }
            win::region(self.input, (bounds.0, bounds.1), &v);
            self.region = v;
        }
    }

    /// The row of the apps: the island itself, or the part of Start along the edge.
    fn apps_row(&self, st: &State) -> Option<Rect> {
        let s = self.surface(Slot::Bar(Island::Apps)).filter(|_| self.side.shows(Island::Apps))?;
        match s.what {
            What::Island(_) => Some(s.rect),
            What::Start if apps_stay(st) => Some(self.edge.place((self.ctx.w, self.ctx.h), Seat { deep: views::bar::H, ..self.seat(s.rect) })),
            _ => None,
        }
    }
    /// Whether that point is on the row of the apps, or between it and the edge.
    pub fn on_apps(&self, st: &State, x: f32, y: f32) -> bool {
        self.apps_row(st).is_some_and(|r| r.contains(x, y) || self.to_the_edge(r).contains(x, y))
    }

    /// The part between the middle of an island and the edge of the screen. It belongs to the island
    /// too: the edge is easy to hit, and the pointer is there when it has called the bar. An island at the end
    /// of the bar has all of its corner.
    fn to_the_edge(&self, r: Rect) -> Rect {
        let screen = (self.ctx.w, self.ctx.h);
        let (s, all) = (self.seat(r), self.edge.turn(screen).0);
        let (first, last) = (s.at < layout::MARGIN + 1.0, s.end() > all - layout::MARGIN - 1.0);
        let (at, end) = (if first { 0.0 } else { s.at }, if last { all } else { s.end() });
        // A pill that lies on an upright bar is much deeper than the others.
        let half = if self.edge.upright() { s.deep.min(views::bar::PILL_H) } else { s.deep } / 2.0;
        self.edge.place(screen, Seat { at, len: end - at, off: 0.0, deep: s.off + half })
    }

    /// The places whose list changed under its chrome since anyone asked.
    pub fn swapped(&mut self) -> Vec<Slot> {
        let mut out = vec![];
        for (i, s) in &mut self.bar {
            if std::mem::take(&mut s.swapped) {
                out.push(Slot::Bar(*i));
            }
        }
        for (slot, s) in [(Slot::Pop, &mut self.pop), (Slot::Sheet, &mut self.sheet), (Slot::Menu, &mut self.menu)] {
            if let Some(s) = s {
                if std::mem::take(&mut s.swapped) {
                    out.push(slot);
                }
            }
        }
        for s in [&mut self.tip, &mut self.cargo].into_iter().flatten() {
            s.swapped = false;
        }
        out
    }
    /// How far along the bar the pill is from the middle of the screen.
    pub fn pill(&self) -> Option<f32> {
        self.surface(Slot::Bar(Island::Pill)).filter(|s| s.what == What::Island(Island::Pill)).map(|s| self.seat(s.rect).middle() - self.edge.turn((self.ctx.w, self.ctx.h)).0 / 2.0)
    }
    pub fn surface(&self, s: Slot) -> Option<&Surface> {
        match s {
            Slot::Menu => self.menu.as_ref(),
            Slot::Sheet => self.sheet.as_ref(),
            Slot::Pop => self.pop.as_ref(),
            Slot::Bar(i) => self.bar.iter().find(|b| b.0 == i).map(|b| &b.1),
        }
    }
    /// Do something to a surface that may paint.
    pub fn with<R>(&mut self, st: &State, motion: Motion, s: Slot, f: impl FnOnce(&Cx, &mut Surface) -> R) -> Option<R> {
        let cx = Cx { gfx: &self.gfx, st, motion, ctx: self.ctx, scale: self.scale, lens: &self.lens };
        let surface = match s {
            Slot::Menu => self.menu.as_mut(),
            Slot::Sheet => self.sheet.as_mut(),
            Slot::Pop => self.pop.as_mut(),
            Slot::Bar(i) => self.bar.iter_mut().find(|b| b.0 == i).map(|b| &mut b.1),
        }?;
        let out = f(&cx, surface);
        let _ = surface.glass.renew(Duration::from_millis(300));
        Some(out)
    }
    /// What is at a point, from the top layer down.
    pub fn hit(&self, st: &State, x: f32, y: f32) -> Option<(Slot, Option<Place>)> {
        let mut slots = vec![Slot::Menu, Slot::Sheet, Slot::Pop];
        // An open panel covers its neighbours.
        let (open, rest): (Vec<_>, Vec<_>) = self.bar.iter().filter(|b| self.side.shows(b.0)).partition(|b| !matches!(b.1.what, What::Island(_)));
        slots.extend(open.into_iter().chain(rest).map(|b| Slot::Bar(b.0)));
        slots.into_iter().find_map(|s| {
            let f = self.surface(s)?;
            let below = || {
                let r = match f.what {
                    What::Island(_) => f.rect,
                    What::Start if s == Slot::Bar(Island::Apps) => self.apps_row(st)?,
                    _ => return None,
                };
                self.to_the_edge(r).contains(x, y).then(|| {
                    let ((at, _), (len, deep)) = (self.edge.turn((x - r.x, y - r.y)), self.edge.turn((r.w, r.h)));
                    let (x, y) = self.edge.turn((at.min(len - 1.0), deep / 2.0));
                    (x + r.x - f.rect.x, y + r.y - f.rect.y)
                })
            };
            let (lx, ly) = f.local(x, y).or_else(below)?;
            Some((s, f.page.hit(lx, ly)))
        })
    }
    pub fn spot(&self, s: Slot, p: Place) -> Option<(&Spot, Rect)> {
        let f = self.surface(s)?;
        Some((f.page.spot(p)?, f.page.place(p)?.offset(f.rect.x, f.rect.y)))
    }
    /// The apps in the bar and where their buttons are.
    pub fn buttons(&self) -> Vec<(String, Rect)> {
        let Some(s) = self.surface(Slot::Bar(Island::Apps)) else { return vec![] };
        s.page.out.spots.iter().filter_map(|p| if let Act::App(id) = &p.act { Some((id.clone(), p.r.offset(s.rect.x, s.rect.y))) } else { None }).collect()
    }
    pub fn island(&self, i: Island) -> Option<Rect> {
        self.bar.iter().find(|b| b.0 == i).map(|b| b.1.rect)
    }

    /// The pointer is over the apps, at a point in units of the interface, or no longer there.
    pub fn magnify(&self, at: Option<(f32, f32)>, motion: Motion) {
        if let Some(at) = at {
            self.lens_to(at);
        }
        let _ = self.lens.strength(at.is_some() as u8 as f32, motion.popover());
    }
    pub fn lens_to(&self, at: (f32, f32)) {
        let from = self.island(Island::Apps).map_or(0.0, |r| self.seat(r).at);
        let _ = self.lens.follow((self.edge.turn(at).0 - from) * self.scale);
    }

    pub fn levels(&self, v: &[[f32; 5]; 2], time: Duration) {
        for (_, s) in &self.bar {
            s.page.levels(v, time);
        }
    }
    pub fn has_wave(&self) -> bool {
        self.bar.iter().any(|b| self.side.shows(b.0) && b.1.page.has_wave())
    }

    /// Send islands over the edge (`false`) or bring them back (`true`), in a wave that starts at
    /// `from`, a place along the bar, or ends there. Returns how long the last one is on its way.
    fn carry(&self, st: &State, motion: Motion, from: Option<f32>, which: impl Fn(Island) -> Option<bool>) -> Duration {
        let cx = Cx { gfx: &self.gfx, st, motion, ctx: self.ctx, scale: self.scale, lens: &self.lens };
        let x = from.unwrap_or(self.edge.turn((self.ctx.w, self.ctx.h)).0 / 2.0);
        // Over the edge, `pull` pixels to the side. A pill that lies on an upright bar has further to go.
        let away = |r: Rect, pull: f32, scale: f32| {
            let far = if self.edge.upright() { r.w.max(views::bar::pill_h(st)) + 30.0 } else { 76.0 };
            let ((x, y), (dx, dy)) = (self.edge.inward(-far * self.scale), self.edge.turn((pull, 0.0)));
            Away { x: x + dx, y: y + dy, scale }
        };
        // The pill alone comes out from below itself.
        let far = |r: Rect| if self.alone { 0.0 } else { (self.seat(r).at - x).max(x - self.seat(r).end()).max(0.0) };
        let list: Vec<_> = self.bar.iter().filter_map(|(i, s)| Some((*i, s, &self.carriers.iter().find(|c| c.0 == *i)?.1, which(*i)?))).collect();
        let (first, last) = list.iter().map(|l| far(l.1.rect)).fold((f32::MAX, 0.0f32), |a, f| (a.0.min(f), a.1.max(f)));
        let mut longest = Duration::ZERO;
        for (i, s, c, on) in list {
            let f = far(s.rect);
            // Gathered under the pointer, from where they spread out.
            let pull = if self.alone { 0.0 } else { ((x - self.seat(s.rect).middle()) * 0.24).clamp(-150.0, 150.0) * self.scale };
            let _ = if on {
                let after = motion.wave(f - first);
                if i == Island::Apps {
                    let _ = s.page.emerge(&cx, x - self.seat(s.rect).at, after);
                }
                // What grows from less swings further, so the place of the pointer stands out.
                let near = (1.0 - f / 600.0).max(0.0);
                c.enter(away(s.rect, pull, 0.66 - 0.36 * near), motion.emerge(near), after, motion.content_out())
            } else {
                // The furthest go first, the last one is where the pointer was.
                let after = motion.wave((last - f) * 0.4);
                longest = longest.max(after);
                c.leave(away(s.rect, pull * 0.6, 0.72), motion.sink(), after, motion.popover())
            };
        }
        longest + motion.popover()
    }

    /// Step aside, or come back. `from`: where along the bar the pointer is, if it is on this screen.
    pub fn step_aside(&mut self, st: &State, motion: Motion, side: Side, from: Option<f32>) {
        let was = std::mem::replace(&mut self.side, side);
        if was == side {
            return;
        }
        if side.shows(Island::Pill) {
            let alone = side == Side::Pill;
            self.unseen |= !was.shows(Island::Pill) && self.alone != alone;
            self.alone = alone;
        }
        self.clear_frost();
        self.arrived = Instant::now() + ARRIVE;
        let time = self.carry(st, motion, from, |i| Some(side.shows(i)).filter(|on| *on != was.shows(i)));
        if side == Side::Gone {
            // Gone from the screen altogether, so the system can hand it to the video or the game.
            self.hide_at = Some(Instant::now() + time + Duration::from_millis(60));
            if !self.kept_off {
                win::raise(self.input);
            }
        } else if was == Side::Gone {
            self.wake();
        }
        self.mask(st);
    }
    fn wake(&mut self) {
        self.hide_at = None;
        win::visible(self.show, true);
        win::raise(self.show);
        win::raise(self.input);
    }
    /// Leave the edge to what is full screen: neither the pointer nor clicks end up with us there.
    pub fn keep_off(&mut self, st: &State, on: bool) {
        if std::mem::replace(&mut self.kept_off, on) != on {
            self.mask(st);
        }
    }
    /// The pointer touches the edge where the bar is hidden: answer at once.
    pub fn touched(&mut self, motion: Motion, along: f32) {
        let time = motion.bloom();
        if time.is_zero() || self.side == Side::Here {
            return;
        }
        if self.side == Side::Gone {
            self.wake();
            self.hide_at = Some(Instant::now() + time);
        }
        let r = self.edge.place((self.m.w as f32, self.m.h as f32), Seat { at: along * self.scale, ..Default::default() });
        let _ = self.touch.at(r.x, r.y, time);
    }
    /// Would something of this size show here, with the pointer there on the desktop?
    pub fn touches(&self, (w, h): (f32, f32), at: (i32, i32)) -> bool {
        // As it leans, it takes a little more.
        let (x, y, r) = (at.0 - self.m.x, at.1 - self.m.y, (w.max(h) * self.scale) as i32 + 40);
        x > -r && x < self.m.w + r && y > -r && y < self.m.h + r
    }
    /// Something of the stash hangs on the pointer. Screens next to each other show their part of it.
    pub fn hold(&mut self, motion: Motion, b: &Bitmap, size: (f32, f32), at: (i32, i32), lean: f32) -> Result<()> {
        let k = self.scale;
        if self.held.is_none() {
            if !self.touches(size, at) {
                return Ok(());
            }
            let (w, h) = ((size.0 * k).round(), (size.1 * k).round());
            // By its lower part, so that the place it goes to can be seen.
            let v = Held::new(&self.gfx, b, (w, h), (w / 2.0, h * 0.86), k, motion.follow())?;
            self.panels.Children()?.InsertAtTop(&v.root)?;
            self.held = Some(v);
            // Over windows that stay on top as well.
            self.raise();
        }
        let v = self.held.as_ref().unwrap();
        v.at((at.0 - self.m.x) as f32, (at.1 - self.m.y) as f32)?;
        v.lean(lean, motion.swing())
    }
    /// The button is up. What was held goes into the program below, or is gone at once.
    pub fn let_go(&mut self, motion: Motion, gently: bool) {
        let Some(v) = self.held.take() else { return };
        let time = if gently { motion.popover() } else { Duration::ZERO };
        if !time.is_zero() {
            let _ = v.leave(motion.retreat(), time);
        }
        self.fading_drags.push((v.root, Instant::now() + time));
    }
    pub fn end_flight(&mut self) -> bool {
        let Some(v) = self.shot_flight.take() else { return false };
        let _ = self.panels.Children().and_then(|c| c.Remove(&v));
        true
    }
    /// The picture of a screenshot flies from the pointer into the pill. Says when it is there; `None`
    /// if it cannot go.
    pub fn fly(&mut self, st: &State, motion: Motion, f: &Flight) -> Option<Duration> {
        if st.pill() != Pill::Shot {
            return None;
        }
        let (b, at) = (&f.picture, f.at);
        let time = motion.flight();
        let k = self.scale;
        let pill = self.surface(Slot::Bar(Island::Pill)).filter(|s| !time.is_zero() && self.side.shows(Island::Pill) && matches!(s.what, What::Island(_)))?.rect;
        let to = px(views::bar::shot_place(st)?.offset(pill.x, pill.y), k);
        // As large as the pointer can hold, and all of it on the screen.
        let w = (f.width * k).min(self.m.w as f32 / 3.0);
        let h = w * to.h / to.w;
        let on = |at: i32, size: f32, all: i32| (at as f32 - size / 2.0).clamp(12.0 * k, (all as f32 - size - 12.0 * k).max(12.0 * k));
        let from = rect(on(at.0 - self.m.x, w, self.m.w), on(at.1 - self.m.y, h, self.m.h), w, h);
        let v = smooth_compose::play::fly(&self.gfx, b, k, from, to, views::bar::SHOT_ROUND * k, f.fresh, time).ok()?;
        self.panels.Children().and_then(|c| c.InsertAtTop(&v)).ok()?;
        self.shot_flight = Some(v);
        Some(time)
    }
    /// Something has landed in an island: it gives way for a moment.
    pub fn land(&self, i: Island, motion: Motion) {
        if let Some(s) = self.surface(Slot::Bar(i)).filter(|_| !motion.reduced && self.side.shows(i)) {
            let _ = s.glass.press(true, None).and_then(|_| s.glass.press(false, motion.bounce()));
        }
    }
    /// For games: not even the thread at the edge stays.
    pub fn vanish(&self, gone: bool) {
        win::visible(self.input, !gone);
        if gone {
        }
    }

    /// These windows lie behind the bar now. Is that another matter for any of the islands?
    pub fn lie_under(&mut self, wins: Vec<(i32, i32, i32, i32)>) -> bool {
        if self.under == wins { return false; }
        let was = std::mem::replace(&mut self.under, wins);
        let at = (self.m.x, self.m.y);
        self.bar.iter().any(|(_, s)| covers(&was, at, self.scale, s.rect) != covers(&self.under, at, self.scale, s.rect))
    }
    /// The lowest of our windows a panel consists of: what is to be behind the panel has to be behind its blur as well.
    pub fn lowest(&self) -> isize {
        if self.frost.is_empty() { return self.show; }
        let ours = |h: isize| self.frost.iter().any(|f| f.2.as_ref().is_some_and(|f| f.has(h)));
        win::beneath(self.show).take(64).filter(|h| ours(*h)).last().unwrap_or(self.show)
    }
    fn clear_frost(&mut self) {
        if self.frost.is_empty() { return; }
        self.spend(Instant::now(), &[]);
        for s in self.bar.iter().map(|b| &b.1).chain(self.pop.iter()).chain(self.sheet.iter()).chain(self.menu.iter()).chain(self.tip.iter()) {
            s.glass.native_underlay(false);
        }
    }

    /// Do without all but these. A window is gone at once, but what the glass shows in its place comes with one of the next
    /// images: without some time between them, what is behind it would be seen as it is for a moment, as a flash.
    fn spend(&mut self, now: Instant, but: &[usize]) {
        let until = now + win::frame_time() * 3;
        for (_, _, f) in self.frost.extract_if(.., |f| !but.contains(&f.0)) {
            self.spent.extend(f.map(|f| (until, f)));
        }
    }
    // One region per settled panel. Drop obsolete regions before the next compositor frame.
    fn sync_frost(&mut self, now: Instant, tint: f32) -> Option<Instant> {
        if !self.style.limited_host || self.side == Side::Gone {
            self.clear_frost();
            for (_, s) in &self.bar {
                s.glass.panel_shadow(self.shaded && matches!(s.what, What::Island(_)));
            }
            return None;
        }
        let mut next = None;
        let mut seen = vec![];
        // What the compositor moves begins with the next frame it makes. A window that is moved now would be ahead of it by one.
        let then = now.checked_sub(win::frame_time()).unwrap_or(now);
        // Those that leave keep theirs until they are gone, and it fades with them: without it the glass would for a moment
        // show little else than what is behind it, which over something white is a flash.
        let leaving = self.leaving.iter().filter(|l| l.1.is_none() && l.0.glass.leaving()).map(|l| &l.0);
        for s in self.bar.iter_mut().map(|b| &mut b.1).chain(self.pop.iter_mut()) {
            s.turning &= !s.glass.left(then).is_zero();
        }
        for s in self.bar.iter().map(|b| &b.1).chain(self.pop.iter()).chain(self.sheet.iter()).chain(self.menu.iter()).chain(self.tip.iter()).chain(leaving) {
            let island = matches!(s.what, What::Island(_));
            s.glass.panel_shadow(island && self.shaded);
            let key = s.glass.root.as_raw() as usize;
            let out = s.glass.leaving();
            // Windows moves its windows, and so the blur, some moments before or after the glass, which at this speed is seen
            // as a stripe along the edge. So the glass shows a picture of what is behind it until it stands.
            if s.turning {
                s.glass.native_underlay(false);
                next = Some(now + Duration::from_millis(8));
                continue;
            }
            let of_bar = self.bar.iter().any(|b| std::ptr::eq(&b.1, s)) || s.grown;
            let mut back = false;
            if island && !out {
                let here = self.side == Side::Here && !self.alone;
                if here && covers(&self.under, (self.m.x, self.m.y), self.scale, s.rect) {
                    if now < self.arrived {
                        next = Some(next.map_or(self.arrived, |n: Instant| n.min(self.arrived)));
                        continue;
                    }
                } else if !here || !s.glass.covered(now, FADE) {
                    // Back to the picture of the wallpaper, and only then without the blur.
                    s.glass.native_underlay(false);
                    continue;
                } else {
                    next = Some(now + Duration::from_millis(8));
                    back = true;
                }
            }
            // One that never had any does not get it now.
            if out && !self.frost.iter().any(|f| f.0 == key) { continue; }
            let shape = s.glass.shape(then);
            if out || !s.glass.settled(then) { next = Some(now + Duration::from_millis(8)); }
            let r = shape.rect;
            let (x,y) = (r.x.round() as i32, r.y.round() as i32);
            let bounds = [self.m.x+x,self.m.y+y,r.right().round() as i32-x,r.bottom().round() as i32-y,
                shape.radius.round() as i32];
            if bounds[2] <= 0 || bounds[3] <= 0 || bounds[2] >= self.m.w || bounds[3] >= self.m.h {
                s.glass.native_underlay(false);
                continue;
            }
            // Each glass has a window of its own. One taken over from the panel before would change its shape and its place
            // one after the other, and could be seen where that panel was.
            seen.push(key);
            let at = self.frost.iter().position(|f| f.0 == key).unwrap_or_else(|| {
                self.frost.push((key, bounds, win::Frost::new(self.show, bounds, tint).ok()));
                self.frost.len() - 1
            });
            let (_, old, frost) = &mut self.frost[at];
            if let Some(f) = frost {
                // Also when something else moved it.
                if (*old != bounds || !f.lies(bounds)) && f.place(self.show, bounds, true).is_err() || f.dense(tint, s.glass.strength(then)).is_err() { *frost = None; }
            }
            *old = bounds;
            match frost {
                _ if out => {}
                Some(_) if back => {}
                Some(_) if of_bar => s.glass.uncover(if island { FADE } else { SETTLE }),
                f => s.glass.native_underlay(f.is_some()),
            }
        }
        self.spend(now, &seen);
        next
    }
    pub fn tick(&mut self, now: Instant) -> Option<Instant> {
        let mut next: Option<Instant> = None;
        let mut soon = |t: Option<Instant>| {
            if let Some(t) = t {
                next = Some(next.map_or(t, |n| n.min(t)));
            }
        };
        for s in self.bar.iter_mut().map(|b| &mut b.1).chain([&mut self.pop, &mut self.sheet, &mut self.menu, &mut self.tip, &mut self.cargo].into_iter().flatten()) {
            soon(s.tick(now));
        }
        self.leaving.retain_mut(|(s, c)| {
            let t = s.tick(now);
            soon(t);
            // A surface on its way out lives until its glass is hidden.
            let keep = s.glass.leaving();
            if !keep {
                let _ = match c {
                    Some(c) => self.bars.Children().and_then(|k| k.Remove(&c.visual)),
                    None => self.panels.Children().and_then(|k| k.Remove(&s.glass.root)),
                };
            }
            keep
        });
        let frost_tick = self.sync_frost(now, self.tint);
        self.frost_moving = frost_tick.is_some();
        self.spent.retain(|s| now < s.0);
        soon(self.spent.iter().map(|s| s.0).min());
        soon(frost_tick);
        soon(self.thumbs.tick(now));
        let panels = &self.panels;
        self.fading_drags.retain(|(v, t)| {
            if now >= *t {
                let _ = panels.Children().and_then(|c| c.Remove(v));
            }
            now < *t
        });
        soon(self.fading_drags.iter().map(|f| f.1).min());
        if self.hide_at.is_some_and(|t| now >= t) {
            self.hide_at = None;
            win::visible(self.show, false);
        }
        soon(self.hide_at);
        next
    }
    /// Does anything lie over the bar that is not to? Then `raise` helps; otherwise it would only have the whole screen
    /// put together anew, and race with programs that keep a picture of their own on top.
    pub fn beneath(&self) -> bool {
        self.side != Side::Gone && wins::under_another(self.show) || (self.side != Side::Gone || !self.kept_off) && wins::under_another(self.input)
    }
    pub fn raise(&self) {
        if self.side != Side::Gone {
            win::raise(self.show);
            // Nothing may come between them either.
            self.frost.iter().filter_map(|f| f.2.as_ref()).for_each(|f| f.follow(self.show));
            win::raise(self.input);
        } else if !self.kept_off {
            win::raise(self.input);
        }
    }
}

impl Drop for Overlay {
    fn drop(&mut self) {
        self.clear_frost();
        self.spent.clear();
        self.thumbs.clear();
        self.strip = None;
        crate::uia::forget(self.input);
        win::lists(self.input, vec![]);
        crate::drop::refuse(self.input);
        win::destroy(self.input);
        win::destroy(self.show);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::views::topic;
    #[test]
    fn the_apps_stay_under_the_pointer() {
        let bar = |pill: f32| {
            let x = 500.0 - pill / 2.0;
            vec![(Island::Apps, rect(x - 208.0, 700.0, 200.0, 40.0)), (Island::Pill, rect(x, 700.0, pill, 40.0)), (Island::Status, rect(x + pill + 8.0, 700.0, 100.0, 40.0))]
        };
        let still = |mut v: Vec<(Island, Rect)>, w: f32, row: &dyn Fn(Island) -> bool| {
            keep_still(&mut v, Edge::Bottom, (w, 748.0), bar(100.0)[0].1.x, row);
            v
        };
        let v = still(bar(160.0), 1000.0, &|_| true);
        assert_eq!(v[0].1, bar(100.0)[0].1);
        assert!(v.windows(2).all(|p| p[1].1.x - p[0].1.right() == 8.0));
        // Not over the end of the screen, nor over what stands there.
        assert_eq!(still(bar(160.0), 700.0, &|_| true)[2].1.right(), 692.0);
        let end = |mut v: Vec<(Island, Rect)>| { v.push((Island::Tray, rect(700.0, 700.0, 200.0, 40.0))); v };
        assert_eq!(still(end(bar(160.0)), 1000.0, &|i| i != Island::Tray)[2].1.right(), 692.0);
    }
    #[test]
    fn floating_panels_leave_their_islands_in_place() {
        let look = smooth_platform::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None };
        let mut st = State::new(Default::default(), look);
        st.cfg.bar.start_at_icon = false;
        for floating in [false, true, false] {
            st.cfg.bar.floating_panels = floating;
            for what in [What::Start, What::Home, What::Clips, What::Code, What::Shot] {
                assert_eq!(grows_from(&st, &what), (!floating).then_some(Island::Pill));
            }
            assert_eq!(grows_from(&st, &What::Quick(Quick::Main)), (!floating).then_some(Island::Status));
            assert_eq!(grows_from(&st, &What::Widget(Island::Github)), None);
        }
        // An upright bar is too narrow to grow into a panel.
        st.cfg.bar.edge = Edge::Left;
        assert_eq!(grows_from(&st, &What::Start), None);
    }
    #[test]
    fn start_grows_out_of_the_apps() {
        let look = smooth_platform::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None };
        let mut st = State::new(Default::default(), look);
        for (at_icon, owner) in [(true, Island::Apps), (false, Island::Pill)] {
            st.cfg.bar.start_at_icon = at_icon;
            assert_eq!(grows_from(&st, &What::Start), Some(owner));
            for what in [What::Home, What::Clips, What::Code, What::Shot] {
                assert_eq!(grows_from(&st, &what), Some(Island::Pill));
            }
        }
        st.cfg.bar.start_at_icon = true;
        st.cfg.bar.floating_panels = true;
        assert!(floats(&st, &What::Start) && grows_from(&st, &What::Start).is_none());
    }
    /// Opening Start for real, on a desktop nobody sees: the pictures on the bar are the same ones in Start, at the same
    /// place on the screen, and can be used there.
    #[test]
    fn start_takes_the_apps_with_it() {
        crate::render::tests::on_stage(|gfx| {
            for (edge, far, size, scale) in [(Edge::Bottom, false, (1920, 1080), 1.0), (Edge::Bottom, false, (2560, 1600), 1.5), (Edge::Bottom, true, (1920, 1080), 1.25), (Edge::Top, false, (1920, 1080), 1.0)] {
                let mut st = crate::render::demo(true, None, None);
                (st.cfg.bar.edge, st.cfg.bar.start_far) = (edge, far);
                (st.cfg.bar.start_at_icon, st.cfg.bar.floating_panels) = (true, false);
                let m = Monitor { id: 1, name: String::new(), x: 0, y: 0, w: size.0, h: size.1, scale, primary: true };
                let mut o = Overlay::new(gfx, &st, &m).unwrap();
                let motion = Motion::default();
                let open = Shown { panel: Some(Panel { what: What::Start, monitor: 1, from: Rect::default() }), ..Default::default() };
                o.refresh(&st, motion, &Shown::default(), topic::ALL).unwrap();
                // Those the bar has room for.
                let apps: Vec<String> = st.tasks_on(1).iter().map(|t| t.id.clone()).filter(|a| o.surface(Slot::Bar(Island::Apps)).unwrap().page.standing(a).is_some()).collect();
                assert!(apps.len() > 3, "{apps:?}");
                let places = |o: &Overlay| {
                    let s = o.surface(Slot::Bar(Island::Apps)).unwrap();
                    apps.iter().map(|a| { let (v, x, y) = s.page.standing(a).unwrap(); (v, (x + s.rect.x * o.scale).round(), (y + s.rect.y * o.scale).round()) }).collect::<Vec<_>>()
                };
                let bar = places(&o);
                let same = |o: &Overlay, when: &str| {
                    let sent = o.surface(Slot::Bar(Island::Apps)).unwrap().page.gliding();
                    assert!(sent.is_empty(), "{edge:?} {when}: {sent:?} are sent to where they are, from where they were last drawn");
                    for ((a, b), app) in bar.iter().zip(places(o)).zip(&apps) {
                        assert!(a.0 == b.0 && (a.1 - b.1).abs() <= 1.0 && (a.2 - b.2).abs() <= 1.0, "{edge:?} {when}: {app} was {a:?} and is {b:?}");
                    }
                };
                let row = o.island(Island::Apps).unwrap();
                assert!(o.on_apps(&st, row.cx(), row.cy()));
                o.refresh(&st, motion, &open, topic::VIEW).unwrap();
                same(&o, "open");
                let start = o.island(Island::Apps).unwrap();
                assert!(start.h > 300.0 && !o.on_apps(&st, start.cx(), start.cy()) && o.on_apps(&st, row.cx(), row.cy()));
                // On an app, and below it at the very edge of the screen.
                let x = bar[2].1 / o.scale + 12.0;
                let brink = if edge == Edge::Top { 0.5 } else { o.ctx.h - 0.5 };
                for y in [row.cy(), brink] {
                    let hit = o.hit(&st, x, y);
                    let (slot, place) = hit.expect("nothing there");
                    assert!(matches!(&o.spot(slot, place.unwrap()).unwrap().0.act, Act::App(a) if *a == apps[2]), "{edge:?}");
                }
                st.drafts.insert(Field::Search, smooth_core::edit::TextBox::new("no"));
                st.results = crate::search::results(&st, "no");
                o.refresh(&st, motion, &open, topic::SEARCH).unwrap();
                same(&o, "searching");
                st.drafts.clear();
                o.refresh(&st, motion, &Shown::default(), topic::VIEW | topic::SEARCH).unwrap();
                same(&o, "closed");
                assert_eq!(o.island(Island::Apps).unwrap(), row);
                // Again right away, before anything has come to rest.
                o.refresh(&st, motion, &open, topic::VIEW).unwrap();
                o.refresh(&st, motion, &Shown::default(), topic::VIEW).unwrap();
                same(&o, "opened and closed at once");
            }
        });
    }
    /// Whatever happens on the desktop meanwhile, Start goes back into the bar without a leap, and the apps in it stand still.
    #[test]
    fn start_never_leaps() {
        crate::render::tests::on_stage(|gfx| {
            let mut wrong = vec![];
            for (case, what) in ["nothing", "another window", "an app gone", "a new app", "no animation left", "results"].into_iter().enumerate() {
                let mut st = crate::render::demo(true, None, None);
                (st.cfg.bar.start_at_icon, st.cfg.bar.floating_panels) = (true, false);
                let m = Monitor { id: 1, name: String::new(), x: 0, y: 0, w: 1920, h: 1080, scale: 1.0, primary: true };
                let mut o = Overlay::new(gfx, &st, &m).unwrap();
                let motion = Motion::default();
                let open = Shown { panel: Some(Panel { what: What::Start, monitor: 1, from: Rect::default() }), ..Default::default() };
                let shut = Shown::default();
                let wait = |ms: u64| std::thread::sleep(Duration::from_millis(ms));
                let shape = |o: &Overlay| o.surface(Slot::Bar(Island::Apps)).unwrap().glass.shape(Instant::now()).rect;
                let icon = |o: &Overlay| { let s = o.surface(Slot::Bar(Island::Apps)).unwrap(); let (_, x, y) = s.page.standing("MSEdge").unwrap(); (x + s.rect.x, y + s.rect.y) };
                o.refresh(&st, motion, &shut, topic::ALL).unwrap();
                wait(30);
                o.refresh(&st, motion, &open, topic::VIEW).unwrap();
                if case == 5 {
                    let was = icon(&o);
                    for words in ["n", "no", "nothing at all"] {
                        st.drafts.insert(Field::Search, smooth_core::edit::TextBox::new(words));
                        st.results = crate::search::results(&st, words);
                        st.results.truncate(7 - words.len() / 2);
                        for h in &mut st.results { h.more.truncate(words.len()); }
                        o.refresh(&st, motion, &open, topic::SEARCH).unwrap();
                        let now = icon(&o);
                        if (now.0 - was.0).abs() > 1.0 || (now.1 - was.1).abs() > 1.0 { wrong.push(format!("{what} {words:?}: the icon leaps from {was:?} to {now:?}")); }
                    }
                }
                wait(if case == 4 { 1300 } else { 450 });
                st.drafts.clear();
                let mut last = shape(&o);
                let mut before = Instant::now();
                o.refresh(&st, motion, &shut, topic::VIEW).unwrap();
                let began = Instant::now();
                let mut n = 0;
                while began.elapsed() < Duration::from_millis(1400) {
                    wait(3);
                    let t = began.elapsed().as_millis() as u64 / 60;
                    if t > n {
                        n = t;
                        match case {
                            1 => st.active = (n % 4) as isize + 1,
                            2 if n == 2 => { st.tasks.pop(); }
                            3 if n == 2 => st.tasks.push(smooth_core::tasks::Task { id: "New".into(), windows: vec![77], pinned: false }),
                            _ => {}
                        }
                        o.refresh(&st, motion, &shut, topic::APPS | topic::CLOCK).unwrap();
                    }
                    let now = shape(&o);
                    let time = before.elapsed().as_secs_f32();
                    before = Instant::now();
                    // The spring is never faster than this: a third of the way in 20 ms.
                    let most = 4.0 + 640.0 * (time * 19.0 * 1.4);
                    let far = [(now.x - last.x).abs(), (now.bottom() - last.bottom()).abs(), (now.w - last.w).abs(), (now.h - last.h).abs()];
                    if far.iter().any(|d| *d > most) { wrong.push(format!("{what}, after {} ms: {last:?} to {now:?} in {:.0} ms", began.elapsed().as_millis(), time * 1000.0)); }
                    last = now;
                }
            }
            assert!(wrong.is_empty(), "{}", wrong.join("\n"));
        });
    }
    #[test]
    fn the_bar_leaves_only_when_nobody_needs_it() {
        let away = Scene { away: true, ..Default::default() };
        assert_eq!(Side::of(Scene { news: true, middle: true, ..Default::default() }), Side::Here);
        assert_eq!(Side::of(away), Side::Gone);
        assert_eq!(Side::of(Scene { revealed: true, ..away }), Side::Here);
        assert_eq!(Side::of(Scene { used: true, news: true, ..away }), Side::Here);
        assert_eq!(Side::of(Scene { news: true, middle: true, ..away }), Side::Pill);
        assert_eq!(Side::of(Scene { middle: true, ..away }), Side::Panel);
        assert!(Side::Pill.shows(Island::Pill) && !Side::Pill.shows(Island::Apps));
    }
}
