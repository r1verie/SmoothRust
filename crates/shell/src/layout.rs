//! Where the islands of one screen go.
use crate::state::State;
use crate::ui::Ctx;
use crate::views::bar;
use smooth_compose::painter::Shared;
use smooth_core::config::{Island, Stand};
use smooth_core::layout::{fit_apps, grow, row, row_around, Item, Placed, Seat};
use smooth_core::{rect, Rect};
use std::cmp::Ordering;

pub const GAP: f32 = 8.0;
pub const MARGIN: f32 = 8.0;
/// Start is never narrower than this because of the end of the screen.
const LEAST: f32 = 640.0;
pub fn bar_depth(st: &State) -> f32 {
    bar::pill_h(st) + f32::from(st.cfg.bar.edge_gap)
}

/// The full strip that maximised windows leave clear.
pub fn reserved_depth(st: &State) -> f32 {
    bar_depth(st) + f32::from(st.cfg.bar.work_area_gap)
}

/// The side of an island that stays where it is when a panel grows out of it: 0 is its start along the bar, 1 its end.
pub fn hold(st: &State, i: Island) -> f32 {
    let order = st.cfg.bar.in_line();
    let mid = order.iter().position(|i| *i == Island::Pill).unwrap_or(0);
    // A panel stays over its island. One from the side opens away from the pill, and one at an end of the bar into the screen.
    let at = order.iter().position(|o| *o == i).unwrap_or(mid);
    match (st.cfg.bar.stand(i), at.cmp(&mid)) {
        (Stand::Start, _) => 0.0,
        (Stand::End, _) => 1.0,
        // Start stays where its button is, at that end of the apps.
        _ if i == Island::Apps => if st.cfg.bar.start_left() { 0.0 } else { 1.0 },
        (_, Ordering::Less) => 1.0,
        (_, Ordering::Equal) => 0.5,
        (_, Ordering::Greater) => 0.0,
    }
}

/// Places in units of the interface, on a screen of `w`×`h` such units. Fills in `ctx.apps`.
/// `grown`: an island that has turned into a panel of that size; the others make room for it. On an upright bar they go
/// from top to bottom.
pub fn islands(st: &State, sh: &Shared, ctx: &mut Ctx, grown: Option<(Island, (f32, f32))>) -> Vec<(Island, Rect)> {
    let mut order = st.cfg.bar.in_line();
    order.retain(|i| st.shows_on(ctx.monitor, *i));
    let order = &order;
    let edge = st.cfg.bar.edge;
    let (width, grown) = (edge.turn((ctx.w, ctx.h)).0, grown.filter(|_| !edge.upright()));
    let long = |ctx: Ctx, i: Island| match i {
        Island::Pill if edge.upright() => bar::pill_slot(st, sh),
        _ => edge.turn(bar::size(st, sh, ctx, i)).0,
    };
    let mid = order.iter().position(|i| *i == Island::Pill).unwrap_or(0);
    // A panel opened by a shortcut still needs its place, even when the resting pill is hidden.
    let show_pill = st.pill_visible() || matches!(grown, Some((Island::Pill, _)));
    let mut items: Vec<_> = order.iter().copied()
        .filter(|i| *i != Island::Pill || show_pill)
        .map(|i| Item { kind: i, w: if i == Island::Apps { 0.0 } else { long(*ctx, i) } }).collect();
    // Keep the user's position in the order even when all favourite apps are closed.
    items.retain(|i| i.kind != Island::Tray || i.w > 0.0);
    // The apps take what the others leave.
    let n = st.tasks_on(ctx.monitor).len();
    loop {
        let others: f32 = items.iter().filter(|i| i.kind != Island::Apps).map(|i| i.w + GAP).sum();
        let (least, room) = (10.0 + bar::SLOT, width - MARGIN * 2.0 - others);
        ctx.apps = fit_apps(n, bar::SLOT, least, room);
        if ctx.apps >= n.min(4) && room >= least {
            break;
        }
        // Too tight: apps matter more than the widgets, and those furthest from the pill go first.
        let far = |i: &Item<Island>| order.iter().position(|o| *o == i.kind).unwrap_or(mid).abs_diff(mid);
        let Some(out) = items.iter().filter(|i| !i.kind.fixed()).max_by_key(|i| far(i)).map(|i| i.kind) else { break };
        items.retain(|i| i.kind != out);
    }
    for i in items.iter_mut().filter(|i| i.kind == Island::Apps) {
        i.w = long(*ctx, Island::Apps);
    }
    // Some stand at the ends of the bar. The rest stays in the middle, and moves only as far as those need.
    let stands = |i: Island| st.cfg.bar.stand(i);
    let group = |s: Stand| items.iter().copied().filter(|i| stands(i.kind) == s).collect::<Vec<_>>();
    let (first, mid_row, last) = (group(Stand::Start), group(Stand::Row), group(Stand::End));
    let from = |items: &[Item<Island>], mut x: f32| items.iter().map(|i| { let p = Placed { kind: i.kind, x, w: i.w }; x += i.w + GAP; p }).collect::<Vec<_>>();
    let first = from(&first, MARGIN);
    let last = from(&last, (width - MARGIN + GAP - last.iter().map(|i| i.w + GAP).sum::<f32>()).floor());
    let mut placed = match mid_row.iter().position(|i| i.kind == Island::Pill).filter(|_| st.cfg.bar.locked) {
        Some(at) => {
            let off = st.held.iter().find(|h| h.0 == ctx.monitor).map_or(0.0, |h| h.1);
            row_around(&mid_row, at, off, bar::rest(st, sh), width, GAP, MARGIN)
        }
        None => row(&mid_row, width, GAP),
    };
    if let (Some(a), Some(b)) = (placed.first(), placed.last()) {
        let low = first.last().map_or(MARGIN, |p| p.x + p.w + GAP);
        let high = last.first().map_or(width - MARGIN, |p| p.x - GAP);
        let by = if first.is_empty() && last.is_empty() { 0.0 } else { (high - b.x - b.w).min(0.0).max(low - a.x) };
        placed.iter_mut().for_each(|p| p.x += by);
    }
    let mut groups = [first, placed, last];
    if let Some((i, s)) = grown {
        let hold = hold(st, i);
        if let Some(own) = groups.iter().position(|g| g.iter().any(|p| p.kind == i)) {
            let len = match groups[own].iter().find(|p| p.kind == i) {
                // The apps stand still in Start, so it takes what room there is rather than being pushed back by the end of the screen.
                Some(p) if i == Island::Apps => s.0.min((if hold == 0.0 { width - MARGIN - p.x } else { p.x + p.w - MARGIN }).max(LEAST)),
                _ => s.0,
            };
            groups[own] = grow(&groups[own], i, len, hold, width, GAP, MARGIN);
            // Those of the other groups keep their places, and leave where there is no room for both.
            let (from, to) = (groups[own][0].x, groups[own].last().map_or(0.0, |p| p.x + p.w));
            for (n, g) in groups.iter_mut().enumerate().filter(|(n, _)| *n != own) {
                g.retain(|p| if n < own { p.x + p.w + GAP <= from + 0.5 } else { to + GAP <= p.x + 0.5 });
            }
        }
    }
    let placed = groups.concat();
    let gap = f32::from(st.cfg.bar.edge_gap);
    let place = |p: Placed<Island>| {
        let rest = if p.kind == Island::Pill { bar::pill_h(st) } else { bar::H };
        let deep = match grown {
            Some((i, s)) if i == p.kind => s.1,
            _ if p.kind == Island::Pill && !edge.upright() => bar::pill_height(st),
            _ => rest,
        };
        // A taller pill, with a notification, keeps to the edge of its neighbours.
        let rest = if p.kind == Island::Pill && deep > rest && grown.is_none_or(|g| g.0 != p.kind) { bar::H } else { rest };
        // Panels grow away from the edge.
        (p.kind, edge.place((ctx.w, ctx.h), Seat { at: p.x, len: p.w, off: gap + (bar::pill_h(st) - rest) / 2.0, deep }))
    };
    let mut out: Vec<_> = placed.into_iter().map(place).collect();
    if let Some((_, r)) = out.iter_mut().find(|p| p.0 == Island::Pill && st.pill_lies()) {
        // It reaches over the windows as far as it needs to, around its place in the column, so it moves nobody.
        let (len, deep) = edge.turn(bar::size(st, sh, *ctx, Island::Pill));
        let at = (edge.seat((ctx.w, ctx.h), *r).middle() - len / 2.0).round();
        *r = edge.place((ctx.w, ctx.h), Seat { at, len, off: gap, deep });
    }
    out
}

/// Keep the whole row clear, even when a notification makes the pill taller.
pub fn popover(st: &State, ctx: Ctx, from: Rect, size: (f32, f32)) -> Rect {
    let gap = if st.cfg.bar.magnify { 16.0 } else { 10.0 };
    let edge = st.cfg.bar.edge;
    let inset = f32::from(st.cfg.bar.edge_gap) + if edge.upright() || !st.pill_visible() { bar::pill_h(st) } else { bar::pill_height(st) } + gap;
    let ((width, height), (len, deep)) = (edge.turn((ctx.w, ctx.h)), edge.turn(size));
    let len = len.min((width - 2.0 * MARGIN).max(1.0));
    let deep = deep.min((height - inset - MARGIN).max(1.0));
    let at = (edge.turn(from.center_point()).0 - len / 2.0).clamp(MARGIN, (width - len - MARGIN).max(MARGIN));
    edge.place((ctx.w, ctx.h), Seat { at, len, off: inset, deep })
}
/// As close to that place as the edges of the screen allow.
fn within(ctx: Ctx, r: Rect) -> Rect {
    let near = |at: f32, room: f32| at.clamp(MARGIN, (room - MARGIN).max(MARGIN));
    rect(near(r.x, ctx.w - r.w), near(r.y, ctx.h - r.h), r.w, r.h)
}

/// A panel of size `s` that floats next to `from`, away from the edge.
pub fn above(st: &State, ctx: Ctx, from: Rect, s: (f32, f32), gap: f32) -> Rect {
    let (edge, screen) = (st.cfg.bar.edge, (ctx.w, ctx.h));
    let (from, (len, deep)) = (edge.seat(screen, from), edge.turn(s));
    let off = from.far().max(bar_depth(st) - 3.0) + gap;
    within(ctx, edge.place(screen, Seat { at: from.middle() - len / 2.0, len, off, deep }))
}
/// A menu at a point: beside the pointer, or next to the bar, never off the screen.
pub fn at(st: &State, ctx: Ctx, x: f32, y: f32, s: (f32, f32)) -> Rect {
    let (edge, screen, depth) = (st.cfg.bar.edge, (ctx.w, ctx.h), reserved_depth(st));
    let point = edge.seat(screen, rect(x, y, 0.0, 0.0));
    if point.off < depth {
        return above(st, ctx, edge.place(screen, Seat { off: depth, ..point }), s, 4.0);
    }
    within(ctx, rect(x, if y + s.1 > ctx.h - MARGIN { y - s.1 } else { y }, s.0, s.1))
}
pub fn middle(ctx: Ctx, s: (f32, f32)) -> Rect {
    rect(((ctx.w - s.0) / 2.0).round(), ((ctx.h - s.1) / 2.0 - 12.0).max(MARGIN).round(), s.0, s.1)
}

/// The quick search: its line stays where it is while the list under it grows.
pub fn upper(ctx: Ctx, s: (f32, f32)) -> Rect {
    let y = (ctx.h * 0.2).min(ctx.h - s.1 - MARGIN).max(MARGIN);
    rect(((ctx.w - s.0) / 2.0).round(), y.round(), s.0, s.1)
}

/// The lower left corner, where the Run window of Windows is, clear of the bar.
pub fn corner(st: &State, ctx: Ctx, s: (f32, f32)) -> Rect {
    let bar = reserved_depth(st).max(MARGIN);
    let of = |e: smooth_core::config::Edge| if st.cfg.bar.edge == e { bar } else { MARGIN };
    rect(of(smooth_core::config::Edge::Left) + 4.0, (ctx.h - of(smooth_core::config::Edge::Bottom) - 4.0 - s.1).max(MARGIN).round(), s.0, s.1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use smooth_compose::Gfx;
    use smooth_core::config::Edge;
    fn screen(w: f32, h: f32) -> (Ctx, State) {
        let look = smooth_platform::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None };
        (Ctx { apps: 0, monitor: 0, w, h }, State::new(Default::default(), look))
    }
    fn toast() -> crate::state::Toast {
        let note = smooth_platform::notify::Note { id: 1, app: "Mail".into(), aumid: String::new(), title: "Dinner on Friday".into(), body: "Are you coming?".into(), at: 0, face: None, click: None };
        crate::state::Toast { note, until: std::time::Instant::now() + std::time::Duration::from_secs(60), to: crate::state::To::Sender }
    }
    fn shared() -> Shared {
        Gfx::fonts().unwrap()
    }
    #[test]
    fn run_is_small_and_stands_in_the_corner() {
        for edge in Edge::ALL.iter().copied() {
            let (ctx, mut st) = screen(1920.0, 1080.0);
            st.cfg.bar.edge = edge;
            let s = crate::views::run::size(&st, ctx);
            assert!(s.0 <= 414.0 && s.1 <= 200.0, "no larger than that of Windows");
            let r = corner(&st, ctx, s);
            assert!(r.x < 100.0 && r.bottom() <= 1080.0 - MARGIN);
            assert!(edge != Edge::Bottom || r.bottom() <= 1080.0 - reserved_depth(&st));
        }
    }
    #[test]
    fn start_keeps_the_edge_of_the_apps_where_its_button_is() {
        let sh = shared();
        let (mut ctx, mut st) = screen(1920.0, 1080.0);
        for order in [vec![Island::Status, Island::Pill, Island::Apps], vec![Island::Apps, Island::Pill, Island::Status]] {
            st.cfg.bar.order = order;
            let before = islands(&st, &sh, &mut ctx, None);
            let open = islands(&st, &sh, &mut ctx, Some((Island::Apps, (560.0, 610.0))));
            let edge = |v: &[(Island, Rect)]| { let r = v.iter().find(|p| p.0 == Island::Apps).unwrap().1; if st.cfg.bar.start_left() { r.x } else { r.right() } };
            assert!((edge(&before) - edge(&open)).abs() <= 1.0);
            assert_eq!((before.len(), open.len()), (3, 3));
        }
    }
    #[test]
    fn pill_only_during_playback_leaves_no_gap_and_keeps_panels_accessible() {
        let sh = shared();
        for edge in Edge::ALL.iter().copied() {
            for locked in [false, true] {
                let (mut ctx, mut st) = screen(1920.0, 1080.0);
                st.cfg.bar.edge = edge;
                st.cfg.bar.locked = locked;
                let order = vec![Island::Status, Island::Pill, Island::Apps];
                st.cfg.bar.order = order.clone();
                let visible = |st: &State, ctx: &mut Ctx| islands(st, &sh, ctx, None).into_iter().map(|p| p.0).collect::<Vec<_>>();
                assert_eq!(visible(&st, &mut ctx), order);
                st.cfg.bar.pill_only_playing = true;
                st.toast = Some(toast());
                let row = islands(&st, &sh, &mut ctx, None);
                assert_eq!(row.iter().map(|p| p.0).collect::<Vec<_>>(), [Island::Status, Island::Apps]);
                let seat = |r| edge.seat((ctx.w, ctx.h), r);
                assert_eq!(seat(row[0].1).end() + GAP, seat(row[1].1).at);
                if !edge.upright() {
                    let open = islands(&st, &sh, &mut ctx, Some((Island::Pill, (440.0, 540.0))));
                    assert!(open.iter().any(|(i, r)| *i == Island::Pill && r.h == 540.0));
                }
                st.toast = None;
                st.track = Some(smooth_platform::media::Track {
                    app: "player".into(), title: "Song".into(), artist: String::new(), cover: None,
                    playing: true, position: 0.0, duration: 60.0, at: std::time::Instant::now(),
                    can_next: true, can_prev: true, can_seek: true, sources: 1,
                });
                assert_eq!(visible(&st, &mut ctx), order);
                st.track.as_mut().unwrap().playing = false;
                assert_eq!(visible(&st, &mut ctx), [Island::Status, Island::Apps]);
                st.cfg.bar.pill_only_playing = false;
                assert_eq!(visible(&st, &mut ctx), order);
            }
        }
    }
    #[test]
    fn all_islands_can_have_one_height() {
        let sh = shared();
        for edge in Edge::ALL.iter().copied() {
            let (mut ctx, mut st) = screen(1920.0, 1080.0);
            st.cfg.bar.edge = edge;
            let lines = |st: &State, ctx: &mut Ctx| -> Vec<(f32, f32)> { islands(st, &sh, ctx, None).iter().map(|p| edge.seat((1920.0, 1080.0), p.1)).map(|s| (s.off, s.far())).collect() };
            assert!(lines(&st, &mut ctx).iter().any(|l| l.1 - l.0 > bar::H), "as it always was");
            st.cfg.bar.same_height = true;
            let gap = f32::from(st.cfg.bar.edge_gap);
            assert!(lines(&st, &mut ctx).iter().all(|l| *l == (gap, gap + bar::H)), "{edge:?}");
            st.toast = Some(toast());
            assert!(lines(&st, &mut ctx).iter().any(|l| l.1 - l.0 > bar::H + 10.0), "a notification still has its room");
        }
    }
    #[test]
    fn clock_seconds_do_not_move_the_other_islands() {
        let sh = shared();
        let (mut ctx, mut st) = screen(1366.0, 768.0);
        st.cfg.general.show_seconds = true;
        for uniform in [false, true] {
            st.cfg.general.uniform_clock_style = uniform;
            for format in ["", "d/m | dddd dd mmmm | HH:nn:ss", "HH:nn:s", "h:nn:ss tt • ddd dd mmm", "yyyy-mm-dd"] {
                st.cfg.general.clock_format = format.into();
                st.now = 14 * 3600;
                let original = islands(&st, &sh, &mut ctx, None);
                assert!(original.iter().any(|(i, _)| *i == Island::Status));
                for _ in 1..60 {
                    st.now += 1;
                    assert_eq!(islands(&st, &sh, &mut ctx, None), original, "{format} at {}", st.now);
                }
            }
        }
    }
    #[test]
    fn locking_the_islands_moves_none_of_them() {
        let sh = shared();
        for w in [1366.0, 1707.0, 1920.0, 2560.0] {
            let (mut ctx, mut st) = screen(w, 1080.0);
            for order in [st.cfg.bar.order.clone(), vec![Island::Disk, Island::Memory, Island::Cpu, Island::Apps, Island::Pill, Island::Status]] {
                st.cfg.bar.order = order;
                st.cfg.bar.locked = false;
                let free = islands(&st, &sh, &mut ctx, None);
                let open = islands(&st, &sh, &mut ctx, Some((Island::Pill, (640.0, 700.0))));
                let pill = free.iter().find(|p| p.0 == Island::Pill).unwrap().1;
                st.cfg.bar.locked = true;
                st.held = vec![(ctx.monitor, pill.cx() - ctx.w / 2.0)];
                assert_eq!(islands(&st, &sh, &mut ctx, None), free);
                assert_eq!(islands(&st, &sh, &mut ctx, Some((Island::Pill, (640.0, 700.0)))), open, "panels open as ever");
                // One island less: the pill stays.
                st.cfg.bar.order.retain(|i| *i != Island::Disk);
                let less = islands(&st, &sh, &mut ctx, None);
                assert_eq!(less.iter().find(|p| p.0 == Island::Pill).unwrap().1, pill);
            }
        }
    }
    #[test]
    fn tray_only_takes_space_for_visible_pins() {
        let sh = shared();
        let (mut ctx, mut st) = screen(1920.0, 1080.0);
        let original = islands(&st, &sh, &mut ctx, None);
        st.cfg.bar.toggle_tray_pin("app:chat:1");
        assert_eq!(islands(&st, &sh, &mut ctx, None), original);
        let mut icon = smooth_platform::tray::Icon::default();
        icon.pin_key = "app:chat:1".into();
        icon.image = Some(smooth_platform::image::Pixels { w: 1, h: 1, bgra: vec![255; 4] }.into());
        st.tray.push(icon);
        let shown = islands(&st, &sh, &mut ctx, None);
        assert!(shown.iter().any(|(i, r)| *i == Island::Tray && r.w > 0.0));
        st.tray[0].hidden = true;
        assert_eq!(islands(&st, &sh, &mut ctx, None), original);
        st.tray[0].hidden = false;
        assert_eq!(islands(&st, &sh, &mut ctx, None), shown);
        for i in 2..=30 {
            let mut other = st.tray[0].clone();
            other.pin_key = format!("app:chat:{i}");
            st.cfg.bar.toggle_tray_pin(&other.pin_key);
            st.tray.push(other);
        }
        let width = bar::size(&st, &sh, ctx, Island::Tray).0;
        assert!(width > 42.0 && width <= ctx.w * 0.2);
    }

    #[test]
    fn neighbours_make_room_for_an_open_panel() {
        let sh = shared();
        for (w, h) in [(1920.0, 1080.0), (2560.0, 1440.0), (1366.0, 768.0), (1080.0, 1920.0)] {
            for grown in [None, Some((Island::Pill, (456.0, 700.0))), Some((Island::Status, (384.0, 500.0)))] {
                let (mut ctx, st) = screen(w, h);
                let v = islands(&st, &sh, &mut ctx, grown);
                assert!(v.iter().any(|i| i.0 == Island::Pill));
                if let Some((i, s)) = grown {
                    let r = v.iter().find(|x| x.0 == i).unwrap().1;
                    assert_eq!((r.w, r.h), s);
                }
                for (i, r) in &v {
                    assert!(r.x >= 0.0 && r.right() <= w && r.y >= 0.0 && r.bottom() <= h, "{i:?} {r:?} on {w}x{h}");
                }
            }
        }
    }
    #[test]
    fn popovers_clear_the_bar_on_every_edge() {
        let sh = shared();
        for (w, h) in [(1920.0, 1080.0), (1366.0, 768.0), (800.0, 600.0), (540.0, 960.0)] {
            let (mut ctx, mut st) = screen(w, h);
            for edge in Edge::ALL.iter().copied() {
                st.cfg.bar.edge = edge;
                let row = islands(&st, &sh, &mut ctx, None);
                for (_, from) in &row {
                    for size in [(640.0, 740.0), (800.0, 478.0), (384.0, 500.0)] {
                        let r = popover(&st, ctx, *from, size);
                        assert!(r.x >= MARGIN && r.right() <= w - MARGIN && r.y >= MARGIN && r.bottom() <= h - MARGIN, "{r:?} on {w}x{h}");
                        for (_, island) in &row {
                            assert!(edge.seat((w, h), r).off >= edge.seat((w, h), *island).far() + 10.0, "{edge:?}");
                        }
                    }
                }
            }
        }
    }
    #[test]
    fn an_upright_bar_is_a_column_no_wider_than_the_others_are_high() {
        let sh = shared();
        for (w, h) in [(1920.0, 1080.0), (1366.0, 768.0), (1080.0, 1920.0)] {
            for edge in [Edge::Left, Edge::Right] {
                let (mut ctx, mut st) = screen(w, h);
                st.cfg.bar.edge = edge;
                st.cfg.bar.order.extend([Island::Cpu, Island::Memory, Island::Network, Island::Disk, Island::ScreenTime, Island::Github].into_iter().filter(|i| !st.cfg.bar.order.contains(i)).collect::<Vec<_>>());
                // A clock that is too long for it changes nothing.
                for format in ["", "dddd dd mmmm yyyy HH:nn:ss"] {
                    st.cfg.general.clock_format = format.into();
                    let rest = islands(&st, &sh, &mut ctx, None);
                    for must in [Island::Pill, Island::Status, Island::Apps] {
                        assert!(rest.iter().any(|i| i.0 == must), "{must:?} on {w}x{h}");
                    }
                    for pair in rest.windows(2) {
                        assert!(pair[0].1.bottom() + GAP <= pair[1].1.y + 0.01, "{pair:?}");
                    }
                    for (i, r) in &rest {
                        let s = edge.seat((w, h), *r);
                        assert_eq!((r.w, r.h), bar::size(&st, &sh, ctx, *i), "{i:?} has the room it was drawn for");
                        assert!(s.at >= 0.0 && s.end() <= h && s.off >= 8.0 && s.far() <= bar_depth(&st), "{i:?} {r:?} on {w}x{h}");
                    }
                    // Panels never move it, and what the pill says for a moment neither.
                    assert_eq!(islands(&st, &sh, &mut ctx, Some((Island::Pill, (640.0, 700.0)))), rest);
                    st.toast = Some(toast());
                    let lying = islands(&st, &sh, &mut ctx, None);
                    st.toast = None;
                    for ((i, a), (_, b)) in lying.iter().zip(&rest) {
                        assert!(if *i == Island::Pill { a.w > 200.0 && a.cy() == b.cy() && a.x >= 0.0 && a.right() <= w } else { a == b }, "{i:?} {a:?} {b:?}");
                    }
                }
            }
        }
    }
    #[test]
    fn start_and_search_share_an_anchor() {
        let (ctx, mut st) = screen(1920.0, 1080.0);
        st.cfg.bar.magnify = false;
        let button = rect(902.0, 1033.0, 36.0, 32.0);
        for size in [(640.0, 615.0), (800.0, 478.0)] {
            let r = popover(&st, ctx, button, size);
            assert_eq!((r.w, r.h), size);
            assert_eq!(r.cx(), button.cx());
            assert_eq!(r.bottom(), ctx.h - MARGIN - bar::pill_h(&st) - 10.0);
        }
    }
    #[test]
    fn the_button_for_the_desktop_goes_to_the_corner() {
        let sh = shared();
        let (mut ctx, mut st) = screen(1536.4, 864.0);
        let before = islands(&st, &sh, &mut ctx, None);
        st.cfg.bar.order.push(Island::ShowDesktop);
        let mut after = islands(&st, &sh, &mut ctx, None);
        let (i, r) = after.pop().unwrap();
        assert_eq!((i, r.w, r.h), (Island::ShowDesktop, bar::H, bar::H));
        assert!((ctx.w - MARGIN - 1.0..=ctx.w - MARGIN).contains(&r.right()));
        assert_eq!(after, before, "the others do not make room for it");
        // It gives way to a panel that needs its place.
        for (w, stays) in [(300.0, true), (1500.0, false)] {
            let v = islands(&st, &sh, &mut ctx, Some((Island::Pill, (w, 500.0))));
            assert_eq!(v.iter().any(|(i, _)| *i == Island::ShowDesktop), stays);
        }
        // Anywhere else, and without room to stand apart, it is one of the row.
        st.cfg.bar.order.rotate_right(1);
        let v = islands(&st, &sh, &mut ctx, None);
        assert_eq!((v[0].0, v[0].1.right() + GAP), (Island::ShowDesktop, v[1].1.x));
        st.cfg.bar.order.rotate_left(1);
        // Where it was told to be, wherever it is in the order.
        for edge in [Edge::Bottom, Edge::Left] {
            st.cfg.bar.edge = edge;
            for (at, corner) in [(Stand::Start, MARGIN), (Stand::End, edge.turn((ctx.w, ctx.h)).0 - MARGIN - bar::H)] {
                st.cfg.bar.set_stand(Island::ShowDesktop, at);
                let v = islands(&st, &sh, &mut ctx, None);
                let r = v.iter().find(|p| p.0 == Island::ShowDesktop).unwrap().1;
                assert!((edge.seat((ctx.w, ctx.h), r).at - corner).abs() < 1.0, "{edge:?} {at:?} {r:?}");
                assert_eq!(v[if at == Stand::Start { 0 } else { v.len() - 1 }].0, Island::ShowDesktop, "in the order they stand in");
            }
            st.cfg.bar.set_stand(Island::ShowDesktop, Stand::Row);
            let v = islands(&st, &sh, &mut ctx, None);
            let (a, b) = (edge.seat((ctx.w, ctx.h), v[v.len() - 2].1), edge.seat((ctx.w, ctx.h), v[v.len() - 1].1));
            assert!((a.end() + GAP - b.at).abs() < 0.01);
        }
        st.cfg.bar.edge = Edge::Bottom;
        st.cfg.bar.stands.clear();
        let w = before.last().unwrap().1.right() - before[0].1.x + 2.0 * MARGIN + GAP + bar::H;
        let v = islands(&st, &sh, &mut screen(w, 864.0).0, None);
        assert_eq!(v[v.len() - 2].1.right() + GAP, v[v.len() - 1].1.x);
    }
    #[test]
    fn every_island_can_stand_at_either_end() {
        let sh = shared();
        for (w, h) in [(1920.0, 1080.0), (1366.0, 768.0), (2560.0, 1440.0)] {
            for edge in Edge::ALL.iter().copied() {
                let (mut ctx, mut st) = screen(w, h);
                (st.cfg.bar.edge, st.cfg.bar.locked) = (edge, w > 2000.0);
                let all = edge.turn((w, h)).0;
                for i in st.cfg.bar.order.clone() {
                    for (stand, other) in [(Stand::Start, Stand::End), (Stand::End, Stand::Start)] {
                        st.cfg.bar.stands.clear();
                        st.cfg.bar.set_stand(i, stand);
                        // One across from it as well, and one beside it.
                        let more: Vec<_> = st.cfg.bar.order.iter().copied().filter(|x| *x != i).collect();
                        st.cfg.bar.set_stand(more[0], other);
                        st.cfg.bar.set_stand(more[1], stand);
                        let v = islands(&st, &sh, &mut ctx, None);
                        let seats: Vec<_> = v.iter().map(|p| edge.seat((w, h), p.1)).collect();
                        assert_eq!(v.iter().map(|p| p.0).collect::<Vec<_>>(), st.cfg.bar.in_line(), "{edge:?} on {w}");
                        assert!(seats[0].at == MARGIN && (seats.last().unwrap().end() - all + MARGIN).abs() <= 1.0, "{i:?} {stand:?} {seats:?}");
                        assert!(seats.windows(2).all(|p| p[0].end() + GAP <= p[1].at + 0.01), "{i:?} {stand:?} {seats:?}");
                        if edge.upright() {
                            continue;
                        }
                        for who in [Island::Pill, Island::Status] {
                            let v = islands(&st, &sh, &mut ctx, Some((who, (420.0, 500.0))));
                            assert!(v.iter().any(|p| p.0 == who && p.1.w == 420.0));
                            assert!(v[0].1.x >= MARGIN && v.last().unwrap().1.right() <= w - MARGIN + 0.5);
                            assert!(v.windows(2).all(|p| p[0].1.right() + GAP <= p[1].1.x + 0.51), "{who:?} {v:?}");
                        }
                    }
                }
            }
        }
    }
    #[test]
    fn a_full_bar_gives_up_widgets_before_apps() {
        let sh = shared();
        let mut st = screen(0.0, 0.0).1;
        // One that may stand apart from the row has a test of its own.
        st.cfg.bar.order = Island::ALL.iter().copied().filter(|i| *i != Island::ShowDesktop).collect();
        for w in [1920.0, 1366.0, 1080.0, 800.0] {
            let mut ctx = screen(w, 900.0).0;
            let v = islands(&st, &sh, &mut ctx, None);
            for must in [Island::Pill, Island::Status, Island::Apps] {
                assert!(v.iter().any(|i| i.0 == must), "{must:?} on {w}");
            }
            let (first, last) = (v[0].1, v[v.len() - 1].1);
            assert!(first.x >= MARGIN && (first.x - (w - last.right())).abs() <= 1.0, "{first:?} {last:?} on {w}");
        }
    }
    #[test]
    fn the_quick_search_keeps_its_line_in_place() {
        let ctx = screen(1920.0, 1080.0).0;
        let (line, list) = (upper(ctx, (680.0, 60.0)), upper(ctx, (680.0, 520.0)));
        assert_eq!((line.x, line.y), (list.x, list.y));
        let r = upper(screen(1024.0, 560.0).0, (680.0, 520.0));
        assert!(r.y >= MARGIN && r.bottom() <= 560.0);
    }
    #[test]
    fn panels_and_menus_stay_on_the_screen() {
        let (ctx, st) = screen(1366.0, 768.0);
        for x in [0.0, 700.0, 1366.0] {
            let r = above(&st, ctx, rect(x, 720.0, 40.0, 40.0), (400.0, 600.0), 10.0);
            assert!(r.x >= MARGIN && r.right() <= ctx.w - MARGIN && r.y >= MARGIN && r.bottom() < 720.0);
            let r = at(&st, ctx, x, 767.0, (200.0, 300.0));
            assert!(r.x >= MARGIN && r.right() <= ctx.w - MARGIN && r.bottom() <= ctx.h);
        }
    }
}
