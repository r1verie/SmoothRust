//! A piece of glass: backdrop, tint, rim, shadow and content that all follow one shape.
//!
//! The shape is five numbers in one property set. Springs run on those numbers inside the
//! compositor, and everything else is an expression of them, so no part can lag behind another.
use crate::gfx::Gfx;
use smooth_motion::{Animated, Spring};
use smooth_shapes::color::{Color, Palette};
use smooth_shapes::{rect, Rect};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Foundation::{IReference, PropertyValue, TimeSpan};
use windows::UI::Composition::*;
use windows_numerics::{Vector2, Vector3};

pub fn ui_color(c: Color) -> windows::UI::Color {
    let q = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    windows::UI::Color { A: q(c.a), R: q(c.r), G: q(c.g), B: q(c.b) }
}
pub fn single(v: f32) -> Result<IReference<f32>> {
    PropertyValue::CreateSingle(v)?.cast()
}
pub fn span(d: Duration) -> TimeSpan {
    TimeSpan { Duration: (d.as_nanos() / 100) as i64 }
}

/// How the glass is made; shared by all pieces on one screen.
#[derive(Clone)]
pub enum Backdrop {
    /// What is behind the window, blurred live by the compositor.
    Live,
    /// The wallpaper, blurred once. Placed at the origin of the overlay.
    Wallpaper(CompositionBrush),
    Solid,
}

pub struct GlassStyle {
    pub backdrop: Backdrop,
    /// The blurred wallpaper, for live glass that has nothing else behind it. See `Glass::calm`.
    pub still: Option<CompositionBrush>,
    /// HostBackdrop may yield opaque black when Explorer is absent.
    pub limited_host: bool,
    pub frame: Option<CompositionBrush>,
    /// How far the blur under glass that lies on other glass goes.
    blur: f32,
    shadows: [Shadow; 6],
}

/// The shadow of a piece of glass. Each is made for the corners of what casts it: where the two differ, it gets heavy.
#[derive(Clone, Copy, PartialEq)]
pub enum Cast {
    /// Islands of the bar and the panels they grow into. It follows the corners of the glass, at every moment on the way.
    Panel,
    Menu,
    Tip,
    /// Hardly there: for the search, which stands alone in the middle of the screen.
    Find,
    /// Like `Panel`, but as it was chosen, see `Under`.
    Island,
}
/// The picture of a shadow, one for each `Cast`: how far it reaches, how much is around its middle, and how far below the
/// glass it hangs.
type Shadow = (CompositionBrush, f32, f32, f32);

/// The shadow under the islands: how strong it is and how far it reaches, and how far below them it hangs. All are parts of the usual.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Under {
    pub strength: f32,
    pub size: f32,
    pub drop: f32,
}
impl Default for Under {
    fn default() -> Self {
        Under { strength: 1.0, size: 1.0, drop: 1.0 }
    }
}
/// How far below the glass its shadow hangs, as a share of its reach.
const DROP: f32 = 0.08;
/// After those for each `Cast`: the one of an island, with nothing of it under the island.
const AROUND: usize = 5;

impl GlassStyle {
    pub fn new(gfx: &Rc<Gfx>, backdrop: Backdrop, scale: f32, strength: f32, under: Under) -> Result<GlassStyle> {
        // Everything is measured in units times the scale of the screen, so it looks the same on every one.
        let nine = |reach: f32, corner: f32, strength: f32, under: Under, around: bool| -> Result<Shadow> {
            let usual = (reach * DROP * scale).round();
            let (reach, corner) = ((reach * under.size * scale).round(), (corner * crate::painter::corners() * scale).round());
            let drop = (usual * under.drop).round();
            let inset = reach + corner;
            let n = (inset * 2.0) as u32 + 2;
            let px = shadow_pixels(n, reach, corner, strength, usual, under, around);
            let layer = gfx.layer()?;
            layer.paint(n as f32, n as f32, 1.0, |p| p.raw(n, n, &px))?;
            layer.stretch()?;
            Ok((layer.brush().cast()?, reach, inset, drop))
        };
        // In the order of `Cast`.
        let shadows = [
            nine(26.0, 27.0, strength, Under::default(), false)?,
            nine(16.0, 18.0, strength * 0.9, Under::default(), false)?,
            nine(8.0, 11.0, strength * 0.7, Under::default(), false)?,
            nine(26.0, 26.0, strength * 0.5, Under::default(), false)?,
            nine(26.0, 27.0, strength, under, false)?,
            nine(26.0, 27.0, strength, under, true)?,
        ];
        let blur = (20.0 * scale).round();
        if let Backdrop::Live = backdrop {
            // Ready before the first menu.
            gfx.effect(true, blur, h!("below"))?;
        }
        Ok(GlassStyle { backdrop, still: None, limited_host: false, frame: None, blur, shadows })
    }
}

/// The corners of a panel, for whose shadow corners of `corner` were painted: 28 for 27.
fn full_corner(corner: f32) -> f32 {
    corner * 28.0 / 27.0
}

#[derive(Clone, Copy, PartialEq)]
enum Part {
    Whole,
    /// One pixel along the edge.
    Line,
}
fn curve_pixels(radius: u32, part: Part) -> Vec<u8> {
    let n = radius * 2 + 2;
    let mut pixels = Vec::with_capacity((n*n*4) as usize);
    for y in 0..n {
        for x in 0..n {
            // How much of the pixel is in the shape, whose corners are parts of a circle of this size around the same middle.
            let within = |r: f32| {
                let mut hits = 0;
                for j in 0..16 {
                    for i in 0..16 {
                        let sample = |p: u32, k: i32| (radius as f32 - p.min(n-1-p) as f32 - (k as f32 + 0.5) / 16.).max(0.);
                        hits += (sample(x,i).hypot(sample(y,j)) <= r) as u32;
                    }
                }
                hits as f32 / 256.
            };
            let axis = |p: u32| (radius as f32 - p.min(n-1-p) as f32 - 0.5).max(0.);
            let inside = radius as f32 - axis(x).hypot(axis(y));
            let coverage = match part {
                Part::Line => within(radius as f32) - within(radius as f32 - 1.0),
                _ if inside <= -0.71 => 0.,
                _ if inside >= 0.5 => 1.,
                Part::Whole => within(radius as f32),
            };
            let a = (255. * coverage).round() as u8;
            pixels.extend_from_slice(&[a; 4]);
        }
    }
    pixels
}

#[cfg(test)]
#[test]
fn smooth_curve_has_no_inner_ring() {
    for radius in [11, 18, 24, 26, 28, 42] {
        let n = (radius * 2 + 2) as usize;
        let pixels = curve_pixels(radius, Part::Whole);
        for y in 0..n {
            let at = |x: usize| pixels[4 * (y * n + x) + 3];
            for x in 0..n/2 {
                assert_eq!(at(x), at(n-1-x));
                assert!(at(x) <= at(x+1));
            }
            if y >= 2 && y < n-2 { assert_eq!(at(n/2), 255); }
        }
        assert_eq!(pixels[4 * (n/2) + 3], 255);
        assert!(pixels.iter().any(|&a| a > 0 && a < 255));
        // The line is one pixel thick all the way: as much of it in every row and column that goes through a side.
        let line = curve_pixels(radius, Part::Line);
        assert_eq!((line[4 * (n/2) + 3], line[4 * (n + n/2) + 3]), (255, 0));
        let all: f32 = line.chunks(4).map(|p| p[3] as f32 / 255.).sum();
        let want = std::f32::consts::PI * (2. * radius as f32 - 1.) + 8.;
        assert!((all - want).abs() < want * 0.02, "{all} {want}");
    }
}

/// `usual` is how far below the glass it hangs unless something else was chosen.
fn shadow_pixels(n: u32, reach: f32, corner: f32, strength: f32, usual: f32, under: Under, around: bool) -> Vec<u8> {
    let drop = (usual * under.drop).round();
    // One that hangs lower is seen further in, and gets darker up to there: an even plate with an edge would show otherwise.
    let deep = (drop - usual).max(0.0);
    // The stronger or lower it is, the more a lighter spot at the corners would be seen.
    let dip = 0.3 / under.strength.max(under.drop).max(1.0);
    let half = n as f32 / 2.0;
    let edge = half - reach;
    let mut out = Vec::with_capacity((n * n * 4) as usize);
    for y in 0..n {
        for x in 0..n {
            let (px, py) = ((x as f32 + 0.5 - half).abs(), (y as f32 + 0.5 - half).abs());
            let (qx, qy) = (px - edge + corner, py - edge + corner);
            let far = |qx: f32, qy: f32| qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - corner;
            let d = far(qx, qy);
            // It only ever gets lighter, slower and slower, so there is no place where it is seen to end.
            let soft = (1.0 - ((d + deep) / (reach + deep)).clamp(0.0, 1.0)).powi(3) * 0.44;
            // Less light is missing around a corner than along an edge.
            let (cx, cy) = (qx.max(0.0), qy.max(0.0));
            let round = 1.0 - dip * (2.0 * cx * cy / (cx * cx + cy * cy).max(1.0)).powi(2);
            // Nothing in the middle: while the glass fades, it would show through as a dark plate. The
            // shadow hangs a little lower than the glass, and so far in it is still needed.
            let inside = drop + 1.0;
            let hollow = if around {
                // The glass itself lies that much higher.
                (far(qx, (y as f32 + 0.5 - half + drop).abs() - edge + corner) + 0.5).clamp(0.0, 1.0)
            } else {
                (d + inside + 1.0).clamp(0.0, 1.0)
            };
            // Stronger is like several on top of each other, which never ends in plain black.
            let a = (1.0 - (1.0 - (soft * round * strength).clamp(0.0, 1.0)).powf(under.strength)) * hollow;
            out.extend_from_slice(&[0, 0, 0, (a * 255.0).round() as u8]);
        }
    }
    out
}

/// Where a piece of glass is, in physical pixels of its overlay. `ax`/`ay` say which point of it
/// stays put while it grows: `(0.5, 1.0)` is the middle of the bottom edge.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shape {
    pub rect: Rect,
    pub radius: f32,
}

pub struct Glass {
    gfx: Rc<Gfx>,
    pub root: ContainerVisual,
    props: CompositionPropertySet,
    backdrop: SpriteVisual,
    tint: SpriteVisual,
    shadow: SpriteVisual,
    rim: SpriteVisual,
    /// Its colours, and its shape: a line of one pixel around the glass.
    line: CompositionMaskBrush,
    /// The size of the whole screen.
    all: Cell<(f32, f32)>,
    masked: RefCell<Option<(ContainerVisual, SpriteVisual)>>,
    clip: CompositionClip,
    /// The same on whole pixels, for the content.
    sharp: CompositionClip,
    mask_radius: Cell<u32>,
    /// What gives each layer of a live glass its corners, see `smooth_layers`.
    edges: RefCell<Vec<CompositionMaskBrush>>,
    /// Its blur is made by Windows of what is behind the window.
    host: Cell<bool>,
    /// Its layers get their corners one by one, see `smooth_layers`.
    layered: Cell<bool>,
    /// Clipped to the shape; its origin is the overlay's origin.
    /// The layers of the glass, and what is on it.
    body: ContainerVisual,
    pub content: ContainerVisual,
    /// Not clipped; its origin is the overlay's origin too.
    pub above: ContainerVisual,
    anchor: Cell<(f32, f32)>,
    values: RefCell<[Animated; 5]>,
    visible: Cell<bool>,
    pressed: Cell<bool>,
    lifted: Cell<f32>,
    /// Which shadow, and how much larger than usual.
    cast: Cell<(Cast, f32)>,
    /// Those there are, from the style.
    shadows: RefCell<Option<[Shadow; 6]>>,
    fade_until: Cell<Option<Instant>>,
    /// How long that takes.
    gone_in: Cell<Duration>,
    /// Blurs what other glass of the same window shows underneath.
    frost: RefCell<Option<SpriteVisual>>,
    /// Lies over the live backdrop while the glass is calm.
    still: SpriteVisual,
    calm: Cell<bool>,
    limited_host: Cell<bool>,
    native: Cell<bool>,
    /// Until when the picture of the wallpaper comes back over the blur beneath it.
    covering: Cell<Option<Instant>>,
    /// Around open live glass: see `wake`.
    halo: SpriteVisual,
    awake: Cell<bool>,
    /// What is on it is scaled the other way, see `steady`.
    steady: Cell<bool>,
    live: Cell<bool>,
    /// Until when it is fading in.
    coming: Cell<Option<Instant>>,
    /// Of the glass and its rim, as last told: top to bottom, twice.
    colours: Cell<Option<[Color; 4]>>,
}

/// How long glass that has just come is still painted as a whole.
const AFTER: Duration = Duration::from_millis(400);

/// Windows needs a few frames before the blur of `over` works; until then the colour is another one.
const READY: Duration = Duration::from_millis(60);

const NAMES: [&HSTRING; 5] = [h!("px"), h!("py"), h!("w"), h!("h"), h!("r")];

impl Glass {
    pub fn new(gfx: &Rc<Gfx>, overlay: (f32, f32)) -> Result<Glass> {
        let c = &gfx.compositor;
        let props = c.CreatePropertySet()?;
        for n in NAMES.iter().chain(&[h!("ax"), h!("ay")]) {
            props.InsertScalar(n, 0.0)?;
        }
        let expr = |e: &HSTRING| -> Result<ExpressionAnimation> {
            let x = c.CreateExpressionAnimationWithExpression(e)?;
            x.SetReferenceParameter(h!("g"), &props)?;
            Ok(x)
        };
        const POS: &str = "Vector2(g.px - g.w * g.ax, g.py - g.h * g.ay)";
        let pos2 = expr(&HSTRING::from(POS))?;
        let pos3 = expr(&HSTRING::from("Vector3(g.px - g.w * g.ax, g.py - g.h * g.ay, 0)"))?;
        let size = expr(h!("Vector2(g.w, g.h)"))?;
        let radius = expr(h!("Vector2(Min(g.r, Min(g.w, g.h) / 2), Min(g.r, Min(g.w, g.h) / 2))"))?;

        let geo = c.CreateRoundedRectangleGeometry()?;
        geo.StartAnimation(h!("Offset"), &pos2)?;
        geo.StartAnimation(h!("Size"), &size)?;
        geo.StartAnimation(h!("CornerRadius"), &radius)?;

        let root = c.CreateContainerVisual()?;
        let shadow = c.CreateSpriteVisual()?;
        let body = c.CreateContainerVisual()?;
        body.SetSize(Vector2 { X: overlay.0, Y: overlay.1 })?;
        // Soft borders apply to the rounded clip and its animated descendants.
        // Keep the content and the blur on the same subpixel boundary.
        body.SetBorderMode(CompositionBorderMode::Soft)?;
        // The clip of Windows 11 has smooth corners, also around the blur; a shape has steps there.
        let smooth = |how: &str| -> Result<CompositionClip> {
            let clip = c.CreateRectangleClip()?;
            let edge = |e: &str| expr(&HSTRING::from(format!("{how}({e})")));
            clip.StartAnimation(h!("Left"), &edge("g.px - g.w * g.ax")?)?;
            clip.StartAnimation(h!("Top"), &edge("g.py - g.h * g.ay")?)?;
            clip.StartAnimation(h!("Right"), &edge("g.px - g.w * g.ax + g.w")?)?;
            clip.StartAnimation(h!("Bottom"), &edge("g.py - g.h * g.ay + g.h")?)?;
            for corner in [h!("TopLeftRadius"), h!("TopRightRadius"), h!("BottomLeftRadius"), h!("BottomRightRadius")] {
                clip.StartAnimation(corner, &radius)?;
            }
            clip.cast()
        };
        let clip = match smooth("") {
            Ok(clip) => clip,
            Err(_) => c.CreateGeometricClipWithGeometry(&geo)?.cast()?,
        };
        // What is on the glass is drawn from where its clip begins: between two pixels all of its text would be blurred.
        let sharp = smooth("Round").unwrap_or_else(|_| clip.clone());
        body.SetClip(&clip)?;
        let (backdrop, tint) = (c.CreateSpriteVisual()?, c.CreateSpriteVisual()?);
        for v in [&backdrop, &tint] {
            v.StartAnimation(h!("Offset"), &pos3)?;
            v.StartAnimation(h!("Size"), &size)?;
            body.Children()?.InsertAtTop(v)?;
        }
        let still = c.CreateSpriteVisual()?;
        still.SetOpacity(0.0)?;
        body.Children()?.InsertAbove(&still, &backdrop)?;
        let content = c.CreateContainerVisual()?;
        body.Children()?.InsertAtTop(&content)?;
        let above = c.CreateContainerVisual()?;

        // Not a line of Windows either: it is as uneven in the corners.
        let (rim, line) = (c.CreateSpriteVisual()?, c.CreateMaskBrush()?);
        rim.StartAnimation(h!("Offset"), &pos3)?;
        rim.StartAnimation(h!("Size"), &size)?;
        let kids = root.Children()?;
        let halo = c.CreateSpriteVisual()?;
        halo.SetBrush(&c.CreateColorBrushWithColor(windows::UI::Color { A: 1, R: 0, G: 0, B: 0 })?)?;
        halo.SetIsVisible(false)?;
        kids.InsertAtTop(&halo)?;
        kids.InsertAtTop(&shadow)?;
        kids.InsertAtTop(&body)?;
        kids.InsertAtTop(&rim)?;
        kids.InsertAtTop(&above)?;
        root.SetIsVisible(false)?;
        Ok(Glass {
            gfx: gfx.clone(),
            root,
            props,
            backdrop,
            tint,
            shadow,
            rim,
            line,
            all: Cell::new(overlay),
            clip,
            sharp,
            masked: RefCell::new(None),
            mask_radius: Cell::new(0),
            edges: Default::default(),
            host: Cell::new(false),
            layered: Cell::new(false),
            body,
            content,
            above,
            anchor: Cell::new((0.0, 0.0)),
            values: RefCell::new([Animated::new(0.0); 5]),
            visible: Cell::new(false),
            pressed: Cell::new(false),
            lifted: Cell::new(0.0),
            cast: Cell::new((Cast::Panel, 1.0)),
            shadows: RefCell::new(None),
            fade_until: Cell::new(None),
            gone_in: Cell::new(Duration::ZERO),
            frost: RefCell::new(None),
            still,
            calm: Cell::new(false),
            limited_host: Cell::new(false),
            native: Cell::new(false),
            covering: Cell::new(None),
            halo,
            awake: Cell::new(false),
            steady: Cell::new(false),
            live: Cell::new(false),
            coming: Cell::new(None),
            colours: Cell::new(None),
        })
    }

    /// For glass that lies on other glass. The live backdrop only knows what is behind the window, so
    /// without this the text underneath would shine through. Call it before `style`.
    pub fn over(&self) -> Result<()> {
        let v = self.gfx.compositor.CreateSpriteVisual()?;
        v.StartAnimation(h!("Offset"), &self.expr(h!("Vector3(g.px - g.w * g.ax, g.py - g.h * g.ay, 0)"))?)?;
        v.StartAnimation(h!("Size"), &self.expr(h!("Vector2(g.w, g.h)"))?)?;
        self.backdrop.Parent()?.Children()?.InsertAbove(&v, &self.backdrop)?;
        self.frost.replace(Some(v));
        Ok(())
    }
    /// A formula in which `g` is the shape.
    fn expr(&self, e: &HSTRING) -> Result<ExpressionAnimation> {
        let x = self.gfx.compositor.CreateExpressionAnimationWithExpression(e)?;
        x.SetReferenceParameter(h!("g"), &self.props)?;
        Ok(x)
    }

    fn colours_of(p: &Palette) -> [Color; 4] {
        [p.tint.0, p.tint.1, p.rim, p.rim.alpha(p.rim.a * 0.3)]
    }
    /// Would it have other colours with these?
    pub fn recolours(&self, p: &Palette) -> bool {
        self.colours.get().is_some_and(|c| c != Self::colours_of(p))
    }
    /// Update the existing gradients without replacing the live backdrop,
    /// its blur effect, or the surfaces that display the window.
    pub fn retint(&self, p: &Palette, time: Duration) -> Result<()> {
        let to = Self::colours_of(p);
        if self.colours.get() == Some(to) { return Ok(()); }
        let tint = self.tint.Brush()?;
        let tint: CompositionLinearGradientBrush = match tint.cast::<CompositionMaskBrush>() {
            Ok(m) => m.Source()?.cast()?,
            Err(_) => tint.cast()?,
        };
        let rim: CompositionLinearGradientBrush = self.line.Source()?.cast()?;
        let stops = [tint.ColorStops()?, rim.ColorStops()?];
        for (i, colour) in to.into_iter().enumerate() {
            let stop = stops[i / 2].GetAt((i % 2) as u32)?;
            if time.is_zero() {
                stop.StopAnimation(h!("Color"))?;
                stop.SetColor(ui_color(colour))?;
            } else {
                let animation = self.gfx.compositor.CreateColorKeyFrameAnimation()?;
                animation.InsertKeyFrame(1.0, ui_color(colour))?;
                animation.SetDuration(span(time))?;
                stop.StartAnimation(h!("Color"), &animation)?;
            }
        }
        self.colours.set(Some(to));
        Ok(())
    }

    // A small reusable nine-grid texture, with physical pixel coverage at
    // the outer curve. The interior stays fully live, with no separate rim.
    fn coverage(&self, radius: u32, part: Part) -> Result<CompositionNineGridBrush> {
        let n = 2 * radius + 2;
        let pixels = curve_pixels(radius, part);
        let layer = self.gfx.layer()?;
        layer.paint(n as f32, n as f32, 1., |p| p.raw(n, n, &pixels))?;
        layer.stretch()?;
        let grid = self.gfx.compositor.CreateNineGridBrush()?;
        grid.SetInsets(radius as f32)?;
        grid.SetSource(layer.brush())?;
        // Made for corners of `radius`, and as much smaller as those of the glass are right now.
        let scale = self.expr(&HSTRING::from(format!("Max(Min(g.r, Min(g.w, g.h) / 2), 0.5) / {radius}")))?;
        for side in [h!("LeftInsetScale"), h!("TopInsetScale"), h!("RightInsetScale"), h!("BottomInsetScale")] {
            grid.StartAnimation(side, &scale)?;
        }
        Ok(grid)
    }

    fn smooth_panel(&self, radius: u32) -> Result<()> {
        let c = &self.gfx.compositor;
        let body = self.body.clone();
        let size = self.expr(h!("Vector2(Max(g.w, 1), Max(g.h, 1))"))?;
        let surface = c.CreateVisualSurface()?;
        surface.SetSourceVisual(&body)?;
        surface.StartAnimation(h!("SourceOffset"), &self.expr(h!("Vector2(g.px-g.w*g.ax, g.py-g.h*g.ay)"))?)?;
        surface.StartAnimation(h!("SourceSize"), &size)?;
        let result = c.CreateMaskBrush()?;
        result.SetSource(&c.CreateSurfaceBrushWithSurface(&surface)?)?;
        result.SetMask(&self.coverage(radius, Part::Whole)?)?;
        let output = c.CreateSpriteVisual()?;
        output.SetBrush(&result)?;
        output.StartAnimation(h!("Size"), &size)?;
        output.StartAnimation(h!("Offset"), &self.expr(h!("Vector3(g.px-g.w*g.ax, g.py-g.h*g.ay, 0)"))?)?;
        let children = self.root.Children()?;
        children.InsertAbove(&output, &body)?;
        children.Remove(&body)?;
        // Not in the picture of the glass, which is taken between the pixels while it moves: text would be blurred there.
        body.Children()?.Remove(&self.content)?;
        children.InsertAbove(&self.content, &output)?;
        self.content.SetClip(&self.sharp)?;
        self.masked.replace(Some((body.clone(), output)));
        body.SetClip(None::<&CompositionClip>)?;
        Ok(())
    }

    /// The corners of a glass that shows live what is behind it, or below it: Windows does not do that in a picture of the
    /// glass, so each layer is cut by itself.
    fn smooth_layers(&self, radius: u32) -> Result<()> {
        let c = &self.gfx.compositor;
        let grid = self.coverage(radius, Part::Whole)?;
        if self.edges.borrow().is_empty() {
            let frost = self.frost.borrow();
            let layers = [Some(&self.backdrop), Some(&self.tint), Some(&self.still), frost.as_ref()];
            let mut edges = vec![];
            for v in layers.into_iter().flatten() {
                let Ok(b) = v.Brush() else { continue };
                let m = c.CreateMaskBrush()?;
                m.SetSource(&b)?;
                m.SetMask(&grid)?;
                edges.push((v, m));
            }
            // All of them or none.
            for (v, m) in &edges {
                v.SetBrush(m)?;
            }
            self.edges.replace(edges.into_iter().map(|e| e.1).collect());
            self.body.SetClip(None::<&CompositionClip>)?;
            self.content.SetClip(&self.sharp)?;
            return Ok(());
        }
        self.edges.borrow().iter().try_for_each(|m| m.SetMask(&grid))
    }
    /// A brush made for the whole screen, for a sprite that is only as large as the glass.
    fn local(&self, whole: &CompositionBrush) -> Result<CompositionSurfaceBrush> {
        let surface = whole.cast::<CompositionSurfaceBrush>()?.Surface()?;
        let (all, own) = (self.whole(), surface.cast::<CompositionDrawingSurface>()?.SizeInt32()?);
        let b = self.gfx.compositor.CreateSurfaceBrushWithSurface(&surface)?;
        b.SetStretch(CompositionStretch::None)?;
        b.SetHorizontalAlignmentRatio(0.0)?;
        b.SetVerticalAlignmentRatio(0.0)?;
        b.SetScale(Vector2 { X: all.X / own.Width.max(1) as f32, Y: all.Y / own.Height.max(1) as f32 })?;
        b.StartAnimation(h!("Offset"), &self.expr(h!("Vector2(g.w * g.ax - g.px, g.h * g.ay - g.py)"))?)?;
        Ok(b)
    }

    fn whole(&self) -> Vector2 {
        let (w, h) = self.all.get();
        Vector2 { X: w, Y: h }
    }
    fn restore_panel(&self) -> Result<()> {
        if !self.edges.take().is_empty() {
            self.content.SetClip(None::<&CompositionClip>)?;
            self.body.SetClip(&self.clip)?;
        }
        if let Some((body, output)) = self.masked.borrow_mut().take() {
            body.SetClip(&self.clip)?;
            let children = self.root.Children()?;
            children.Remove(&self.content)?;
            self.content.SetClip(None::<&CompositionClip>)?;
            body.Children()?.InsertAtTop(&self.content)?;
            children.InsertAbove(&body, &output)?;
            children.Remove(&output)?;
        }
        Ok(())
    }

    /// It takes `time` to get from the colours it has to the new ones.
    pub fn style(&self, s: &GlassStyle, p: &Palette, time: Duration) -> Result<()> {
        let to = Self::colours_of(p);
        let from = self.colours.replace(Some(to)).filter(|f| !time.is_zero() && *f != to);
        let stop = |i: usize| -> Result<CompositionColorGradientStop> {
            let c = &self.gfx.compositor;
            let x = c.CreateColorGradientStopWithOffsetAndColor((i % 2) as f32, ui_color(to[i]))?;
            if let Some(f) = from {
                let a = c.CreateColorKeyFrameAnimation()?;
                a.InsertKeyFrame(0.0, ui_color(f[i]))?;
                a.InsertKeyFrame(1.0, ui_color(to[i]))?;
                a.SetDuration(span(time))?;
                x.StartAnimation(h!("Color"), &a)?;
            }
            Ok(x)
        };
        let c = &self.gfx.compositor;
        self.host.set(matches!(s.backdrop, Backdrop::Live) && s.frame.is_none());
        self.layered.set(self.host.get() || self.frost.borrow().is_some());
        match &s.backdrop {
            Backdrop::Live => {
                if let Some(frame) = &s.frame {
                    // DWM applies no extra saturation to the live underlay.
                    self.backdrop.SetBrush(frame)?;
                    self.mask_radius.set(0);
                    self.backdrop.SetIsVisible(true)?;
                } else if let Ok(behind) = c.CreateHostBackdropBrush() {
                    // Raw blur washes colours out; put some life back.
                    let brush = self.gfx.effect(false, if p.dark { 1.55 } else { 1.35 }, h!("behind"))?;
                    brush.SetSourceParameter(h!("behind"), &behind)?;
                    self.backdrop.SetBrush(&brush)?;
                    self.backdrop.SetIsVisible(true)?;
                } else {
                    self.backdrop.SetBrush(&c.CreateColorBrushWithColor(ui_color(p.solid))?)?;
                    self.backdrop.SetIsVisible(true)?;
                }
            }
            Backdrop::Wallpaper(b) => {
                self.backdrop.SetBrush(b)?;
                self.backdrop.SetIsVisible(true)?;
            }
            Backdrop::Solid => {
                self.backdrop.SetBrush(&c.CreateColorBrushWithColor(ui_color(p.solid))?)?;
                self.backdrop.SetIsVisible(true)?;
            }
        }
        if let Some(f) = &*self.frost.borrow() {
            let live = matches!(s.backdrop, Backdrop::Live);
            if live {
                let brush = self.gfx.effect(true, s.blur, h!("below"))?;
                brush.SetSourceParameter(h!("below"), &c.CreateBackdropBrush()?)?;
                f.SetBrush(&brush)?;
            }
            f.SetIsVisible(live)?;
        }
        self.live.set(matches!(s.backdrop, Backdrop::Live));
        self.limited_host.set(self.live.get() && s.limited_host && s.frame.is_none());
        if s.frame.is_none() || self.layered.get() { self.restore_panel()?; self.mask_radius.set(0); self.native.set(false); self.panel_shadow(true); }
        if !self.native.get() { self.backdrop.SetOpacity(if self.host.get() && self.calm.get() { 0.0 } else { self.host_alpha() })?; }
        self.still.SetOpacity(self.wall_alpha())?;
        match s.still.as_ref().filter(|_| self.live.get()) {
            Some(wall) => {
                let brush = self.gfx.effect(false, if p.dark { 1.55 } else { 1.35 }, h!("wall"))?;
                if self.layered.get() {
                    brush.SetSourceParameter(h!("wall"), &self.local(wall)?)?;
                    self.still.StartAnimation(h!("Offset"), &self.expr(h!("Vector3(g.px - g.w * g.ax, g.py - g.h * g.ay, 0)"))?)?;
                    self.still.StartAnimation(h!("Size"), &self.expr(h!("Vector2(g.w, g.h)"))?)?;
                } else {
                    brush.SetSourceParameter(h!("wall"), wall)?;
                    self.still.StopAnimation(h!("Offset"))?;
                    self.still.StopAnimation(h!("Size"))?;
                    self.still.SetOffset(Vector3::default())?;
                    self.still.SetSize(self.whole())?;
                }
                self.still.SetBrush(&brush)?;
                self.still.SetIsVisible(true)?;
            }
            None => self.still.SetIsVisible(false)?,
        }
        // The wallpaper is drawn as if the sprite were the whole screen.
        let expr = |e: &HSTRING| self.expr(e);
        let whole = match &s.backdrop {
            Backdrop::Wallpaper(b) => Some(b),
            Backdrop::Live => s.frame.as_ref(),
            Backdrop::Solid => None,
        };
        if let Some(b) = whole.filter(|_| self.layered.get()) {
            self.backdrop.SetBrush(&self.local(b)?)?;
        }
        if whole.is_some() && !self.layered.get() {
            self.backdrop.StopAnimation(h!("Offset"))?;
            self.backdrop.StopAnimation(h!("Size"))?;
            self.backdrop.SetOffset(Vector3::default())?;
            self.backdrop.SetSize(self.whole())?;
        } else {
            self.backdrop.StartAnimation(h!("Offset"), &expr(h!("Vector3(g.px - g.w * g.ax, g.py - g.h * g.ay, 0)"))?)?;
            self.backdrop.StartAnimation(h!("Size"), &expr(h!("Vector2(g.w, g.h)"))?)?;
        }
        let tint = c.CreateLinearGradientBrush()?;
        tint.SetStartPoint(Vector2 { X: 0.0, Y: 0.0 })?;
        tint.SetEndPoint(Vector2 { X: 0.0, Y: 1.0 })?;
        tint.ColorStops()?.Append(&stop(0)?)?;
        tint.ColorStops()?.Append(&stop(1)?)?;
        self.tint.SetBrush(&tint)?;

        let rim = c.CreateLinearGradientBrush()?;
        rim.SetStartPoint(Vector2 { X: 0.0, Y: 0.0 })?;
        rim.SetEndPoint(Vector2 { X: 0.0, Y: 1.0 })?;
        rim.ColorStops()?.Append(&stop(2)?)?;
        rim.ColorStops()?.Append(&stop(3)?)?;
        self.line.SetSource(&rim)?;
        self.rim.SetBrush(&self.line)?;

        let far = s.blur * 5.0;
        self.halo.StartAnimation(h!("Offset"), &expr(&HSTRING::from(format!("Vector3(g.px - g.w * g.ax - {far}, g.py - g.h * g.ay - {far}, 0)")))?)?;
        self.halo.StartAnimation(h!("Size"), &expr(&HSTRING::from(format!("Vector2(g.w + {0}, g.h + {0})", far * 2.0)))?)?;
        if !self.live.get() {
            self.wake(false)?;
        }
        self.shadows.replace(Some(s.shadows.clone()));
        if self.masked.borrow().is_none() && self.edges.borrow().is_empty() {
            self.update_mask(self.corner());
        }
        self.shade()
    }
    /// The shadow of what the glass has turned into.
    pub fn recast(&self, cast: Cast, size: f32) -> Result<()> {
        if self.cast.replace((cast, size)) == (cast, size) {
            return Ok(());
        }
        self.shade()
    }
    fn shade(&self) -> Result<()> {
        let (cast, size) = self.cast.get();
        let shadows = self.shadows.borrow();
        // Over a blur of its own only the shadow around it, or it would darken that along the edge.
        let which = if self.native.get() && matches!(cast, Cast::Island) { AROUND } else { cast as usize };
        let Some((picture, reach, inset, drop)) = shadows.as_ref().map(|s| &s[which]) else { return Ok(()) };
        let shadow = self.gfx.compositor.CreateNineGridBrush()?;
        shadow.SetInsets(*inset)?;
        shadow.SetInsetScales(size)?;
        shadow.SetSource(picture)?;
        let expr = |e: &HSTRING| self.expr(e);
        self.shadow.SetBrush(&shadow)?;
        if matches!(cast, Cast::Panel | Cast::Island) {
            // Made for the corners of a panel, and as much smaller as those of the glass are right now. With a size of its
            // own for each, one of the two would stick out under the other while an island opens or closes.
            // Square ones have nothing to follow.
            let corner = *inset - reach;
            let s = format!("(1 + (Min(g.r, Min(g.w, g.h) / 2) - {}) * {})", full_corner(corner), if corner < 2.0 { 0.0 } else { 0.875 / corner });
            for side in [h!("LeftInsetScale"), h!("TopInsetScale"), h!("RightInsetScale"), h!("BottomInsetScale")] {
                shadow.StartAnimation(side, &expr(&HSTRING::from(&s))?)?;
            }
            self.shadow.StartAnimation(h!("Offset"), &expr(&HSTRING::from(format!("Vector3(g.px - g.w * g.ax - {reach} * {s}, g.py - g.h * g.ay - {} * {s}, 0)", reach - drop)))?)?;
            return self.shadow.StartAnimation(h!("Size"), &expr(&HSTRING::from(format!("Vector2(g.w + {0} * {s}, g.h + {0} * {s})", reach * 2.0)))?);
        }
        let r = (reach * size).round();
        self.shadow.StartAnimation(h!("Offset"), &expr(&HSTRING::from(format!("Vector3(g.px - g.w * g.ax - {r}, g.py - g.h * g.ay - {r} + {}, 0)", (r * DROP).round())))?)?;
        self.shadow.StartAnimation(h!("Size"), &expr(&HSTRING::from(format!("Vector2(g.w + {}, g.h + {})", r * 2.0, r * 2.0)))?)
    }

    pub fn resize_overlay(&self, w: f32, h: f32) -> Result<()> {
        let s = Vector2 { X: w, Y: h };
        self.all.set((w, h));
        self.still.SetSize(s)?;
        self.body.SetSize(s)
    }

    /// Tie content of size `w`×`h` to the resting point: while the glass grows from its bottom
    /// edge the content stays on that edge and is only uncovered.
    pub fn pin(&self, v: &ContainerVisual, w: f32, h: f32) -> Result<()> {
        v.SetSize(Vector2 { X: w, Y: h })?;
        let x = self.gfx.compositor.CreateExpressionAnimationWithExpression(&HSTRING::from(format!("Vector3(g.px - {w} * g.ax, g.py - {h} * g.ay, 0)")))?;
        x.SetReferenceParameter(h!("g"), &self.props)?;
        v.StartAnimation(h!("Offset"), &x)
    }

    /// Put content where it will be when the glass has arrived, and let the glass uncover it there. What moves along with a spring
    /// lies between the pixels most of the time: its text is blurred, and trembles until all is at rest.
    pub fn fix(&self, v: &ContainerVisual, to: Rect) -> Result<()> {
        v.StopAnimation(h!("Offset"))?;
        v.SetSize(Vector2 { X: to.w, Y: to.h })?;
        v.SetOffset(Vector3 { X: to.x.round(), Y: to.y.round(), Z: 0.0 })
    }

    fn numbers(&self, s: Shape) -> [f32; 5] {
        let (ax, ay) = self.anchor.get();
        [s.rect.x + s.rect.w * ax, s.rect.y + s.rect.h * ay, s.rect.w, s.rect.h, s.radius]
    }

    /// Change the resting point without moving anything.
    pub fn set_anchor(&self, ax: f32, ay: f32) -> Result<()> {
        if self.anchor.get() == (ax, ay) {
            return Ok(());
        }
        let now = Instant::now();
        let shape = self.shape(now);
        self.anchor.set((ax, ay));
        self.props.InsertScalar(h!("ax"), ax)?;
        self.props.InsertScalar(h!("ay"), ay)?;
        self.move_to(shape, None)
    }

    /// Head for a shape. `None` jumps there.
    pub fn move_to(&self, s: Shape, spring: Option<Spring>) -> Result<()> {
        let now = Instant::now();
        let target = self.numbers(s);
        let radius = Self::corner_of(target);
        if self.mask_radius.get() != 0 && self.mask_radius.get() != radius {
            self.update_mask(radius);
        }
        let mut vals = self.values.borrow_mut();
        for (i, a) in vals.iter_mut().enumerate() {
            if a.target() == target[i] && (spring.is_some() || a.settled(now)) {
                continue;
            }
            drive(&self.gfx.compositor, &self.props, NAMES[i], a, target[i], spring, now)?;
        }
        Ok(())
    }
    /// The way still ahead of the point that `pin` ties content to.
    pub fn path(&self, now: Instant) -> crate::thumbs::Path {
        let v = self.values.borrow();
        let mut steps = vec![];
        for i in 0..60u32 {
            // Close enough that the curve between two of them is that of the spring.
            let t = Duration::from_millis(25) * i;
            let ((x, vx), (y, vy)) = (v[0].at(now + t), v[1].at(now + t));
            steps.push((t.as_secs_f32(), (x, y), (vx, vy)));
            if v[0].settled(now + t) && v[1].settled(now + t) {
                break;
            }
        }
        crate::thumbs::Path { to: (v[0].target(), v[1].target()), steps }
    }
    /// Where it is on screen right now.
    pub fn shape(&self, now: Instant) -> Shape {
        let v = self.values.borrow();
        let [px, py, w, h, r] = [0, 1, 2, 3, 4].map(|i| v[i].value(now));
        let (ax, ay) = self.anchor.get();
        Shape { rect: rect(px - w * ax, py - h * ay, w, h), radius: r }
    }
    pub fn target(&self) -> Shape {
        let v = self.values.borrow();
        let [px, py, w, h, r] = [0, 1, 2, 3, 4].map(|i| v[i].target());
        let (ax, ay) = self.anchor.get();
        Shape { rect: rect(px - w * ax, py - h * ay, w, h), radius: r }
    }
    /// How long until nothing of it is more than a pixel from where it belongs.
    pub fn left(&self, now: Instant) -> Duration {
        self.values.borrow().iter().map(|v| v.left(now, 1.0)).max().unwrap_or_default()
    }
    pub fn panel_shadow(&self, visible: bool) {
        // The nine-grid shadow overlaps the panel by several pixels. An opaque
        // opening frame used to cover that band, but the live underlay cannot.
        // The rim stays: its line is smoothed, and lies over the edge of the underlay.
        if self.shadow.IsVisible().ok() != Some(visible) {
            let _ = self.shadow.SetIsVisible(visible);
            // Back under a panel that closes: not all at once.
            if visible {
                let _ = fade(&self.shadow, Some(0.0), 1.0, Duration::from_millis(180), Duration::ZERO);
            }
        }
    }
    fn corner(&self) -> u32 {
        let v = self.values.borrow();
        Self::corner_of([0, 1, 2, 3, 4].map(|i| v[i].target()))
    }
    /// The corners there is room for.
    fn corner_of([_, _, w, h, r]: [f32; 5]) -> u32 {
        r.min(w.min(h) / 2.0).round().clamp(1., 256.) as u32
    }
    fn update_mask(&self, radius: u32) {
        self.mask_radius.set(radius);
        if let Ok(line) = self.coverage(radius, Part::Line) {
            let _ = self.line.SetMask(&line);
        }
        if self.layered.get() {
            let _ = self.smooth_layers(radius);
            return;
        }
        // An isolated visual surface cannot sample sibling panels through a backdrop brush.
        if self.restore_panel().is_ok() {
            let _ = self.smooth_panel(radius);
        }
    }

    pub fn native_underlay(&self, on: bool) {
        let back = self.covering.take().is_some();
        if self.native.replace(on) == on && !(on && back) { return; }
        let _ = self.shade();
        self.update_mask(self.corner());
        let _ = self.backdrop.StopAnimation(h!("Opacity"));
        let _ = self.backdrop.SetOpacity(if on { 0.0 } else { self.host_alpha() });
        // Windows would blur for it even though nothing of it is to be seen, and it needs no surrounding that is always repainted.
        let _ = self.backdrop.SetIsVisible(!on);
        if self.awake.get() { let _ = self.stir(!on); }
    }

    /// There is a blur beneath an island now: what it showed instead fades.
    pub fn uncover(&self, time: Duration) {
        let back = self.covering.take().is_some();
        if self.native.replace(true) && !back { return; }
        // Evenly: a fade that begins fast is seen as a jump.
        let _ = (|| {
            let a = self.gfx.compositor.CreateScalarKeyFrameAnimation()?;
            a.InsertKeyFrameWithEasingFunction(1.0, 0.0, &self.gfx.compositor.CreateLinearEasingFunction()?)?;
            a.SetDuration(span(time))?;
            self.backdrop.StartAnimation(h!("Opacity"), &a)
        })();
        if !back {
            self.update_mask(self.corner());
            let _ = self.shade();
        }
    }
    /// It shows that again. As long as this says so, the blur beneath it is still needed.
    pub fn covered(&self, now: Instant, time: Duration) -> bool {
        if !self.native.get() { return false; }
        // A panel that closes is an island again first.
        if !self.settled(now) { return true; }
        let until = self.covering.get().unwrap_or_else(|| {
            let _ = self.backdrop.SetIsVisible(true);
            let _ = fade(&self.backdrop, Some(0.0), self.host_alpha(), time, Duration::ZERO);
            self.covering.set(Some(now + time));
            now + time
        });
        now < until
    }

    pub fn live_in(&self, from: (f32, f32), time: Duration) -> Result<()> {
        self.show()?;
        self.root.SetCenterPoint(Vector3 { X: from.0, Y: from.1, Z: 0.0 })?;
        if time.is_zero() { return Ok(()); }
        // The blur beneath it is there at once. What is on the glass appears where it belongs: text that is scaled is not sharp.
        [&self.content, &self.above].iter().try_for_each(|v| fade(*v, Some(0.0), 1.0, time.mul_f32(0.8), Duration::ZERO))
    }
    /// The same for glass that grows: all of it fades in quickly while it is still small.
    pub fn grow_in(&self, time: Duration) -> Result<()> {
        self.show()?;
        if time.is_zero() { return Ok(()); }
        self.dim(Some(0.0), 1.0, time / 2, Duration::ZERO)?;
        [&self.content, &self.above].iter().try_for_each(|v| fade(*v, Some(0.0), 1.0, time * 2, Duration::ZERO))
    }
    /// While the glass is scaled around a point, what is on it keeps its size, or its text would be blurred until the end.
    fn steady(&self, on: bool) -> Result<()> {
        if self.steady.replace(on) == on && !on {
            return Ok(());
        }
        for v in [&self.content, &self.above] {
            if !on {
                SIDES.iter().try_for_each(|n| put(v, n, 1.0))?;
                continue;
            }
            v.SetCenterPoint(self.root.CenterPoint()?)?;
            for (n, how) in SIDES.iter().zip([h!("1 / g.Scale.X"), h!("1 / g.Scale.Y")]) {
                let x = self.gfx.compositor.CreateExpressionAnimationWithExpression(how)?;
                x.SetReferenceParameter(h!("g"), &self.root)?;
                v.StartAnimation(n, &x)?;
            }
        }
        Ok(())
    }
    pub fn settled(&self, now: Instant) -> bool {
        self.values.borrow().iter().all(|v| v.settled(now))
    }
    pub fn visible(&self) -> bool {
        self.visible.get()
    }
    pub fn show(&self) -> Result<()> {
        self.visible.set(true);
        self.fade_until.set(None);
        self.root.SetIsVisible(true)?;
        self.dim(None, 1.0, Duration::ZERO, Duration::ZERO)?;
        self.steady(false)?;
        scale(&self.root, None, 1.0, None, Duration::ZERO)
    }
    pub fn hide(&self) -> Result<()> {
        self.wake(false)?;
        self.visible.set(false);
        self.fade_until.set(None);
        self.root.SetIsVisible(false)
    }
    /// Which shadow it casts, `size` times as large as usual. Call it before `style`.
    pub fn cast(&self, cast: Cast, size: f32) {
        self.cast.set((cast, size));
    }
    /// Show the still picture of the wallpaper instead of the live backdrop. Windows repaints only
    /// the part of a window that changed, and blurs that part anew: next to the rest, which it left
    /// alone, it shows as a box of another shade. A still picture has no such seams.
    fn host_alpha(&self) -> f32 { if self.limited_host.get() { 0.28 } else { 1.0 } }
    fn wall_alpha(&self) -> f32 {
        if self.calm.get() { 1.0 } else if self.limited_host.get() { 0.16 } else { 0.0 }
    }
    pub fn calm(&self, on: bool, time: Duration, delay: Duration) -> Result<()> {
        if self.calm.replace(on) == on {
            return Ok(());
        }
        if self.host.get() {
            // Under the wallpaper there is nothing to see, and two layers would make the corners harder than one.
            if on {
                fade(&self.backdrop, None, 0.0, Duration::from_millis(1), delay + time)?;
            } else {
                self.backdrop.StopAnimation(h!("Opacity"))?;
                self.backdrop.SetOpacity(self.host_alpha())?;
            }
        }
        fade(&self.still, None, self.wall_alpha(), time, delay)
    }
    /// Have all of a live glass repainted for as long as a part of it changes, for the same reason.
    pub fn renew(&self, time: Duration) -> Result<()> {
        let now = Instant::now();
        // While it fades, all of it is repainted anyway.
        if !self.live.get() || self.calm.get() || self.leaving() || self.coming.get().is_some_and(|t| now < t) {
            return Ok(());
        }
        // Too little to see, enough to count as a change.
        fade(&self.tint, Some(0.985), 1.0, time, Duration::ZERO)
    }
    /// Live glass takes its colour from a wide surrounding, but Windows blurs with only as much of that
    /// as it happens to be repainting, so the colour jumps with whatever changes nearby. While this
    /// is on, the whole surrounding is always repainted. Only for glass that is open for a moment.
    pub fn wake(&self, on: bool) -> Result<()> {
        let on = on && self.live.get();
        if self.awake.replace(on) == on {
            return Ok(());
        }
        self.stir(on && !self.native.get())
    }
    fn stir(&self, on: bool) -> Result<()> {
        self.halo.SetIsVisible(on)?;
        if !on {
            return self.halo.StopAnimation(h!("Opacity"));
        }
        let c = &self.gfx.compositor;
        let (a, line) = (c.CreateScalarKeyFrameAnimation()?, c.CreateLinearEasingFunction()?);
        // Always less than half a step of a colour, or it would be seen as a slightly darker box around the glass.
        for (t, v) in [(0.0, 0.2), (0.5, 0.4), (1.0, 0.2)] {
            a.InsertKeyFrameWithEasingFunction(t, v, &line)?;
        }
        a.SetDuration(span(Duration::from_secs(1)))?;
        a.SetIterationBehavior(AnimationIterationBehavior::Forever)?;
        self.halo.StartAnimation(h!("Opacity"), &a)
    }
    /// Cast no shadow.
    pub fn flat(&self) -> Result<()> {
        self.shadow.SetIsVisible(false)
    }
    /// Give way a little under the finger.
    pub fn press(&self, down: bool, on: Option<Spring>) -> Result<()> {
        if self.pressed.replace(down) == down {
            return Ok(());
        }
        let r = self.target().rect;
        let (middle, to) = (Vector3 { X: r.cx(), Y: r.cy(), Z: 0.0 }, if down { 0.955 } else { 1.0 });
        let own = !(down && self.native.get());
        if !down || !own {
            // A blur beneath it does not give way: only what is on the glass.
            for v in [&self.content, &self.above] {
                v.SetCenterPoint(middle)?;
                scale(v, None, to, on, Duration::ZERO)?;
            }
        }
        if !own { return Ok(()); }
        self.root.SetCenterPoint(middle)?;
        scale(&self.root, None, to, on, Duration::ZERO)
    }
    /// Rise towards the pointer by `dy` pixels; 0 to lie down again.
    pub fn lift(&self, dy: f32, on: Option<Spring>) -> Result<()> {
        if self.lifted.replace(dy) == dy {
            return Ok(());
        }
        go(&self.root, h!("Offset.Y"), None, dy, on, Duration::ZERO)
    }
    /// The point that stays while the glass grows, for expressions about it.
    pub(crate) fn rest(&self, v: &Visual) -> Result<()> {
        let x = self.gfx.compositor.CreateExpressionAnimationWithExpression(h!("Vector3(g.px, g.py, 0)"))?;
        x.SetReferenceParameter(h!("g"), &self.props)?;
        v.StartAnimation(h!("CenterPoint"), &x)
    }
    pub fn anchor(&self) -> (f32, f32) {
        self.anchor.get()
    }
    /// Fade and scale in from the point nearest its owner.
    pub fn pop_in(&self, from: (f32, f32), time: Duration) -> Result<()> {
        self.show()?;
        if time.is_zero() {
            return Ok(());
        }
        self.root.SetCenterPoint(Vector3 { X: from.0, Y: from.1, Z: 0.0 })?;
        let wait = if self.frost.borrow().is_some() && self.live.get() { READY } else { Duration::ZERO };
        self.coming.set(Some(Instant::now() + wait + time + AFTER));
        // Not quite invisible while it waits, or nothing would be made ready.
        self.dim(Some(if wait.is_zero() { 0.0 } else { 0.01 }), 1.0, time, wait)?;
        if self.live.get() {
            // What it replaces may still be fading under it: stay fresh until that is gone.
            let c = &self.gfx.compositor;
            let a = c.CreateScalarKeyFrameAnimation()?;
            a.InsertKeyFrame(0.0, 0.0)?;
            a.InsertKeyFrameWithEasingFunction(time.as_secs_f32() / (time + AFTER).as_secs_f32(), 0.985, &ease(c)?)?;
            a.InsertKeyFrame(1.0, 1.0)?;
            a.SetDuration(span(time + AFTER))?;
            if !wait.is_zero() {
                a.SetDelayTime(span(wait))?;
                a.SetDelayBehavior(AnimationDelayBehavior::SetInitialValueBeforeDelay)?;
            }
            self.tint.StartAnimation(h!("Opacity"), &a)?;
        }
        self.steady(true)?;
        zoom(&self.root, Some(0.93), 1.0, time + wait)
    }
    /// Fade all of it. A half transparent group is drawn on its own first, and in there live glass does
    /// not see what is behind it: it would have another colour until the fade is over. So its layers
    /// fade one by one.
    fn dim(&self, from: Option<f32>, to: f32, time: Duration, wait: Duration) -> Result<()> {
        if !self.live.get() {
            return fade(&self.root, from, to, time, wait);
        }
        let f = |v: Visual| fade(&v, from, to, time, wait);
        for v in [self.shadow.cast()?, self.tint.cast()?, self.content.cast()?, self.rim.cast()?, self.above.cast()?] {
            f(v)?;
        }
        self.frost.borrow().as_ref().map_or(Ok(()), |v| f(v.cast()?))?;
        // The picture of the wallpaper has an opacity of its own.
        let a = if self.native.get() { 0.0 } else { self.host_alpha() };
        fade(&self.backdrop, from.map(|x| x * a), to * a, time, wait)?;
        let b = self.wall_alpha();
        if b > 0.0 {
            fade(&self.still, from.map(|x| x * b), to * b, time, wait)?;
        }
        Ok(())
    }
    pub fn pop_out(&self, time: Duration) -> Result<()> {
        if time.is_zero() || !self.visible() {
            return self.hide();
        }
        self.fade_out(time, Duration::ZERO)?;
        if self.native.get() {
            // The blur beneath it is a window of its own and keeps its size.
            return Ok(());
        }
        self.steady(true)?;
        zoom(&self.root, None, 0.96, time)
    }
    /// Only that it fades, after `wait`: for one that goes back into what it came out of, which is to be seen.
    pub fn fade_out(&self, time: Duration, wait: Duration) -> Result<()> {
        if time.is_zero() || !self.visible() {
            return self.hide();
        }
        self.visible.set(false);
        self.fade_until.set(Some(Instant::now() + wait + time));
        self.gone_in.set(time);
        self.dim(None, 0.0, time, wait)
    }
    /// How much of it is still to be seen on its way out, for the blur beneath it.
    pub fn strength(&self, now: Instant) -> f32 {
        match self.fade_until.get() {
            Some(t) => {
                let left = t.saturating_duration_since(now).as_secs_f64() / self.gone_in.get().as_secs_f64().max(0.001);
                1.0 - crate::thumbs::eased(1.0 - left.min(1.0)) as f32
            }
            None => 1.0,
        }
    }
    /// On its way out, but still to be seen.
    pub fn leaving(&self) -> bool {
        self.fade_until.get().is_some()
    }
    /// Finish a `pop_out`. Returns when to call again.
    pub fn tick(&self, now: Instant) -> Result<Option<Instant>> {
        match self.fade_until.get() {
            Some(t) if now >= t => self.hide().map(|_| None),
            other => Ok(other),
        }
    }
}

/// Run one number on a spring in the compositor, starting from where it is and how fast it moves.
pub fn drive(c: &Compositor, props: &CompositionPropertySet, name: &HSTRING, a: &mut Animated, target: f32, spring: Option<Spring>, now: Instant) -> Result<()> {
    let from = a.value(now);
    let v = a.go(now, target, spring);
    match spring {
        Some(s) if !a.settled(now) => {
            let x = c.CreateSpringScalarAnimation()?;
            x.SetDampingRatio(s.zeta)?;
            x.SetPeriod(span(s.period()))?;
            x.SetInitialValue(&single(from)?)?;
            x.SetInitialVelocity(v)?;
            x.SetFinalValue(&single(target)?)?;
            props.StartAnimation(name, &x)
        }
        _ => {
            props.InsertScalar(name, target)?;
            put(props, name, target)
        }
    }
}

pub fn fade(v: &impl Interface, from: Option<f32>, to: f32, time: Duration, delay: Duration) -> Result<()> {
    let v: Visual = v.cast()?;
    if time.is_zero() {
        v.SetOpacity(to)?;
        return put(&v, h!("Opacity"), to);
    }
    let c = v.Compositor()?;
    let a = c.CreateScalarKeyFrameAnimation()?;
    if let Some(f) = from {
        a.InsertKeyFrame(0.0, f)?;
    }
    a.InsertKeyFrameWithEasingFunction(1.0, to, &ease(&c)?)?;
    a.SetDuration(span(time))?;
    if !delay.is_zero() {
        a.SetDelayTime(span(delay))?;
        a.SetDelayBehavior(AnimationDelayBehavior::SetInitialValueBeforeDelay)?;
    }
    v.StartAnimation(h!("Opacity"), &a)
}

/// Both sides of a visual's size, each animated on its own: other movements touch only one of them.
const SIDES: [&HSTRING; 2] = [h!("Scale.X"), h!("Scale.Y")];

pub fn zoom(v: &impl Interface, from: Option<f32>, to: f32, time: Duration) -> Result<()> {
    let v: Visual = v.cast()?;
    let c = v.Compositor()?;
    let a = c.CreateScalarKeyFrameAnimation()?;
    if let Some(f) = from {
        a.InsertKeyFrame(0.0, f)?;
    }
    a.InsertKeyFrameWithEasingFunction(1.0, to, &ease(&c)?)?;
    a.SetDuration(span(time.max(Duration::from_millis(1))))?;
    SIDES.iter().try_for_each(|n| v.StartAnimation(n, &a))
}

/// Set one number of something that may be moving, at once. An animation surely takes the place of
/// the one before. A value set after stopping that one can get lost, because the compositor skips
/// what it believes to be there already and does not know where the animation has got to.
pub fn put(o: &impl Interface, name: &HSTRING, v: f32) -> Result<()> {
    let o: CompositionObject = o.cast()?;
    let a = o.Compositor()?.CreateScalarKeyFrameAnimation()?;
    a.InsertKeyFrame(0.0, v)?;
    a.InsertKeyFrame(1.0, v)?;
    a.SetDuration(span(Duration::from_millis(1)))?;
    o.StartAnimation(name, &a)
}

/// Send one number of something to a value: on a spring that starts from where it is, as fast as it
/// moves, or from `from`; without a spring at once. It sets out `after` a while.
pub fn go(o: &impl Interface, name: &HSTRING, from: Option<f32>, to: f32, on: Option<Spring>, after: Duration) -> Result<()> {
    let o: CompositionObject = o.cast()?;
    let c = o.Compositor()?;
    // A spring without a way to go would not even start, and leave everything as it is.
    let Some(s) = on.filter(|_| from != Some(to)) else {
        return put(&o, name, to);
    };
    let a = c.CreateSpringScalarAnimation()?;
    a.SetDampingRatio(s.zeta)?;
    a.SetPeriod(span(s.period()))?;
    a.SetFinalValue(&single(to)?)?;
    if let Some(f) = from {
        a.SetInitialValue(&single(f)?)?;
    }
    if !after.is_zero() {
        a.SetDelayTime(span(after))?;
        a.SetDelayBehavior(AnimationDelayBehavior::SetInitialValueBeforeDelay)?;
    }
    o.StartAnimation(name, &a)
}
pub fn scale(v: &impl Interface, from: Option<f32>, to: f32, on: Option<Spring>, after: Duration) -> Result<()> {
    SIDES.iter().try_for_each(|n| go(v, n, from, to, on, after))
}

/// Quick start, long soft landing.
pub fn ease(c: &Compositor) -> Result<CubicBezierEasingFunction> {
    c.CreateCubicBezierEasingFunction(Vector2 { X: 0.16, Y: 1.0 }, Vector2 { X: 0.3, Y: 1.0 })
}
