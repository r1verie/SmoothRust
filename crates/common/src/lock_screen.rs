//! A picture for the lock screen, through WinRT `Windows.System.UserProfile.LockScreen`.
//! Needs neither administrator rights nor Explorer.
use crate::{t, tf};
use std::{io::Read, path::{Path, PathBuf}};
use windows::{Storage::StorageFile, System::UserProfile::LockScreen, core::HSTRING};

const SUPPORTED_EXTS: &[&str] = &["jpg", "jpeg", "png", "bmp", "webp", "tif", "tiff", "jfif", "gif"];
const E_ACCESSDENIED: i32 = 0x8007_0005_u32 as i32;

/// Removes a temporary extension-tagged copy once `LockScreen::SetImageFileAsync` finishes.
struct TempCopy(PathBuf);

impl Drop for TempCopy {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// Normalizes a path for `StorageFile::GetFileFromPathAsync`: forward slashes become backslashes and any
/// extended-length `\\?\` prefix is stripped (`\\?\UNC\server\share` becomes `\\server\share`).
fn winrt_file_path(p: &Path) -> String {
    let normalized = p.to_string_lossy().replace('/', "\\");
    if let Some(rest) = normalized.strip_prefix(r"\\?\") {
        if rest.len() >= 4 && rest[..4].eq_ignore_ascii_case(r"UNC\") {
            return format!(r"\\{}", &rest[4..]);
        }
        return rest.to_string();
    }
    normalized
}

/// Whether the lock screen takes files like this one, going by the name alone.
pub fn is_supported_ext(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| SUPPORTED_EXTS.iter().any(|k| e.eq_ignore_ascii_case(k)))
}

fn sniff_image_ext(path: &Path) -> Option<&'static str> {
    let mut f = std::fs::File::open(path).ok()?;
    let mut head = [0u8; 12];
    let n = f.read(&mut head).ok()?;
    let b = &head[..n];
    match b {
        [0xFF, 0xD8, 0xFF, ..] => Some("jpg"),
        [0x89, b'P', b'N', b'G', ..] => Some("png"),
        [b'B', b'M', ..] => Some("bmp"),
        [b'G', b'I', b'F', b'8', ..] => Some("gif"),
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P'] => Some("webp"),
        [b'I', b'I', 0x2A, 0x00, ..] | [b'M', b'M', 0x00, 0x2A, ..] => Some("tif"),
        _ => None,
    }
}

/// Validates that `path` exists, is a regular file, and is a supported lock screen image format.
fn validate_lock_image_path(path: &Path) -> Result<(), String> {
    if path.as_os_str().is_empty() || !path.is_file() {
        return Err(t!("Файл картинки не найден", "Image file was not found", ja: "画像ファイルが見つかりませんでした", pt: "Arquivo de imagem não encontrado", zh: "找不到图片文件", cs: "Soubor obrázku nebyl nalezen", es: "No se encontró el archivo de imagen", de: "Bilddatei wurde nicht gefunden", fr: "Fichier image introuvable", tr: "Resim dosyası bulunamadı", tw: "找不到圖片檔案", ko: "이미지 파일을 찾을 수 없습니다", uk: "Файл зображення не знайдено", pl: "Nie znaleziono pliku obrazu").into());
    }
    let supported = if path.extension().is_some() { is_supported_ext(path) } else { sniff_image_ext(path).is_some() };
    if !supported {
        return Err(t!("Неподдерживаемый формат изображения для экрана блокировки", "Unsupported image format for the lock screen", ja: "ロック画面ではサポートされていない画像形式です", pt: "Formato de imagem não suportado para a tela de bloqueio", zh: "锁屏界面不支持该图片格式", cs: "Nepodporovaný formát obrázku pro zamykací obrazovku", es: "Formato de imagen no compatible con la pantalla de bloqueo", de: "Nicht unterstütztes Bildformat für den Sperrbildschirm", fr: "Format d’image non pris en charge pour l’écran de verrouillage", tr: "Kilit ekranı için desteklenmeyen resim biçimi", tw: "鎖定畫面不支援此圖片格式", ko: "잠금 화면에서 지원하지 않는 이미지 형식입니다", uk: "Непідтримуваний формат зображення для екрана блокування", pl: "Nieobsługiwany format obrazu dla ekranu blokady").into());
    }
    Ok(())
}

/// Formats a WinRT HRESULT and message into a localized user-facing error.
fn format_winrt_error(code: i32, detail: &str) -> String {
    if code == E_ACCESSDENIED {
        return t!("Windows запретила смену экрана блокировки (проверьте политики или права доступа)", "Windows denied changing the lock screen (check policies or permissions)", ja: "Windows によりロック画面の変更が拒否されました（ポリシーまたは権限を確認してください）", pt: "O Windows negou a alteração da tela de bloqueio (verifique políticas ou permissões)", zh: "Windows 拒绝更改锁屏界面（请检查策略或权限）", cs: "Windows zamítl změnu zamykací obrazovky (zkontrolujte zásady nebo oprávnění)", es: "Windows denegó el cambio de la pantalla de bloqueo (comprueba directivas o permisos)", de: "Windows hat die Änderung des Sperrbildschirms verweigert (Richtlinien oder Berechtigungen prüfen)", fr: "Windows a refusé de modifier l’écran de verrouillage (vérifiez les stratégies ou les autorisations)", tr: "Windows kilit ekranını değiştirmeyi reddetti (ilkeleri veya izinleri kontrol et)", tw: "Windows 拒絕變更鎖定畫面（請檢查原則或權限）", ko: "Windows에서 잠금 화면 변경을 거부했습니다(정책 또는 권한을 확인하세요)", uk: "Windows заборонила зміну екрана блокування (перевірте політики або права доступу)", pl: "Windows odmówił zmiany ekranu blokady (sprawdź zasady lub uprawnienia)").into();
    }
    let msg = if detail.trim().is_empty() { format!("0x{:08X}", code as u32) } else { detail.trim().to_string() };
    tf!("Не удалось задать обои экрана блокировки: {}", "Could not set lock screen wallpaper: {}", ja: "ロック画面の壁紙を設定できませんでした: {}", pt: "Não foi possível definir o papel de parede da tela de bloqueio: {}", zh: "无法设置锁屏壁纸：{}", cs: "Nepodařilo se nastavit tapetu zamykací obrazovky: {}", es: "No se pudo establecer el fondo de pantalla de bloqueo: {}", de: "Sperrbildschirm-Hintergrund konnte nicht festgelegt werden: {}", fr: "Impossible de définir le fond d’écran de verrouillage : {}", tr: "Kilit ekranı duvar kâğıdı ayarlanamadı: {}", tw: "無法設定鎖定畫面桌布：{}", ko: "잠금 화면 배경을 설정할 수 없습니다: {}", uk: "Не вдалося встановити шпалери екрана блокування: {}", pl: "Nie udało się ustawić tapety ekranu blokady: {}", msg)
}

/// Applies `path` as the current user's lock screen wallpaper through WinRT `LockScreen::SetImageFileAsync`.
pub fn apply_file(path: &Path) -> Result<(), String> {
    validate_lock_image_path(path)?;
    let abs = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    // Windows' TranscodedWallpaper has no file extension; copy it briefly with its detected extension so WinRT accepts it.
    let _temp = if abs.extension().is_none() {
        let ext = sniff_image_ext(&abs).unwrap_or("jpg");
        let tmp = std::env::temp_dir().join(format!("winrust-lockscreen-{}.{ext}", std::process::id()));
        std::fs::copy(&abs, &tmp).map_err(|e| format_winrt_error(0, &e.to_string()))?;
        Some(TempCopy(tmp))
    } else {
        None
    };
    let target = _temp.as_ref().map_or(abs.as_path(), |t| t.0.as_path());
    let winrt_path = winrt_file_path(target);
    crate::com::hold_mta();
    let file = StorageFile::GetFileFromPathAsync(&HSTRING::from(&winrt_path))
        .and_then(|op| op.join())
        .map_err(|e| format_winrt_error(e.code().0, &e.message()))?;
    LockScreen::SetImageFileAsync(&file)
        .and_then(|op| op.join())
        .map_err(|e| format_winrt_error(e.code().0, &e.message()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn winrt_file_path_strips_extended_prefixes_and_normalizes_slashes() {
        assert_eq!(winrt_file_path(Path::new(r"C:\Users\me\wall.jpg")), r"C:\Users\me\wall.jpg");
        assert_eq!(winrt_file_path(Path::new("C:/Users/me/wall.png")), r"C:\Users\me\wall.png");
        assert_eq!(winrt_file_path(Path::new(r"\\?\C:\Users\me\wall.jpg")), r"C:\Users\me\wall.jpg");
        assert_eq!(winrt_file_path(Path::new("//?/C:/Users/me/wall.jpg")), r"C:\Users\me\wall.jpg");
        assert_eq!(winrt_file_path(Path::new(r"\\?\UNC\server\share\img.jpg")), r"\\server\share\img.jpg");
        assert_eq!(winrt_file_path(Path::new(r"\\?\unc\server\share\img.jpg")), r"\\server\share\img.jpg");
        assert_eq!(winrt_file_path(Path::new(r"\\server\share\img.jpg")), r"\\server\share\img.jpg");
    }

    #[test]
    fn validate_lock_image_path_checks_existence_and_extensions() {
        let dir = std::env::temp_dir().join(format!("winrust-lock-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        assert!(validate_lock_image_path(Path::new("")).is_err());
        assert!(validate_lock_image_path(&dir).is_err());
        assert!(validate_lock_image_path(&dir.join("missing.jpg")).is_err());

        for bad in ["notes.txt", "run.exe", "script.rs", "noext"] {
            let p = dir.join(bad);
            std::fs::write(&p, b"not an image").unwrap();
            assert!(validate_lock_image_path(&p).is_err(), "{bad} should be rejected");
        }

        for good in ["a.jpg", "b.JPEG", "c.png", "d.bmp", "e.webp", "f.tif", "g.tiff", "h.jfif", "i.gif"] {
            let p = dir.join(good);
            std::fs::write(&p, b"placeholder").unwrap();
            assert!(validate_lock_image_path(&p).is_ok(), "{good} should be accepted");
        }

        let transcoded = dir.join("TranscodedWallpaper");
        std::fs::write(&transcoded, b"\xFF\xD8\xFF\xE0\x00\x10JFIF").unwrap();
        assert!(validate_lock_image_path(&transcoded).is_ok());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn format_winrt_error_distinguishes_access_denied() {
        let denied = format_winrt_error(E_ACCESSDENIED, "Access is denied.");
        assert!(denied.contains("запретила") || denied.contains("denied"), "{denied}");
        let other = format_winrt_error(0x8007_0057_u32 as i32, "invalid arg");
        assert!(other.contains("invalid arg"), "{other}");
        let empty = format_winrt_error(0x8007_0057_u32 as i32, "   ");
        assert!(empty.contains("0x80070057"), "{empty}");
    }
}
