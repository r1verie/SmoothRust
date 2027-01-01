//! What is typed, as the console of Windows wants to hear it: every key with all that Windows says about it, going down
//! and coming up. So shortcuts in programs are those they have in a window of Windows itself.
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;

const KEYS: [(u16, u32); 5] = [(VK_RMENU, 1), (VK_LMENU, 2), (VK_RCONTROL, 4), (VK_LCONTROL, 8), (VK_SHIFT, 0x10)];
const LOCKS: [(u16, u32); 3] = [(VK_NUMLOCK, 0x20), (VK_SCROLL, 0x40), (VK_CAPITAL, 0x80)];
const ENHANCED: u32 = 0x100;

/// Which of Shift, Ctrl and the like are held now.
pub fn held() -> u32 {
    let state = |k: u16| unsafe { GetKeyState(k as i32) };
    KEYS.iter().filter(|k| state(k.0) < 0).chain(LOCKS.iter().filter(|k| state(k.0) & 1 != 0)).map(|k| k.1).sum()
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Key {
    pub vk: u16,
    pub scan: u16,
    /// The character it makes, or 0.
    pub unit: u16,
    pub down: bool,
    pub held: u32,
    pub times: u16,
}

impl Key {
    /// From `wParam` and `lParam` of WM_KEYDOWN and WM_KEYUP.
    pub fn new(wp: usize, lp: isize, down: bool, unit: u16) -> Key {
        // characters that come from elsewhere than the keyboard have a key of their own
        let vk = if wp as u16 == VK_PACKET { 0 } else { wp as u16 };
        Key { vk, scan: (lp >> 16 & 0xFF) as u16, unit, down, held: held() | if lp >> 24 & 1 != 0 { ENHANCED } else { 0 }, times: if down { (lp & 0xFFFF).max(1) as u16 } else { 1 } }
    }
    pub fn bytes(&self) -> Vec<u8> {
        let k = self;
        format!("\x1b[{};{};{};{};{};{}_", k.vk, k.scan, k.unit, k.down as u8, k.held, k.times).into_bytes()
    }
}

/// Characters without a key, such as those of Chinese and Japanese.
pub fn character(unit: u16) -> Vec<u8> {
    [true, false].into_iter().flat_map(|down| Key { vk: 0, scan: 0, unit, down, held: 0, times: 1 }.bytes()).collect()
}

/// A key pressed and let go `times` times by us.
pub fn press(vk: u16, times: usize) -> Vec<u8> {
    let scan = unsafe { MapVirtualKeyW(vk as u32, MAPVK_VK_TO_VSC) } as u16;
    let one: Vec<u8> = [true, false].into_iter().flat_map(|down| Key { vk, scan, unit: 0, down, held: ENHANCED, times: 1 }.bytes()).collect();
    one.repeat(times)
}

/// Text from the clipboard: lines end as Enter ends them, and no sign that could be a command to the terminal is left.
pub fn pasted(text: &str, in_brackets: bool) -> Vec<u8> {
    let clean: String = text.replace("\r\n", "\r").replace('\n', "\r").chars().filter(|&c| matches!(c, '\r' | '\t') || !c.is_control()).collect();
    if in_brackets { format!("\x1b[200~{clean}\x1b[201~") } else { clean }.into_bytes()
}

/// More than one line: each but the last would run at once.
pub fn runs_at_once(text: &str) -> bool {
    text.trim_end_matches(['\r', '\n']).contains(['\r', '\n'])
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Mouse {
    Down(u8),
    Up(u8),
    /// With which button held; 3 for none.
    Move(u8),
    Wheel { up: bool },
}

/// For programs that want to know about the mouse. `at`: column and line from 0.
pub fn mouse(what: Mouse, (column, line): (usize, usize), held: u32, sgr: bool) -> Vec<u8> {
    let code = match what {
        Mouse::Down(b) | Mouse::Up(b) => b,
        Mouse::Move(b) => 32 + b,
        Mouse::Wheel { up } => 64 + !up as u8,
    } + if held & 0x10 != 0 { 4 } else { 0 } + if held & 3 != 0 { 8 } else { 0 } + if held & 12 != 0 { 16 } else { 0 };
    let up = matches!(what, Mouse::Up(_));
    if sgr {
        return format!("\x1b[<{code};{};{}{}", column + 1, line + 1, if up { 'm' } else { 'M' }).into_bytes();
    }
    // the old way cannot say which one came up, and nothing beyond 223
    let code = if up { code | 3 } else { code };
    if column > 222 || line > 222 { vec![] } else { vec![0x1b, b'[', b'M', 32 + code, 33 + column as u8, 33 + line as u8] }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_says_all_about_itself() {
        let k = Key { vk: 0x41, scan: 30, unit: 97, down: true, held: 0x20, times: 1 };
        assert_eq!(k.bytes(), b"\x1b[65;30;97;1;32;1_");
        assert_eq!(Key { down: false, ..k }.bytes(), b"\x1b[65;30;97;0;32;1_");
        let up = Key::new(VK_UP as usize, 0x0148_0001, true, 0);
        assert_eq!((up.scan, up.held & ENHANCED, up.times), (0x48, ENHANCED, 1));
        assert_eq!(Key::new(VK_PACKET as usize, 1, true, 0xD83D).vk, 0);
    }
    #[test]
    fn what_is_pasted_cannot_command_the_terminal() {
        assert_eq!(pasted("dir\r\ncd ..\nx", false), b"dir\rcd ..\rx");
        assert_eq!(pasted("a\x1b[201~b\tc", true), b"\x1b[200~a[201~b\tc\x1b[201~");
        assert_eq!(pasted("héé", false), "héé".as_bytes());
    }
    #[test]
    fn only_several_lines_run_at_once() {
        assert!(runs_at_once("a\r\nb") && !runs_at_once("a\r\n") && !runs_at_once("a") && !runs_at_once(""));
    }
    #[test]
    fn the_mouse_in_both_ways() {
        assert_eq!(mouse(Mouse::Down(0), (4, 9), 0, true), b"\x1b[<0;5;10M");
        assert_eq!(mouse(Mouse::Up(2), (4, 9), 0x10, true), b"\x1b[<6;5;10m");
        assert_eq!(mouse(Mouse::Wheel { up: false }, (0, 0), 8, true), b"\x1b[<81;1;1M");
        assert_eq!(mouse(Mouse::Up(0), (0, 0), 0, false), b"\x1b[M#!!");
        assert!(mouse(Mouse::Down(0), (300, 0), 0, false).is_empty());
    }
}
