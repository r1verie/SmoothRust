use super::{paths::*, walk::*, *};

/// A folder that goes away with the test, also when that fails.
struct Dir(PathBuf);
impl Dir {
    fn new(name: &str) -> Self {
        let d = env::temp_dir().join(format!("smooth-clean-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        Dir(d)
    }
    fn file(&self, rel: &str, bytes: usize, days: u64) -> PathBuf {
        let p = self.0.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(&p, vec![1u8; bytes]).unwrap();
        aged(&p, days);
        p
    }
}
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn aged(p: &Path, days: u64) {
    use std::os::windows::fs::{FileTimesExt, OpenOptionsExt};
    let t = std::time::SystemTime::now() - Duration::from_secs(days * 86400 + 60);
    // FILE_FLAG_BACKUP_SEMANTICS opens a folder too
    fs::OpenOptions::new().write(true).custom_flags(0x0200_0000).open(p).unwrap().set_times(fs::FileTimes::new().set_created(t).set_modified(t).set_accessed(t)).unwrap();
}

fn link(at: &Path, to: &Path) {
    assert!(std::process::Command::new("cmd").args(["/c", "mklink", "/J"]).arg(at.components().collect::<PathBuf>()).arg(to).output().unwrap().status.success());
}

#[test]
fn junctions_and_everything_under_them_are_linked() {
    let d = env::temp_dir().join(format!("smooth-clean-linked-{}", std::process::id()));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(d.join("real/sub")).unwrap();
    let link = d.join("link");
    assert!(std::process::Command::new("cmd").args(["/c", "mklink", "/J"]).arg(&link).arg(d.join("real")).output().unwrap().status.success());
    assert!(!linked(&d.join("real/sub")) && !linked(&d.join("missing")));
    assert!(linked(&link) && linked(&link.join("sub")));
    fs::remove_dir(&link).unwrap(); // the junction itself, never its target
    assert!(d.join("real/sub").is_dir());
    let _ = fs::remove_dir_all(&d);
}

#[test]
fn only_whole_old_entries_are_leftovers() {
    let d = Dir::new("old");
    d.file("a.tmp", 10, 5);
    d.file("new.tmp", 10, 0);
    d.file("mixed/old.txt", 10, 5);
    d.file("mixed/new.txt", 10, 0);
    d.file("done/x.txt", 10, 5);
    for p in ["mixed", "done"] {
        aged(&d.0.join(p), 5);
    }
    let mut got: Vec<_> = leftovers_of(&d.0, Duration::from_secs(2 * 86400)).iter().map(|p| p.file_name().unwrap().to_string_lossy().into_owned()).collect();
    got.sort();
    assert_eq!(got, ["a.tmp", "done"]);
    assert!(age() >= Duration::from_secs(2 * 86400));
}

#[test]
fn a_link_goes_and_what_it_points_at_stays() {
    let d = Dir::new("through");
    let kept = d.file("outside/kept.txt", 100, 0);
    fs::create_dir_all(d.0.join("cache/sub")).unwrap();
    link(&d.0.join("cache/link"), &d.0.join("outside"));
    link(&d.0.join("cache/sub/link"), &d.0.join("outside"));
    assert_eq!(size_of(&d.0.join("cache")), 0);
    wipe(&d.0.join("cache"));
    assert_eq!(fs::read_dir(d.0.join("cache")).unwrap().count(), 0);
    assert!(kept.is_file());
}

#[test]
fn a_file_in_use_does_not_save_the_others() {
    use std::os::windows::fs::OpenOptionsExt;
    let d = Dir::new("busy");
    let held = d.file("c/b.bin", 10, 0);
    d.file("c/a.bin", 10, 0);
    d.file("c/z/z.bin", 10, 0);
    let open = fs::OpenOptions::new().read(true).share_mode(1).open(&held).unwrap();
    wipe(&d.0);
    assert!(held.is_file() && !d.0.join("c/a.bin").exists() && !d.0.join("c/z").exists());
    drop(open);
}

#[test]
fn the_walk_finds_forgotten_things_and_leaves_programs_alone() {
    let d = Dir::new("walk");
    let film = d.file("Videos/holiday.mkv", 100, 200);
    let setup = d.file("Downloads/setup.exe", 50, 100);
    for (rel, days) in [("Videos/new.mkv", 10), ("Games/G/game.exe", 200), ("Games/G/intro.mp4", 200), ("Games/G/data/pack.zip", 200), ("Downloads/new.zip", 10),
        ("OneDrive/old.zip", 300), ("AppData/old.zip", 300), (".tool/old.zip", 300), ("Documents/thesis.docx", 900)] {
        d.file(rel, 100, days);
    }
    for (project, mark, days) in [("p1/target", "p1/Cargo.toml", 60), ("p2/target", "p2/Cargo.toml", 1), ("p3/node_modules", "p3/package.json", 60), ("p4/target", "p4/readme.txt", 60)] {
        d.file(mark, 1, 60);
        d.file(&format!("{project}/x/lib"), 1, days);
        aged(&d.0.join(project).join("x"), 60);
        aged(&d.0.join(project), 60);
    }
    let (home, down) = (d.0.as_path(), d.0.join("Downloads"));
    for _ in 0..2 { // looking is not using
        let mut f = Found::default();
        walk(home, &[home, &down], &down, 100, 9, &mut f);
        let mut files: Vec<_> = f.files.into_iter().map(|x| x.1).collect();
        files.sort();
        assert_eq!(files, [setup.clone(), film.clone()]);
        assert_eq!((f.target, f.node), (vec![home.join("p1/target")], vec![home.join("p3/node_modules")]));
    }
    assert!(still(&home.join("p1/target")) && !still(&home.join("p2/target")) && !still(&home.join("p4/target")) && !still(home));
}

#[test]
fn places_are_full_paths_inside_the_users_folders() {
    let all = places(|k| Some(PathBuf::from(r"C:\u").join(k)));
    assert!(all.len() > 10 && all.iter().flat_map(|i| &i.paths).all(|p| p.starts_with(r"C:\u") && p.components().count() > 2));
    // a missing or odd variable never becomes a path in the current folder
    assert!(places(|_| None).iter().all(|i| i.paths.is_empty()));
    assert!(places(|_| Some("".into())).iter().chain(&places(|_| Some("x".into()))).all(|i| i.paths.is_empty()));
}

fn item(id: &str, kind: Kind, how: How) -> Item {
    Item { id: id.into(), kind, how, name: id.into(), note: String::new(), paths: vec![], bytes: Some(CRUMBS), apps: &[] }
}

#[test]
fn only_leftovers_are_picked_from_the_start() {
    let mut s = State { busy: None, said: None, note: String::new(), found: Some(vec![item("a", Kind::Junk, How::Old), item("w", Kind::Junk, How::Windows("temp")), item("b", Kind::Cache, How::Wipe), item("c", Kind::Own, How::Recycle)]) };
    let ids = |s: &State| s.chosen().into_iter().map(|i| i.id).collect::<Vec<_>>();
    assert_eq!(ids(&s), ["a"]);
    s.said = Some([("a".to_string(), false), ("c".to_string(), true)].into());
    assert_eq!(ids(&s), ["c"]);
    let rows = rows_of(&s, (1 << 30, 1 << 40));
    assert_eq!(rows.iter().filter(|r| matches!(r, Row::Hint(i, _) if matches!(i.as_ref(), Row::Optional(..)))).count(), 4);
    s.busy = Some("x");
    assert!(!rows_of(&s, (0, 0)).iter().any(|r| matches!(r, Row::Item(..) | Row::Hint(..))), "nothing to click while it works");
}

#[test]
fn the_bin_is_emptied_before_anything_goes_into_it() {
    let list = in_order(vec![item("w", Kind::Junk, How::Windows("temp")), item("f", Kind::Own, How::Recycle), item("bin", Kind::Own, How::Bin)]);
    assert_eq!(list.iter().map(|i| i.id.as_str()).collect::<Vec<_>>(), ["bin", "f", "w"]);
}

#[test]
fn a_file_that_does_not_fit_the_bin_is_left_alone() {
    assert!(room_for(10 << 20, 80 << 20, 100, Some(0)) && room_for(1, 0, 1, None));
    assert!(!room_for(30 << 20, 80 << 20, 100, Some(0)), "older files would be let go");
    assert!(!room_for(1, 0, 100, Some(1)), "a bin that is switched off");
    assert!(!fits(Path::new(r"\\server\share\a.zip")) && !fits(Path::new("a")));
}

#[test]
fn the_helper_takes_words_and_no_paths() {
    for bad in [&[][..], &["C:\\"], &["temp", "C:\\Users"], &["Temp "], &["bin"]] {
        assert_eq!(run_cli(&bad.iter().map(|s| s.to_string()).collect::<Vec<_>>()), 2, "{bad:?}");
    }
}

#[test]
#[ignore] // only looks, but at the real folders: takes as long as they are large
fn live_look() {
    let t = std::time::Instant::now();
    for i in look_now() {
        println!("{:?} {:?} {} | {:?} | {}", i.kind, i.how, i.name, i.bytes.map(human), i.note);
    }
    println!("{:?}", t.elapsed());
}

#[test]
#[ignore] // leaves a small file in the Recycle Bin
fn live_recycle() {
    let d = Dir::new("bin");
    let f = d.file("smooth clean test.txt", 10, 0);
    assert!(recycle(&f) && !f.exists());
}
