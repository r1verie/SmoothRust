//! The name of every file on the drives inside this PC, kept in memory and up to date while something holds a `Names`.
//! From WinRust's rust-search: its index, and the reader and watcher it has for ReFS. They need no administrator, no service
//! and no journal, only what the user may read, so they are used for every drive here.
use std::{
    ffi::OsStr,
    fs,
    os::windows::{ffi::OsStrExt, fs::MetadataExt},
    path::{Path, PathBuf},
    ptr,
    sync::{Arc, Mutex, RwLock, atomic::{AtomicBool, Ordering::SeqCst}},
    thread,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE, WAIT_TIMEOUT},
    Storage::FileSystem::{BusTypeUsb, CreateFileW, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING},
    System::{
        IO::DeviceIoControl,
        Ioctl::{IOCTL_STORAGE_QUERY_PROPERTY, STORAGE_DEVICE_DESCRIPTOR, STORAGE_PROPERTY_QUERY},
        Threading::{CreateEventW, GetCurrentThread, INFINITE, SetEvent, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL, WaitForSingleObject},
    },
};

mod find;
mod index;
mod snapshot;
mod tracker;
mod walk;
mod watch;
use find::best;
pub use find::Found;
use index::Index;
use tracker::Tracker;
use watch::{DirWatch, WatchEvent};

/// Changes are taken together: a program that writes a thousand files wakes this once, not a thousand times.
const GATHER: Duration = Duration::from_secs(1);
/// After a start the names of last time answer. Reading the drives waits until the other programs have started.
const LATER: Duration = Duration::from_secs(90);
/// When changes were missed the drive is read again, but not while they go on, and not all the time.
const SETTLE: Duration = Duration::from_secs(60);
const APART: Duration = Duration::from_secs(20 * 60);

/// Says to every thread at once that it is over.
struct Stop(HANDLE, AtomicBool);
unsafe impl Send for Stop {}
unsafe impl Sync for Stop {}
impl Stop {
    fn new() -> Option<Self> {
        let event = unsafe { CreateEventW(ptr::null(), 1, 0, ptr::null()) };
        (!event.is_null()).then(|| Self(event, AtomicBool::new(false)))
    }
    fn on(&self) -> bool {
        self.1.load(SeqCst)
    }
    /// Whether it was said within this time.
    fn within(&self, time: Duration) -> bool {
        unsafe { WaitForSingleObject(self.0, time.as_millis() as u32) != WAIT_TIMEOUT }
    }
}
impl Drop for Stop {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.0) };
    }
}

struct Volume {
    letter: char,
    /// None until its names are known.
    names: RwLock<Option<Index>>,
}

static VOLUMES: RwLock<Vec<Arc<Volume>>> = RwLock::new(vec![]);

/// The names are kept for as long as this is there.
pub struct Names(Arc<Stop>);

impl Names {
    /// `dir` is where the names of last time are, one file for each drive.
    pub fn start(drives: &[char], dir: &Path) -> Option<Self> {
        let stop = Arc::new(Stop::new()?);
        let volumes: Vec<_> = drives.iter().filter(|d| !is_usb(**d)).map(|&letter| Arc::new(Volume { letter, names: RwLock::new(None) })).collect();
        *VOLUMES.write().unwrap_or_else(|e| e.into_inner()) = volumes.clone();
        let (dir, all) = (dir.to_path_buf(), stop.clone());
        // One drive after the other to begin with, then each has a thread that sleeps until something changes.
        let turn = Arc::new(Mutex::new(()));
        for v in volumes {
            let (file, stop, turn) = (file(&dir, v.letter), all.clone(), turn.clone());
            let _ = thread::Builder::new().name(format!("names {}", v.letter)).spawn(move || keep(&v, &file, &stop, &turn));
        }
        Some(Self(stop))
    }
}
impl Drop for Names {
    fn drop(&mut self) {
        self.0.1.store(true, SeqCst);
        unsafe { SetEvent(self.0.0) };
        VOLUMES.write().unwrap_or_else(|e| e.into_inner()).clear();
    }
}

fn file(dir: &Path, letter: char) -> PathBuf {
    dir.join(format!("names-{letter}.idx"))
}
/// Remove what was written for the next start.
pub fn forget(dir: &Path) {
    for letter in 'A'..='Z' {
        let _ = fs::remove_file(file(dir, letter));
    }
}

/// How many names are known, once every drive has been read.
pub fn count() -> Option<usize> {
    let volumes = VOLUMES.read().unwrap_or_else(|e| e.into_inner()).clone();
    (!volumes.is_empty()).then_some(())?;
    volumes.iter().map(|v| v.names.read().unwrap_or_else(|e| e.into_inner()).as_ref().map(Index::len)).sum()
}

/// The best answers to `query`, or None while the names are not all known. `rank` says how well a lowercase name that has
/// every word answers, 0 is best; None leaves it out. What is in `home` comes before the rest.
pub fn find(query: &str, home: &str, max: usize, rank: impl Fn(&str) -> Option<u8> + Sync) -> Option<Vec<Found>> {
    let volumes = VOLUMES.read().unwrap_or_else(|e| e.into_inner()).clone();
    if volumes.is_empty() {
        return None;
    }
    let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
    let mut hits = vec![];
    for v in &volumes {
        hits.extend(best(v.names.read().unwrap_or_else(|e| e.into_inner()).as_ref()?, v.letter, &words, home, &rank));
    }
    Some(find::newest(hits, max))
}

/// Every file below `folder` (`C:\dir`, or `C:`) that ends in one of `exts`, or None while the names of its drive are not known.
pub fn below(folder: &str, exts: &[&str]) -> Option<Vec<String>> {
    let letter = folder.chars().next()?.to_ascii_uppercase();
    let v = VOLUMES.read().unwrap_or_else(|e| e.into_inner()).iter().find(|v| v.letter == letter && folder.get(1..2) == Some(":"))?.clone();
    let names = v.names.read().unwrap_or_else(|e| e.into_inner());
    // An empty one is a drive that could not be read.
    find::below(names.as_ref().filter(|i| i.len() > 0)?, letter, &folder[2..], exts)
}

fn keep(v: &Volume, file: &Path, stop: &Stop, turn: &Mutex<()>) {
    unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL) };
    let publish = |i: Index| *v.names.write().unwrap_or_else(|e| e.into_inner()) = Some(i);
    if let Some(i) = fs::read(file).ok().and_then(|b| Index::read_from(&b)) {
        publish(i);
        if stop.within(LATER) {
            return;
        }
    }
    while !stop.on() {
        let read = {
            let _turn = turn.lock().unwrap_or_else(|e| e.into_inner());
            // Listening comes first, so that nothing is missed while the drive is read.
            DirWatch::open_drive(v.letter).ok().and_then(|w| Some((w, walk::scan_drive(v.letter, stop).ok()?)))
        };
        if stop.on() {
            return;
        }
        let Some((mut watch, index)) = read else {
            // A drive that cannot be read, such as a locked one, must not keep the others from answering.
            if v.names.read().unwrap_or_else(|e| e.into_inner()).is_none() {
                publish(Index::default());
            }
            if stop.within(APART) {
                return;
            }
            continue;
        };
        let _ = write(file, &index);
        let mut tracker = Tracker::from_index(&index);
        publish(index);
        follow(v, &mut watch, &mut tracker, stop);
    }
}

/// Written beside it first: a file that is there is whole.
fn write(file: &Path, index: &Index) -> std::io::Result<()> {
    let part = file.with_extension("part");
    let done = fs::File::create(&part).and_then(|f| {
        let mut w = std::io::BufWriter::with_capacity(1 << 20, f);
        index.write_to(&mut w)?;
        std::io::Write::flush(&mut w)
    });
    done.and_then(|_| fs::rename(&part, file)).inspect_err(|_| _ = fs::remove_file(&part))
}

/// Until it is over, or the drive has to be read again.
fn follow(v: &Volume, watch: &mut DirWatch, tracker: &mut Tracker, stop: &Stop) {
    let since = Instant::now();
    let mut again: Option<Instant> = None;
    loop {
        let wait = again.map_or(INFINITE, |t| t.saturating_duration_since(Instant::now()).as_millis() as u32);
        match watch.recv(wait, stop.0) {
            WatchEvent::Stopped | WatchEvent::Timeout => return,
            WatchEvent::Changes(c) => {
                if let Some(i) = v.names.write().unwrap_or_else(|e| e.into_inner()).as_mut() {
                    tracker.apply(i, &c);
                }
            }
            e => {
                again = again.max(Some((since + APART).max(Instant::now() + SETTLE)));
                if matches!(e, WatchEvent::Error) && stop.within(SETTLE) {
                    return;
                }
            }
        }
        if stop.within(GATHER) {
            return;
        }
    }
}

/// Folders of Windows nobody looks into: what is in them is left out, a tenth of the names of a drive.
fn skipped(name: &str) -> bool {
    ["WinSxS", "$Recycle.Bin", "System Volume Information"].iter().any(|s| name.eq_ignore_ascii_case(s))
}

fn wide(path: impl AsRef<OsStr>) -> Vec<u16> {
    path.as_ref().encode_wide().chain([0]).collect()
}

/// A drive that is listened to cannot be ejected. One that cannot be asked is taken for a built-in one.
fn is_usb(letter: char) -> bool {
    unsafe {
        let h = CreateFileW(wide(format!(r"\\.\{letter}:")).as_ptr(), 0, FILE_SHARE_READ | FILE_SHARE_WRITE, ptr::null(), OPEN_EXISTING, 0, ptr::null_mut());
        if h == INVALID_HANDLE_VALUE {
            return false;
        }
        let ask: STORAGE_PROPERTY_QUERY = std::mem::zeroed(); // the descriptor of the device
        let (mut out, mut n) = ([0u64; 128], 0);
        let ok = DeviceIoControl(h, IOCTL_STORAGE_QUERY_PROPERTY, (&raw const ask).cast(), size_of_val(&ask) as u32, out.as_mut_ptr().cast(), size_of_val(&out) as u32, &mut n, ptr::null_mut());
        CloseHandle(h);
        ok != 0 && n as usize >= size_of::<STORAGE_DEVICE_DESCRIPTOR>() && (*out.as_ptr().cast::<STORAGE_DEVICE_DESCRIPTOR>()).BusType == BusTypeUsb
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_names_of_last_time_are_whole_or_not_there() {
        let dir = std::env::temp_dir().join(format!("smooth-names-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let mut i = Index::default();
        i.insert(1, 0, "Docs");
        i.insert(2, 1, "a.txt");
        write(&file(&dir, 'Q'), &i).unwrap();
        let bytes = fs::read(file(&dir, 'Q')).unwrap();
        let back = Index::read_from(&bytes).unwrap();
        assert_eq!((back.len(), back.get(2)), (2, Some((1, "a.txt"))));
        assert!(Index::read_from(&bytes[..bytes.len() - 1]).is_none());
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
        forget(&dir);
        fs::remove_dir(&dir).unwrap();
    }

    #[test]
    fn a_stop_is_heard_at_once() {
        let s = Arc::new(Stop::new().unwrap());
        assert!(!s.within(Duration::from_millis(1)));
        let (t, at) = (s.clone(), Instant::now());
        let waits = thread::spawn(move || t.within(Duration::from_secs(20)));
        unsafe { SetEvent(s.0) };
        assert!(waits.join().unwrap() && at.elapsed() < Duration::from_secs(5));
    }

    /// Reads all drives of this PC.
    #[test]
    #[ignore]
    fn real_drives_answer_and_follow() {
        let dir = std::env::temp_dir().join(format!("smooth-names-real-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let t = Instant::now();
        let names = Names::start(&['C', 'D'], &dir).unwrap();
        while count().is_none() {
            thread::sleep(Duration::from_millis(50));
        }
        println!("{:?} names after {:?}", count(), t.elapsed());
        let home = std::env::var("USERPROFILE").unwrap();
        let ask = |q: &str| find(q, &home, 8, |_| Some(0)).unwrap();
        for q in ["pdf", "smooth", "hosts", "fortnite", "e", "zzqqxx"] {
            let t = Instant::now();
            println!("{q}: {} in {:?}", ask(q).len(), t.elapsed());
        }
        let name = format!("smooth-fresh-{}.txt", std::process::id());
        fs::write(dir.join(&name), "").unwrap();
        let t = Instant::now();
        while ask(&name).is_empty() {
            assert!(t.elapsed() < Duration::from_secs(10));
            thread::sleep(Duration::from_millis(50));
        }
        println!("a new file after {:?}", t.elapsed());
        drop(names);
        assert!(find("pdf", &home, 8, |_| Some(0)).is_none());
        fs::remove_dir_all(dir).unwrap();
    }
}
