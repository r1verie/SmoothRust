//! A piece of glass together with what is in it. Painting happens only here; everything that
//! moves is handed to the compositor.
use crate::state::{Act, Field, State, What};
use crate::ui::{draw_sprite, Ctx, Drawn, Letter, Out, Spot, Sprite, Ui};
use crate::views;
use smooth_compose::glass::{fade, go, scale, zoom};
use smooth_compose::parts::{glide, soft_edges, Caret, Frame, Lens, Marquee, Wave};
use smooth_compose::play;
use smooth_compose::{Gfx, Glass, GlassStyle, Layer, Shape};
use smooth_core::color::Color;
use smooth_core::config::{Edge, Island};
use smooth_core::start::{Target, Tile, Zone};
use smooth_core::{rect, Rect};
use smooth_motion::{Motion, Spring};
use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::UI::Composition::*;
use windows_numerics::{Vector2, Vector3};

/// The letter that was typed last, fading in beside the text that is already there.
struct Fresh {
    of: Letter,
    layer: Layer,
}
/// Keep the one on screen like the one the view declared.
fn letter(cx: &Cx, kids: &VisualCollection, now: &mut Option<Fresh>, want: Option<&Letter>, k: f32) -> Result<()> {
    if now.as_ref().map(|f| &f.of) == want && now.as_ref().is_none_or(|f| !f.layer.stale()) {
        return Ok(());
    }
    let Some(l) = want else {
        if let Some(f) = now.take() {
            kids.Remove(&f.layer.visual)?;
        }
        return Ok(());
    };
    let layer = match now.take() {
        Some(f) => f.layer,
        None => {
            let layer = cx.gfx.layer()?;
            kids.InsertAtTop(&layer.visual)?;
            layer
        }
    };
    // On whole pixels, as the text beside it: letters must not change when they become part of it.
    let r = px(l.at, k);
    let (left, top) = (r.x.floor(), r.y.round());
    let off = (r.x - left) / k;
    layer.paint(l.at.w + off, l.at.h, k, |p| p.text(&l.text, rect(off - l.before, 0.0, l.before + l.at.w + 1000.0, l.at.h), l.style))?;
    layer.visual.SetOffset(Vector3 { X: left, Y: top, Z: 0.0 })?;
    // It stays where it belongs and only becomes visible: a letter that moves draws the eye away from the word.
    fade(&layer.visual, Some(0.15), 1.0, cx.motion.content_in().mul_f32(0.8), Duration::ZERO)?;
    *now = Some(Fresh { of: l.clone(), layer });
    Ok(())
}
/// How the caret follows what is typed.
fn quick(m: Motion) -> Option<Spring> {
    m.follow().map(|s| Spring::new(s.omega * 3.2, 1.0))
}

/// What painting needs to know.
pub struct Cx<'a> {
    pub gfx: &'a Rc<Gfx>,
    pub st: &'a State,
    pub motion: Motion,
    pub ctx: Ctx,
    pub scale: f32,
    pub lens: &'a Lens,
}

const TILE: f32 = 480.0;
/// Where strip `i` begins and how high it is. It ends on a whole pixel, or two strips would share one,
/// and what is translucent would show a line there.
fn strip(i: i32, total: f32, k: f32) -> (f32, f32) {
    let tile = tile(k);
    let y = i as f32 * tile;
    // A hair less than whole pixels, as layers round up.
    (y, (tile - 0.01 / k).min(total - y).max(1.0))
}
fn tile(k: f32) -> f32 {
    (TILE * k).round() / k
}
/// How much an icon grows right under the pointer.
const GROWTH: f32 = 1.15;

pub fn px(r: Rect, k: f32) -> Rect {
    let (x, y) = ((r.x * k).round(), (r.y * k).round());
    rect(x, y, (r.right() * k).round() - x, (r.bottom() * k).round() - y)
}

/// One of the clickable places of a page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    Chrome(usize),
    Body(usize),
}

/// Leave four units around the icon for the folder's shadow.
const DRAG_SIZE: f32 = views::start::ICON_SIZE + 8.0;

/// One small layer follows the pointer without repainting the grid. Losing capture drops it too.
pub struct DragIcon {
    host: ContainerVisual,
    layer: Layer,
}

impl DragIcon {
    pub fn grouping(&self, on: bool, motion: Motion) {
        let _ = fade(&self.layer.visual, None, if on { 0.0 } else { 0.85 }, motion.content_in(), Duration::ZERO);
    }

    pub fn move_to(&self, x: f32, y: f32, scale: f32) {
        let half = DRAG_SIZE / 2.0;
        let _ = self.layer.visual.SetOffset(Vector3 { X: ((x - half) * scale).round(), Y: ((y - half - 10.0) * scale).round(), Z: 0.0 });
    }
}

impl Drop for DragIcon {
    fn drop(&mut self) {
        let _ = self.host.Children().and_then(|c| c.Remove(&self.layer.visual));
    }
}

/// The scrolled part. It is painted in strips, and only the ones near the view exist.
struct Body {
    clip: ContainerVisual,
    scroller: ContainerVisual,
    strips: BTreeMap<i32, Layer>,
    /// Only while a pin of Start is moved: each of the others, with its name.
    pins: HashMap<Tile, (Layer, Rect, bool)>,
    hover: Frame,
    ring: Option<Frame>,
    focus: Option<Frame>,
    caret: Option<Caret>,
    letter: Option<Fresh>,
    thumb: SpriteVisual,
    area: Rect,
    total: f32,
    scroll: f32,
    out: Out,
}

impl Body {
    fn new(cx: &Cx, host: &ContainerVisual, area: Rect, total: f32) -> Result<Body> {
        let c = &cx.gfx.compositor;
        let k = cx.scale;
        let a = px(area, k);
        let clip = c.CreateContainerVisual()?;
        clip.SetOffset(Vector3 { X: a.x, Y: a.y, Z: 0.0 })?;
        clip.SetSize(Vector2 { X: a.w, Y: a.h })?;
        clip.SetClip(&c.CreateInsetClip()?)?;
        let scroller = c.CreateContainerVisual()?;
        clip.Children()?.InsertAtTop(&scroller)?;
        let hover = Frame::new(cx.gfx, (a.w, total * k), 0.0, cx.st.pal.glow)?;
        scroller.Children()?.InsertAtTop(&hover.visual)?;
        let thumb = c.CreateSpriteVisual()?;
        thumb.SetBrush(&c.CreateColorBrushWithColor(smooth_compose::glass::ui_color(cx.st.pal.faint))?)?;
        thumb.SetOpacity(0.0)?;
        clip.Children()?.InsertAtTop(&thumb)?;
        host.Children()?.InsertAtTop(&clip)?;
        Ok(Body { clip, scroller, strips: BTreeMap::new(), pins: HashMap::new(), hover, ring: None, focus: None, caret: None, letter: None, thumb, area, total, scroll: 0.0, out: Out::default() })
    }
    fn paint(&mut self, cx: &Cx, w: &What, again: bool) -> Result<()> {
        let k = cx.scale;
        let tile = tile(k);
        let last = ((self.total / tile).ceil() as i32 - 1).max(0);
        let from = (((self.scroll - tile * 0.5) / tile).floor() as i32).clamp(0, last);
        let to = (((self.scroll + self.area.h + tile * 0.5) / tile).floor() as i32).clamp(0, last);
        let kids = self.scroller.Children()?;
        // In a list of results those that are kept next to the view must not show the answers from before.
        let near: Vec<i32> = if again && matches!(w, What::Start | What::Find) { self.strips.keys().copied().filter(|i| *i == from - 1 || *i == to + 1).filter(|i| *i <= last).collect() } else { vec![] };
        for i in (from..=to).chain(near) {
            if self.strips.contains_key(&i) && !again {
                continue;
            }
            let (y, h) = strip(i, self.total, k);
            let fresh = !self.strips.contains_key(&i);
            if fresh {
                self.strips.insert(i, cx.gfx.layer()?);
            }
            let l = &self.strips[&i];
            let out = &mut self.out;
            l.paint(self.area.w, h, k, |p| {
                p.inner(rect(0.0, -y, self.area.w, self.total), |p| {
                    let mut ui = Ui::new(p, cx.st, cx.ctx);
                    views::body_in_view(&mut ui, w, self.scroll, self.scroll + self.area.h);
                    *out = ui.out;
                })
            })?;
            if fresh {
                let top = (y * k).round();
                l.visual.SetOffset(Vector3 { X: 0.0, Y: top, Z: 0.0 })?;
                if self.limit() > 0.0 {
                    soft_edges(cx.gfx, l, &self.scroller.cast()?, top, self.area.h * k, self.total * k, 26.0 * k)?;
                }
                kids.InsertAtBottom(&l.visual)?;
            }
        }
        self.strips.retain(|i, l| {
            // The glide lags behind a key held down: what it still shows has to stay.
            let slack = if again { 1 } else { 4 };
            let keep = (from - slack..=to + slack).contains(i);
            if !keep {
                let _ = kids.Remove(&l.visual);
            }
            keep
        });
        if !self.pins.is_empty() || !self.out.pin_cells.is_empty() && cx.st.pin_drag.is_some() {
            self.moving_pins(cx, w)?;
        }
        match self.out.ring {
            Some((r, q)) => {
                if self.ring.is_none() {
                    let f = Frame::new(cx.gfx, (self.area.w * k, self.total * k), (2.0 * k).round(), cx.st.pal.accent)?;
                    kids.InsertAtTop(&f.visual)?;
                    self.ring = Some(f);
                }
                self.ring.as_ref().unwrap().go(px(r, k), smooth_compose::painter::rounded(r, q) * k, cx.motion.follow(), Duration::ZERO)?;
            }
            None => {
                if let Some(f) = self.ring.take() {
                    kids.Remove(&f.visual)?;
                }
            }
        }
        letter(cx, &kids, &mut self.letter, self.out.letter.as_ref(), k)?;
        match (self.out.caret, &self.caret) {
            (Some(r), Some(c)) => c.place(px(r, k), quick(cx.motion))?,
            (Some(r), None) => {
                let c = Caret::new(cx.gfx, cx.st.pal.accent)?;
                kids.InsertAtTop(&c.visual)?;
                c.place(px(r, k), None)?;
                self.caret = Some(c);
            }
            (None, _) => {
                if let Some(c) = self.caret.take() {
                    kids.Remove(&c.visual)?;
                }
            }
        }
        Ok(())
    }
    fn moving_pins(&mut self, cx: &Cx, w: &What) -> Result<()> {
        let kids = self.scroller.Children()?;
        let mut old = std::mem::take(&mut self.pins);
        if let Some(d) = cx.st.pin_drag.as_ref().filter(|d| d.folder.is_some() == matches!(w, What::StartFolder(_))) {
            for (i, tile) in d.tiles.iter().enumerate() {
                if i == d.from {
                    continue;
                }
                let Some(&cell) = self.out.pin_cells.get(d.position(i)) else { continue };
                if cell.bottom() < self.scroll - cell.h || cell.y > self.scroll + self.area.h + cell.h {
                    continue;
                }
                let r = px(cell, cx.scale);
                let group = d.target == Target::Group(i);
                let previous = old.remove(tile);
                let fresh = previous.is_none();
                let (layer, prev, was_group) = match previous {
                    Some(l) => l,
                    None => {
                        let l = cx.gfx.layer()?;
                        kids.InsertAtTop(&l.visual)?;
                        let start = px(self.out.pin_cells.get(i).copied().unwrap_or(cell), cx.scale);
                        glide(&l.visual, start.x, start.y, None)?;
                        l.visual.SetCenterPoint(Vector3 { X: r.w / 2.0, Y: r.h / 2.0, Z: 0.0 })?;
                        (l, start, false)
                    }
                };
                if fresh || was_group != group || layer.stale() || prev.w != r.w || prev.h != r.h {
                    layer.paint(cell.w, cell.h, cx.scale, |p| {
                        let ui = Ui::new(p, cx.st, cx.ctx);
                        views::start::paint_tile(&ui, ui.p.area(), tile, d.preview(i));
                    })?;
                }
                if prev != r {
                    glide(&layer.visual, r.x, r.y, cx.motion.follow())?;
                }
                if group && !was_group {
                    scale(&layer.visual, Some(0.62), 1.0, cx.motion.bounce(), Duration::ZERO)?;
                    fade(&layer.visual, Some(0.45), 1.0, cx.motion.content_in(), Duration::ZERO)?;
                }
                self.pins.insert(tile.clone(), (layer, r, group));
            }
        }
        for (layer, ..) in old.into_values() {
            kids.Remove(&layer.visual)?;
        }
        Ok(())
    }

    /// Scroll no further than it takes to see all of `r`.
    fn show(&mut self, cx: &Cx, w: &What, r: Rect) -> Result<()> {
        let spring = cx.motion.follow().map(|s| Spring::new(s.omega, 1.0));
        // Clear of the edges, where everything fades. At the top the heading above it comes along.
        const EDGE: f32 = 24.0;
        if r.y < 60.0 {
            self.go(cx, w, 0.0, spring)
        } else if r.y - EDGE < self.scroll {
            self.go(cx, w, r.y - EDGE, spring)
        } else if r.bottom() + EDGE > self.scroll + self.area.h {
            self.go(cx, w, r.bottom() + EDGE - self.area.h, spring)
        } else {
            Ok(())
        }
    }
    fn limit(&self) -> f32 {
        (self.total - self.area.h).max(0.0)
    }
    /// Put the mark on the right edge where the scrolling has got to.
    fn mark(&self, k: f32, spring: Option<Spring>) -> Result<()> {
        let h = (self.area.h * self.area.h / self.total.max(1.0)).max(24.0);
        let y = (self.area.h - h) * self.scroll / self.limit().max(1.0);
        self.thumb.SetSize(Vector2 { X: (3.0 * k).round(), Y: h * k })?;
        glide(&self.thumb, ((self.area.w - 4.0) * k).round(), y * k, spring)
    }
    fn go(&mut self, cx: &Cx, w: &What, to: f32, spring: Option<Spring>) -> Result<()> {
        let to = to.clamp(0.0, self.limit());
        if to == self.scroll {
            return Ok(());
        }
        self.scroll = to;
        let settings = matches!(w, What::Settings(_));
        self.paint(cx, w, settings)?;
        glide(&self.scroller, 0.0, -(to * cx.scale).round(), if settings { None } else { spring })?;
        // Show for a moment where we are.
        self.mark(cx.scale, spring)?;
        let a = cx.gfx.compositor.CreateScalarKeyFrameAnimation()?;
        for (t, v) in [(0.1, 1.0), (0.6, 1.0), (1.0, 0.0)] {
            a.InsertKeyFrame(t, v)?;
        }
        a.SetDuration(smooth_compose::glass::span(Duration::from_millis(900)))?;
        self.thumb.StartAnimation(h!("Opacity"), &a)
    }
    /// Begin where the page before this one had got to.
    fn resume(&mut self, cx: &Cx, w: &What, at: f32) -> Result<()> {
        self.scroll = at.clamp(0.0, self.limit());
        self.paint(cx, w, matches!(w, What::Settings(_)))?;
        glide(&self.scroller, 0.0, -(self.scroll * cx.scale).round(), None)?;
        self.mark(cx.scale, None)
    }
}

/// A sprite on screen. A picture has two parts: the outer one glides to its place and grows under
/// the pointer, the picture inside gives way and hops.
struct Live {
    sprite: Sprite,
    pic: Option<(ContainerVisual, Layer)>,
    dot: Option<Frame>,
    /// Where it was put since it was last told where to be. The compositor would let a spring begin where it last drew it,
    /// and that was in a page of another size.
    from: Option<(f32, f32)>,
    /// Whether it has been sent somewhere on a spring, as of the last painting.
    glides: bool,
}

/// What can happen to a picture.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Poke {
    Down,
    Up,
    /// So many units high.
    Hop(f32),
    Dip,
}
/// How far a hop goes when something opens, and when it only comes to the front.
pub const LEAP: f32 = 15.0;
pub const STEP: f32 = 6.0;

/// One content of the glass. Another panel is a new page fading in; another list under the
/// same chrome keeps this page and cross-fades only the list.
pub struct Page {
    root: ContainerVisual,
    above: ContainerVisual,
    chrome: Layer,
    size: Rect,
    /// It stands where the glass will be, and does not come along with that.
    fixed: bool,
    body: Option<Body>,
    hover: Option<Frame>,
    ring: Option<Frame>,
    focus: Option<Frame>,
    caret: Option<Caret>,
    letter: Option<Fresh>,
    wave: Option<(Rect, Color, Wave)>,
    marquee: Option<(Rect, String, Marquee)>,
    sprites: HashMap<String, Live>,
    /// On their way out: from where to take them, and when.
    gone: Vec<(ContainerVisual, Visual, Instant)>,
    /// The light of clicks, with the button each one belongs to.
    lit: Vec<(ContainerVisual, Visual, Rect)>,
    turned: bool,
    /// The pictures are those of the page before, so what goes with them is there at once too.
    adopted: bool,
    /// Follows the pointer, so it is not told where to be.
    pub held: Option<String>,
    pub out: Out,
}

impl Page {
    fn new(cx: &Cx, glass: &Glass) -> Result<Page> {
        let c = &cx.gfx.compositor;
        let (root, above) = (c.CreateContainerVisual()?, c.CreateContainerVisual()?);
        let chrome = cx.gfx.layer()?;
        root.Children()?.InsertAtTop(&chrome.visual)?;
        glass.content.Children()?.InsertAtTop(&root)?;
        glass.above.Children()?.InsertAtTop(&above)?;
        Ok(Page {
            root,
            above,
            chrome,
            size: Rect::default(),
            fixed: false,
            body: None,
            hover: None,
            ring: None,
            focus: None,
            caret: None,
            letter: None,
            wave: None,
            marquee: None,
            sprites: HashMap::new(),
            gone: vec![],
            lit: vec![],
            turned: false,
            adopted: false,
            held: None,
            out: Out::default(),
        })
    }

    fn drop_part(&self, v: &impl Interface) {
        if let Ok(v) = v.cast::<Visual>() {
            let _ = self.root.Children().and_then(|c| c.Remove(&v));
        }
    }

    /// The list that was there fades out under the new one, then goes.
    fn retire(&mut self, cx: &Cx, old: Body) -> Result<()> {
        let out = cx.motion.content_out();
        fade(&old.clip, None, 0.0, out, Duration::ZERO)?;
        self.gone.push((self.root.clone(), old.clip.cast()?, Instant::now() + out));
        Ok(())
    }

    /// Stay at the place where it will be, or go along with the glass.
    fn hold(&self, glass: &Glass, p: Rect) -> Result<()> {
        [&self.root, &self.above].iter().try_for_each(|v| if self.fixed { glass.fix(v, p) } else { glass.pin(v, p.w, p.h) })
    }
    /// `at`: the glass' target in units of the interface. `swap`: another list under the same
    /// chrome, so the list cross-fades and starts at its top, however alike the two lists are.
    fn paint(&mut self, cx: &Cx, glass: &Glass, w: &What, at: Rect, swap: bool) -> Result<()> {
        let k = cx.scale;
        let p = px(at, k);
        let resized = (p.w, p.h) != (self.size.w, self.size.h);
        if resized {
            let (ax, ay) = glass.anchor();
            // A new page has no size yet, and what it took over stands right already.
            if self.size.w > 0.0 && (ax, ay) != cx.st.cfg.bar.edge.anchor() {
                self.shift(((p.w - self.size.w) * ax, (p.h - self.size.h) * ay), k)?;
            }
            self.size = p;
            self.hold(glass, p)?;
            // These are as large as the page.
            for f in [self.hover.take(), self.ring.take(), self.focus.take()].into_iter().flatten() {
                self.drop_part(&f.visual);
            }
        }
        let mut out = Out::default();
        self.chrome.paint(at.w, at.h, k, |p| {
            let mut ui = Ui::new(p, cx.st, cx.ctx);
            views::draw(&mut ui, w);
            out = ui.out;
        })?;
        self.out = out;
        self.parts(cx)?;
        self.sprites(cx)?;
        match self.out.body {
            Some((area, total)) => {
                if swap || self.body.as_ref().is_none_or(|b| b.area != area || b.total != total) {
                    // Keep the previous pixels attached until every visible strip is ready.
                    let mut b = Body::new(cx, &self.root, area, total)?;
                    if !swap {
                        if let Some(old) = &self.body {
                            b.scroll = old.scroll.clamp(0.0, b.limit());
                            glide(&b.scroller, 0.0, -(b.scroll * k).round(), None)?;
                        }
                    }
                    b.mark(k, None)?;
                    if let Err(e) = b.paint(cx, w, true) {
                        self.drop_part(&b.clip);
                        return Err(e);
                    }
                    if swap {
                        fade(&b.clip, Some(0.0), 1.0, cx.motion.content_in(), Duration::ZERO)?;
                    }
                    if let Some(old) = self.body.replace(b) {
                        if swap { self.retire(cx, old)?; }
                        else { self.drop_part(&old.clip); }
                    }
                } else {
                    self.body.as_mut().unwrap().paint(cx, w, true)?;
                }
            }
            None => {
                if let Some(b) = self.body.take() {
                    if swap {
                        self.retire(cx, b)?;
                    } else {
                        self.drop_part(&b.clip);
                    }
                }
            }
        }
        // The light of a click does not stay behind where its button no longer is.
        let body = self.body.as_ref().map_or(&[][..], |b| &b.out.spots[..]);
        let spots = &self.out.spots;
        self.lit.retain(|(host, v, r)| {
            let stays = !resized && !swap && spots.iter().chain(body).any(|s| s.r == *r);
            if !stays {
                // It may have faded out and been taken away already.
                let _ = host.Children().and_then(|c| c.Remove(v));
            }
            stays
        });
        if swap {
            // Places have new numbers: no frame may stay on the place it had.
            self.hover(cx, None)?;
            self.focus(cx, w, None)?;
        }
        Ok(())
    }

    fn parts(&mut self, cx: &Cx) -> Result<()> {
        let (k, pal, kids) = (cx.scale, &cx.st.pal, self.root.Children()?);
        let area = (self.size.w, self.size.h);
        match self.out.ring {
            Some((r, q)) => {
                if self.ring.is_none() {
                    let f = Frame::new(cx.gfx, area, (2.0 * k).round(), pal.accent)?;
                    kids.InsertAtTop(&f.visual)?;
                    self.ring = Some(f);
                }
                self.ring.as_ref().unwrap().go(px(r, k), smooth_compose::painter::rounded(r, q) * k, cx.motion.follow(), Duration::ZERO)?;
            }
            None => {
                if let Some(f) = self.ring.take() {
                    self.drop_part(&f.visual);
                }
            }
        }
        match self.out.wave {
            Some((r, c)) => {
                let r = px(r, k);
                match &mut self.wave {
                    Some((at, col, w)) if *at == r => {
                        if *col != c {
                            *col = c;
                            w.color(cx.gfx, c)?;
                        }
                    }
                    _ => {
                        if let Some(w) = self.wave.take() {
                            self.drop_part(&w.2.visual);
                        }
                        let w = Wave::new(cx.gfx, r, c)?;
                        kids.InsertAtTop(&w.visual)?;
                        self.wave = Some((r, c, w));
                    }
                }
            }
            None => {
                if let Some(w) = self.wave.take() {
                    self.drop_part(&w.2.visual);
                }
            }
        }
        match self.out.marquee.clone() {
            Some((r, t, s)) => {
                let r = px(r, k);
                if self.marquee.as_ref().is_none_or(|m| m.0 != r || m.1 != t) {
                    if let Some(m) = self.marquee.take() {
                        self.drop_part(&m.2.visual);
                    }
                    let m = Marquee::new(cx.gfx, r, k, &t, s)?;
                    kids.InsertAtTop(&m.visual)?;
                    self.marquee = Some((r, t, m));
                }
            }
            None => {
                if let Some(m) = self.marquee.take() {
                    self.drop_part(&m.2.visual);
                }
            }
        }
        letter(cx, &kids, &mut self.letter, self.out.letter.as_ref(), k)?;
        match self.out.caret {
            Some(r) => {
                if self.caret.is_none() {
                    let c = Caret::new(cx.gfx, pal.accent)?;
                    kids.InsertAtTop(&c.visual)?;
                    self.caret = Some(c);
                }
                self.caret.as_ref().unwrap().place(px(r, k), quick(cx.motion))?;
            }
            None => {
                if let Some(c) = self.caret.take() {
                    self.drop_part(&c.visual);
                }
            }
        }
        Ok(())
    }

    /// Match the sprites on screen with the ones the view declared: move, change, add, remove.
    fn sprites(&mut self, cx: &Cx) -> Result<()> {
        let k = cx.scale;
        let kids = self.above.Children()?;
        let edge = cx.st.cfg.bar.edge;
        let (long, deep) = edge.turn((self.size.w, self.size.h));
        let ground = edge.anchor();
        let list = std::mem::take(&mut self.out.sprites);
        let first = self.sprites.is_empty();
        let adopted = std::mem::take(&mut self.adopted);
        let mut old = std::mem::take(&mut self.sprites);
        for s in &list {
            let r = px(s.r, k);
            let was = old.remove(&s.key);
            let fresh = was.is_none();
            let mut live = was.unwrap_or(Live { sprite: s.clone(), pic: None, dot: None, from: None, glides: false });
            let q = r.h.min(r.w) / 2.0;
            match &s.draw {
                Drawn::Dot(col) => {
                    if live.dot.is_none() {
                        let f = Frame::new(cx.gfx, edge.turn((long * 4.0, deep * 2.0)), 0.0, *col)?;
                        kids.InsertAtBottom(&f.visual)?;
                        live.dot = Some(f);
                    }
                    let d = live.dot.as_ref().unwrap();
                    if live.sprite.draw != s.draw {
                        d.color(cx.gfx, *col)?;
                    }
                    d.go(r, q, cx.motion.follow(), if adopted { Duration::ZERO } else { cx.motion.content_in() })?;
                }
                _ => {
                    let changed = live.sprite.draw != s.draw || live.sprite.r.w != s.r.w;
                    if live.pic.is_none() {
                        let (holder, l) = (cx.gfx.compositor.CreateContainerVisual()?, cx.gfx.layer()?);
                        holder.Children()?.InsertAtTop(&l.visual)?;
                        kids.InsertAtTop(&holder)?;
                        live.pic = Some((holder, l));
                    }
                    let (holder, l) = live.pic.as_ref().unwrap();
                    if fresh || changed || l.stale() {
                        // Twice the pixels where the picture may grow.
                        let more = if s.magnify { 2.0 } else { 1.0 };
                        l.paint(s.r.w, s.r.h, k * more, |p| {
                            let a = p.area();
                            draw_sprite(p, &cx.st.pal, &s.draw, a)
                        })?;
                        l.stretch()?;
                        l.visual.SetSize(Vector2 { X: r.w, Y: r.h })?;
                        holder.SetSize(Vector2 { X: r.w, Y: r.h })?;
                    }
                    if fresh {
                        // It stands on the edge of the screen; the mark turns around its middle.
                        let ground = if s.draw == Drawn::Mark { (0.5, 0.5) } else { ground };
                        l.visual.SetCenterPoint(Vector3 { X: r.w * ground.0, Y: r.h * ground.1, Z: 0.0 })?;
                    }
                    if fresh && s.magnify {
                        holder.SetCenterPoint(Vector3 { X: r.w * ground.0, Y: r.h * ground.1, Z: 0.0 })?;
                        if cx.st.cfg.bar.magnify && !cx.motion.reduced {
                            cx.lens.attach(&holder.cast()?, 40.0 * k, GROWTH, edge.upright())?;
                        }
                    }
                    if self.held.as_deref() != Some(&s.key) {
                        let near = |f: &(f32, f32)| (f.0 - r.x).abs() <= 1.0 && (f.1 - r.y).abs() <= 1.0;
                        let on = cx.motion.follow().filter(|_| !fresh && !live.from.as_ref().is_some_and(near));
                        live.glides = on.is_some();
                        match live.from.filter(|_| on.is_some()) {
                            Some(f) => {
                                go(holder, h!("Offset.X"), Some(f.0), r.x, on, Duration::ZERO)?;
                                go(holder, h!("Offset.Y"), Some(f.1), r.y, on, Duration::ZERO)?;
                            }
                            None => glide(holder, r.x, r.y, on)?,
                        }
                    }
                    if fresh && !first {
                        fade(holder, Some(0.0), 1.0, cx.motion.content_in(), Duration::ZERO)?;
                        scale(&l.visual, Some(0.35), 1.0, cx.motion.bounce(), Duration::ZERO)?;
                    }
                }
            }
            live.from = None;
            live.sprite = s.clone();
            self.sprites.insert(s.key.clone(), live);
        }
        let out = cx.motion.popover();
        for (_, l) in old {
            let v: Visual = match (&l.pic, &l.dot) {
                (Some((holder, l)), _) => {
                    zoom(&l.visual, None, 0.4, out)?;
                    holder.cast()?
                }
                (_, Some(d)) => d.visual.cast()?,
                _ => continue,
            };
            fade(&v, None, 0.0, out, Duration::ZERO)?;
            self.gone.push((self.above.clone(), v, Instant::now() + out));
        }
        self.out.sprites = list;
        Ok(())
    }
    /// Put a held sprite under the pointer. `at`: where along the bar its middle is.
    pub fn carry(&self, edge: Edge, key: &str, at: f32, k: f32) -> Result<()> {
        if let Some((l, s)) = self.sprites.get(key).and_then(|l| Some((l.pic.as_ref()?, &l.sprite))) {
            let r = edge.slide(s.r, at - edge.turn((s.r.w, s.r.h)).0 / 2.0);
            glide(&l.0, (r.x * k).round(), (r.y * k).round(), None)?;
        }
        Ok(())
    }

    /// Which visual a picture has, and where that stands in the page.
    #[cfg(test)]
    pub fn standing(&self, key: &str) -> Option<(usize, f32, f32)> {
        let (holder, _) = self.sprites.get(key)?.pic.as_ref()?;
        let at = holder.Offset().ok()?;
        Some((holder.cast::<IUnknown>().ok()?.as_raw() as usize, at.X, at.Y))
    }

    #[cfg(test)]
    pub fn gliding(&self) -> Vec<String> {
        self.sprites.iter().filter(|s| s.1.glides).map(|s| s.0.clone()).collect()
    }
    /// The same anywhere on the page, above all others.
    pub fn carry_to(&self, key: &str, (x, y): (f32, f32), k: f32) -> Result<()> {
        if let Some((l, s)) = self.sprites.get(key).and_then(|l| Some((l.pic.as_ref()?, &l.sprite))) {
            glide(&l.0, ((x - s.r.w / 2.0) * k).round(), ((y - s.r.h / 2.0) * k).round(), None)?;
        }
        Ok(())
    }
    pub fn lift(&self, key: &str) -> Result<()> {
        if let Some(l) = self.sprites.get(key).and_then(|l| l.pic.as_ref()) {
            let kids = self.above.Children()?;
            kids.Remove(&l.0)?;
            kids.InsertAtTop(&l.0)?;
        }
        Ok(())
    }

    /// Let a picture feel what happened to it.
    pub fn poke(&self, cx: &Cx, key: &str, p: Poke) -> Result<()> {
        let Some((_, l)) = self.sprites.get(key).and_then(|l| l.pic.as_ref()) else { return Ok(()) };
        let up = |by: f32| cx.st.cfg.bar.edge.inward(by * cx.scale);
        let v: Visual = l.visual.cast()?;
        match p {
            _ if cx.motion.reduced => Ok(()),
            Poke::Down => scale(&v, None, 0.8, cx.motion.feedback(), Duration::ZERO),
            Poke::Up => scale(&v, None, 1.0, cx.motion.bounce(), Duration::ZERO),
            Poke::Hop(_) if cx.motion.hop().is_zero() => scale(&v, None, 1.0, cx.motion.bounce(), Duration::ZERO),
            // A smaller hop takes less time.
            Poke::Hop(high) => play::hop(&v, up(high), cx.motion.hop().mul_f32((high / LEAP).sqrt().min(1.0))),
            Poke::Dip => play::dip(&v, up(-7.0), cx.motion.bounce()),
        }
    }
    /// The pictures come out one after another, starting at the pointer. `at` is where along the page that is.
    pub fn emerge(&self, cx: &Cx, at: f32, after: Duration) -> Result<()> {
        let edge = cx.st.cfg.bar.edge;
        let (x, y) = edge.inward(-30.0 * cx.scale);
        let (offset, from) = if edge.upright() { (h!("Offset.X"), x) } else { (h!("Offset.Y"), y) };
        for l in self.sprites.values().filter(|l| l.sprite.magnify) {
            let Some((_, p)) = &l.pic else { continue };
            let far = (edge.turn(l.sprite.r.center_point()).0 - at).abs();
            let after = after + cx.motion.wave(far * 2.2);
            let on = cx.motion.emerge((1.0 - far / 400.0).max(0.0));
            go(&p.visual, offset, on.map(|_| from), 0.0, on, after)?;
            scale(&p.visual, on.map(|_| 0.3), 1.0, on, after)?;
        }
        Ok(())
    }
    /// The mark lies on its side while Start is open.
    pub fn turn(&mut self, cx: &Cx, on: bool) -> Result<()> {
        if std::mem::replace(&mut self.turned, on) == on {
            return Ok(());
        }
        match self.sprites.values().find(|l| l.sprite.draw == Drawn::Mark).and_then(|l| l.pic.as_ref()) {
            Some((_, l)) => go(&l.visual, h!("RotationAngleInDegrees"), None, if on { 90.0 } else { 0.0 }, cx.motion.panel(), Duration::ZERO),
            None => Ok(()),
        }
    }

    /// A place gives way under the finger and lights up from there; `None` when it is let go.
    pub fn press(&mut self, cx: &Cx, p: Place, at: Option<(f32, f32)>) -> Result<()> {
        let k = cx.scale;
        let frame = match p {
            Place::Chrome(_) => self.hover.as_ref(),
            Place::Body(_) => self.body.as_ref().map(|b| &b.hover),
        };
        // What lies on a painted button keeps its outline: that does not move either. And none may swing out over its own.
        let (by, on) = (if self.spot(p).is_some_and(|s| s.solid) { 0.0 } else { 2.0 * k }, cx.motion.feedback());
        if let Some(f) = frame {
            f.squeeze(if at.is_some() { by } else { 0.0 }, on)?;
        }
        let time = cx.motion.bloom();
        let Some(((x, y), (r, q))) = at.zip(self.spot(p).and_then(|s| Some((s.frame(k), s.glow?)))).filter(|_| !time.is_zero()) else { return Ok(()) };
        let c = cx.st.pal.glow;
        let light = c.alpha((c.a * 3.2).min(0.5));
        // Above what is painted, below what moves.
        let (host, above, x, y): (_, Visual, _, _) = match (p, &self.body) {
            (Place::Body(_), Some(b)) => (b.scroller.clone(), b.hover.visual.cast()?, x - b.area.x, y - b.area.y + b.scroll),
            _ => (self.root.clone(), self.chrome.visual.cast()?, x, y),
        };
        let v = play::bloom(cx.gfx, r, q * k, (by, on), (x * k, y * k), light, time)?;
        host.Children()?.InsertAbove(&v, &above)?;
        let r = self.spot(p).map_or(r, |s| s.r);
        self.lit.push((host.clone(), v.cast()?, r));
        self.gone.push((host, v.cast()?, Instant::now() + time));
        Ok(())
    }

    pub fn levels(&self, v: &[[f32; 5]; 2], time: Duration) {
        if let Some(w) = &self.wave {
            let _ = w.2.set(v, time);
        }
    }
    pub fn has_wave(&self) -> bool {
        self.wave.is_some()
    }

    /// What is at a point of the page. Later spots lie on top of earlier ones.
    pub fn hit(&self, x: f32, y: f32) -> Option<Place> {
        if let Some(b) = self.body.as_ref().filter(|b| b.area.contains(x, y)) {
            let (bx, by) = (x - b.area.x, y - b.area.y + b.scroll);
            return b.out.spots.iter().rposition(|s| s.r.contains(bx, by)).map(Place::Body);
        }
        self.out.spots.iter().rposition(|s| s.r.contains(x, y)).map(Place::Chrome)
    }
    pub fn spot(&self, p: Place) -> Option<&Spot> {
        match p {
            Place::Chrome(i) => self.out.spots.get(i),
            Place::Body(i) => self.body.as_ref()?.out.spots.get(i),
        }
    }
    /// Where a spot is on the page, scrolling included.
    pub fn place(&self, p: Place) -> Option<Rect> {
        let r = self.spot(p)?.r;
        Some(match (p, &self.body) {
            (Place::Body(_), Some(b)) => r.offset(b.area.x, b.area.y - b.scroll),
            _ => r,
        })
    }
    /// Whether something in the scrolled part can be seen.
    pub fn in_view(&self, r: Rect) -> bool {
        self.body.as_ref().is_none_or(|b| r.bottom() > b.area.y + 2.0 && r.y < b.area.bottom() - 2.0)
    }
    /// Where in the grid of pins a point is, the space between them included.
    pub fn pin_cell(&self, x: f32, y: f32) -> Option<Zone> {
        let b = self.body.as_ref().filter(|b| b.area.contains(x, y))?;
        let (x, y) = (x - b.area.x, y - b.area.y + b.scroll);
        let (i, r) = b.out.pin_cells.iter().enumerate().find(|(_, r)| r.contains(x, y))?;
        Some(Zone::at(i, (x - r.x) / r.w, (y - r.y) / r.h))
    }
    /// The picture of a pin, to hang on the pointer.
    pub fn drag_icon(&self, cx: &Cx, tile: &Tile) -> Result<DragIcon> {
        let layer = cx.gfx.layer()?;
        layer.paint(DRAG_SIZE, DRAG_SIZE, cx.scale, |p| views::start::drag_icon(&Ui::new(p, cx.st, cx.ctx), tile))?;
        layer.visual.SetOpacity(0.85)?;
        self.above.Children()?.InsertAtTop(&layer.visual)?;
        Ok(DragIcon { host: self.above.clone(), layer })
    }
    /// All places in reading order: what is above the scrolled part, the part itself, the rest.
    pub fn order(&self) -> Vec<Place> {
        let chrome = (0..self.out.spots.len()).map(Place::Chrome);
        let Some(b) = &self.body else { return chrome.collect() };
        let (top, bottom): (Vec<_>, Vec<_>) = chrome.partition(|p| matches!(p, Place::Chrome(i) if self.out.spots[*i].r.y < b.area.y));
        top.into_iter().chain((0..b.out.spots.len()).map(Place::Body)).chain(bottom).collect()
    }
    /// The place of a field's text on the page and the size of its letters.
    pub fn edit(&self, f: Field) -> Option<(Rect, f32)> {
        let find = |o: &Out| o.edits.iter().find(|e| e.0 == f).map(|e| (e.1, e.2));
        find(&self.out).or_else(|| {
            let b = self.body.as_ref()?;
            find(&b.out).map(|(r, s)| (r.offset(b.area.x, b.area.y - b.scroll), s))
        })
    }
    /// The caret on the page, for input methods.
    pub fn caret(&self) -> Option<Rect> {
        self.out.caret.or_else(|| {
            let b = self.body.as_ref()?;
            b.out.caret.map(|r| r.offset(b.area.x, b.area.y - b.scroll))
        })
    }

    pub fn hover(&mut self, cx: &Cx, p: Option<Place>) -> Result<()> {
        let k = cx.scale;
        let glow = p.and_then(|p| self.spot(p).and_then(|s| Some((p, s.frame(k), s.glow?))));
        let (time, spring) = (cx.motion.content_in().mul_f32(0.6), cx.motion.feedback());
        // Within a list the highlight slides, across the page it does not.
        let near = |f: &Frame, r: Rect| {
            spring.filter(|_| {
                f.at().is_some_and(|a| (a.w - r.w).abs() < 1.0 && (a.cx() - r.cx()).abs().min((a.cy() - r.cy()).abs()) < 1.0 && (a.cx() - r.cx()).hypot(a.cy() - r.cy()) < r.w.max(r.h) * 1.6)
            })
        };
        let mut done = [false; 2];
        match glow {
            Some((Place::Chrome(_), r, q)) => {
                if self.hover.is_none() {
                    let f = Frame::new(cx.gfx, (self.size.w, self.size.h), 0.0, cx.st.pal.glow)?;
                    self.root.Children()?.InsertAbove(&f.visual, &self.chrome.visual)?;
                    self.hover = Some(f);
                }
                let f = self.hover.as_ref().unwrap();
                f.go(r, q * k, near(f, r), time)?;
                done[0] = true;
            }
            Some((Place::Body(_), r, q)) => {
                if let Some(b) = &self.body {
                    b.hover.go(r, q * k, near(&b.hover, r), time)?;
                    done[1] = true;
                }
            }
            None => {}
        }
        if let Some(f) = self.hover.as_ref().filter(|_| !done[0]) {
            f.hide(time)?;
        }
        if let Some(b) = self.body.as_ref().filter(|_| !done[1]) {
            b.hover.hide(time)?;
        }
        Ok(())
    }

    /// The frame that shows where the keyboard is.
    pub fn focus(&mut self, cx: &Cx, w: &What, p: Option<Place>) -> Result<()> {
        if let Some(f) = &self.focus {
            f.hide(Duration::ZERO)?;
        }
        if let Some(f) = self.body.as_ref().and_then(|b| b.focus.as_ref()) {
            f.hide(Duration::ZERO)?;
        }
        let Some((p, r, q)) = p.and_then(|p| self.spot(p).map(|s| (p, s.r, s.glow.unwrap_or(10.0)))) else { return Ok(()) };
        let k = cx.scale;
        let make = |w: f32, h: f32| Frame::new(cx.gfx, (w, h), (2.0 * k).round(), cx.st.pal.text);
        match p {
            Place::Chrome(_) => {
                if self.focus.is_none() {
                    let f = make(self.size.w, self.size.h)?;
                    self.root.Children()?.InsertAtTop(&f.visual)?;
                    self.focus = Some(f);
                }
                self.focus.as_ref().unwrap().go(px(r, k), q * k, None, Duration::ZERO)
            }
            Place::Body(_) => {
                let Some(b) = &mut self.body else { return Ok(()) };
                if b.focus.is_none() {
                    let f = make(b.area.w * k, b.total * k)?;
                    b.scroller.Children()?.InsertAtTop(&f.visual)?;
                    b.focus = Some(f);
                }
                b.focus.as_ref().unwrap().go(px(r, k), q * k, None, Duration::ZERO)?;
                b.show(cx, w, r)
            }
        }
    }

    /// Bring what is selected in the scrolled part into view.
    pub fn reveal(&mut self, cx: &Cx, w: &What, glide: bool) -> Result<()> {
        match self.body.as_mut().and_then(|b| Some((b.out.chosen.or(b.out.ring.map(|r| r.0))?, b))) {
            Some((_, b)) if !glide => b.resume(cx, w, 0.0),
            Some((r, b)) => b.show(cx, w, r),
            None => Ok(()),
        }
    }
    /// Returns whether there was anything to scroll. The pointer may be anywhere on the page.
    pub fn scroll(&mut self, cx: &Cx, w: &What, by: f32) -> Result<bool> {
        let spring = cx.motion.follow().map(|s| Spring::new(s.omega, 1.0));
        match self.body.as_mut().filter(|b| b.limit() > 0.0) {
            Some(b) => b.go(cx, w, b.scroll + by, spring).map(|_| true),
            None => Ok(false),
        }
    }

    /// Put all pictures and marks elsewhere in the page, at once.
    fn shift(&mut self, by: (f32, f32), k: f32) -> Result<()> {
        let held = self.held.clone();
        for (_, l) in self.sprites.iter_mut().filter(|s| held.as_ref() != Some(s.0)) {
            let r = px(l.sprite.r, k).offset(by.0, by.1);
            if let Some((holder, _)) = &l.pic {
                glide(holder, r.x, r.y, None)?;
                l.from = Some((r.x, r.y));
            }
            if let Some(d) = &l.dot {
                d.go(r, r.h.min(r.w) / 2.0, None, Duration::ZERO)?;
            }
        }
        Ok(())
    }
    /// Take the pictures of the apps over from the page before, as they are: they stay where they stand on the screen, and
    /// nothing that happens to them is cut short. `by`: how far they move within the page.
    fn adopt(&mut self, was: &mut Page, by: (f32, f32), k: f32) -> Result<()> {
        let (from, to) = (was.above.Children()?, self.above.Children()?);
        for key in was.sprites.iter().filter(|s| s.1.pic.is_some()).map(|s| s.0.clone()).collect::<Vec<_>>() {
            let live = was.sprites.remove(&key).unwrap();
            let (holder, _) = live.pic.as_ref().unwrap();
            from.Remove(holder)?;
            to.InsertAtTop(holder)?;
            self.sprites.insert(key, live);
        }
        self.turned = was.turned;
        self.adopted = true;
        self.shift(by, k)?;
        self.held = was.held.take();
        was.above.SetIsVisible(false)
    }
    /// The same with a finger on it: at once, as the finger does the moving.
    pub fn drag(&mut self, cx: &Cx, w: &What, by: f32) -> Result<()> {
        self.body.as_mut().map_or(Ok(()), |b| b.go(cx, w, b.scroll + by, None))
    }
    /// The list on it, if there is more of it than can be seen.
    pub fn list(&self) -> Option<Rect> {
        self.body.as_ref().filter(|b| b.limit() > 0.0).map(|b| b.area)
    }

    fn leave(&self, time: Duration) -> Result<()> {
        fade(&self.root, None, 0.0, time, Duration::ZERO)?;
        fade(&self.above, None, 0.0, time, Duration::ZERO)
    }
    fn remove(&self, glass: &Glass) {
        let _ = glass.content.Children().and_then(|c| c.Remove(&self.root));
        let _ = glass.above.Children().and_then(|c| c.Remove(&self.above));
    }
    fn tick(&mut self, now: Instant) -> Option<Instant> {
        // Touching the compositor without need would wake this thread again, forever.
        self.gone.retain(|(host, v, t)| {
            if now >= *t {
                let _ = host.Children().and_then(|c| c.Remove(v));
            }
            now < *t
        });
        let gone = &self.gone;
        self.lit.retain(|l| gone.iter().any(|g| g.1 == l.1));
        self.gone.iter().map(|g| g.2).min()
    }
}

pub struct Surface {
    pub what: What,
    key: views::Key,
    /// The list under the chrome changed since anyone asked: places have new numbers.
    pub swapped: bool,
    /// An island on its way to a panel, or back.
    pub turning: bool,
    /// It has come out of what was clicked, and showed a picture on its way. See `grow`.
    pub grown: bool,
    /// The numbers it shows, to tell whether there is anything to paint.
    figures: Option<(String, i32)>,
    pub glass: Glass,
    pub page: Page,
    old: Vec<(Page, Instant)>,
    /// Where it is or is heading, in units of the interface.
    pub rect: Rect,
    /// It holds on to one side until then, and by its middle afterwards.
    aside: Option<Instant>,
}

impl Surface {
    /// `anchor`: the point that stays while the glass grows.
    pub fn new(cx: &Cx, style: &GlassStyle, overlay: (f32, f32), what: &What, r: Rect, anchor: (f32, f32), over: bool) -> Result<Surface> {
        let glass = Glass::new(cx.gfx, overlay)?;
        // It lies on other glass.
        if over {
            glass.over()?;
        }
        let (cast, size) = views::shadow(what, cx.ctx);
        glass.cast(cast, size);
        glass.style(style, &cx.st.pal, Duration::ZERO)?;
        // Hide the overlapping shadow before the first composition commit.
        if style.limited_host && !matches!(what, What::Island(_)) {
            glass.panel_shadow(false);
        }
        glass.set_anchor(anchor.0, anchor.1)?;
        let mut s = Surface { what: what.clone(), key: views::key(cx.st, what), swapped: false, turning: false, grown: false, figures: None, page: Page::new(cx, &glass)?, glass, old: vec![], rect: r, aside: None };
        s.glass.move_to(s.shape(cx, r), None)?;
        s.page.paint(cx, &s.glass, what, r, false)?;
        Ok(s)
    }
    /// The way of what is on the glass, for pictures that are drawn by another part of Windows.
    pub fn path(&self, now: Instant) -> smooth_compose::Path {
        let p = self.glass.path(now);
        if self.page.fixed { smooth_compose::Path { steps: vec![], ..p } } else { p }
    }
    fn shape(&self, cx: &Cx, r: Rect) -> Shape {
        Shape { rect: px(r, cx.scale), radius: views::radius(&self.what, r) * cx.scale }
    }
    /// Where the icon of a folder of Start is right now, if it can be seen.
    pub fn folder_icon(&self, id: u32, scale: f32) -> Option<Shape> {
        let index = self.page.body.as_ref()?.out.spots.iter().position(|s| matches!(s.act, Act::StartTile(Tile::Folder(f)) if f == id))?;
        let icon = views::start::folder_plate(self.page.place(Place::Body(index))?);
        self.page.in_view(icon).then(|| Shape { rect: px(icon.offset(self.rect.x, self.rect.y), scale), radius: views::start::FOLDER_RADIUS * scale })
    }
    /// Open out of that icon.
    pub fn unfold(&self, cx: &Cx, icon: Option<Shape>, time: Duration) -> Result<()> {
        let to = self.glass.target();
        let from = icon.filter(|_| !cx.motion.reduced);
        self.glass.pop_in(from.unwrap_or(to).rect.center_point(), time)?;
        if let Some(from) = from {
            self.glass.move_to(from, None)?;
            self.glass.move_to(to, cx.motion.panel())?;
        }
        Ok(())
    }
    /// Open out of what was clicked, over the blur of Windows. What is on it appears where it belongs.
    pub fn grow(&mut self, cx: &Cx, from: Option<Shape>, time: Duration) -> Result<()> {
        let tile = crate::overlay::tile(&self.what);
        let to = self.glass.target();
        self.page.fixed = true;
        self.page.hold(&self.glass, self.page.size)?;
        if tile { self.glass.grow_in(cx.motion.tile_time())? } else { self.glass.live_in(to.rect.center_point(), time)? }
        if let Some(from) = from.filter(|_| !cx.motion.reduced) {
            self.glass.move_to(from, None)?;
            self.glass.move_to(to, if tile { cx.motion.tile() } else { cx.motion.panel().map(|s| Spring::new(s.omega * 1.45, 0.86)) })?;
            (self.turning, self.grown) = (true, true);
        }
        Ok(())
    }
    /// Go back into it. When Start itself leaves, there is none any more.
    pub fn fold(&mut self, motion: Motion, icon: Option<Shape>) -> Result<()> {
        if self.grown && icon.is_some() && !motion.reduced {
            // Back to the picture: the blur of Windows would not keep up.
            self.turning = true;
            self.glass.native_underlay(false);
            self.page.leave(motion.content_out())?;
            let (spring, time) = match crate::overlay::tile(&self.what) {
                true => (motion.tile_back(), motion.tile_time()),
                false => (motion.retreat().map(|s| Spring::new(s.omega * 1.4, s.zeta)), motion.popover().mul_f32(0.65)),
            };
            self.glass.move_to(icon.unwrap_or(self.glass.target()), spring)?;
            return self.glass.fade_out(time, time);
        }
        if let Some(to) = icon.filter(|_| !motion.reduced) {
            self.page.leave(motion.content_out())?;
            self.glass.move_to(to, motion.retreat())?;
        }
        self.glass.pop_out(motion.popover())
    }
    /// Start grows from the side its button is on (`hold`), and goes back there, so that the apps below it stand still.
    pub fn stand(&mut self, edge: Edge, hold: f32, open: bool) -> Result<()> {
        let now = Instant::now();
        if open || self.aside.is_some() && self.what == What::Start {
            self.aside = Some(now + Duration::from_secs(1));
        } else if self.aside.is_none_or(|t| now >= t) {
            self.aside = None;
        }
        let middle = edge.anchor();
        let (x, y) = if self.aside.is_some() { edge.turn((hold, edge.turn(middle).1)) } else { middle };
        self.glass.set_anchor(x, y)
    }

    /// Show `what` at `r`. Paints only when `dirty` touches what is shown.
    pub fn update(&mut self, cx: &Cx, what: &What, r: Rect, dirty: u32, spring: Option<Spring>) -> Result<()> {
        let key = views::key(cx.st, what);
        let mut change = views::change(&self.key, &key);
        let other = self.what != *what;
        if change == views::Change::InPlace && other && !views::flows(&self.what, what) {
            change = views::Change::Page;
        }
        let apps = self.aside.is_some() && [&self.what, what].into_iter().all(|w| matches!(w, What::Start | What::Island(Island::Apps)));
        self.what = what.clone();
        let (cast, size) = views::shadow(what, cx.ctx);
        self.glass.recast(cast, size)?;
        let figures = if let What::Island(i) = what { views::bar::figures(cx.st, *i) } else { None };
        let same = figures.is_some() && figures == self.figures;
        self.figures = figures;
        if self.page.fixed && r != self.rect && change != views::Change::Page {
            // It has arrived and goes on to another place: from now on what is on it goes along.
            self.page.fixed = !self.glass.settled(Instant::now());
            let now = if self.page.fixed { px(r, cx.scale) } else { self.page.size };
            self.page.hold(&self.glass, Rect { w: self.page.size.w, h: self.page.size.h, ..now })?;
        }
        let sized = (px(r, cx.scale).w, px(r, cx.scale).h) != (self.page.size.w, self.page.size.h);
        if change == views::Change::Content {
            // The chrome is painted again where it stands; only the list cross-fades.
            self.key = key;
            self.swapped = true;
            self.page.paint(cx, &self.glass, what, r, true)?;
        } else if change == views::Change::Page {
            self.key = key;
            let ring = self.page.ring.as_ref().and_then(|f| f.at());
            let mut next = Page::new(cx, &self.glass)?;
            next.fixed = !matches!(what, What::Island(_));
            // The selection frame crosses over from the old page.
            if let Some(at) = ring {
                let f = Frame::new(cx.gfx, (px(r, cx.scale).w, px(r, cx.scale).h), (2.0 * cx.scale).round(), cx.st.pal.accent)?;
                f.go(at, 12.0 * cx.scale, None, Duration::ZERO)?;
                next.root.Children()?.InsertAtTop(&f.visual)?;
                next.size = px(r, cx.scale);
                next.hold(&self.glass, next.size)?;
                next.ring = Some(f);
            }
            let (ax, ay) = self.glass.anchor();
            if apps {
                let (now, was) = (px(r, cx.scale), self.page.size);
                next.adopt(&mut self.page, ((now.w - was.w) * ax, (now.h - was.h) * ay), cx.scale)?;
            }
            next.paint(cx, &self.glass, what, r, false)?;
            let (out, into) = (cx.motion.content_out(), cx.motion.content_in());
            if !into.is_zero() {
                // The glass opens over it. It has its own size from the start: text that is scaled is not sharp.
                for v in [&next.root, &next.above].into_iter().take(if apps { 1 } else { 2 }) {
                    fade(v, Some(0.0), 1.0, into, Duration::ZERO)?;
                }
            }
            let was = std::mem::replace(&mut self.page, next);
            was.leave(out)?;
            self.old.push((was, Instant::now() + out));
        } else if sized || other || dirty & views::topics(what) != 0 && !(same && dirty & views::topics(what) == views::topic::STATS) {
            self.page.paint(cx, &self.glass, what, r, false)?;
            self.glass.renew(Duration::from_millis(300))?;
        }
        // Another page, or another place: all of the glass has to follow, for as long as that takes.
        if matches!(change, views::Change::Page | views::Change::Content) || r != self.rect {
            self.glass.renew(Duration::from_millis(600))?;
        }
        self.rect = r;
        self.glass.move_to(self.shape(cx, r), spring)
    }
    /// Colours or sizes changed: start over. Other colours of the glass, as between light and dark, fade over.
    pub fn retint(&mut self, cx: &Cx) -> Result<()> {
        let duration = if cx.st.look.animations { Duration::from_millis(70) } else { Duration::ZERO };
        self.glass.retint(&cx.st.pal, duration)?;
        if self.what == What::Settings(crate::state::Page::Look) {
            if let Some(body) = &mut self.page.body {
                body.paint(cx, &self.what, true)?;
            }
        }
        Ok(())
    }

    pub fn redo(&mut self, cx: &Cx, style: &GlassStyle) -> Result<()> {
        let (cast, size) = views::shadow(&self.what, cx.ctx);
        self.glass.cast(cast, size);
        let time = if self.glass.recolours(&cx.st.pal) { cx.motion.content_in() * 2 } else { Duration::ZERO };
        self.glass.style(style, &cx.st.pal, time)?;
        for (p, _) in self.old.drain(..) {
            p.remove(&self.glass);
        }
        let mut next = Page::new(cx, &self.glass)?;
        next.paint(cx, &self.glass, &self.what, self.rect, false)?;
        if let (Some(b), Some(old)) = (&mut next.body, &self.page.body) {
            b.resume(cx, &self.what, old.scroll)?;
        }
        let was = std::mem::replace(&mut self.page, next);
        if time.is_zero() {
            was.remove(&self.glass);
            return Ok(());
        }
        for v in [&self.page.root, &self.page.above] {
            fade(v, Some(0.0), 1.0, time, Duration::ZERO)?;
        }
        was.leave(time)?;
        self.old.push((was, Instant::now() + time));
        self.glass.renew(time)
    }
    /// A point of the overlay as a point of the page, if it is on this glass.
    pub fn local(&self, x: f32, y: f32) -> Option<(f32, f32)> {
        self.rect.contains(x, y).then_some((x - self.rect.x, y - self.rect.y))
    }
    pub fn tick(&mut self, now: Instant) -> Option<Instant> {
        let glass = &self.glass;
        self.old.retain(|(p, t)| {
            if now >= *t {
                p.remove(glass);
            }
            now < *t
        });
        let a = self.glass.tick(now).ok().flatten();
        let b = self.page.tick(now);
        self.old.iter().map(|o| o.1).chain(a).chain(b).min()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn strips_meet_without_sharing_a_pixel() {
        for screen in [1.0, 1.25, 1.5, 1.75, 2.0, 2.25, 3.0] {
            for size in [0.88, 1.0, 1.14, 1.3] {
                let k: f32 = screen * size;
                for i in 0..20 {
                    let (y, h) = strip(i, 1e5, k);
                    let next = strip(i + 1, 1e5, k).0;
                    assert_eq!((y * k).round() + (h * k).ceil(), (next * k).round(), "strip {i} at {k}");
                    assert!(((y * k) - (y * k).round()).abs() < 0.01);
                }
            }
        }
    }
}
