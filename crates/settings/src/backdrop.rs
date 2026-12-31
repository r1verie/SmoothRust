//! The desktop background's picture, on every display or on one of them, through Windows' own `IDesktopWallpaper`.
//! That is a part of Explorer. Without it the picture is set as our desktop does it.
//! What Windows says is kept until the page opens again or something changes: rows ask at every paint.
use super::*;
use std::{path::PathBuf, sync::{Mutex, atomic::{AtomicUsize, Ordering::Relaxed}}, time::SystemTime};
use windows::{
    Win32::{
        System::Com::{CLSCTX_ALL, CoCreateInstance, CoTaskMemFree},
        UI::Shell::{DWPOS_CENTER, DWPOS_FILL, DWPOS_FIT, DWPOS_SPAN, DWPOS_STRETCH, DWPOS_TILE, DesktopWallpaper, DESKTOP_WALLPAPER_POSITION, IDesktopWallpaper},
    },
    core::{HSTRING, PCWSTR, PWSTR},
};
use winrust_common::{live_wallpaper, permanent, wallpaper::{self, Fit}};

/// A display: how Windows names it here, its size, and its picture.
#[derive(Clone, Debug)]
struct Screen {
    id: String,
    size: (i32, i32),
    picture: Option<PathBuf>,
}

#[derive(Clone, Default, Debug)]
struct Seen {
    screens: Vec<Screen>,
    fit: Option<Fit>,
}

static SCREEN: AtomicUsize = AtomicUsize::new(0); // the nth display, 0 = all of them; a download sets its picture from a thread
static SEEN: Mutex<Option<Seen>> = Mutex::new(None);

/// The next look asks Windows again.
pub fn forget() {
    if let Ok(mut s) = SEEN.lock() {
        *s = None;
    }
}

fn desktop() -> windows::core::Result<IDesktopWallpaper> {
    crate::com::hold_mta();
    unsafe { CoCreateInstance(&DesktopWallpaper, None, CLSCTX_ALL) }
}

unsafe fn take(p: PWSTR) -> String {
    unsafe {
        let s = p.to_string().unwrap_or_default();
        CoTaskMemFree(Some(p.0 as _));
        s
    }
}

/// The same without Explorer.
fn look_ourselves() -> Seen {
    let screens = live_wallpaper::displays().into_iter().map(|d| Screen {
        size: (d.rect.2 - d.rect.0, d.rect.3 - d.rect.1),
        picture: wallpaper::screen_stamp(&d.key).0,
        id: d.key,
    });
    Seen { screens: screens.collect(), fit: Some(wallpaper::fit()) }
}

fn look() -> windows::core::Result<Seen> {
    if permanent::active() {
        return Ok(look_ourselves());
    }
    let d = desktop()?;
    let mut seen = Seen::default();
    unsafe {
        for i in 0..d.GetMonitorDevicePathCount()? {
            let id = take(d.GetMonitorDevicePathAt(i)?);
            let name = HSTRING::from(&id);
            // one that was connected once is on the list too, without a place
            let Ok(r) = d.GetMonitorRECT(&name) else { continue };
            let size = (r.right - r.left, r.bottom - r.top);
            if size.0 > 0 && size.1 > 0 {
                let picture = d.GetWallpaper(&name).ok().map(|p| take(p)).filter(|p| !p.is_empty()).map(PathBuf::from);
                seen.screens.push(Screen { id, size, picture });
            }
        }
        seen.fit = d.GetPosition().ok().and_then(fit_of);
    }
    Ok(seen)
}

fn seen() -> Seen {
    let Ok(mut s) = SEEN.lock() else { return Seen::default() };
    s.get_or_insert_with(|| look().unwrap_or_default()).clone()
}

const FITS: [(Fit, DESKTOP_WALLPAPER_POSITION); 6] = [(Fit::Fill, DWPOS_FILL), (Fit::Fit, DWPOS_FIT), (Fit::Stretch, DWPOS_STRETCH), (Fit::Tile, DWPOS_TILE), (Fit::Center, DWPOS_CENTER), (Fit::Span, DWPOS_SPAN)];

fn fit_of(p: DESKTOP_WALLPAPER_POSITION) -> Option<Fit> {
    FITS.iter().find(|f| f.1 == p).map(|f| f.0)
}

/// The entry of the list (the displays, then "All displays") for the display `n`.
fn entry(n: usize, displays: usize) -> usize {
    if n == 0 || n > displays { displays } else { n - 1 }
}

/// The display for the entry `i` of the list.
fn display(i: usize, displays: usize) -> usize {
    if i < displays { i + 1 } else { 0 }
}

/// "1 · 2560 × 1600" for each display, then all of them.
pub fn choices() -> (Vec<String>, Option<usize>) {
    let screens = seen().screens;
    let mut list: Vec<String> = screens.iter().enumerate().map(|(i, s)| format!("{} · {} × {}", i + 1, s.size.0, s.size.1)).collect();
    list.push(t!("Все экраны", "All displays").into());
    (list, Some(entry(SCREEN.load(Relaxed), screens.len())))
}

pub fn pick(i: usize) {
    SCREEN.store(display(i, seen().screens.len()), Relaxed);
}

pub fn next() {
    SCREEN.store((SCREEN.load(Relaxed) + 1) % (seen().screens.len() + 1), Relaxed);
}

fn text() -> String {
    let (mut list, cur) = choices();
    cur.filter(|&i| i < list.len()).map(|i| list.swap_remove(i)).unwrap_or_default()
}

/// Which display the rows below act on (a picture, a color, a link); no row with a single display.
pub fn row() -> Option<Row> {
    (seen().screens.len() > 1).then(|| Row::Cycle(t!("Экран", "Display", ja: "ディスプレイ", pt: "Tela", zh: "显示器", es: "Pantalla", de: "Bildschirm", fr: "Écran", tr: "Ekran", tw: "顯示器", ko: "디스플레이", uk: "Екран", ar: "الشاشة", pl: "Ekran").into(), text, Op::PictureScreen))
}

/// Localized name of a static wallpaper fit mode.
fn fit_label(fit: Fit) -> &'static str {
    match fit {
        Fit::Fill => t!("Заполнение", "Fill", ar: "ملء", ja: "画面に合わせる", pt: "Preencher", zh: "填充", cs: "Vyplnit", es: "Rellenar", de: "Ausfüllen", fr: "Remplir", tr: "Doldur", tw: "填滿", ko: "채우기", uk: "Заповнення", pl: "Wypełnij"),
        Fit::Fit => t!("По размеру", "Fit", ar: "ملاءمة", ja: "全体を表示", pt: "Ajustar", zh: "适应", cs: "Přizpůsobit", es: "Ajustar", de: "Anpassen", fr: "Ajuster", tr: "Sığdır", tw: "符合", ko: "맞춤", uk: "Умістити", pl: "Dopasuj"),
        Fit::Stretch => t!("Растянуть", "Stretch", ar: "تمديد", ja: "拡大して表示", pt: "Ampliar", zh: "拉伸", cs: "Roztáhnout", es: "Expandir", de: "Strecken", fr: "Étirer", tr: "Uzat", tw: "延展", ko: "확대", uk: "Розтягнути", pl: "Rozciągnij"),
        Fit::Tile => t!("Замостить", "Tile", ar: "تجانب", ja: "並べて表示", pt: "Lado a lado", zh: "平铺", cs: "Vedle sebe", es: "Mosaico", de: "Kachel", fr: "Mosaïque", tr: "Döşe", tw: "並排", ko: "바둑판식 배열", uk: "Плиткою", pl: "Sąsiadująco"),
        Fit::Center => t!("По центру", "Center", ar: "توسيط", ja: "中央に表示", pt: "Centralizar", zh: "居中", cs: "Na střed", es: "Centro", de: "Zentriert", fr: "Centrer", tr: "Ortala", tw: "置中", ko: "가운데", uk: "По центру", pl: "Do środka"),
        Fit::Span => t!("Расширение", "Span", ar: "توزيع", ja: "スパン", pt: "Estender", zh: "跨区", cs: "Rozpětí", es: "Distribuir", de: "Verteilen", fr: "Étendre", tr: "Yay", tw: "跨距", ko: "스팬", uk: "Розширення", pl: "Rozłóż na ekrany"),
    }
}

/// The six ways to lay a picture over a display, and the index of the current one.
pub fn fit_choices() -> (Vec<String>, Option<usize>) {
    let now = seen().fit;
    (FITS.iter().map(|f| fit_label(f.0).to_string()).collect(), FITS.iter().position(|f| Some(f.0) == now))
}

fn fit_text() -> String {
    seen().fit.map(fit_label).unwrap_or_default().into()
}

/// Applies entry `i` of `fit_choices()`.
pub fn pick_fit(i: usize) {
    let Some(f) = FITS.get(i) else { return };
    let done = if permanent::active() { wallpaper::set_fit(f.0) } else { desktop().and_then(|d| unsafe { d.SetPosition(f.1) }).is_ok() };
    if !done {
        note(wall::refused());
    }
    forget();
}

pub fn fit_row() -> Row {
    Row::Cycle(t!("Положение", "Choose a fit", ar: "اختيار ملاءمة", ja: "調整方法を選ぶ", pt: "Escolher um ajuste", zh: "选择契合度", cs: "Zvolit přizpůsobení", es: "Elegir un ajuste", de: "Anpassung auswählen", fr: "Choisir un ajustement", tr: "Bir uyum seç", tw: "選擇顯示方式", ko: "맞춤 선택", uk: "Розміщення", pl: "Dopasowanie obrazu").into(), fit_text, Op::PictureFit)
}

/// The display chosen on the page; None = all of them.
fn chosen() -> Option<Screen> {
    let mut screens = seen().screens;
    let n = SCREEN.load(Relaxed);
    (n > 0 && n <= screens.len()).then(|| screens.swap_remove(n - 1))
}

/// The display in the preview: the chosen one, or the first.
fn shown() -> Option<Screen> {
    chosen().or_else(|| seen().screens.into_iter().next())
}

pub fn screen_size() -> (i32, i32) {
    shown().map_or((16, 9), |s| s.size)
}

/// The picture of the chosen display, and when it was written.
pub fn still() -> (Option<PathBuf>, Option<SystemTime>) {
    let file = shown().and_then(|s| s.picture);
    let time = file.as_ref().and_then(|f| std::fs::metadata(f).ok()?.modified().ok());
    (file, time)
}

/// Shows the picture `file` on the chosen display, or on all.
pub fn set(file: &str) -> Result<(), String> {
    if permanent::active() {
        let done = match chosen() {
            Some(s) if s.id.is_empty() || !wallpaper::readable(std::path::Path::new(file)) => Err(std::io::ErrorKind::InvalidData.into()),
            Some(s) => wallpaper::set_screen(&s.id, std::path::Path::new(file)).inspect(|()| live_wallpaper::off_on(&s.id)),
            None => wallpaper::everywhere(file),
        };
        forget();
        return done.map_err(|_| wall::refused());
    }
    let id = chosen().map(|s| HSTRING::from(s.id));
    let id = id.as_ref().map_or(PCWSTR::null(), |h| PCWSTR(h.as_ptr()));
    let done = desktop().and_then(|d| unsafe { d.SetWallpaper(id, &HSTRING::from(file)) });
    forget();
    done.map_err(|e| e.message())
}

/// File-picker filter for desktop and lock screen pictures.
pub fn image_filter() -> String {
    format!("{}\0*.jpg;*.jpeg;*.png;*.bmp;*.gif;*.tif;*.tiff;*.webp;*.jfif", t!("Изображения", "Images", zh: "图片", tw: "圖片", ja: "画像", pt: "Imagens", cs: "Obrázky", es: "Imágenes", de: "Bilder", fr: "Images", tr: "Resimler", ko: "이미지", uk: "Зображення", ar: "الصور", pl: "Obrazy"))
}

/// Asks for a picture and shows it.
pub fn choose(owner: HWND) {
    if let Some(Err(e)) = sys::pick_file(owner, wall::pictures().ok().as_deref(), &image_filter()).map(|file| set(&file)) {
        note(e);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_list_ends_with_all_displays() {
        for displays in 1..4 {
            for n in 0..=displays {
                assert_eq!(display(entry(n, displays), displays), n);
            }
            assert_eq!(entry(0, displays), displays);
            assert_eq!(entry(displays + 1, displays), displays); // it was unplugged
        }
    }

    #[test]
    fn windows_tells_of_a_picture_and_its_place() {
        // only looks
        let ours = look_ourselves();
        assert!(ours.fit.is_some() && ours.screens.iter().all(|s| s.size.0 > 0 && s.size.1 > 0));
        let Ok(seen) = look() else { return };
        assert!(seen.screens.iter().all(|s| !s.id.is_empty() && s.size.0 > 0));
        assert_eq!(FITS.iter().filter(|f| Some(f.0) == seen.fit).count(), 1);
    }
}
