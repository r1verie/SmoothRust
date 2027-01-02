//! The keyboard layout: which one somebody types with, and the next one.
use crate::util::{hwnd, reg_text};
use windows::Win32::Foundation::*;
use windows::Win32::Globalization::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

#[derive(Clone, Debug, PartialEq)]
pub struct Layout {
    /// As Windows shows it beside its clock: ENG, POL.
    pub code: String,
    pub name: String,
}

fn all() -> Vec<HKL> {
    let mut v = [HKL::default(); 32];
    let n = unsafe { GetKeyboardLayoutList(Some(&mut v)) };
    v[..n.clamp(0, 32) as usize].to_vec()
}
/// The window that has the keyboard in the program of `h`, and what it is typed into with. Windows does not say it of a console.
fn typed_with(h: isize) -> Option<(HWND, HKL)> {
    unsafe {
        let top = hwnd(h);
        let mut g = GUITHREADINFO { cbSize: size_of::<GUITHREADINFO>() as u32, ..Default::default() };
        let known = GetGUIThreadInfo(GetWindowThreadProcessId(top, None), &mut g).is_ok() && !g.hwndFocus.is_invalid();
        let focus = if known { g.hwndFocus } else { top };
        let k = GetKeyboardLayout(GetWindowThreadProcessId(focus, None));
        (!k.is_invalid()).then_some((focus, k))
    }
}
fn language(id: u16) -> String {
    let mut name = [0u16; 85];
    unsafe { LCIDToLocaleName(id as u32, Some(&mut name), 0) };
    crate::util::text(&name)
}
fn about(id: u16, what: u32) -> String {
    let (name, mut out) = (windows::core::HSTRING::from(language(id)), [0u16; 128]);
    unsafe { GetLocaleInfoEx(&name, what, Some(&mut out)) };
    crate::util::text(&out)
}
/// By which language a layout goes. Two layouts for one language, such as English on a Polish keyboard, go by their own.
fn known_by(k: usize, all: &[usize]) -> u16 {
    let (language, own) = (k as u16, (k >> 16) as u16);
    let alone = all.iter().filter(|o| **o as u16 == language).count() < 2;
    // From 0xE000 on it is the number of a special layout, and not a language.
    if alone || own == 0 || own >= 0xE000 { language } else { own }
}
fn told(k: HKL, all: &[HKL]) -> Layout {
    let raw = |k: HKL| k.0 as usize;
    let by = known_by(raw(k), &all.iter().map(|k| raw(*k)).collect::<Vec<_>>());
    let mut name = about(k.0 as usize as u16, LOCALE_SLOCALIZEDDISPLAYNAME);
    let keys = (k.0 as usize >> 16) as u16;
    if keys < 0xE000 {
        let path = format!(r"SYSTEM\CurrentControlSet\Control\Keyboard Layouts\{keys:08x}");
        if let Some(l) = reg_text(windows::Win32::System::Registry::HKEY_LOCAL_MACHINE, &path, "Layout Text") {
            name = format!("{name} · {l}");
        }
    }
    Layout { code: about(by, LOCALE_SISO639LANGNAME2).to_uppercase(), name }
}
/// What is typed with in the program of this window.
pub fn of(h: isize) -> Option<Layout> {
    typed_with(h).map(|(_, k)| told(k, &all()))
}
/// Type with the next one there, or with the one before.
pub fn next(h: isize, back: bool) -> Option<Layout> {
    let all = all();
    let (focus, now) = typed_with(h)?;
    let at = all.iter().position(|k| *k == now).unwrap_or(0);
    let to = *all.get((at + if back { all.len() - 1 } else { 1 }) % all.len().max(1))?;
    unsafe { PostMessageW(Some(focus), WM_INPUTLANGCHANGEREQUEST, WPARAM(0), LPARAM(to.0 as isize)) }.ok()?;
    Some(told(to, &all))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn two_layouts_of_one_language_have_two_names() {
        let (us, polish, russian) = (0x0409_0409, 0x0415_0409, 0x0419_0419);
        assert_eq!(known_by(us, &[us, polish]), 0x409);
        assert_eq!(known_by(polish, &[us, polish]), 0x415);
        assert_eq!(known_by(polish, &[polish, russian]), 0x409, "the only one for English");
        assert_eq!(known_by(0xF002_0409, &[us, 0xF002_0409]), 0x409, "a special layout has no language of its own");
        assert_eq!([0x409u16, 0x415, 0x419].map(|l| about(l, LOCALE_SISO639LANGNAME2).to_uppercase()), ["ENG", "POL", "RUS"]);
    }
}
