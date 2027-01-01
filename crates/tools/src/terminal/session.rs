//! A program and the text it has written so far. The text is read in a thread of its own; the window is told that there is
//! something new, once, and looks when it has time for it.
use super::{Size, colours, keep::Shell, pty::{self, Hear, Pty}};
use crate::gui::*;
use alacritty_terminal::{
    Term,
    event::{Event, EventListener, WindowSize},
    sync::FairMutex,
    term::{ClipboardType, Config},
    vte::ansi::{CursorShape, CursorStyle, Processor, StdSyncHandler},
};
use std::path::Path;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, AtomicUsize, Ordering::*},
    mpsc::{Sender, channel},
};
use std::time::{Duration, Instant};

/// There is something new to be seen. In this and the others `wParam` is the number of the session.
pub const WM_NEWS: u32 = WM_APP + 40;
/// The program has ended; `lParam`: with which number.
pub const WM_ENDED: u32 = WM_APP + 41;
/// It has another name for itself, see `name`.
pub const WM_NAMED: u32 = WM_APP + 42;
/// It wants to put something on the clipboard, see `copied`.
pub const WM_COPIED: u32 = WM_APP + 43;
/// It rang the bell.
pub const WM_RANG: u32 = WM_APP + 44;

/// How many lines that have gone by are kept.
const KEPT: usize = 10_000;

pub struct Ear {
    hwnd: isize,
    number: usize,
    /// The window was told and has not looked yet.
    told: AtomicBool,
    keys: Sender<Vec<u8>>,
    size: AtomicUsize,
    name: Mutex<Option<String>>,
    copied: Mutex<Option<String>>,
}
pub struct Listener(Arc<Ear>);

impl Ear {
    fn post(&self, msg: u32) {
        unsafe { PostMessageW(self.hwnd as HWND, msg, self.number, 0) };
    }
    fn news(&self) {
        if !self.told.swap(true, AcqRel) {
            self.post(WM_NEWS);
        }
    }
}

impl EventListener for Listener {
    fn send_event(&self, event: Event) {
        let ear = &self.0;
        let answer = |s: String| _ = ear.keys.send(s.into_bytes());
        let give = |to: &Mutex<Option<String>>, s: Option<String>, msg| {
            if let Ok(mut t) = to.lock() { *t = s }
            ear.post(msg);
        };
        match event {
            Event::PtyWrite(s) => answer(s),
            Event::Title(s) => give(&ear.name, Some(s), WM_NAMED),
            Event::ResetTitle => give(&ear.name, None, WM_NAMED),
            Event::ClipboardStore(ClipboardType::Clipboard, s) => give(&ear.copied, Some(s), WM_COPIED),
            Event::ColorRequest(i, f) => answer(f(colours::parts(colours::look().numbered(i)))),
            Event::TextAreaSizeRequest(f) => {
                let s = ear.size.load(Relaxed);
                answer(f(WindowSize { num_cols: s as u16, num_lines: (s >> 16) as u16, cell_width: (s >> 32) as u16, cell_height: (s >> 48) as u16 }));
            }
            Event::Bell => ear.post(WM_RANG),
            // What is on the clipboard is nobody's business: a program far away could ask as well.
            _ => {}
        }
    }
}

pub struct Text {
    pub term: Term<Listener>,
    reader: Processor<StdSyncHandler>,
}

pub struct Session {
    pub shell: Shell,
    pub text: Arc<FairMutex<Text>>,
    ear: Arc<Ear>,
    pty: Option<Pty>,
    begun: Instant,
    pub number: usize,
    /// What the program was told its window has.
    size: Size,
    pub over: bool,
}

fn config() -> Config {
    Config { scrolling_history: KEPT, default_cursor_style: CursorStyle { shape: CursorShape::Beam, blinking: true }, ..Config::default() }
}

impl Session {
    /// `cell`: the size of one place in pixels.
    pub fn start(h: HWND, shell: Shell, folder: Option<&Path>, size: Size, cell: (i32, i32), number: usize) -> Session {
        let (keys, typed) = channel();
        let ear = Arc::new(Ear { hwnd: h as isize, number, told: AtomicBool::new(false), keys, size: AtomicUsize::new(0), name: Mutex::new(None), copied: Mutex::new(None) });
        let text = Arc::new(FairMutex::new(Text { term: Term::new(config(), &size, Listener(ear.clone())), reader: Processor::new() }));
        let hear = Hear {
            read: {
                let (text, ear) = (text.clone(), ear.clone());
                move |bytes: &[u8]| {
                    let t = &mut *text.lock();
                    t.reader.advance(&mut t.term, bytes);
                    ear.news();
                }
            },
            ended: {
                let h = h as isize;
                move |code| {
                    std::thread::sleep(Duration::from_millis(60)); // its last words are still on the way
                    unsafe { PostMessageW(h as HWND, WM_ENDED, number, code as isize) };
                }
            },
        };
        let (command, at) = shell.in_folder(folder);
        let pty = pty::start(&command, at.as_deref(), (size.0, size.1), typed, hear);
        let mut s = Session { shell, text, ear, pty: None, begun: Instant::now(), number, size, over: false };
        match pty {
            Ok(p) => s.pty = Some(p),
            Err(e) => s.say(&format!("{} could not be started: {e}", shell.name())),
        }
        s.measured(size, cell);
        s
    }
    fn measured(&self, size: Size, (w, h): (i32, i32)) {
        self.ear.size.store(size.0 & 0xFFFF | (size.1 & 0xFFFF) << 16 | (w as usize & 0xFFFF) << 32 | (h as usize & 0xFFFF) << 48, Relaxed);
    }
    pub fn resize(&mut self, size: Size, cell: (i32, i32)) {
        self.measured(size, cell);
        if std::mem::replace(&mut self.size, size) == size {
            return;
        }
        self.text.lock().term.resize(size);
        if let Some(p) = &self.pty { p.resize((size.0, size.1)) }
    }
    pub fn send(&self, bytes: Vec<u8>) {
        if !self.over && !bytes.is_empty() {
            let _ = self.ear.keys.send(bytes);
        }
    }
    /// The window looks now. Returns when it has to look again although nothing new comes: a program said that it was not
    /// done with the picture yet, and may have forgotten to say that it is.
    pub fn looking(&self) -> Option<Duration> {
        self.ear.told.store(false, Release);
        let t = &mut *self.text.lock();
        let until = t.reader.sync_timeout().sync_timeout()?;
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            t.reader.stop_sync(&mut t.term);
            return None;
        }
        Some(left)
    }
    /// It wrote something since the window looked last.
    pub fn has_news(&self) -> bool {
        self.ear.told.load(Acquire)
    }
    pub fn name(&self) -> Option<String> {
        self.ear.name.lock().ok()?.clone()
    }
    pub fn copied(&self) -> Option<String> {
        self.ear.copied.lock().ok()?.take()
    }
    /// It is over. Does the window stay, so that one can read why?
    pub fn end(&mut self, code: u32) -> bool {
        self.over = true;
        let stays = code != 0 && self.begun.elapsed() < Duration::from_secs(3);
        if stays { self.say(&format!("It ended with the number {code}.")) }
        stays
    }
    fn say(&mut self, what: &str) {
        self.over = true;
        let t = &mut *self.text.lock();
        t.reader.advance(&mut t.term, format!("\r\n\x1b[0m{what}\r\nPress Enter to start it again.\r\n").as_bytes());
        self.ear.news();
    }
}
