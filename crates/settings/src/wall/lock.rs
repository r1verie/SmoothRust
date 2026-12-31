//! Lock screen wallpaper via WinRT `Windows.System.UserProfile.LockScreen`.
//! Works on Windows 10 & Windows 11 Home/Pro without admin rights or Explorer/Store Settings.

use crate::*;
use std::{
    path::{Path, PathBuf},
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering::SeqCst},
    },
};
use windows::System::UserProfile::LockScreen;
use winrust_common::lock_screen::apply_file;

static BUSY: AtomicBool = AtomicBool::new(false);
static PROBED: AtomicBool = AtomicBool::new(false);
static CURRENT: Mutex<Option<PathBuf>> = Mutex::new(None);

/// One lock screen update at a time; dropping it always releases the lock.
struct Busy;

impl Busy {
    fn take() -> Option<Self> {
        (!BUSY.swap(true, SeqCst)).then_some(Self)
    }
}

impl Drop for Busy {
    fn drop(&mut self) {
        BUSY.store(false, SeqCst);
    }
}

/// Display name of the current lock screen image (just its file name, or empty when unknown).
pub(crate) fn current_label(path: Option<&Path>) -> String {
    path.and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

fn percent_decode(s: &str) -> String {
    let mut out = Vec::with_capacity(s.len());
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && i + 2 < b.len()
            && let (Some(hi), Some(lo)) = ((b[i + 1] as char).to_digit(16), (b[i + 2] as char).to_digit(16))
        {
            out.push(((hi << 4) | lo) as u8);
            i += 3;
            continue;
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn uri_to_path(raw: &str) -> Option<PathBuf> {
    let s = raw.trim();
    if s.is_empty() {
        return None;
    }
    let path = if let Some(rest) = s.strip_prefix("file:///").or_else(|| s.strip_prefix("FILE:///")) {
        percent_decode(rest).replace('/', "\\")
    } else if let Some(rest) = s.strip_prefix("file://").or_else(|| s.strip_prefix("FILE://")) {
        format!(r"\\{}", percent_decode(rest).replace('/', "\\"))
    } else {
        s.replace('/', "\\")
    };
    (!path.is_empty()).then(|| PathBuf::from(path))
}

fn read_original_image_file() -> Option<PathBuf> {
    crate::com::hold_mta();
    let uri = LockScreen::OriginalImageFile().ok()?;
    let raw = uri.AbsoluteUri().or_else(|_| uri.RawUri()).ok()?.to_string();
    uri_to_path(&raw).filter(|p| !current_label(Some(p)).is_empty())
}

fn current_text() -> String {
    CURRENT.lock().ok().map(|p| current_label(p.as_deref())).unwrap_or_default()
}

/// Reads the current lock screen image path once in a background thread so opening the Wallpapers page never blocks.
pub(crate) fn refresh(done: impl FnOnce() + Send + 'static) {
    if PROBED.swap(true, SeqCst) {
        return;
    }
    std::thread::spawn(move || {
        if let Some(path) = read_original_image_file() {
            let updated = CURRENT.lock().is_ok_and(|mut cur| {
                if cur.is_none() {
                    *cur = Some(path);
                    true
                } else {
                    false
                }
            });
            if updated {
                done();
            }
        }
    });
}

/// Rows for the Lock screen section on the Wallpapers page.
pub(crate) fn rows() -> Vec<Row> {
    vec![
        Row::Header(t!("Экран блокировки", "Lock screen", ja: "ロック画面", pt: "Tela de bloqueio", zh: "锁屏界面", cs: "Zamykací obrazovka", es: "Pantalla de bloqueo", de: "Sperrbildschirm", fr: "Écran de verrouillage", tr: "Kilit ekranı", tw: "鎖定畫面", ko: "잠금 화면", uk: "Екран блокування", pl: "Ekran blokady").into()),
        Row::Item(t!("Выбрать картинку для экрана блокировки…", "Choose a lock screen picture…", ja: "ロック画面の画像を選択…", pt: "Escolher imagem da tela de bloqueio…", zh: "选择锁屏图片…", cs: "Vybrat obrázek zamykací obrazovky…", es: "Elegir una imagen de pantalla de bloqueo…", de: "Bild für den Sperrbildschirm auswählen …", fr: "Choisir une image d’écran de verrouillage…", tr: "Kilit ekranı resmi seç…", tw: "選擇鎖定畫面圖片…", ko: "잠금 화면 사진 선택…", uk: "Вибрати зображення для екрана блокування…", pl: "Wybierz obraz ekranu blokady…").into(), current_text(), Cmd::LockWallpaper),
        Row::Item(t!("Использовать текущие обои рабочего стола", "Use current desktop wallpaper", ja: "現在のデスクトップ壁紙を使う", pt: "Usar o papel de parede atual da área de trabalho", zh: "使用当前桌面壁纸", cs: "Použít aktuální tapetu plochy", es: "Usar el fondo de escritorio actual", de: "Aktuellen Desktophintergrund verwenden", fr: "Utiliser le fond d’écran actuel du bureau", tr: "Geçerli masaüstü duvar kâğıdını kullan", tw: "使用目前的桌面桌布", ko: "현재 바탕 화면 배경 사용", uk: "Використати поточні шпалери робочого стола", pl: "Użyj bieżącej tapety pulpitu").into(), String::new(), Cmd::LockFromDesktop),
    ]
}

/// Opens the picture picker and applies the chosen image to the lock screen on a background thread.
pub(crate) fn choose(hwnd: HWND) {
    if let Some(file) = sys::pick_file(hwnd, super::pictures().ok().as_deref(), &backdrop::image_filter()) {
        set_from_path(PathBuf::from(file));
    }
}

/// Applies `path` to the lock screen on a background thread and posts a localized confirmation or error to the bottom bar.
pub(crate) fn set_from_path(path: PathBuf) {
    let Some(busy) = Busy::take() else { return };
    std::thread::spawn(move || {
        let done = apply_file(&path);
        drop(busy);
        let msg = match done {
            Ok(()) => {
                if let Ok(mut cur) = CURRENT.lock() {
                    *cur = Some(path.clone());
                }
                let name = current_label(Some(&path));
                tf!("Обои экрана блокировки изменены: {}", "Lock screen wallpaper changed: {}", ja: "ロック画面の壁紙を変更しました: {}", pt: "Papel de parede da tela de bloqueio alterado: {}", zh: "锁屏壁纸已更改：{}", cs: "Tapeta zamykací obrazovky změněna: {}", es: "Fondo de pantalla de bloqueo cambiado: {}", de: "Sperrbildschirm-Hintergrund geändert: {}", fr: "Fond d’écran de verrouillage modifié : {}", tr: "Kilit ekranı duvar kâğıdı değiştirildi: {}", tw: "鎖定畫面桌布已變更：{}", ko: "잠금 화면 배경을 변경했습니다: {}", uk: "Шпалери екрана блокування змінено: {}", pl: "Zmieniono tapetę ekranu blokady: {}", name)
            }
            Err(e) => e,
        };
        note(msg);
    });
}

fn desktop_wallpaper_path() -> Option<PathBuf> {
    backdrop::still().0.filter(|p| p.is_file() && super::color_of(p).is_none())
}

/// Applies the current desktop wallpaper picture to the lock screen, or reports when the desktop has no picture.
pub(crate) fn set_from_desktop() {
    match desktop_wallpaper_path() {
        Some(path) => set_from_path(path),
        None => note(t!("На рабочем столе сейчас сплошной цвет или нет файла обоев", "No desktop wallpaper picture is currently set", ja: "現在デスクトップに壁紙画像が設定されていません", pt: "Nenhuma imagem de papel de parede está definida na área de trabalho", zh: "当前未设置桌面壁纸图片", cs: "Na ploše momentálně není nastaven žádný obrázek tapety", es: "Actualmente no hay ninguna imagen de fondo de escritorio establecida", de: "Derzeit ist kein Desktop-Hintergrundbild festgelegt", fr: "Aucune image de fond d’écran n’est actuellement définie sur le bureau", tr: "Şu anda masaüstü duvar kâğıdı resmi ayarlı değil", tw: "目前未設定桌面桌布圖片", ko: "현재 바탕 화면 배경 사진이 설정되어 있지 않습니다", uk: "На робочому столі зараз суцільний колір або немає файлу шпалер", pl: "Obecnie nie ustawiono obrazu tapety pulpitu").into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn current_label_and_uri_helpers_extract_filenames() {
        assert_eq!(current_label(None), "");
        assert_eq!(current_label(Some(Path::new(""))), "");
        assert_eq!(current_label(Some(Path::new(r"C:\"))), "");
        assert_eq!(current_label(Some(Path::new(r"C:\Users\me\Pictures\sunset.jpg"))), "sunset.jpg");
        assert_eq!(uri_to_path("file:///C:/Users/me/My%20Photo.jpg"), Some(PathBuf::from(r"C:\Users\me\My Photo.jpg")));
        assert_eq!(uri_to_path("file://server/share/img.png"), Some(PathBuf::from(r"\\server\share\img.png")));
        assert_eq!(uri_to_path(""), None);
    }

    #[test]
    fn lock_screen_rows_expose_both_actions_and_are_searchable() {
        let lock_rows = rows();
        assert_eq!(lock_rows.len(), 3);
        assert!(matches!(&lock_rows[0], Row::Header(_)));
        assert!(matches!(&lock_rows[1], Row::Item(_, _, Cmd::LockWallpaper)));
        assert!(matches!(&lock_rows[2], Row::Item(_, _, Cmd::LockFromDesktop)));

        let mut fake: Vec<Page> = (0..PAGE_KEYS.len()).map(|i| Page { title: format!("Page{i}"), rows: vec![] }).collect();
        fake[WALL_PAGE].rows = lock_rows;
        assert!(find::hits_with(&fake, "lockscreen").iter().any(|h| h.page == WALL_PAGE));
        assert!(find::hits_with(&fake, "блокировки").iter().any(|h| h.page == WALL_PAGE && !h.name.is_empty()));
    }
}
