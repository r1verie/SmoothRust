//! A window that is drawn into the bar, or comes out of it. Windows keeps a live picture of it and lays that there in strips, and its compositor
//! moves them: it does so with every image of the screen, however many of them there are in a second, on whatever draws the
//! rest of the desktop. Nothing of it is counted here after the start.
use crate::thumbs::{border, rounded, shared, Tree};
use smooth_shapes::{rect, Rect};
use std::time::Duration;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::DirectComposition::*;
use windows::Win32::Graphics::Dwm::*;

const STRIPS: usize = 72;
/// By so much a strip goes on under the next one. They lie edge to edge, and whenever two edges are rounded differently on the way,
/// a line of what is behind the window would be seen between them.
const TAIL: f32 = 4.0;
/// How long and how thick a strip is when it arrives.
const END: (f32, f32) = (10.0, 2.0);

struct Strip {
    visual: IDCompositionVisual2,
    size: IDCompositionScaleTransform,
    id: isize,
    /// Where it begins and how long it is, seen from the bar, and when its turn is: 1 for the one next to the bar.
    at: f32,
    len: f32,
    first: f32,
}
pub struct Genie {
    tree: Tree,
    /// What holds the strips.
    all: IDCompositionVisual2,
    strips: Vec<Strip>,
    frame: Rect,
    goal: (f32, f32),
    upright: bool,
}

/// A part of what Windows keeps of a window, as something that can be laid anywhere in `win`.
fn picture(tree: &Tree, win: isize, of: isize, to: RECT, from: RECT) -> Result<(IDCompositionVisual2, isize)> {
    const ENABLE_3D: u32 = 0x400_0000;
    const FLAGS: u32 = DWM_TNP_VISIBLE | DWM_TNP_RECTDESTINATION | DWM_TNP_RECTSOURCE | DWM_TNP_OPACITY | ENABLE_3D;
    let make = shared().ok_or(Error::empty())?;
    let p = DWM_THUMBNAIL_PROPERTIES { dwFlags: FLAGS, rcDestination: to, rcSource: from, opacity: 255, fVisible: true.into(), ..Default::default() };
    unsafe {
        let (mut v, mut id) = (std::ptr::null_mut(), 0isize);
        make(HWND(win as _), HWND(of as _), 2, &p, tree.dev.as_raw(), &mut v, &mut id).ok()?;
        Ok((IUnknown::from_raw(v).cast()?, id))
    }
}

/// The whole picture of a window, as large as that is.
pub struct Still {
    tree: Tree,
    win: isize,
    held: Option<Held>,
}
struct Held {
    visual: IDCompositionVisual2,
    id: isize,
    size: (i32, i32),
}
impl Still {
    pub fn new(win: isize) -> Result<Still> {
        Ok(Still { tree: Tree::new(HWND(win as _))?, win, held: None })
    }
    fn drop_it(&mut self) {
        if let Some(h) = self.held.take() {
            unsafe {
                let _ = self.tree.host.RemoveVisual(&h.visual);
                let _ = DwmUnregisterThumbnail(h.id);
            }
        }
    }
    pub fn hold(&mut self, source: isize, corner: f32) -> Result<()> {
        self.drop_it();
        let size = Genie::size(self.win, source).ok_or(Error::empty())?;
        let (x, y) = border(source, size);
        let (to, from) = (RECT { left: 0, top: 0, right: size.0, bottom: size.1 }, RECT { left: x, top: y, right: x + size.0, bottom: y + size.1 });
        let (seen, id) = picture(&self.tree, self.win, source, to, from)?;
        let visual = unsafe { self.tree.dev.CreateVisual()? };
        unsafe {
            visual.AddVisual(&seen, false, None)?;
            if corner > 0.0 {
                visual.SetBorderMode(DCOMPOSITION_BORDER_MODE_SOFT)?;
                visual.SetClip(&rounded(&self.tree.dev, rect(0.0, 0.0, size.0 as f32, size.1 as f32), corner)?)?;
            }
            self.tree.host.AddVisual(&visual, false, None)?;
            self.tree.dev.Commit()?;
        }
        self.held = Some(Held { visual, id, size });
        Ok(())
    }
    /// How large the window was when its picture was taken up.
    pub fn size(&self) -> Option<(i32, i32)> {
        self.held.as_ref().map(|h| h.size)
    }
}
impl Drop for Still {
    fn drop(&mut self) {
        self.drop_it();
    }
}

/// The strips of a window, on whole pixels: begin, length, turn. `ahead`: the bar is on the side of the last one.
fn cut(long: f32, ahead: bool) -> impl Iterator<Item = (f32, f32, f32)> {
    let n = (long as usize).clamp(1, STRIPS);
    let at = move |i: usize| (long * i as f32 / n as f32).round();
    (0..n).map(move |i| {
        let k = i as f32 / (n - 1).max(1) as f32;
        (at(i), at(i + 1) - at(i), if ahead { k } else { 1.0 - k })
    })
}
/// How far all of it is at a part of the time: slowly, then fast, then slowly again.
fn way(t: f32) -> f32 {
    t * t * (3.0 - 2.0 * t)
}
/// How far the sides of a strip are. The part next to the bar gets narrow first.
fn pull(t: f32, first: f32) -> f32 {
    let p = way(t);
    (p + p * (1.0 - p) * (first - 0.5)).clamp(0.0, 1.0)
}
/// Any movement as curves that the compositor follows by itself.
fn curve(t: &Tree, time: Duration, f: impl Fn(f32) -> f32) -> Result<IDCompositionAnimation> {
    const N: usize = 8;
    let (all, step) = (time.as_secs_f32(), time.as_secs_f32() / N as f32);
    let speed = |i: usize| {
        let (a, b) = ((i as f32 / N as f32 - 1e-3).max(0.0), (i as f32 / N as f32 + 1e-3).min(1.0));
        (f(b) - f(a)) / ((b - a) * all)
    };
    unsafe {
        let a = t.dev.CreateAnimation()?;
        for i in 0..N {
            let (p, q) = (f(i as f32 / N as f32), f((i + 1) as f32 / N as f32));
            let (u, v, d) = (speed(i), speed(i + 1), (q - p) / step);
            a.AddCubic((i as f32 * step) as f64, p, u, (3.0 * d - 2.0 * u - v) / step, (u + v - 2.0 * d) / (step * step))?;
        }
        a.End(all as f64, f(1.0))?;
        Ok(a)
    }
}

impl Genie {
    /// How large the picture of a window is that Windows keeps.
    pub fn size(win: isize, source: isize) -> Option<(i32, i32)> {
        unsafe {
            let t = DwmRegisterThumbnail(HWND(win as _), HWND(source as _)).ok()?;
            let s = DwmQueryThumbnailSourceSize(t);
            let _ = DwmUnregisterThumbnail(t);
            s.ok().filter(|s| s.cx > 0 && s.cy > 0).map(|s| (s.cx, s.cy))
        }
    }
    /// The picture of `source` lies on `frame`, and is to go to `goal`; both in pixels of `win`. To an `upright` bar it goes in
    /// columns. One that `comes` is to come from there, and cannot be seen until then. `corner`: how round the window is. Its picture
    /// is not, and has something dark there.
    pub fn new(win: isize, source: isize, comes: bool, frame: Rect, corner: f32, goal: (f32, f32), upright: bool) -> Result<Genie> {
        let (w, h) = Self::size(win, source).ok_or(Error::empty())?;
        let tree = Tree::new(HWND(win as _))?;
        let all = unsafe { tree.dev.CreateVisual()? };
        let mut me = Genie { tree, all, strips: vec![], frame, goal, upright };
        if comes {
            unsafe { me.all.cast::<IDCompositionVisual3>()?.SetOpacity2(0.0)? };
        }
        unsafe { me.tree.host.AddVisual(&me.all, false, None)? };
        let (bx, by) = border(source, (w, h));
        let (long, whole, ahead) = if upright { (frame.w, w, goal.0 >= frame.cx()) } else { (frame.h, h, goal.1 >= frame.cy()) };
        for (at, len, first) in cut(long, ahead).filter(|s| s.1 > 0.0) {
            let part = |v: f32| (v / long * whole as f32).round() as i32;
            let deep = (len + TAIL).min(long - at);
            let (from, to) = (part(at), part(at + deep).max(part(at) + 1));
            let (to, from) = if upright {
                (RECT { left: 0, top: 0, right: deep as i32, bottom: frame.h as i32 }, RECT { left: from, top: 0, right: to, bottom: h })
            } else {
                (RECT { left: 0, top: 0, right: frame.w as i32, bottom: deep as i32 }, RECT { left: 0, top: from, right: w, bottom: to })
            };
            let from = RECT { left: from.left + bx, top: from.top + by, right: from.right + bx, bottom: from.bottom + by };
            let (picture, id) = picture(&me.tree, win, source, to, from)?;
            unsafe {
                let visual = me.tree.dev.CreateVisual()?;
                let size = me.tree.dev.CreateScaleTransform()?;
                me.strips.push(Strip { visual, size, id, at, len, first });
                let s = me.strips.last().unwrap();
                // Hard edges: soft ones would let the desktop through between two strips.
                s.visual.SetBorderMode(DCOMPOSITION_BORDER_MODE_HARD)?;
                s.visual.SetBitmapInterpolationMode(DCOMPOSITION_BITMAP_INTERPOLATION_MODE_LINEAR)?;
                s.visual.SetTransform(&s.size)?;
                if corner > 0.0 && (at < corner || at + deep > long - corner) {
                    let page = me.tree.dev.CreateVisual()?;
                    let (x, y) = if upright { (-at, 0.0) } else { (0.0, -at) };
                    page.SetBorderMode(DCOMPOSITION_BORDER_MODE_SOFT)?;
                    page.SetClip(&rounded(&me.tree.dev, rect(x, y, frame.w, frame.h), corner)?)?;
                    // Not every kind of picture takes that.
                    let _ = picture.SetBorderMode(DCOMPOSITION_BORDER_MODE_HARD);
                    page.AddVisual(&picture, false, None)?;
                    s.visual.AddVisual(&page, false, None)?;
                } else {
                    s.visual.AddVisual(&picture, false, None)?;
                }
                s.visual.SetOffsetX2(frame.x + if upright { at } else { 0.0 })?;
                s.visual.SetOffsetY2(frame.y + if upright { 0.0 } else { at })?;
                // Above those before it.
                me.all.AddVisual(&s.visual, false, None)?;
            }
        }
        unsafe {
            me.tree.dev.Commit()?;
            me.tree.dev.WaitForCommitCompletion()?;
        }
        Ok(me)
    }
    /// Off it goes, from a part of its way to another: 0 is the place of the window, 1 the bar. It can turn round at any time.
    /// Comes back when it has set out, which takes longer when the computer has a lot to do: whoever counts the time begins then.
    pub fn go(&self, from: f32, to: f32, time: Duration) -> Result<()> {
        let curve = |t: &Tree, time, f: &dyn Fn(f32) -> f32| curve(t, time, |k| f(from + (to - from) * k));
        let turn = |a: f32, b: f32| if self.upright { (b, a) } else { (a, b) };
        let (f, t) = (self.frame, &self.tree);
        // Seen from the bar: along it, and towards it.
        let ((x, y), (w, _), (gx, gy)) = (turn(f.x, f.y), turn(f.w, f.h), turn(self.goal.0, self.goal.1));
        let mix = |a: f32, b: f32, k: f32| a + (b - a) * k;
        unsafe {
            for s in &self.strips {
                let along = curve(t, time, &|k| mix(x, gx - END.0 / 2.0, pull(k, s.first)))?;
                let towards = curve(t, time, &|k| mix(y + s.at, gy, way(k)))?;
                let long = curve(t, time, &|k| mix(1.0, END.0 / w, pull(k, s.first)))?;
                let thick = curve(t, time, &|k| mix(1.0, END.1 / s.len, way(k)))?;
                let ((ox, oy), (sx, sy)) = if self.upright { ((&towards, &along), (&thick, &long)) } else { ((&along, &towards), (&long, &thick)) };
                s.visual.SetOffsetX(ox)?;
                s.visual.SetOffsetY(oy)?;
                s.size.SetScaleX(sx)?;
                s.size.SetScaleY(sy)?;
            }
            // It melts into the bar, and does not stay there as a line.
            self.all.cast::<IDCompositionVisual3>()?.SetOpacity(&curve(t, time, &|k| ((1.0 - k) / 0.25).clamp(0.0, 1.0))?)?;
            t.dev.Commit()?;
            t.dev.WaitForCommitCompletion()
        }
    }
}
impl Drop for Genie {
    fn drop(&mut self) {
        for s in &self.strips {
            unsafe {
                let _ = self.all.RemoveVisual(&s.visual);
                let _ = DwmUnregisterThumbnail(s.id);
            }
        }
    }
}

/// Where a strip is at a part of the time, for the tests: left, top, right, bottom.
#[cfg(test)]
fn strip_at(f: Rect, goal: (f32, f32), (at, len, first): (f32, f32, f32), k: f32) -> [f32; 4] {
    let mix = |a: f32, b: f32, k: f32| a + (b - a) * k;
    let (x, y) = (mix(f.x, goal.0 - END.0 / 2.0, pull(k, first)), mix(f.y + at, goal.1, way(k)));
    [x, y, x + mix(f.w, END.0, pull(k, first)), y + mix(len, END.1, way(k))]
}

#[cfg(test)]
mod tests {
    use super::*;
    use smooth_shapes::rect;
    #[test]
    fn strips_cover_the_window_without_a_gap() {
        for long in [1.0, 30.0, 420.0, 1079.0, 2160.0] {
            let all: Vec<_> = cut(long, true).collect();
            assert_eq!(all[0].0, 0.0);
            assert!(all.windows(2).all(|w| w[0].0 + w[0].1 == w[1].0 && w[0].2 < w[1].2));
            assert_eq!(all.last().map(|l| l.0 + l.1), Some(long));
        }
        assert_eq!(cut(500.0, false).next().unwrap().2, 1.0, "the one next to the bar goes first");
    }
    #[test]
    fn they_lie_on_the_window_first_stay_together_and_end_at_the_goal() {
        let f = rect(100.0, 50.0, 800.0, 600.0);
        for goal in [(500.0, 1000.0), (500.0, 10.0)] {
            let all: Vec<_> = cut(600.0, goal.1 > 350.0).collect();
            for (i, s) in all.iter().enumerate() {
                assert_eq!(strip_at(f, goal, *s, 0.0), [100.0, 50.0 + s.0, 900.0, 50.0 + s.0 + s.1]);
                assert_eq!(strip_at(f, goal, *s, 1.0), [495.0, goal.1, 505.0, goal.1 + 2.0]);
                if let Some(n) = all.get(i + 1) {
                    assert!(strip_at(f, goal, *s, 0.4)[3] >= strip_at(f, goal, *n, 0.4)[1] - 0.01);
                }
            }
        }
    }
}
