//! A small vocabulary for drawing interface: rounded boxes, text, icons, rings, charts.
//! All coordinates are device-independent pixels.
use crate::gfx::Gfx;
use smooth_shapes::color::Color;
use smooth_shapes::{rect, Rect};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use windows::core::*;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows_numerics::{Matrix3x2, Vector2};

thread_local!(static CORNERS: Cell<f32> = const { Cell::new(1.0) });
/// How round corners are: 1 is as they were designed, 0 is square.
pub fn set_corners(part: f32) {
    CORNERS.set(part.clamp(0.0, 1.0));
}
pub fn corners() -> f32 {
    CORNERS.get()
}
/// Corners of `radius` on a box of that size, as round as the user likes them. A circle stays one, and so does what is as
/// thin as a switch, a line or a dot.
pub fn rounded(a: Rect, radius: f32) -> f32 {
    let (part, least) = (corners(), a.w.min(a.h));
    let whole = radius * 2.0 >= least - 0.5;
    if part >= 1.0 || least <= 12.0 || whole && (least <= 26.0 || (a.w - a.h).abs() < 1.0) {
        radius
    } else {
        radius.min(least / 2.0) * part
    }
}

const ICONS: &str = "Segoe Fluent Icons";
const ICONS_FALLBACK: &str = "Segoe MDL2 Assets";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum Align {
    #[default]
    Left,
    Center,
    Right,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextStyle {
    pub size: f32,
    pub weight: u16,
    pub align: Align,
    pub color: Color,
    /// Break into lines instead of ending with an ellipsis.
    pub wrap: bool,
}

type Key = (u32, u16, Align, bool, bool);

/// Fonts; the same for every device.
pub struct Shared {
    dwrite: IDWriteFactory,
    /// Asked for once. Otherwise every new page asks which screens there are, and that waits for as long as Explorer
    /// moves the edges of the desktop: up to three seconds.
    smoothing: Option<IDWriteRenderingParams>,
    formats: RefCell<HashMap<Key, IDWriteTextFormat>>,
    family: RefCell<(HSTRING, HSTRING)>,
    /// The language of the texts. It decides which typeface stands in for signs that the chosen one does not have.
    locale: RefCell<HSTRING>,
    round: ID2D1StrokeStyle,
    /// Figures of equal width, so clocks and percentages do not wobble.
    tabular: IDWriteTypography,
    widths: RefCell<Widths>,
    /// The outlines of icons at a size of 64, and where their ink is.
    shapes: RefCell<HashMap<char, Option<(ID2D1PathGeometry1, Rect)>>>,
    /// Coloured signs, by their size in tenths of a pixel.
    signs: RefCell<HashMap<(String, u32), Option<Rc<Bitmap>>>>,
    /// Texts that did not fit where they were drawn, once somebody asked for them.
    cut: RefCell<Option<std::collections::BTreeSet<String>>>,
}

/// The size of a line of text, by its text, size and weight.
type Widths = HashMap<(String, u32, u16), (f32, f32)>;

impl Shared {
    pub(crate) fn new(factory: &ID2D1Factory1) -> Result<Self> {
        unsafe {
            let cap = D2D1_STROKE_STYLE_PROPERTIES { startCap: D2D1_CAP_STYLE_ROUND, endCap: D2D1_CAP_STYLE_ROUND, lineJoin: D2D1_LINE_JOIN_ROUND, miterLimit: 1.0, ..Default::default() };
            let dwrite: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let tabular = dwrite.CreateTypography()?;
            tabular.AddFontFeature(DWRITE_FONT_FEATURE { nameTag: DWRITE_FONT_FEATURE_TAG_TABULAR_FIGURES, parameter: 1 })?;
            Ok(Self {
                smoothing: dwrite.CreateRenderingParams().ok(),
                dwrite,
                tabular,
                widths: Default::default(),
                cut: Default::default(),
                formats: Default::default(),
                family: RefCell::new(("Segoe UI Variable Text".into(), "Segoe UI Variable Display".into())),
                locale: Default::default(),
                shapes: Default::default(),
                signs: Default::default(),
                round: factory.cast::<ID2D1Factory>()?.CreateStrokeStyle(&cap, None)?,
            })
        }
    }
    /// Empty name: the system's own typeface.
    pub fn set_family(&self, name: &str) {
        let sys = name.is_empty() || !self.has_family(name);
        *self.family.borrow_mut() = if sys { ("Segoe UI Variable Text".into(), "Segoe UI Variable Display".into()) } else { (name.into(), name.into()) };
        self.formats.borrow_mut().clear();
        self.widths.borrow_mut().clear();
    }
    /// Texts that were drawn since the last call and had to be cut. Nothing is collected before the first one.
    pub fn cut(&self) -> Vec<String> {
        self.cut.replace(Some(Default::default())).into_iter().flatten().collect()
    }
    /// A tag such as `ja-JP`.
    pub fn set_locale(&self, tag: &str) {
        if *self.locale.borrow() != tag {
            *self.locale.borrow_mut() = tag.into();
            self.formats.borrow_mut().clear();
            self.widths.borrow_mut().clear();
        }
    }
    pub fn has_family(&self, name: &str) -> bool {
        unsafe {
            let mut c = None;
            let (mut i, mut ok) = (0, BOOL(0));
            self.dwrite.GetSystemFontCollection(&mut c, false).is_ok() && c.is_some_and(|c: IDWriteFontCollection| c.FindFamilyName(&HSTRING::from(name), &mut i, &mut ok).is_ok()) && ok.as_bool()
        }
    }
    fn format(&self, size: f32, weight: u16, align: Align, wrap: bool, icon: bool) -> Result<IDWriteTextFormat> {
        let key = ((size * 100.0) as u32, weight, align, wrap, icon);
        if let Some(f) = self.formats.borrow().get(&key) {
            return Ok(f.clone());
        }
        unsafe {
            let fam = self.family.borrow();
            let name = if icon {
                HSTRING::from(if self.has_family(ICONS) { ICONS } else { ICONS_FALLBACK })
            } else if size >= 18.0 {
                fam.1.clone()
            } else {
                fam.0.clone()
            };
            let f = self.dwrite.CreateTextFormat(&name, None, DWRITE_FONT_WEIGHT(weight as i32), DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, size, &*self.locale.borrow())?;
            f.SetTextAlignment(match align {
                Align::Left => DWRITE_TEXT_ALIGNMENT_LEADING,
                Align::Center => DWRITE_TEXT_ALIGNMENT_CENTER,
                Align::Right => DWRITE_TEXT_ALIGNMENT_TRAILING,
            })?;
            f.SetParagraphAlignment(if wrap { DWRITE_PARAGRAPH_ALIGNMENT_NEAR } else { DWRITE_PARAGRAPH_ALIGNMENT_CENTER })?;
            f.SetWordWrapping(if wrap { DWRITE_WORD_WRAPPING_WRAP } else { DWRITE_WORD_WRAPPING_NO_WRAP })?;
            if !icon {
                let dots = self.dwrite.CreateEllipsisTrimmingSign(&f)?;
                f.SetTrimming(&DWRITE_TRIMMING { granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER, ..Default::default() }, &dots)?;
            }
            self.formats.borrow_mut().insert(key, f.clone());
            Ok(f)
        }
    }
    fn layout(&self, text: &str, size: f32, weight: u16, wrap: Option<f32>) -> Result<IDWriteTextLayout> {
        unsafe {
            let f = self.format(size, weight, Align::Left, wrap.is_some(), false)?;
            let l = self.dwrite.CreateTextLayout(&text.encode_utf16().collect::<Vec<_>>(), &f, wrap.unwrap_or(1e5), 1e5)?;
            l.SetTypography(&self.tabular, DWRITE_TEXT_RANGE { startPosition: 0, length: u32::MAX })?;
            Ok(l)
        }
    }
    /// Width and height of one line, or of a wrapped paragraph.
    pub fn measure(&self, text: &str, size: f32, weight: u16, wrap: Option<f32>) -> (f32, f32) {
        let key = (text.to_string(), (size * 100.0) as u32, weight);
        if let Some(m) = self.widths.borrow().get(&key).filter(|_| wrap.is_none()) {
            return *m;
        }
        let mut m = DWRITE_TEXT_METRICS::default();
        let Ok(()) = self.layout(text, size, weight, wrap).and_then(|l| unsafe { l.GetMetrics(&mut m) }) else { return (0.0, 0.0) };
        let out = (m.widthIncludingTrailingWhitespace, m.height);
        if wrap.is_none() {
            let mut w = self.widths.borrow_mut();
            if w.len() > 2000 {
                w.clear();
            }
            w.insert(key, out);
        }
        out
    }
    /// Which character is at `x`.
    pub fn char_at(&self, text: &str, size: f32, weight: u16, x: f32) -> usize {
        unsafe {
            let (mut trail, mut inside, mut m) = (BOOL(0), BOOL(0), DWRITE_HIT_TEST_METRICS::default());
            let Ok(l) = self.layout(text, size, weight, None) else { return 0 };
            if l.HitTestPoint(x, 1.0, &mut trail, &mut inside, &mut m).is_err() {
                return 0;
            }
            let u16s = m.textPosition as usize + if trail.as_bool() { m.length as usize } else { 0 };
            let mut n = 0;
            text.chars()
                .take_while(|c| {
                    n += c.len_utf16();
                    n <= u16s
                })
                .count()
        }
    }
}

enum Data {
    /// Native 32-bit Windows DIB pixels. Keep their original allocation and alignment.
    Words(Vec<u32>),
    Incompressible(Vec<u8>),
    Plain(Vec<u8>),
    /// Deflated. Once uploaded, the pixels are only needed again when the graphics driver was reset.
    Packed(Vec<u8>),
}

/// An image in main memory; uploaded once per device.
pub struct Bitmap {
    pub w: u32,
    pub h: u32,
    /// Premultiplied BGRA.
    data: RefCell<Data>,
    gpu: RefCell<Option<(u64, ID2D1Bitmap1)>>,
}

impl Bitmap {
    pub fn new(w: u32, h: u32, bgra: Vec<u8>) -> Rc<Bitmap> {
        assert_eq!(bgra.len(), (w * h * 4) as usize);
        Rc::new(Bitmap { w, h, data: RefCell::new(Data::Plain(bgra)), gpu: RefCell::new(None) })
    }
    pub fn from_words(w:u32,h:u32,words:Vec<u32>)->Rc<Bitmap>{
        assert_eq!(words.len(),w as usize*h as usize);
        Rc::new(Bitmap { w,h,data:RefCell::new(Data::Words(words)),gpu:RefCell::new(None) })
    }
    /// Take less memory until it is uploaded again. Loses nothing, and costs something only the first time.
    pub fn pack(&self) {
        let mut data = self.data.borrow_mut();
        if let Data::Plain(p) = &*data {
            let mut small = miniz_oxide::deflate::compress_to_vec(p, 1);
            small.shrink_to_fit();
            if small.len() < p.len() / 4 * 3 {
                *data = Data::Packed(small);
            } else if let Data::Plain(bytes) = &mut *data {
                bytes.shrink_to_fit();
                *data = Data::Incompressible(std::mem::take(bytes));
            }
        }
    }
    /// The composition layer keeps its own copy after painting.
    pub fn release_upload(&self) {
        self.gpu.borrow_mut().take();
    }
    fn with<T>(&self, f: impl FnOnce(&[u8]) -> T) -> Option<T> {
        match &*self.data.borrow() {
            Data::Words(p) => {
                // All bytes are initialized and the vector remains borrowed throughout f.
                let bgra=unsafe{std::slice::from_raw_parts(p.as_ptr().cast::<u8>(),std::mem::size_of_val(p.as_slice()))};
                Some(f(bgra))
            }
            Data::Plain(p) | Data::Incompressible(p) => Some(f(p)),
            Data::Packed(s) => {
                let size = (self.w * self.h * 4) as usize;
                let p = miniz_oxide::inflate::decompress_to_vec_with_limit(s, size).ok().filter(|p| p.len() == size)?;
                Some(f(&p))
            }
        }
    }
}

/// The part of a square picture with sides of `n` that has anything on it, `by` times as small. What there is lies in its middle.
fn shrink(bgra: &[u8], n: usize, by: usize) -> Option<(usize, usize, Vec<u8>)> {
    let ink = |x: usize, y: usize| bgra[(y * n + x) * 4 + 3] > 24;
    let xs: Vec<usize> = (0..n).filter(|&x| (0..n).any(|y| ink(x, y))).collect();
    let ys: Vec<usize> = (0..n).filter(|&y| (0..n).any(|x| ink(x, y))).collect();
    let span = |v: &[usize]| {
        let (a, b) = (*v.first()?, *v.last()? + 1);
        let small = (b - a).div_ceil(by);
        Some((a as isize - (small * by - (b - a)) as isize / 2, small))
    };
    let ((x0, w), (y0, h)) = (span(&xs)?, span(&ys)?);
    let mut out = Vec::with_capacity(w * h * 4);
    for y in 0..h {
        for x in 0..w {
            let mut sum = [0usize; 4];
            for j in 0..by {
                for i in 0..by {
                    let (px, py) = (x0 + (x * by + i) as isize, y0 + (y * by + j) as isize);
                    if (0..n as isize).contains(&px) && (0..n as isize).contains(&py) {
                        let at = (py as usize * n + px as usize) * 4;
                        for (s, v) in sum.iter_mut().zip(&bgra[at..at + 4]) {
                            *s += *v as usize;
                        }
                    }
                }
            }
            out.extend(sum.map(|s| ((s + by * by / 2) / (by * by)) as u8));
        }
    }
    Some((w, h, out))
}
#[cfg(test)]
#[test]
fn a_smaller_picture_is_the_mean_of_the_large_one_around_its_ink() {
    let n = 24;
    let mut b = vec![0u8; n * n * 4];
    // 10 wide and 4 high, not in the middle.
    for y in 3..7 {
        for x in 11..21 {
            b[(y * n + x) * 4..][..4].copy_from_slice(&[200, 100, 0, 255]);
        }
    }
    let (w, h, s) = shrink(&b, n, 4).unwrap();
    assert_eq!((w, h), (3, 1));
    assert_eq!((s[3], s[7], s[11]), (191, 255, 191), "as much is missing on the left as on the right");
    assert_eq!(s[4..8], [200, 100, 0, 255]);
    assert!(shrink(&vec![0; n * n * 4], n, 4).is_none());
}

pub struct Painter<'a> {
    dc: &'a ID2D1DeviceContext,
    gfx: &'a Gfx,
    base: Matrix3x2,
    pub scale: f32,
    pub size: (f32, f32),
    /// What can be seen of the area; anything outside is not worth drawing.
    seen: Rect,
    clips: Vec<Rect>,
    /// The boxes that were filled last.
    boxes: Cell<[Rect; 4]>,
}

fn c(v: Color) -> D2D1_COLOR_F {
    D2D1_COLOR_F { r: v.r, g: v.g, b: v.b, a: v.a }
}
fn r(v: Rect) -> D2D_RECT_F {
    D2D_RECT_F { left: v.x, top: v.y, right: v.right(), bottom: v.bottom() }
}
fn v2(x: f32, y: f32) -> Vector2 {
    Vector2 { X: x, Y: y }
}

impl<'a> Painter<'a> {
    pub(crate) fn new(dc: &'a ID2D1DeviceContext, gfx: &'a Gfx, base: Matrix3x2, scale: f32, size: (f32, f32)) -> Self {
        unsafe {
            dc.SetTransform(&base);
            dc.SetTextRenderingParams(gfx.shared.smoothing.as_ref());
            dc.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
        }
        Self { dc, gfx, base, scale, size, seen: rect(0.0, 0.0, size.0, size.1), clips: vec![], boxes: Cell::new([rect(0.0, 0.0, 0.0, 0.0); 4]) }
    }
    pub fn shared(&self) -> &'a Shared {
        &self.gfx.shared
    }
    pub fn area(&self) -> Rect {
        rect(0.0, 0.0, self.size.0, self.size.1)
    }
    /// Whether any of `a` shows.
    pub fn sees(&self, a: Rect) -> bool {
        a.x < self.seen.right() && a.right() > self.seen.x && a.y < self.seen.bottom() && a.bottom() > self.seen.y
    }
    fn brush(&self, col: Color) -> Option<ID2D1SolidColorBrush> {
        unsafe { self.dc.CreateSolidColorBrush(&c(col), None).ok() }
    }
    fn gradient(&self, stops: &[(f32, Color)], a: (f32, f32), b: (f32, f32)) -> Option<ID2D1LinearGradientBrush> {
        unsafe {
            let s: Vec<_> = stops.iter().map(|s| D2D1_GRADIENT_STOP { position: s.0, color: c(s.1) }).collect();
            let col = self.dc.cast::<ID2D1RenderTarget>().ok()?.CreateGradientStopCollection(&s, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP).ok()?;
            self.dc.CreateLinearGradientBrush(&D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES { startPoint: v2(a.0, a.1), endPoint: v2(b.0, b.1) }, None, &col).ok()
        }
    }
    pub fn fill(&self, a: Rect, radius: f32, col: Color) {
        if col.a <= 0.0 || a.w <= 0.0 || a.h <= 0.0 || !self.sees(a) {
            return;
        }
        let [_, x, y, z] = self.boxes.get();
        self.boxes.set([x, y, z, a]);
        let q = rounded(a, radius).min(a.w / 2.0).min(a.h / 2.0);
        if let Some(b) = self.brush(col) {
            unsafe { self.dc.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: r(a), radiusX: q, radiusY: q }, &b) }
        }
    }
    /// Whether a box of just this shape was painted a moment ago.
    pub fn boxed(&self, a: Rect) -> bool {
        self.boxes.get().contains(&a)
    }
    /// A part of `whole`, with the corners that has.
    pub fn fill_part(&self, a: Rect, whole: Rect, radius: f32, col: Color) {
        let q = rounded(whole, radius).min(a.w / 2.0).min(a.h / 2.0);
        if let Some(b) = self.brush(col) {
            unsafe { self.dc.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: r(a), radiusX: q, radiusY: q }, &b) }
        }
    }
    pub fn fill_gradient(&self, a: Rect, radius: f32, stops: &[(f32, Color)], horizontal: bool) {
        let q = rounded(a, radius).min(a.w / 2.0).min(a.h / 2.0);
        let end = if horizontal { (a.right(), a.y) } else { (a.x, a.bottom()) };
        if let Some(b) = self.gradient(stops, (a.x, a.y), end) {
            unsafe { self.dc.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: r(a), radiusX: q, radiusY: q }, &b) }
        }
    }
    pub fn stroke(&self, a: Rect, radius: f32, width: f32, col: Color) {
        let radius = rounded(a, radius);
        let a = a.inset(width / 2.0, width / 2.0);
        let q = (radius - width / 2.0).max(0.0).min(a.w / 2.0).min(a.h / 2.0);
        if let Some(b) = self.brush(col) {
            unsafe { self.dc.DrawRoundedRectangle(&D2D1_ROUNDED_RECT { rect: r(a), radiusX: q, radiusY: q }, &b, width, None) }
        }
    }
    pub fn circle(&self, x: f32, y: f32, radius: f32, col: Color) {
        if let Some(b) = self.brush(col) {
            unsafe { self.dc.FillEllipse(&D2D1_ELLIPSE { point: v2(x, y), radiusX: radius, radiusY: radius }, &b) }
        }
    }
    /// A small cross. The one of the icon font lands between pixels when it is this small, and looks crooked.
    pub fn cross(&self, x: f32, y: f32, half: f32, width: f32, col: Color) {
        if let Some(b) = self.brush(col) {
            for s in [half, -half] {
                unsafe { self.dc.DrawLine(v2(x - half, y - s), v2(x + half, y + s), &b, width, &self.gfx.shared.round) }
            }
        }
    }
    fn path(&self, build: impl FnOnce(&ID2D1GeometrySink)) -> Option<ID2D1PathGeometry1> {
        unsafe {
            let g = self.gfx.factory.CreatePathGeometry().ok()?;
            let s = g.Open().ok()?;
            build(&s);
            s.Close().ok()?;
            Some(g)
        }
    }
    /// A filled shape whose corners are made round by a rim of `soft`.
    pub fn polygon(&self, points: &[(f32, f32)], soft: f32, col: Color) {
        let (Some((first, rest)), Some(b)) = (points.split_first(), self.brush(col)) else { return };
        let Some(g) = self.path(|s| unsafe {
            s.BeginFigure(v2(first.0, first.1), D2D1_FIGURE_BEGIN_FILLED);
            rest.iter().for_each(|p| s.AddLine(v2(p.0, p.1)));
            s.EndFigure(D2D1_FIGURE_END_CLOSED);
        }) else { return };
        unsafe {
            self.dc.FillGeometry(&g, &b, None);
            self.dc.DrawGeometry(&g, &b, soft, &self.gfx.shared.round);
        }
    }
    /// The same shape taken out of what is painted so far, so that the glass shows there.
    pub fn cut(&self, points: &[(f32, f32)], soft: f32) {
        unsafe {
            self.dc.SetPrimitiveBlend(D2D1_PRIMITIVE_BLEND_COPY);
            self.polygon(points, soft, Color { r: 0.0, g: 0.0, b: 0.0, a: 0.0 });
            self.dc.SetPrimitiveBlend(D2D1_PRIMITIVE_BLEND_SOURCE_OVER);
        }
    }
    /// An arc from twelve o'clock, clockwise; `from` and `to` in 0..=1.
    #[allow(clippy::too_many_arguments)]
    pub fn arc(&self, x: f32, y: f32, radius: f32, width: f32, from: f32, to: f32, col: Color) {
        let len = (to - from).clamp(0.0, 1.0);
        if len <= 0.002 {
            return;
        }
        if len >= 0.999 {
            if let Some(b) = self.brush(col) {
                unsafe { self.dc.DrawEllipse(&D2D1_ELLIPSE { point: v2(x, y), radiusX: radius, radiusY: radius }, &b, width, None) }
            }
            return;
        }
        let at = |t: f32| {
            let (s, c) = (t * std::f32::consts::TAU).sin_cos();
            v2(x + radius * s, y - radius * c)
        };
        let g = self.path(|s| unsafe {
            s.BeginFigure(at(from), D2D1_FIGURE_BEGIN_HOLLOW);
            s.AddArc(&D2D1_ARC_SEGMENT {
                point: at(from + len),
                size: D2D_SIZE_F { width: radius, height: radius },
                rotationAngle: 0.0,
                sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
                arcSize: if len > 0.5 { D2D1_ARC_SIZE_LARGE } else { D2D1_ARC_SIZE_SMALL },
            });
            s.EndFigure(D2D1_FIGURE_END_OPEN);
        });
        if let (Some(g), Some(b)) = (g, self.brush(col)) {
            unsafe { self.dc.DrawGeometry(&g, &b, width, &self.gfx.shared.round) }
        }
    }
    #[allow(clippy::too_many_arguments)]
    pub fn ring(&self, x: f32, y: f32, radius: f32, width: f32, value: f32, col: Color, track: Color) {
        self.arc(x, y, radius, width, 0.0, 1.0, track);
        self.arc(x, y, radius, width, 0.0, value.clamp(0.0, 1.0), col);
    }
    /// A smooth line through `values` (0..=1, left to right), optionally with a soft fill below.
    pub fn chart(&self, a: Rect, values: &[f32], width: f32, col: Color, fill: bool) {
        if values.len() < 2 {
            return;
        }
        let step = a.w / (values.len() - 1) as f32;
        let p = |i: usize| (a.x + i as f32 * step, a.bottom() - values[i].clamp(0.0, 1.0) * a.h);
        let curve = |s: &ID2D1GeometrySink| unsafe {
            for i in 1..values.len() {
                let (p0, p1) = (p(i - 1), p(i));
                let mx = (p0.0 + p1.0) / 2.0;
                s.AddBezier(&D2D1_BEZIER_SEGMENT { point1: v2(mx, p0.1), point2: v2(mx, p1.1), point3: v2(p1.0, p1.1) });
            }
        };
        if fill {
            let g = self.path(|s| unsafe {
                s.BeginFigure(v2(a.x, a.bottom()), D2D1_FIGURE_BEGIN_FILLED);
                s.AddLine(v2(p(0).0, p(0).1));
                curve(s);
                s.AddLine(v2(a.right(), a.bottom()));
                s.EndFigure(D2D1_FIGURE_END_CLOSED);
            });
            if let (Some(g), Some(b)) = (g, self.gradient(&[(0.0, col.alpha(col.a * 0.35)), (1.0, col.alpha(0.0))], (a.x, a.y), (a.x, a.bottom()))) {
                unsafe { self.dc.FillGeometry(&g, &b, None) }
            }
        }
        let g = self.path(|s| unsafe {
            s.BeginFigure(v2(p(0).0, p(0).1), D2D1_FIGURE_BEGIN_HOLLOW);
            curve(s);
            s.EndFigure(D2D1_FIGURE_END_OPEN);
        });
        if let (Some(g), Some(b)) = (g, self.brush(col)) {
            unsafe { self.dc.DrawGeometry(&g, &b, width, &self.gfx.shared.round) }
        }
    }
    /// One line, vertically centred in `a`, ending with an ellipsis when it does not fit.
    pub fn text(&self, s: &str, a: Rect, t: TextStyle) {
        if let Some(cut) = self.gfx.shared.cut.borrow_mut().as_mut() {
            let (w, h) = self.gfx.shared.measure(s, t.size, t.weight, t.wrap.then_some(a.w));
            if a.w > 0.0 && if t.wrap { h > a.h + 0.5 } else { w > a.w + 0.5 } {
                cut.insert(s.to_string());
            }
        }
        if s.is_empty() || a.w <= 0.0 || !self.sees(a) {
            return;
        }
        let Some(b) = self.brush(t.color) else { return };
        unsafe {
            let sh = &self.gfx.shared;
            let Ok(f) = sh.format(t.size, t.weight, t.align, t.wrap, false) else { return };
            let utf: Vec<u16> = s.encode_utf16().collect();
            let Ok(l) = sh.dwrite.CreateTextLayout(&utf, &f, a.w, a.h) else { return };
            let _ = l.SetTypography(&sh.tabular, DWRITE_TEXT_RANGE { startPosition: 0, length: utf.len() as u32 });
            self.dc.DrawTextLayout(v2(a.x, a.y), &l, &b, D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT | D2D1_DRAW_TEXT_OPTIONS_CLIP);
        }
    }
    /// A coloured sign with what is seen of it in the middle of `a`. Direct2D hardly smooths the edges of one that is this
    /// small, so it is drawn several times as large, and each pixel is the mean of what falls on it.
    pub fn sign(&self, s: &str, a: Rect, size: f32) {
        if !self.sees(a) {
            return;
        }
        let px = size * self.scale;
        let key = (s.to_string(), (px * 10.0).round() as u32);
        let known = self.gfx.shared.signs.borrow().get(&key).cloned();
        let sign = known.unwrap_or_else(|| {
            const FINE: usize = 6;
            let n = (px * 2.0).ceil() as usize * FINE;
            let large = self.gfx.offscreen(n as u32, n as u32, 1.0, |p| {
                p.text(s, p.area(), TextStyle { size: px * FINE as f32, weight: 400, color: Color::WHITE, align: Align::Center, wrap: false });
            });
            let made = large.ok().and_then(|b| shrink(&b, n, FINE)).map(|(w, h, b)| Bitmap::new(w as u32, h as u32, b));
            self.gfx.shared.signs.borrow_mut().insert(key, made.clone());
            made
        });
        let Some((b, img)) = sign.and_then(|b| self.upload(&b).map(|i| (b, i))) else { return };
        let k = self.scale;
        // On whole pixels, or it would be blurred again.
        let snap = |v: f32, base: f32| ((v * k + base).round() - base) / k;
        let (w, h) = (b.w as f32 / k, b.h as f32 / k);
        let to = rect(snap(a.cx() - w / 2.0, self.base.M31), snap(a.cy() - h / 2.0, self.base.M32), w, h);
        unsafe { self.dc.DrawBitmap(&img, Some(&r(to)), 1.0, D2D1_INTERPOLATION_MODE_LINEAR, None, None) }
    }
    pub fn measure(&self, s: &str, size: f32, weight: u16) -> f32 {
        self.gfx.shared.measure(s, size, weight, None).0
    }
    /// How high the text gets when it is broken into lines of this width.
    pub fn height(&self, s: &str, size: f32, weight: u16, w: f32) -> f32 {
        self.gfx.shared.measure(s, size, weight, Some(w)).1
    }
    /// A glyph from the system icon font, centred in `a`.
    pub fn icon(&self, glyph: char, a: Rect, size: f32, col: Color) {
        if !self.sees(a) {
            return;
        }
        let Some(b) = self.brush(col) else { return };
        unsafe {
            let Ok(f) = self.gfx.shared.format(size, 400, Align::Center, false, true) else { return };
            let mut buf = [0u16; 2];
            let grow = a.inset(-size, -size);
            self.dc.DrawText(glyph.encode_utf16(&mut buf), &f, &r(grow), &b, D2D1_DRAW_TEXT_OPTIONS_NONE, DWRITE_MEASURING_MODE_NATURAL);
        }
    }
    /// The outline of an icon at a size of 64, and the box round its ink.
    fn outline(&self, glyph: char) -> Option<(ID2D1PathGeometry1, Rect)> {
        let sh = &self.gfx.shared;
        if let Some(known) = sh.shapes.borrow().get(&glyph) {
            return known.clone();
        }
        let made = unsafe {
            (|| -> Result<(ID2D1PathGeometry1, Rect)> {
                let (mut all, mut at, mut ok) = (None, 0, BOOL(0));
                sh.dwrite.GetSystemFontCollection(&mut all, false)?;
                let all: IDWriteFontCollection = all.ok_or(Error::empty())?;
                all.FindFamilyName(&HSTRING::from(if sh.has_family(ICONS) { ICONS } else { ICONS_FALLBACK }), &mut at, &mut ok)?;
                let face = all.GetFontFamily(at)?.GetFirstMatchingFont(DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL)?.CreateFontFace()?;
                let mut index = 0u16;
                face.GetGlyphIndices(&(glyph as u32), 1, &mut index)?;
                if index == 0 {
                    return Err(Error::empty());
                }
                let g = self.gfx.factory.CreatePathGeometry()?;
                let s = g.Open()?;
                face.GetGlyphRunOutline(64.0, &index, None, None, 1, false, false, &s)?;
                s.Close()?;
                let b = g.GetBounds(None)?;
                Ok((g, rect(b.left, b.top, b.right - b.left, b.bottom - b.top)))
            })()
            .ok()
        };
        sh.shapes.borrow_mut().insert(glyph, made.clone());
        made
    }
    /// An icon whose ink is exactly in the middle of `a`, wherever that is between the pixels. Letters are put on whole
    /// pixels, and icons do not sit in the middle of their letter, which shows inside of a round highlight.
    pub fn icon_mid(&self, glyph: char, a: Rect, size: f32, col: Color) {
        let Some((g, ink)) = self.outline(glyph).filter(|(_, i)| i.w > 0.0 && i.h > 0.0) else { return self.icon(glyph, a, size, col) };
        if !self.sees(a) {
            return;
        }
        let Some(b) = self.brush(col) else { return };
        let k = size / 64.0;
        unsafe {
            let mut was = Matrix3x2::default();
            self.dc.GetTransform(&mut was);
            let to = Matrix3x2 { M11: k, M12: 0.0, M21: 0.0, M22: k, M31: a.cx() - ink.cx() * k, M32: a.cy() - ink.cy() * k };
            self.dc.SetTransform(&(to * was));
            self.dc.FillGeometry(&g, &b, None);
            self.dc.SetTransform(&was);
        }
    }
    fn upload(&self, b: &Bitmap) -> Option<ID2D1Bitmap1> {
        let gen = self.gfx.generation();
        if let Some((g, x)) = b.gpu.borrow().as_ref() {
            if *g == gen {
                return Some(x.clone());
            }
        }
        let made = b.with(|bgra| unsafe {
            self.dc.CreateBitmap(
                D2D_SIZE_U { width: b.w, height: b.h },
                Some(bgra.as_ptr() as _),
                b.w * 4,
                &D2D1_BITMAP_PROPERTIES1 {
                    pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
                    dpiX: 96.0,
                    dpiY: 96.0,
                    ..Default::default()
                },
            )
        })?
        .ok()?;
        *b.gpu.borrow_mut() = Some((gen, made.clone()));
        Some(made)
    }
    /// The image covering `a` (cropped, never stretched), with rounded corners.
    pub fn image(&self, b: &Bitmap, a: Rect, radius: f32, opacity: f32) {
        if !self.sees(a) {
            return;
        }
        let Some(img) = self.upload(b) else { return };
        let radius = rounded(a, radius);
        let k = (a.w / b.w as f32).max(a.h / b.h as f32);
        let (w, h) = (b.w as f32 * k, b.h as f32 * k);
        let m = Matrix3x2 { M11: k, M12: 0.0, M21: 0.0, M22: k, M31: a.cx() - w / 2.0, M32: a.cy() - h / 2.0 };
        unsafe {
            let props = D2D1_BITMAP_BRUSH_PROPERTIES1 { extendModeX: D2D1_EXTEND_MODE_CLAMP, extendModeY: D2D1_EXTEND_MODE_CLAMP, interpolationMode: D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC };
            let bp = D2D1_BRUSH_PROPERTIES { opacity, transform: m };
            if let Ok(br) = self.dc.CreateBitmapBrush(&img, Some(&props), Some(&bp)) {
                self.dc.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: r(a), radiusX: radius, radiusY: radius }, &br);
            }
        }
    }
    /// The whole image inside `a`, keeping its shape.
    pub fn image_fit(&self, b: &Bitmap, a: Rect, opacity: f32) {
        if !self.sees(a) {
            return;
        }
        let Some(img) = self.upload(b) else { return };
        let k = (a.w / b.w as f32).min(a.h / b.h as f32);
        let to = r(a.center(b.w as f32 * k, b.h as f32 * k));
        unsafe { self.dc.DrawBitmap(&img, Some(&to), opacity, D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC, None, None) }
    }
    /// Draw inside `r` as if it were a painter of its own.
    pub fn inner(&mut self, r: Rect, draw: impl FnOnce(&mut Painter)) {
        let base = Matrix3x2 { M31: self.base.M31 + r.x * self.scale, M32: self.base.M32 + r.y * self.scale, ..self.base };
        let mut p = Painter::new(self.dc, self.gfx, base, self.scale, (r.w, r.h));
        // Things may stick out of `r`, so only the outer limits count.
        p.seen = self.seen.offset(-r.x, -r.y);
        draw(&mut p);
        drop(p);
        unsafe { self.dc.SetTransform(&self.base) }
    }
    pub fn clip(&mut self, a: Rect) {
        unsafe { self.dc.PushAxisAlignedClip(&r(a), D2D1_ANTIALIAS_MODE_PER_PRIMITIVE) }
        self.clips.push(self.seen);
        let s = self.seen;
        let (x, y) = (s.x.max(a.x), s.y.max(a.y));
        self.seen = rect(x, y, (s.right().min(a.right()) - x).max(0.0), (s.bottom().min(a.bottom()) - y).max(0.0));
    }
    pub fn unclip(&mut self) {
        if let Some(s) = self.clips.pop() {
            self.seen = s;
            unsafe { self.dc.PopAxisAlignedClip() }
        }
    }
    /// Black pixels of a rounded, blurred box: the shadow texture.
    pub(crate) fn raw(&self, w: u32, h: u32, bgra: &[u8]) {
        let b = Bitmap { w, h, data: RefCell::new(Data::Plain(bgra.to_vec())), gpu: RefCell::new(None) };
        if let Some(img) = self.upload(&b) {
            unsafe { self.dc.DrawBitmap(&img, Some(&r(rect(0.0, 0.0, w as f32 / self.scale, h as f32 / self.scale))), 1.0, D2D1_INTERPOLATION_MODE_NEAREST_NEIGHBOR, None, None) }
        }
    }
}

impl Drop for Painter<'_> {
    fn drop(&mut self) {
        while !self.clips.is_empty() {
            self.unclip();
        }
    }
}

#[cfg(test)]
mod packing {
    #[test]
    fn packed_pictures_are_the_same_again() {
        let bgra: Vec<u8> = (0..64 * 64 * 4).map(|i: u32| if i % 1024 < 600 { 0 } else { (i * 7 % 251) as u8 }).collect();
        let b = super::Bitmap::new(64, 64, bgra.clone());
        b.pack();
        assert!(matches!(&*b.data.borrow(), super::Data::Packed(p) if p.len() < bgra.len() / 2));
        assert_eq!(b.with(|p| p == bgra), Some(true));
    }
}
