use crate::{draw::*, drive_of, layout::*, scan::*, ui::unseen};
use std::sync::{Arc, Mutex, atomic::{AtomicBool, Ordering}};
use windows_sys::Win32::Foundation::RECT;
use winrust_common::mft::*;

#[test]
fn back_restores_overflow_page_and_invalidates_old_targets() {
    let mut a = App { cur: ROOT, ..Default::default() };
    a.cells.push((RECT { left: 10, top: 10, right: 40, bottom: 40 }, OTHER));
    assert_eq!(a.hit(20, 20), Some(Spot::Cell(0)));
    assert_eq!(a.hit(40, 20), None);
    a.enter(OTHER);
    assert!(a.cells.is_empty());
    a.enter(OTHER);
    a.enter(42);
    assert_eq!((a.cur, a.offset), (42, 0));
    a.page = Some(Page::default());
    a.back();
    assert!(a.page.is_none());
    assert_eq!((a.cur, a.offset), (ROOT, 598));
    a.back();
    assert_eq!((a.cur, a.offset), (ROOT, 299));
    a.back();
    a.back();
    assert_eq!((a.cur, a.offset), (ROOT, 0));
}

#[test]
fn overflow_preserves_bytes_and_reaches_each_child_once() {
    for count in [0, 1, 299, 300, 301, 599, 600, 3939] {
        let t = build((0..count).map(|i| (100 + i, Rec {
            parent: ROOT, name: i.to_string(), dir: false, alloc: u64::from(i + 1), logical: 0,
        })).collect());
        let mut seen = std::collections::HashSet::new();
        let mut bytes = t.tot.get(&ROOT).copied().unwrap_or_default();
        loop {
            let v = page(&t, ROOT, seen.len());
            assert!(v.items.len() <= MAX_CELLS);
            assert!(v.items.windows(2).all(|w| w[0].1 >= w[1].1));
            assert_eq!(v.items.iter().map(|i| i.1).sum::<u64>(), bytes);
            assert_eq!(v.count > 0, count as usize - seen.len() > MAX_CELLS);
            for (id, size) in v.items {
                if id != OTHER { assert!(seen.insert(id)); bytes -= size; }
            }
            assert_eq!(bytes, v.rest);
            if v.count == 0 { break; }
        }
        assert_eq!(seen.len(), count as usize);
    }
}

#[test]
fn treemap_fills_the_rect_and_keeps_size_ratios() {
    let items = [(1, 600), (2, 300), (3, 200), (4, 100), (5, 100)];
    let cells = squarify(&items, (0.0, 0.0, 400.0, 300.0));
    assert_eq!(cells.len(), 5);
    let a = |id: u32| {
        let r = cells.iter().find(|c| c.0 == id).unwrap().1;
        (r[2] - r[0]) * (r[3] - r[1])
    };
    let total: f64 = (1..=5).map(a).sum();
    assert!((total - 120_000.0).abs() < 1.0, "area {total}");
    assert!((a(1) / a(2) - 2.0).abs() < 1e-6);
}

#[test]
fn only_a_drive_is_a_drive() {
    assert_eq!(["d:", "C:\\", "C", "C:\\x", "--disk", ""].map(drive_of), [Some('D'), Some('C'), None, None, None, None]);
}

#[test]
fn a_little_that_is_missing_is_not_mentioned() {
    let gb = 1u64 << 30;
    assert_eq!(unseen(500 * gb, 498 * gb), 0);
    assert_eq!(unseen(500 * gb, 480 * gb), 20 * gb);
    assert_eq!(unseen(500 * gb, 520 * gb), 0, "names that share a file are counted twice");
    assert_eq!(unseen(gb / 2, 0), 0);
}

/// A drive with invented folders.
fn made_up() -> App {
    let gb = 1u64 << 30;
    let mut recs = std::collections::HashMap::new();
    let mut add = |id: u32, parent: u32, name: &str, dir: bool, alloc: u64| {
        recs.insert(id, Rec { parent, name: name.into(), dir, alloc, logical: alloc });
    };
    let top = [("Games", 620), ("Users", 340), ("Windows", 48), ("Program Files", 96), ("Program Files (x86)", 41), ("Videos", 180), ("ProgramData", 22), ("Backup", 75), ("Projects", 33)];
    for (i, (name, size)) in top.into_iter().enumerate() {
        add(20 + i as u32, ROOT, name, true, 0);
        for n in 0..4 {
            add(100 + i as u32 * 10 + n, 20 + i as u32, &format!("part {n}.bin"), false, size * gb / 4);
        }
    }
    add(90, ROOT, "pagefile.sys", false, 16 * gb);
    add(91, ROOT, "hiberfil.sys", false, 12 * gb);
    for i in 0..40 {
        add(1000 + i, ROOT, &format!("small file {i}.log"), false, gb * 3 / (i as u64 + 2));
    }
    App { tree: Some(build(recs)), drive: 'C', drives: vec!['C', 'D'], cur: ROOT, dpi: 96, ..Default::default() }
}

fn save(c: &mut Canvas, name: &str) {
    let Some(dir) = std::env::var_os("SMOOTH_PICTURES") else { return };
    let (w, h) = (c.w as u32, c.h as u32);
    let mut b = b"BM".to_vec();
    for v in [54 + w * h * 4, 0, 54, 40, w, h.wrapping_neg(), 1 | 32 << 16, 0, w * h * 4, 0, 0, 0, 0] {
        b.extend(v.to_le_bytes());
    }
    c.pixels().iter().for_each(|p| b.extend((p | 0xFF00_0000).to_le_bytes()));
    std::fs::write(std::path::Path::new(&dir).join(name), b).unwrap();
}

/// Everything drawn can be pointed at where it is, at every size and scale. With SMOOTH_PICTURES the pictures are kept.
#[test]
fn what_is_drawn_can_be_clicked() {
    use winrust_common::home;
    fn look() -> home::Look {
        home::Look { light: std::env::var_os("SMOOTH_LIGHT").is_some(), accent: 0x00f7_a27a, lang: winrust_common::Lang::En, glass: false, tint: 0.5, square: false, typing_filters: false, flies: false }
    }
    home::set(std::env::temp_dir().join(format!("smooth-disk-test-{}", std::process::id())));
    home::set_look(look);
    for (w, h, dpi) in [(1180, 760, 96), (560, 380, 96), (1770, 1140, 144)] {
        let mut a = made_up();
        a.dpi = dpi;
        a.unseen = 27 << 30;
        let mut c = Canvas::new(w, h).unwrap();
        let f = Fonts::new(dpi);
        draw(&mut c, &mut a, &f, 0);
        // nothing is known yet: no line below, only what is going on
        let mut empty = App { drive: 'C', drives: vec!['C'], cur: ROOT, dpi, status: "Reading".into(), ..Default::default() };
        draw(&mut c, &mut empty, &f, 0);
        assert!(empty.cells.is_empty() && foot(&empty).is_empty() && empty.buttons.len() == 2);
        save(&mut c, &format!("disk-{w}-reading.bmp"));
        draw(&mut c, &mut a, &f, 0);
        assert_eq!(a.cells.len(), 51);
        assert_eq!(a.buttons.iter().map(|b| b.1).collect::<Vec<_>>(), [Spot::Again, Spot::Drive('D'), Spot::Drive('C')], "nothing to go back to yet");
        for (n, (r, _)) in a.cells.iter().enumerate().filter(|(_, (r, _))| r.right > r.left && r.bottom > r.top) {
            assert!(r.left >= 0 && r.right <= w && r.bottom <= h - a.bars().1);
            assert_eq!(a.hit(r.left, r.top), Some(Spot::Cell(n)));
        }
        save(&mut c, &format!("disk-{w}.bmp"));
        a.enter(a.cells[0].1);
        a.hot = Some(Spot::Cell(1));
        draw(&mut c, &mut a, &f, 0);
        assert_eq!((a.cells.len(), a.buttons[0].1), (4, Spot::Back));
        assert_eq!(foot(&a), "C:\\Games\\part 1.bin    155.0 GB    25.0 % of this folder");
        save(&mut c, &format!("disk-{w}-in.bmp"));
    }
    let _ = std::fs::remove_dir_all(home::dir().unwrap());
}

#[test]
fn scan_queue_single_flight_coalesces_bursts() {
    let mut q = ScanQueue::new();
    let req = |id, drive| ScanReq { id, hwnd: 10, drive };
    let (r1, r4) = (req(1, 'C'), req(4, 'C'));
    assert!(!q.is_active() && q.enqueue(r1) && q.is_active());
    // while the first one is read, only the newest of the others is kept
    assert!(!q.enqueue(req(2, 'D')) && !q.enqueue(req(3, 'E')) && !q.enqueue(r4));
    assert_eq!(q.finish(), Some(r4));
    assert!(q.is_active());
    assert_eq!(q.finish(), None);
    assert!(!q.is_active());
    assert!(q.enqueue(req(5, 'F')));
}

#[test]
fn scan_loop_drops_stale_result_and_runs_only_latest_pending() {
    let queue = Mutex::new(ScanQueue::new());
    let [r1, r2, r3] = [(1, 'C'), (2, 'D'), (3, 'E')].map(|(id, drive)| ScanReq { id, hwnd: 99, drive });
    assert!(queue.lock().unwrap().enqueue(r1));
    let (mut scanned, mut delivered) = (Vec::new(), Vec::new());
    run_loop(&queue, r1, |req| {
        scanned.push((req.id, req.drive));
        if req.id == 1 {
            assert!(!queue.lock().unwrap().enqueue(r2));
            assert!(!queue.lock().unwrap().enqueue(r3));
        }
        req.id * 10
    }, |req, val| delivered.push((req.id, req.drive, val)));
    assert_eq!((scanned, delivered), (vec![(1, 'C'), (3, 'E')], vec![(3, 'E', 30)]));
    assert!(!queue.lock().unwrap().is_active());
}

#[test]
fn post_or_drop_reclaims_box_on_failed_post() {
    struct Flag(Arc<AtomicBool>);
    impl Drop for Flag {
        fn drop(&mut self) {
            self.0.store(true, Ordering::SeqCst);
        }
    }
    let gone = Arc::new(AtomicBool::new(false));
    assert!(!post_or_drop(Flag(gone.clone()), |_| false));
    assert!(gone.load(Ordering::SeqCst));
    let gone = Arc::new(AtomicBool::new(false));
    let mut sent = std::ptr::null_mut();
    assert!(post_or_drop(Flag(gone.clone()), |ptr| { sent = ptr; true }));
    assert!(!gone.load(Ordering::SeqCst));
    drop(unsafe { Box::from_raw(sent) });
    assert!(gone.load(Ordering::SeqCst));
}
