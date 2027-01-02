//! Where the islands go: side by side, the whole row in the middle of the screen. On an upright bar a row is a column,
//! and what is a width here is a height there.

use crate::config::{Edge, Stand};
use crate::{rect, Rect};

/// A place as the bar sees it: where along the bar it begins and how long it is, how far from the edge of the screen it
/// begins and how deep it reaches into it. For a bar that lies those are a width and a height, for an upright one the
/// other way round.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Seat {
    pub at: f32,
    pub len: f32,
    pub off: f32,
    pub deep: f32,
}
impl Seat {
    pub fn end(self) -> f32 {
        self.at + self.len
    }
    pub fn middle(self) -> f32 {
        self.at + self.len / 2.0
    }
    /// How far from the edge it ends.
    pub fn far(self) -> f32 {
        self.off + self.deep
    }
}

/// Everything about the bar is said along it and across it, and only here it is known which way that is.
impl Edge {
    pub fn upright(self) -> bool {
        matches!(self, Edge::Left | Edge::Right)
    }
    /// Is the edge at the end of the way across, where the numbers are large?
    fn last(self) -> bool {
        matches!(self, Edge::Bottom | Edge::Right)
    }
    /// A point or a size as `(along, across)`, and such a pair as a point or a size again.
    pub fn turn(self, (x, y): (f32, f32)) -> (f32, f32) {
        if self.upright() {
            (y, x)
        } else {
            (x, y)
        }
    }
    /// So far away from the edge, into the screen.
    pub fn inward(self, by: f32) -> (f32, f32) {
        self.turn((0.0, if self.last() { -by } else { by }))
    }
    /// The same place, but it begins there along the bar.
    pub fn slide(self, r: Rect, at: f32) -> Rect {
        let (x, y) = self.turn((at, self.turn((r.x, r.y)).1));
        rect(x, y, r.w, r.h)
    }
    /// The middle of the side towards the edge, as a part of a width and a height.
    pub fn anchor(self) -> (f32, f32) {
        self.turn((0.5, if self.last() { 1.0 } else { 0.0 }))
    }
    pub fn seat(self, screen: (f32, f32), r: Rect) -> Seat {
        let ((at, y), (len, deep)) = (self.turn((r.x, r.y)), self.turn((r.w, r.h)));
        Seat { at, len, off: if self.last() { self.turn(screen).1 - y - deep } else { y }, deep }
    }
    pub fn place(self, screen: (f32, f32), s: Seat) -> Rect {
        let y = if self.last() { self.turn(screen).1 - s.off - s.deep } else { s.off };
        let ((x, y), (w, h)) = (self.turn((s.at, y)), self.turn((s.len, s.deep)));
        rect(x, y, w, h)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Item<K> {
    pub kind: K,
    pub w: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placed<K> {
    pub kind: K,
    pub x: f32,
    pub w: f32,
}

/// A row of islands, centred as a whole.
pub fn row<K: Copy>(items: &[Item<K>], width: f32, gap: f32) -> Vec<Placed<K>> {
    let total = items.iter().map(|i| i.w + gap).sum::<f32>() - gap;
    let mut x = ((width - total) / 2.0).round();
    let mut out = Vec::with_capacity(items.len());
    for i in items {
        out.push(Placed { kind: i.kind, x, w: i.w });
        x += i.w + gap;
    }
    out
}

/// A row in which the island `mid` keeps its place, `off` from the middle of the screen, in a slot of at least `rest`.
/// Those beside it follow outwards, so whatever changes its width moves only those further out. If one side
/// has no room, the whole row gives way by as much as is missing.
pub fn row_around<K: Copy>(items: &[Item<K>], mid: usize, off: f32, rest: f32, width: f32, gap: f32, margin: f32) -> Vec<Placed<K>> {
    let Some(m) = items.get(mid) else { return row(items, width, gap) };
    let slot = m.w.max(rest);
    let side = |i: &[Item<K>]| i.iter().map(|i| i.w + gap).sum::<f32>();
    let (before, after) = (side(&items[..mid]), side(&items[mid + 1..]));
    if before + slot + after > width - margin * 2.0 {
        return row(items, width, gap);
    }
    let left = ((width - slot) / 2.0 + off).round().clamp(margin + before, width - margin - after - slot);
    let mut x = left - before;
    let mut out = Vec::with_capacity(items.len());
    for (n, i) in items.iter().enumerate() {
        let w = if n == mid { slot } else { i.w };
        out.push(Placed { kind: i.kind, x: x + ((w - i.w) / 2.0).round(), w: i.w });
        x += w + gap;
    }
    out
}

/// One island of a row takes a different width and the others make room for it. `hold` says which
/// point of it stays where it was: 0 is the left edge, 1 the right one. Who no longer fits is left out.
pub fn grow<K: Copy + PartialEq>(row: &[Placed<K>], who: K, w: f32, hold: f32, width: f32, gap: f32, margin: f32) -> Vec<Placed<K>> {
    let Some(at) = row.iter().position(|p| p.kind == who) else { return row.to_vec() };
    let (old, last) = (row[at], (width - margin - w).max(margin));
    let new = Placed { x: (old.x + (old.w - w) * hold).round().clamp(margin, last), w, ..old };
    let mut out = vec![new];
    let mut x = new.x;
    for p in row[..at].iter().rev() {
        x -= gap + p.w;
        if x < margin {
            break;
        }
        out.insert(0, Placed { x, ..*p });
    }
    let mut x = new.x + new.w + gap;
    for p in &row[at + 1..] {
        if x + p.w > width - margin {
            break;
        }
        out.push(Placed { x, ..*p });
        x += p.w + gap;
    }
    out
}

/// How many apps fit. With overflow one slot goes to the "more" button.
pub fn fit_apps(count: usize, slot: f32, pad: f32, room: f32) -> usize {
    let slots = ((room - pad) / slot).floor().max(1.0) as usize;
    if count <= slots {
        count
    } else {
        slots.saturating_sub(1)
    }
}

/// Where a dragged thing belongs, given the centres of all things in order (its own included).
/// A neighbour gives way only once the pointer passes its centre.
pub fn drop_index(centres: &[f32], from: usize, x: f32) -> usize {
    let mut i = from;
    while i + 1 < centres.len() && x > centres[i + 1] {
        i += 1;
    }
    while i > 0 && x < centres[i - 1] {
        i -= 1;
    }
    i
}

pub fn move_item<T>(v: &mut Vec<T>, from: usize, to: usize) {
    if from != to && from < v.len() && to < v.len() {
        let x = v.remove(from);
        v.insert(to, x);
    }
}

/// Where a window of that size goes when it is dropped at a point: around it, but never over the
/// edges of `work`, and no larger than that.
pub fn land(size: (f32, f32), at: (f32, f32), work: Rect) -> Rect {
    let (w, h) = (size.0.min(work.w), size.1.min(work.h));
    let within = |v: f32, a: f32, b: f32| v.clamp(a, b.max(a)).round();
    rect(within(at.0 - w / 2.0, work.x, work.right() - w), within(at.1 - h / 2.0, work.y, work.bottom() - h), w, h)
}

/// Tight bounding box `(x, y, w, h)` covering `boxes`, clamped to `0..w` and `0..h`.
/// Empty input yields `(0, 0, 1, 1)` so an input window stays tiny and never spans the screen.
pub fn input_bounds(boxes: &[(i32, i32, i32, i32, i32)], w: i32, h: i32) -> (i32, i32, i32, i32) {
    let (mw, mh) = (w.max(0), h.max(0));
    let (mut min_x, mut min_y, mut max_x, mut max_y) = (i32::MAX, i32::MAX, i32::MIN, i32::MIN);
    for &(l, t, r, b, _) in boxes {
        let (l, t, r, b) = (l.clamp(0, mw), t.clamp(0, mh), r.clamp(0, mw), b.clamp(0, mh));
        if r > l && b > t {
            min_x = min_x.min(l);
            min_y = min_y.min(t);
            max_x = max_x.max(r);
            max_y = max_y.max(b);
        }
    }
    if min_x < max_x && min_y < max_y {
        (min_x, min_y, max_x - min_x, max_y - min_y)
    } else {
        (0, 0, 1, 1)
    }
}

/// Where an island goes that is held with its middle at `x`: which one comes after it, and the part of the bar it stands in.
/// `line`: what is there, in order, itself included; `free`: from where to where the bar may go.
/// It changes places as soon as its front has passed the middle of the next one, so a long one need not go all the way.
pub fn held<K: Copy + PartialEq>(line: &[(K, Seat, Stand)], own: K, x: f32, free: (f32, f32), gap: f32) -> (Option<K>, Stand) {
    let Some(at) = line.iter().position(|l| l.0 == own) else { return (None, Stand::Row) };
    let half = line[at].1.len / 2.0;
    let (front, back) = (x - half, x + half);
    let mut to = at;
    while to > 0 && line[to - 1].1.middle() > front {
        to -= 1;
    }
    if to == at {
        while to + 1 < line.len() && line[to + 1].1.middle() < back {
            to += 1;
        }
    }
    let next = if to < at { Some(line[to].0) } else { line.get(to + 1).map(|l| l.0) };
    let others = |s: Stand| line.iter().filter(move |l| l.0 != own && l.2 == s).map(|l| l.1);
    let first = others(Stand::Start).map(Seat::end).fold(free.0, f32::max);
    let last = others(Stand::End).map(|s| s.at).fold(free.1, f32::min);
    // The ends are places of their own only where the row leaves them room. On a full bar it is first or last in the row there.
    let row = (others(Stand::Row).map(|s| s.at).fold(f32::MAX, f32::min), others(Stand::Row).map(Seat::end).fold(f32::MIN, f32::max));
    let room = half * 2.0 + gap * 3.0;
    let stand = if front <= first && row.0 - first >= room {
        Stand::Start
    } else if back >= last && last - row.1 >= room {
        Stand::End
    } else {
        Stand::Row
    };
    (next, stand)
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_held_island_changes_places_soon_and_stays_in_the_row_of_a_full_bar() {
        // 100 long each, with 10 between, from 200 on
        let line = |n: usize, from: f32| (0..n).map(|i| (i, Seat { at: from + 110.0 * i as f32, len: 100.0, off: 0.0, deep: 40.0 }, Stand::Row)).collect::<Vec<_>>();
        let l = line(4, 200.0);
        let at = |k: usize, x: f32| held(&l, k, x, (12.0, 1000.0), 10.0);
        assert_eq!(at(1, 360.0), (Some(2), Stand::Row), "not moved");
        assert_eq!(at(1, 295.0), (Some(0), Stand::Row));
        assert_eq!(at(1, 425.0), (Some(3), Stand::Row));
        assert_eq!(at(0, 900.0), (None, Stand::Row));
        assert_eq!(at(0, 951.0), (None, Stand::End));
        assert_eq!(at(3, 50.0), (Some(0), Stand::Start));
        // the same on a bar without room at its ends
        let l = line(8, 60.0);
        assert_eq!(held(&l, 7, 50.0, (12.0, 1000.0), 10.0), (Some(0), Stand::Row));
        assert_eq!(held(&l, 0, 990.0, (12.0, 1000.0), 10.0), (None, Stand::Row));
    }
    use super::*;
    #[test]
    fn a_locked_row_moves_only_what_is_further_out() {
        let at = |pill: f32, near: f32| {
            let items = [("a", 60.0), ("b", near), ("pill", pill), ("c", near), ("d", 80.0)].map(|(kind, w)| Item { kind, w });
            row_around(&items, 2, 0.0, 200.0, 1920.0, 8.0, 8.0).iter().map(|p| (p.x, p.x + p.w)).collect::<Vec<_>>()
        };
        let calm = at(200.0, 100.0);
        assert_eq!(calm[2], (860.0, 1060.0));
        // A pill that takes less than its place, or a wider neighbour, leaves the others alone.
        let small = at(120.0, 100.0);
        assert_eq!((small[2], small[1], small[3]), ((900.0, 1020.0), calm[1], calm[3]));
        let wide = at(200.0, 130.0);
        assert_eq!((wide[2], wide[1].1, wide[3].0), (calm[2], calm[1].1, calm[3].0));
        assert_eq!(wide[0].0, calm[0].0 - 30.0);
        // No room on one side: all of it gives way, and stays on the screen.
        let items = [("pill", 200.0), ("apps", 900.0)].map(|(kind, w)| Item { kind, w });
        let r = row_around(&items, 0, 0.0, 200.0, 1280.0, 8.0, 8.0);
        assert_eq!((r[1].x + r[1].w, r[0].x + 200.0 + 8.0), (1272.0, r[1].x));
    }
    #[test]
    fn a_dropped_window_stays_on_its_screen() {
        let work = rect(-1920.0, 360.0, 1920.0, 1040.0);
        assert_eq!(land((800.0, 600.0), (-960.0, 880.0), work), rect(-1360.0, 580.0, 800.0, 600.0));
        assert_eq!(land((800.0, 600.0), (-1919.0, 361.0), work), rect(-1920.0, 360.0, 800.0, 600.0));
        assert_eq!(land((800.0, 600.0), (-1.0, 1399.0), work), rect(-800.0, 800.0, 800.0, 600.0));
        assert_eq!(land((2560.0, 1400.0), (-5.0, 900.0), work), work);
    }
    #[test]
    fn a_place_is_the_same_seen_from_every_edge() {
        let screen = (1920.0, 1080.0);
        for (edge, r, anchor, inward) in [
            (Edge::Bottom, rect(100.0, 1026.0, 42.0, 46.0), (0.5, 1.0), (0.0, -3.0)),
            (Edge::Top, rect(100.0, 8.0, 42.0, 46.0), (0.5, 0.0), (0.0, 3.0)),
            (Edge::Left, rect(8.0, 100.0, 46.0, 42.0), (0.0, 0.5), (3.0, 0.0)),
            (Edge::Right, rect(1866.0, 100.0, 46.0, 42.0), (1.0, 0.5), (-3.0, 0.0)),
        ] {
            let s = Seat { at: 100.0, len: 42.0, off: 8.0, deep: 46.0 };
            assert_eq!((edge.seat(screen, r), edge.place(screen, s)), (s, r), "{edge:?}");
            assert_eq!((edge.anchor(), edge.inward(3.0), s.far()), (anchor, inward, 54.0));
            assert_eq!(edge.seat(screen, edge.slide(r, 300.0)).at, 300.0);
        }
    }
    fn it(k: char, w: f32) -> Item<char> {
        Item { kind: k, w }
    }
    fn even(p: &[Placed<char>]) -> bool {
        p.windows(2).all(|w| (w[1].x - w[0].x - w[0].w - 8.0).abs() < 1e-3)
    }
    #[test]
    fn the_row_is_centred_whatever_is_in_it() {
        for items in [vec![it('p', 230.0)], vec![it('s', 232.0), it('p', 230.0), it('a', 346.0), it('i', 96.0)], vec![it('p', 200.0), it('a', 300.0)]] {
            let p = row(&items, 1920.0, 8.0);
            let last = p.last().unwrap();
            assert!(even(&p) && p.len() == items.len(), "{p:?}");
            assert!((p[0].x - (1920.0 - last.x - last.w)).abs() <= 1.0, "{p:?}");
        }
    }
    #[test]
    fn neighbours_step_back_from_the_one_that_grows() {
        let r = row(&[it('s', 200.0), it('p', 200.0), it('a', 300.0)], 1200.0, 8.0);
        let p = grow(&r, 'p', 400.0, 0.5, 1200.0, 8.0, 8.0);
        assert!(even(&p) && p.len() == 3);
        assert_eq!(p[1].x + 200.0, r[1].x + 100.0, "it stays over the same place");
        // The one at the end grows outwards and nobody has to move.
        let p = grow(&r, 's', 300.0, 1.0, 1200.0, 8.0, 8.0);
        assert_eq!((p[0].x + p[0].w, p[1], p[2]), (r[0].x + r[0].w, r[1], r[2]));
    }
    #[test]
    fn what_grows_stays_on_the_screen() {
        let r = row(&[it('w', 100.0), it('s', 200.0), it('p', 200.0), it('a', 300.0)], 1000.0, 8.0);
        let p = grow(&r, 's', 400.0, 1.0, 1000.0, 8.0, 8.0);
        assert_eq!(p[0], Placed { kind: 's', x: 8.0, w: 400.0 });
        assert!(even(&p) && p.last().unwrap().x + p.last().unwrap().w <= 992.0);
        assert_eq!(p.iter().map(|p| p.kind).collect::<String>(), "spa", "the outermost gives way");
    }
    #[test]
    fn overflow_keeps_room_for_more() {
        assert_eq!(fit_apps(5, 40.0, 10.0, 210.0), 5);
        assert_eq!(fit_apps(6, 40.0, 10.0, 210.0), 4);
        assert_eq!(fit_apps(3, 40.0, 10.0, 0.0), 0);
    }
    #[test]
    fn neighbours_wait_for_the_pointer() {
        let c = [20.0, 60.0, 100.0, 140.0];
        assert_eq!(drop_index(&c, 1, 95.0), 1);
        assert_eq!(drop_index(&c, 1, 101.0), 2);
        assert_eq!(drop_index(&c, 1, 500.0), 3);
        assert_eq!(drop_index(&c, 3, 19.0), 0);
        let mut v = vec![1, 2, 3, 4];
        move_item(&mut v, 0, 2);
        assert_eq!(v, [2, 3, 1, 4]);
    }
    #[test]
    fn input_bounds_tightly_wraps_active_regions() {
        assert_eq!(input_bounds(&[], 1920, 1080), (0, 0, 1, 1));
        assert_eq!(input_bounds(&[(500, 500, 500, 520, 0), (-50, -50, -10, -10, 0)], 1920, 1080), (0, 0, 1, 1));
        let bar_and_panel = [(400, 1020, 1520, 1080, 20), (760, 420, 1160, 1020, 24)];
        let b = input_bounds(&bar_and_panel, 1920, 1080);
        assert_eq!(b, (400, 420, 1120, 660));
        assert!(b.2 < 1920 && b.3 < 1080);
        assert_eq!(input_bounds(&[(-40, 1030, 2000, 1120, 18)], 1920, 1080), (0, 1030, 1920, 50));
    }
}
