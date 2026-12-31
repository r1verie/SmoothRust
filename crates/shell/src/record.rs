//! Pictures and recordings of the screen. The work is done by `wintools::record` in a process of its own; here it is started, told to
//! pause and to stop, and what it made is offered in the pill.
use crate::app::{App, Tick};
use crate::jobs::{Copied, Link, Msg};
use crate::views::topic;
use smooth_compose::Bitmap;
use smooth_core::i18n::own;
use smooth_core::stash::{Picture, StashKind};
use smooth_platform::image::Pixels;
use smooth_platform::{apps, clipboard, image, util};
use std::io::{BufRead, BufReader, Write};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::time::{Duration, Instant};

pub const FLAG: &str = "--record";

/// A recording that runs.
#[derive(Clone, Debug, PartialEq)]
pub struct Rec {
    pub stage: Stage,
    /// How long it was when it was last paused, and since when it goes on.
    before: Duration,
    since: Instant,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    /// Nothing is recorded yet: the user is choosing, or the encoder gets ready.
    Starting,
    Running,
    Paused,
    /// The file is being finished.
    Saving,
}
impl Rec {
    pub fn new(stage: Stage, before: Duration) -> Rec {
        Rec { stage, before, since: Instant::now() }
    }
    pub fn time(&self) -> Duration {
        self.before + if self.stage == Stage::Running { self.since.elapsed() } else { Duration::ZERO }
    }
    fn go(&mut self, stage: Stage) {
        *self = Rec::new(stage, self.time());
    }
}

/// What the recorder says.
#[derive(Debug, PartialEq)]
pub enum News {
    /// An area was chosen, to be recorded.
    Filming,
    Started,
    /// A picture was taken: its file.
    Shot(String),
    Cancelled,
    Failed(String),
    Done(Film),
}
#[derive(Debug, Default, PartialEq)]
pub struct Film {
    pub path: String,
    pub size: (u32, u32),
    /// The microphone was wanted and could not be had.
    pub no_mic: bool,
    /// Why it ended, when nobody stopped it.
    pub why: String,
}
fn read(line: &str) -> Option<News> {
    let mut p = line.trim_end_matches(['\r', '\n']).split('\t');
    let mut next = || p.next().unwrap_or("");
    Some(match next() {
        "started" => News::Started,
        "filming" => News::Filming,
        "shot" => News::Shot(next().into()),
        "cancelled" => News::Cancelled,
        "failed" => News::Failed(next().into()),
        "done" => News::Done(Film { path: next().into(), size: (next().parse().ok()?, next().parse().ok()?), no_mic: next() == "1", why: next().into() }),
        _ => return None,
    })
}

/// Where they go: the recordings and the pictures, beside those of Windows' own tool.
fn folders() -> [PathBuf; 2] {
    use windows::Win32::UI::Shell::{FOLDERID_Pictures, FOLDERID_Screenshots, FOLDERID_Videos, SHGetKnownFolderPath, KF_FLAG_DEFAULT};
    let known = |id| unsafe { SHGetKnownFolderPath(&id, KF_FLAG_DEFAULT, None) }.ok().map(|p| PathBuf::from(util::take(p)));
    let shots = known(FOLDERID_Screenshots).or_else(|| Some(known(FOLDERID_Pictures)?.join("Screenshots")));
    [known(FOLDERID_Videos).unwrap_or_else(util::data_dir).join("Screen Recordings"), shots.unwrap_or_else(|| util::data_dir().join("Screenshots"))]
}

/// Be the recorder: what follows `--record`.
pub fn be(args: &[String]) {
    let on = |i: usize| args.get(i).is_some_and(|a| a == "1");
    let [films, pictures] = folders();
    let to = |i: usize, usual| args.get(i).map_or(usual, PathBuf::from);
    let want = wintools::record::Want {
        choose: on(0),
        sixty: on(1),
        computer: on(2),
        mic: on(3),
        picture: on(4),
        film: on(5),
        wait: Duration::from_millis(args.get(6).and_then(|a| a.parse().ok()).unwrap_or(0)),
        films: to(7, films),
        pictures: to(8, pictures),
    };
    wintools::record::run(&want, |path, w, h, bgra| smooth_platform::image::save_png(path, &Pixels { w, h, bgra }).map_err(|e| e.message()));
}

fn start(link: &Link, args: &[&str]) -> Option<(u32, ChildStdin)> {
    static NEXT: AtomicU32 = AtomicU32::new(1);
    let id = NEXT.fetch_add(1, Relaxed);
    const NO_CONSOLE: u32 = 0x0800_0000;
    let exe = std::env::current_exe().ok()?;
    let mut child = Command::new(exe).arg(FLAG).args(args).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).creation_flags(NO_CONSOLE).spawn().ok()?;
    let (to, from) = (child.stdin.take()?, child.stdout.take()?);
    let link = link.clone();
    util::thread("recorder", move || {
        let mut ended = false;
        for news in BufReader::new(from).lines().map_while(Result::ok).filter_map(|l| read(&l)) {
            ended |= !matches!(news, News::Started | News::Filming);
            let small = match &news {
                News::Shot(path) => {
                    shot(&link, path);
                    None
                }
                News::Done(f) => apps::preview(&f.path, crate::jobs::BIG as i32),
                _ => None,
            };
            link.send(Msg::Recorder(id, news, small));
        }
        if !ended {
            link.send(Msg::Recorder(id, News::Failed(String::new()), None));
        }
        let _ = child.wait();
    });
    Some((id, to))
}
/// Copies the new picture, and makes it ready for the pill.
fn shot(link: &Link, path: &str) {
    let c = std::fs::read(path).ok().and_then(|png| {
        clipboard::write(link.host, &clipboard::Clip::Png(png.clone()));
        crate::jobs::keep_picture(&image::decode(&png, 0).ok()?, Some(&png), true)
    });
    let name = Path::new(path).file_name().unwrap_or_default().to_string_lossy().into_owned();
    link.send(Msg::Snipped(c, name));
}

impl App {
    /// Begin, or end what runs.
    pub fn record_screen(&mut self, area: bool) {
        if self.st.rec.is_some() {
            return self.record_stop();
        }
        if area {
            return self.select(false, false);
        }
        // Our own panel should not be in the picture.
        self.close(true);
        if self.run.hands_off {
            return;
        }
        let Some((id, to)) = self.start_recorder(false, false, false) else { return self.say(own("The recording did not start"), "") };
        (self.recorder_id, self.recorder) = (id, Some(to));
        self.st.rec = Some(Rec::new(Stage::Starting, Duration::ZERO));
        self.rec_changed();
    }
    fn start_recorder(&self, area: bool, picture: bool, wait: bool) -> Option<(u32, ChildStdin)> {
        let r = &self.st.cfg.record;
        let on = |b| if b { "1" } else { "0" };
        // One recording at a time, but pictures can be taken meanwhile.
        let film = self.st.rec.is_none();
        start(&self.link, &[on(area), on(r.fps > 30), on(r.sound), on(r.microphone), on(picture), on(film), if wait { "350" } else { "0" }])
    }
    /// Take a picture of the screen. `panel`: it was asked for in a panel of ours, which should not be in it.
    pub fn snip(&mut self, panel: bool) {
        if self.st.cfg.general.snip_key {
            self.select(true, panel);
        } else if self.st.permanent.active {
            // The one of Windows needs Explorer.
            self.close(false);
            self.later(Tick::Snip, if panel { 350 } else { 1 });
        } else {
            self.close(false);
            util::thread("open", move || {
                std::thread::sleep(Duration::from_millis(if panel { 350 } else { 0 }));
                util::open("ms-screenclip:");
            });
        }
    }
    /// Let the user choose a picture or a film, or stop asking.
    fn select(&mut self, picture: bool, panel: bool) {
        if self.selector.take().is_some() || self.run.hands_off {
            return;
        }
        // Something open when the keys are pressed may be just what the picture is of.
        if panel || !picture {
            self.close(!panel);
        }
        self.selector = self.start_recorder(true, picture, panel);
        if self.selector.is_none() {
            self.say(own("The snipping tool did not start"), "");
        }
    }
    pub fn snipped(&mut self, c: Option<Copied>, name: &str) {
        let shown = c.is_some() && self.st.cfg.feeds.clipboard && self.st.cfg.alerts.shots && !self.game;
        if let Some(c) = c {
            self.copied(c);
        }
        if !shown {
            self.say(own("Screenshot saved and copied"), name);
        }
    }
    fn tell(&mut self, what: &str) {
        if let Some(to) = &mut self.recorder {
            let _ = writeln!(to, "{what}").and_then(|()| to.flush());
        }
    }
    pub fn record_pause(&mut self) {
        let Some(r) = &mut self.st.rec else { return };
        let what = match r.stage {
            Stage::Running => {
                r.go(Stage::Paused);
                "pause"
            }
            Stage::Paused => {
                r.go(Stage::Running);
                "go"
            }
            _ => return,
        };
        self.tell(what);
        self.rec_changed();
    }
    pub fn record_stop(&mut self) {
        let Some(r) = &mut self.st.rec else { return };
        if r.stage != Stage::Saving {
            r.go(Stage::Saving);
        }
        self.tell("stop");
        // That says so too, should the line have been lost.
        self.recorder = None;
        self.rec_changed();
    }
    fn rec_changed(&mut self) {
        smooth_platform::keys::RECORDING.store(self.st.rec.is_some(), std::sync::atomic::Ordering::Relaxed);
        self.cancel(Tick::Second);
        self.dirty |= topic::TIMER | topic::PILL | topic::NOTES;
    }
    pub fn recorder_says(&mut self, id: u32, news: News, small: Option<Pixels>) {
        if let Some((_, to)) = self.selector.take_if(|s| s.0 == id) {
            match news {
                News::Filming => {
                    (self.recorder_id, self.recorder) = (id, Some(to));
                    self.st.rec = Some(Rec::new(Stage::Starting, Duration::ZERO));
                    self.rec_changed();
                }
                News::Failed(why) => self.say(own("The snipping tool failed"), &why),
                _ => {}
            }
            return;
        }
        // One that was sent away has nothing more to say.
        if id != self.recorder_id || news == News::Filming {
            return;
        }
        if news == News::Started {
            // Not once more, when it had to begin again without the graphics card, and not after it was told to stop.
            if let Some(r) = self.st.rec.as_mut().filter(|r| matches!(r.stage, Stage::Starting | Stage::Running)) {
                *r = Rec::new(Stage::Running, Duration::ZERO);
            }
            return self.rec_changed();
        }
        self.st.rec = None;
        self.recorder = None;
        self.rec_changed();
        match news {
            News::Failed(why) => self.say(own("The recording failed"), &why),
            News::Done(f) => self.recorded_film(f, small),
            _ => {}
        }
    }
    pub fn film_delete(&mut self, id: u64) {
        let Some(StashKind::Files(f)) = self.st.stash.get(id).filter(|i| i.film()).map(|i| &i.kind) else { return };
        let (Some(path), link) = (f.first().map(PathBuf::from), self.link.clone()) else { return };
        util::thread("film", move || {
            // One that is gone already only has to leave the list.
            let gone = !path.exists() || recycle(&path).is_ok() && !path.exists();
            link.send(Msg::FilmGone(id, gone));
        });
    }
    pub fn film_gone(&mut self, id: u64, gone: bool) {
        if !gone {
            return self.say(own("The video is still there"), own("Windows could not delete it. It may be open somewhere"));
        }
        let gone = self.st.stash.remove(id);
        self.forget_pictures(gone);
    }
    fn recorded_film(&mut self, f: Film, small: Option<Pixels>) {
        let name = Path::new(&f.path).file_name().unwrap_or_default().to_string_lossy().into_owned();
        let id = self.st.cfg.feeds.clipboard.then(|| {
            let bytes = std::fs::metadata(&f.path).map_or(0, |m| m.len());
            self.keep_film(StashKind::Files(vec![f.path.clone()]), Picture { w: f.size.0, h: f.size.1, bytes, shot: false })
        });
        if !f.why.is_empty() {
            return self.say(own("The recording ended early, it is saved"), &f.why);
        }
        if f.no_mic {
            return self.say(own("Saved without the microphone"), own("There is none, or Windows keeps it closed"));
        }
        match (id.flatten(), small) {
            (Some(id), Some(p)) if self.st.cfg.alerts.shots && !self.game => {
                self.st.icons.borrow_mut().insert(format!("{}{}", crate::icons::BIG, f.path), Some(Bitmap::new(p.w, p.h, p.bgra)));
                self.offer_film(id);
            }
            _ => self.say(own("Recording saved"), &name),
        }
    }
}

/// To the Recycle Bin. Windows asks first if it would be deleted for good.
fn recycle(path: &Path) -> windows::core::Result<()> {
    use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL};
    use windows::Win32::UI::Shell::{FileOperation, IFileOperation, IShellItem, SHCreateItemFromParsingName, FOFX_EARLYFAILURE, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT, FOF_WANTNUKEWARNING};
    unsafe {
        let op: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL)?;
        op.SetOperationFlags(FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_WANTNUKEWARNING | FOF_SILENT | FOF_NOERRORUI | FOFX_EARLYFAILURE)?;
        let item: IShellItem = SHCreateItemFromParsingName(&windows::core::HSTRING::from(path), None)?;
        op.DeleteItem(&item, None)?;
        op.PerformOperations()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_the_snipping_tool_says_is_understood() {
        assert_eq!(read("filming\r\n"), Some(News::Filming));
        assert_eq!(read(r"shot	C:\Pictures\Screenshot 1.png"), Some(News::Shot(r"C:\Pictures\Screenshot 1.png".into())));
        let [films, pictures] = folders();
        assert!(films.is_absolute() && pictures.is_absolute() && films != pictures);
    }

    /// Leaves an empty file in the Recycle Bin. By hand.
    #[test]
    #[ignore]
    fn a_film_goes_to_the_bin() {
        let dir = std::env::temp_dir().join(format!("smooth-film-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (a, b) = (dir.join("Recording test.mp4"), dir.join("Recording other.mp4"));
        std::fs::write(&a, b"").unwrap();
        std::fs::write(&b, b"").unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        let (one, held) = (a.clone(), b.clone());
        util::thread("film", move || {
            let first = recycle(&one).is_ok();
            // One that is in use stays.
            let open = std::os::windows::fs::OpenOptionsExt::share_mode(std::fs::OpenOptions::new().read(true), 0).open(&held).unwrap();
            let second = recycle(&held).is_ok() && !held.exists();
            drop(open);
            tx.send((first, second)).unwrap();
        });
        assert_eq!(rx.recv_timeout(Duration::from_secs(20)).unwrap(), (true, false));
        assert!(!a.exists() && b.exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }
    #[test]
    fn what_the_recorder_says() {
        assert_eq!(read("started\r\n"), Some(News::Started));
        assert_eq!(read("cancelled"), Some(News::Cancelled));
        assert_eq!(read("failed\tThe disk is full."), Some(News::Failed("The disk is full.".into())));
        let film = |no_mic, why: &str| News::Done(Film { path: r"D:\Films\Recording 1.mp4".into(), size: (1920, 1080), no_mic, why: why.into() });
        assert_eq!(read("done\tD:\\Films\\Recording 1.mp4\t1920\t1080\t0\t"), Some(film(false, "")));
        assert_eq!(read("done\tD:\\Films\\Recording 1.mp4\t1920\t1080\t1\tfull"), Some(film(true, "full")));
        assert_eq!(read("something else"), None);
    }
    #[test]
    fn a_pause_does_not_count() {
        let mut r = Rec::new(Stage::Running, Duration::from_secs(5));
        r.go(Stage::Paused);
        let held = r.time();
        assert!(held >= Duration::from_secs(5) && held < Duration::from_secs(6));
        std::thread::sleep(Duration::from_millis(30));
        assert_eq!(r.time(), held);
        r.go(Stage::Running);
        std::thread::sleep(Duration::from_millis(5));
        assert!(r.time() > held);
        r.go(Stage::Saving);
        let end = r.time();
        std::thread::sleep(Duration::from_millis(5));
        assert_eq!(r.time(), end);
    }
}
