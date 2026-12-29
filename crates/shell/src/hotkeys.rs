//! Shortcuts the user makes: which keys can be one, and what it opens.
use crate::app::App;
use crate::acts::At;
use crate::state::*;
use crate::views::topic;
use smooth_core::config::OwnKey;
use smooth_core::i18n::own;
use smooth_platform::keys;
use std::sync::atomic::Ordering::Relaxed;
use winrust_common::shortcuts::{Shortcut, MOD_ALT, MOD_CONTROL, MOD_SHIFT, MOD_WIN};

/// A shortcut being chosen.
#[derive(Clone, Debug, PartialEq)]
pub struct Recording {
    pub open: String,
    /// Why the last one was not taken.
    pub problem: &'static str,
}

const FEW: &str = "Use two of Ctrl, Alt and Shift, or the Windows key";
const WINDOWS: &str = "Windows or Smooth Desktop uses these keys";
const OTHER: &str = "Another program uses these keys";
const DOUBLE: &str = "Another shortcut of yours has these keys";
const FULL: &str = "There is no room for more shortcuts";

/// Why these keys cannot be a shortcut, as far as that is known without asking Windows.
fn refused(s: Shortcut) -> Option<&'static str> {
    const fn c(b: u8) -> u32 {
        b as u32
    }
    let k = s.vk;
    let digit = (0x30..=0x39).contains(&k);
    let arrow = (0x25..=0x28).contains(&k);
    let any = |list: &[u8]| list.iter().any(|b| c(*b) == k);
    const TAB: u32 = 0x09;
    const ENTER: u32 = 0x0D;
    const ESC: u32 = 0x1B;
    const SPACE: u32 = 0x20;
    const DEL: u32 = 0x2E;
    const PRINT: u32 = 0x2C;
    const F4: u32 = 0x73;
    let function = (0x70..=0x87).contains(&k);
    let taken = if s.mods & MOD_WIN != 0 {
        match s.mods & !MOD_WIN {
            // Nearly everything; J, Y and most of the function keys are left.
            0 => digit || arrow || (0x41..=0x5A).contains(&k) && !any(b"JY") || matches!(k, TAB | ENTER | ESC | SPACE | PRINT | 0x13 | 0x24 | 0x6B | 0x6D | 0x70 | 0xBA..=0xC0 | 0xDE),
            MOD_SHIFT => digit || arrow || any(b"SMRVTC") || k == SPACE,
            MOD_CONTROL => digit || arrow || any(b"CDFNOQSV") || matches!(k, ENTER | SPACE | F4),
            MOD_ALT => digit || arrow || any(b"BDGKMR") || k == PRINT,
            x if x == MOD_CONTROL | MOD_SHIFT => any(b"B") || digit,
            _ => false,
        }
    } else {
        let two = (s.mods & (MOD_ALT | MOD_CONTROL | MOD_SHIFT)).count_ones() > 1;
        let alone = function && (k >= 0x7C || s.mods & (MOD_ALT | MOD_CONTROL) != 0);
        if s.is_none() || !two && !alone {
            return Some(FEW);
        }
        // Closing, switching between windows and pages, the task manager, and what only Windows can answer.
        matches!(k, TAB | ESC | F4) || k == DEL && s.mods & (MOD_ALT | MOD_CONTROL) == MOD_ALT | MOD_CONTROL
    };
    taken.then_some(WINDOWS)
}
/// Whether another program has asked Windows for these keys.
fn elsewhere(s: Shortcut) -> bool {
    use windows::Win32::UI::Input::KeyboardAndMouse::{RegisterHotKey, UnregisterHotKey, HOT_KEY_MODIFIERS};
    const ID: i32 = 0x5344;
    unsafe {
        let free = RegisterHotKey(None, ID, HOT_KEY_MODIFIERS(s.mods), s.vk).is_ok();
        if free {
            let _ = UnregisterHotKey(None, ID);
        }
        !free
    }
}
/// What is wrong with these keys for `open`. `None` = they can be used.
fn problem(list: &[OwnKey], open: &str, s: Shortcut) -> Option<&'static str> {
    let name = s.format();
    refused(s).or_else(|| {
        let others = || list.iter().filter(|k| k.open != open);
        if others().any(|k| k.keys == name) {
            Some(DOUBLE)
        } else {
            (others().count() >= keys::OWN_MAX).then_some(FULL)
        }
    })
}
/// How the keyboard hook knows them.
pub fn codes(list: &[OwnKey]) -> Vec<u32> {
    list.iter().filter_map(|k| Shortcut::parse(&k.keys, true)).filter(|s| refused(*s).is_none()).map(Shortcut::pack).collect()
}
fn is_path(open: &str) -> bool {
    open.contains(":\\") || open.starts_with("\\\\")
}
/// A name for what a shortcut opens.
pub fn name(st: &State, open: &str) -> String {
    if st.app(open).is_some() || !is_path(open) {
        return st.app_name(open);
    }
    let last = std::path::Path::new(open).file_name().map(|n| n.to_string_lossy().into_owned());
    last.unwrap_or_else(|| open.into())
}

impl App {
    /// Let the user press the keys that are to open this.
    pub fn record(&mut self, open: String) {
        let page = What::Settings(Page::Keys);
        if self.panel() != Some(&page) {
            self.open(page, Some(self.here()), None);
        }
        self.st.recording = Some(Recording { open, problem: "" });
        self.recording_changed();
    }
    pub fn stop_recording(&mut self) {
        if self.st.recording.take().is_some() {
            self.recording_changed();
        }
    }
    fn recording_changed(&mut self) {
        keys::RECORD.store(self.st.recording.is_some(), Relaxed);
        self.take_keys();
        self.dirty |= topic::VIEW;
    }
    pub fn recorded(&mut self, code: u32) {
        let Some(r) = self.st.recording.clone() else { return };
        if code == 0 {
            return self.stop_recording();
        }
        let s = Shortcut::unpack(code);
        let same = self.st.cfg.keys.own.iter().any(|k| k.open == r.open && k.keys == s.format());
        let wrong = problem(&self.st.cfg.keys.own, &r.open, s).or_else(|| (!same && elsewhere(s)).then_some(OTHER));
        if let Some(problem) = wrong {
            self.st.recording = Some(Recording { problem, ..r });
            crate::uia::announce(self, own(problem));
            self.dirty |= topic::VIEW;
            return;
        }
        self.stop_recording();
        self.set(move |c| {
            let new = OwnKey { keys: s.format(), open: r.open };
            match c.keys.own.iter_mut().find(|k| k.open == new.open) {
                Some(k) => *k = new,
                None => c.keys.own.push(new),
            }
        });
    }
    /// One of them was pressed.
    pub fn own_key(&mut self, code: u32, at: At) {
        let name = Shortcut::unpack(code).format();
        let Some(open) = self.st.cfg.keys.own.iter().find(|k| k.keys == name).map(|k| k.open.clone()) else { return };
        let program = !is_path(&open) || self.st.app(&open).is_some() || open.to_lowercase().ends_with(".exe");
        self.act(if program { Act::App(open) } else { Act::Url(open) }, at);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn s(t: &str) -> Shortcut {
        Shortcut::parse(t, false).unwrap()
    }
    #[test]
    fn keys_in_use_are_refused() {
        for t in ["T", "F5", "Ctrl+C", "Shift+T", "Alt+T", "Shift+F5"] {
            assert_eq!(refused(s(t)), Some(FEW), "{t}");
        }
        for t in ["Win+E", "Win+1", "Win+V", "Win+Shift+S", "Win+Ctrl+V", "Win+L", "Alt+F4", "Ctrl+Shift+Esc", "Ctrl+Alt+Delete", "Alt+Shift+Tab", "Win+Up", "Win+."] {
            assert_eq!(refused(s(t)), Some(WINDOWS), "{t}");
        }
        for t in ["Ctrl+Alt+T", "Ctrl+Shift+Space", "Alt+Shift+1", "Win+J", "Win+Shift+E", "Win+Ctrl+T", "Ctrl+F9", "F13", "Win+F5"] {
            assert_eq!(refused(s(t)), None, "{t}");
        }
    }
    #[test]
    fn each_has_its_own_keys() {
        let list = [OwnKey { keys: "Ctrl+Alt+T".into(), open: "a".into() }];
        assert_eq!(problem(&list, "b", s("Ctrl+Alt+T")), Some(DOUBLE));
        assert_eq!(problem(&list, "a", s("Ctrl+Alt+T")), None);
        let many: Vec<_> = (0..keys::OWN_MAX).map(|i| OwnKey { keys: format!("{i}"), open: format!("{i}") }).collect();
        assert_eq!(problem(&many, "new", s("Ctrl+Alt+T")), Some(FULL));
        assert_eq!(problem(&many, "3", s("Ctrl+Alt+T")), None, "it only changes");
    }
    #[test]
    fn what_was_written_by_hand() {
        let of = |t: &str| codes(&[OwnKey { keys: t.into(), open: "a".into() }]);
        assert_eq!(of("ctrl+alt+t"), [3 << 16 | 0x54]);
        assert!(of("nonsense").is_empty() && of("Win+L").is_empty() && of("none").is_empty());
    }
    #[test]
    fn paths_and_apps() {
        assert!(is_path(r"C:\Films") && is_path(r"\\nas\films") && !is_path("SmoothDesktop.Calc") && !is_path("steam:12"));
    }
}
