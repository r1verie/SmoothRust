//! The menus above the picture and the one of the right button. What can be chosen in a file is asked when they open.
use super::media::vlc;
use super::state::*;
use crate::gui::*;
use rust_explorer::shared_menu::{Row, show};
use winrust_common::t;

/// The commands of the sound tracks of a file: this and their number.
pub(super) const SOUND: usize = 1000;
pub(super) const END: usize = 2000;

pub(super) type Item = (usize, String, bool); // command (0 = a line), label, checked

fn it(id: usize, label: &str) -> Item {
    (id, label.to_string(), false)
}

/// The names in the bar.
pub(super) fn name() {
    TITLES.set([
        t!("Файл", "File", zh: "文件", tw: "檔案", uk: "Файл", ar: "ملف", es: "Archivo", fr: "Fichier", de: "Datei", tr: "Dosya", pl: "Plik"),
        t!("Вид", "View", zh: "查看", tw: "檢視", uk: "Вигляд", ar: "عرض", es: "Ver", fr: "Affichage", de: "Ansicht", tr: "Görünüm", pl: "Widok"),
        t!("Воспроизведение", "Playback", es: "Reproducción", fr: "Lecture", de: "Wiedergabe", pl: "Odtwarzanie"),
        t!("Звук", "Audio", de: "Ton", pl: "Dźwięk"),
        t!("Субтитры", "Subtitles", zh: "字幕", tw: "字幕", uk: "Субтитри", ar: "الترجمة المرئية", es: "Subtítulos", fr: "Sous-titres", de: "Untertitel", tr: "Altyazılar", pl: "Napisy"),
    ].map(str::to_string).to_vec());
}

/// The sound tracks as rows.
fn sounds() -> Vec<Item> {
    let Some((all, now)) = player().map(|p| p.sounds()) else { return vec![] };
    all.into_iter().map(|s| (SOUND + s.id as usize, s.name, s.id == now)).filter(|r| r.0 < END).collect()
}

fn subtitles() -> Vec<Item> {
    let mut rows = vec![it(23, "Load from a file…")];
    if !SUBS.with_borrow(Vec::is_empty) {
        rows.extend([it(24, "Turn off"), it(0, ""), it(60, "Earlier\tG"), it(61, "Later\tH")]);
        if DELAY.get() != 0 {
            rows.push(it(62, &format!("On time again ({:+.2} s)", DELAY.get() as f32 / 1000.0)));
        }
    }
    rows
}

pub(super) fn rows(menu: usize) -> Vec<Item> {
    let has = current_file().is_some();
    match menu {
        0 => {
            let mut rows = vec![it(3, "Open…\tCtrl+O")];
            if LIST.with_borrow(|l| !l.is_empty()) {
                rows.push(it(20, "Save the list…"));
            }
            if has && vlc().is_some() {
                rows.extend([it(0, ""), it(28, "Open in VLC")]);
            }
            rows
        }
        1 => vec![(21, "Full screen\tF".into(), FULL.get().is_some()), (22, "Playlist\tL".into(), LIST_SHOWN.get()), (27, "Always on top\tT".into(), TOPMOST.get())],
        2 => {
            let mut rows: Vec<Item> = RATES.iter().enumerate().map(|(i, r)| (30 + i, format!("{r}×"), *r == RATE.get())).collect();
            rows.push(it(0, ""));
            rows.extend(REPEATS.iter().zip(["Stop at the end", "Repeat this file", "Repeat the list"]).map(|((id, what), label)| (*id, label.to_string(), *what == REPEAT.get())));
            rows
        }
        3 => {
            let mut rows = sounds();
            if !rows.is_empty() {
                rows.push(it(0, ""));
            }
            rows.push((26, "Mute\tM".into(), volume() == 0.0));
            rows
        }
        _ => subtitles(),
    }
}

fn choose(h: HWND, items: &[Item], at: POINT, button: Option<RECT>) {
    let rows: Vec<Row> = items.iter().map(|(id, label, on)| match id {
        0 => Row::Sep,
        id => Row::Item { id: *id, glyph: "", label, checked: *on, off: false },
    }).collect();
    let id = show(h, &rows, at, button).max(0) as usize;
    if id != 0 {
        unsafe { PostMessageW(h, WM_COMMAND, id, 0) };
    }
}

pub(super) fn open(h: HWND, i: usize) {
    let r = geom().menu[i];
    UI.with_borrow_mut(|u| u.open = Some(i));
    redraw(h);
    let mut at = POINT { x: r.left, y: r.bottom + px(2) };
    unsafe { windows_sys::Win32::Graphics::Gdi::ClientToScreen(h, &mut at) }; // menus are placed on the screen
    choose(h, &rows(i), at, None);
    UI.with_borrow_mut(|u| u.open = None);
    redraw(h);
}

/// The right button: what one wants without leaving the picture.
pub(super) fn context(h: HWND) {
    let mut items = vec![it(5, if PLAYING.get() { "Pause\tSpace" } else { "Play\tSpace" })];
    items.extend(rows(1));
    items.push(it(0, ""));
    let tracks = sounds();
    if tracks.len() > 1 {
        items.extend(tracks);
        items.push(it(0, ""));
    }
    items.extend(subtitles());
    let mut at = POINT { x: 0, y: 0 };
    unsafe { GetCursorPos(&mut at) };
    choose(h, &items, at, None);
}
