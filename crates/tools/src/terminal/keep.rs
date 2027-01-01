//! What is kept from one window to the next: the size of the text, and what a new window starts with.
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Shell {
    PowerShell,
    Cmd,
}

impl Shell {
    pub fn parse(s: &str) -> Option<Shell> {
        match s.to_ascii_lowercase().as_str() {
            "powershell" => Some(Shell::PowerShell),
            "cmd" => Some(Shell::Cmd),
            _ => None,
        }
    }
    pub fn word(self) -> &'static str {
        match self { Shell::PowerShell => "powershell", Shell::Cmd => "cmd" }
    }
    pub fn name(self) -> &'static str {
        match self { Shell::PowerShell => "PowerShell", Shell::Cmd => "Command Prompt" }
    }
    /// What to start so that it is in `folder` then, and where to start it.
    /// cmd refuses a folder of the network; `pushd` gives it a letter of its own. What is between two `%` is not for cmd
    /// to fill in, so they stand outside of the quotes.
    pub fn in_folder(self, folder: Option<&Path>) -> (String, Option<PathBuf>) {
        let far = folder.map(|f| f.to_string_lossy()).filter(|f| self == Shell::Cmd && f.starts_with(r"\\") && !f.starts_with(r"\\?\"));
        match far {
            Some(f) => (format!("{} /V:OFF /k pushd \"{}\"", self.command(), f.replace('%', "\"^%\"")), Some(winrust_common::launch::system32_dir().into())),
            None => (self.command(), folder.map(Into::into)),
        }
    }
    /// Those of Windows, whatever else has the same name.
    pub fn command(self) -> String {
        let dir = winrust_common::launch::system32_dir();
        match self {
            Shell::PowerShell => format!(r#""{dir}\WindowsPowerShell\v1.0\powershell.exe" -NoLogo"#),
            Shell::Cmd => format!(r#""{dir}\cmd.exe""#),
        }
    }
}

/// The height of the text in points.
pub const SIZES: std::ops::RangeInclusive<i32> = 6..=40;
pub const SIZE: i32 = 12;

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Kept {
    pub size: i32,
    pub shell: Shell,
}

fn file() -> Option<PathBuf> {
    Some(PathBuf::from(winrust_common::home::local()?).join("terminal").join("terminal.txt"))
}

fn read(s: &str) -> Kept {
    let mut words = s.split_whitespace();
    let size = words.next().and_then(|w| w.parse().ok()).filter(|s| SIZES.contains(s)).unwrap_or(SIZE);
    Kept { size, shell: words.next().and_then(Shell::parse).unwrap_or(Shell::PowerShell) }
}

pub fn kept() -> Kept {
    read(&file().and_then(|p| std::fs::read_to_string(p).ok()).unwrap_or_default())
}

pub fn keep(change: impl FnOnce(&mut Kept)) {
    let (was, mut k) = (kept(), kept());
    change(&mut k);
    let Some(p) = file().filter(|_| was != k) else { return };
    if let Some(dir) = p.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = crate::notepad::write_atomic(&p, format!("{} {}", k.size, k.shell.word()).as_bytes());
}

#[test]
fn only_cmd_needs_help_in_the_network() {
    let (far, near) = (Path::new(r"\\pc\a%b%"), Path::new(r"C:\a"));
    assert_eq!(Shell::Cmd.in_folder(Some(near)), (Shell::Cmd.command(), Some(near.into())));
    assert_eq!(Shell::PowerShell.in_folder(Some(far)), (Shell::PowerShell.command(), Some(far.into())));
    let (line, at) = Shell::Cmd.in_folder(Some(far));
    assert!(line.ends_with(r#"/k pushd "\\pc\a"^%"b"^%"""#) && at.is_some_and(|p| p.is_dir()), "{line}");
}

#[test]
fn what_was_kept_comes_back_and_junk_does_not() {
    assert_eq!(read("15 cmd\r\n"), Kept { size: 15, shell: Shell::Cmd });
    for junk in ["", "x y", "900 bash"] {
        assert_eq!(read(junk), Kept { size: SIZE, shell: Shell::PowerShell });
    }
}
