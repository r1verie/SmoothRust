//! "Set as lock screen" in the menu of a picture, here and in the photo viewer.
use super::*;
use std::{cell::RefCell, sync::mpsc::{Receiver, TryRecvError, channel}};
use winrust_common::lock_screen::{apply_file, is_supported_ext};

struct Job { owner: HWND, name: String, done: Receiver<Result<(), String>> }
thread_local!(static JOB: RefCell<Option<Job>> = const { RefCell::new(None) });

pub fn label() -> &'static str {
    t!("Сделать картинкой экрана блокировки", "Set as lock screen", ar: "تعيين كشاشة قفل", ja: "ロック画面に設定", pt: "Definir como tela de bloqueio", zh: "设置为锁屏界面", cs: "Nastavit jako zamykací obrazovku", es: "Establecer como pantalla de bloqueo", de: "Als Sperrbildschirm festlegen", fr: "Définir comme écran de verrouillage", tr: "Kilit ekranı olarak ayarla", tw: "設定為鎖定畫面", ko: "잠금 화면으로 설정", uk: "Зробити зображенням екрана блокування", pl: "Ustaw jako ekran blokady")
}

/// Whether to offer it for this file.
pub fn takes(p: &Path) -> bool { p.is_file() && is_supported_ext(p) }

/// Windows may take a moment, so it is asked on a thread of its own. The lock screen cannot be seen from here: what came of
/// it is said in a box, on the thread that asked.
pub fn set(owner: HWND, p: &Path) {
    if JOB.with_borrow(Option::is_some) { return; }
    let (tell, done) = channel();
    let path = p.to_path_buf();
    std::thread::spawn(move || _ = tell.send(apply_file(&path)));
    JOB.set(Some(Job { owner, name: p.file_name().unwrap_or_default().to_string_lossy().into_owned(), done }));
    unsafe { SetTimer(ptr::null_mut(), 0, 30, Some(look)) };
}

unsafe extern "system" fn look(_: HWND, _: u32, id: usize, _: u32) {
    let result = JOB.with_borrow(|j| j.as_ref().map(|j| j.done.try_recv()));
    if matches!(result, Some(Err(TryRecvError::Empty))) { return; }
    unsafe { KillTimer(ptr::null_mut(), id) };
    let (Some(job), Some(result)) = (JOB.take(), result) else { return };
    let owner = if unsafe { IsWindow(job.owner) } != 0 { job.owner } else { ptr::null_mut() };
    match result {
        Ok(Ok(())) => _ = ask_box::message(owner, &said(&job.name), "Smooth Desktop", MB_OK),
        Ok(Err(e)) => warn(owner, &e),
        Err(_) => {}
    }
}

fn said(name: &str) -> String {
    tf!("Картинка экрана блокировки изменена\n{}", "The lock screen has a new picture\n{}", ar: "لشاشة القفل صورة جديدة\n{}", ja: "ロック画面の画像を変更しました\n{}", pt: "A tela de bloqueio tem uma nova imagem\n{}", zh: "锁屏图片已更改\n{}", cs: "Zamykací obrazovka má nový obrázek\n{}", es: "La pantalla de bloqueo tiene una imagen nueva\n{}", de: "Der Sperrbildschirm hat ein neues Bild\n{}", fr: "L’écran de verrouillage a une nouvelle image\n{}", tr: "Kilit ekranının yeni bir resmi var\n{}", tw: "鎖定畫面圖片已變更\n{}", ko: "잠금 화면 사진을 변경했습니다\n{}", uk: "Зображення екрана блокування змінено\n{}", pl: "Ekran blokady ma nowy obraz\n{}", name)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// With a file that is not there: Windows is never asked, so the lock screen of whoever runs this stays.
    #[test]
    fn it_is_offered_for_pictures_and_a_failure_comes_back() {
        assert!(!takes(Path::new(r"C:\Windows\win.ini")) && !takes(Path::new(r"C:\not there.jpg")));
        let (tell, done) = channel();
        std::thread::spawn(move || _ = tell.send(apply_file(Path::new(r"C:\not there.jpg"))));
        assert!(done.recv().unwrap().is_err());
        assert!(said("a.jpg").ends_with("\na.jpg"));
    }
}
