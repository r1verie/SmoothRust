use super::{HEADS, Volume, current, list_h, load};
use crate::gui::*;
use std::ptr::null;
use windows_sys::Win32::{
    Storage::FileSystem::{
        DeleteVolumeMountPointW, GetLogicalDrives, GetVolumeNameForVolumeMountPointW,
        SetVolumeLabelW, SetVolumeMountPointW,
    },
    UI::Shell::ShellExecuteW,
};
use winrust_common::{t, tf};

pub(super) fn denied(h: HWND) {
    let e = std::io::Error::last_os_error();
    info(h, &format!("{e}\n\n{}", t!("Нужны права администратора: меню «Действие».", "Administrator rights are needed: see the Action menu.", zh: "需要管理员权限：请使用“操作”菜单。", tw: "需要系統管理員權限：請見「動作」選單。", uk: "Потрібні права адміністратора: меню «Дія».", ar: "حقوق المسؤول مطلوبة: راجع قائمة الإجراء.", es: "Se necesitan derechos de administrador: consulte el menú Acción.", fr: "Il faut les droits d’administrateur : voir le menu Action.", de: "Administratorrechte sind erforderlich: siehe Menü „Aktion“.", tr: "Yönetici hakları gerekiyor: Eylem menüsüne bakın.", pl: "Wymagane są uprawnienia administratora: zobacz menu Akcja.")));
}

/// The selected volume, unless it is there for starting or recovering the computer.
fn changeable(h: HWND) -> Option<Volume> {
    let v = current(h)?;
    if v.hidden {
        info(h, t!("Этот раздел нужен для запуска или восстановления компьютера, он остаётся как есть", "This partition is for starting or recovering the computer: it stays as it is"));
        return None;
    }
    Some(v)
}

pub(super) fn rename(h: HWND) {
    let Some(v) = changeable(h) else { return };
    let Some(label) = prompt(h, t!("Новая метка тома", "New volume label", ar: "تسمية وحدة التخزين الجديدة", zh: "新卷标", tw: "新磁碟區標籤", uk: "Нова мітка тома", es: "Etiqueta del nuevo volumen", fr: "Nouveau nom du volume", de: "Neue Volumebezeichnung", tr: "Yeni birim etiketi", pl: "Nowa etykieta woluminu"), &v.label) else { return };
    if unsafe { SetVolumeLabelW(w(&v.guid).as_ptr(), w(&label).as_ptr()) } == 0 {
        denied(h);
    }
    load();
}

/// "d", "D:" -> "D:\". A and B are left alone.
pub fn mount_point(s: &str) -> Option<String> {
    let s = s.trim().trim_end_matches(['\\', ':']);
    let c = s.chars().next()?.to_ascii_uppercase();
    (s.len() == 1 && ('C'..='Z').contains(&c)).then(|| format!("{c}:\\"))
}

pub(super) fn letter(h: HWND) {
    let Some(v) = changeable(h) else { return };
    if !v.mount.is_empty() && v.mount.len() != 3 {
        return info(h, t!("Том подключён в папку, здесь его не переназначить", "The volume is mounted in a folder; it cannot be changed here", ar: "وحدة التخزين مثبّتة في مجلد؛ لا يمكن تغييرها هنا", zh: "此卷已装载到文件夹中，无法在此处更改", tw: "此磁碟區已掛接至資料夾，無法在此變更", uk: "Том підключено до теки, тут його не перепризначити", es: "El volumen está montado en una carpeta; no se puede cambiar aquí", fr: "Le volume est monté dans un dossier ; il ne peut pas être modifié ici", de: "Das Volume ist in einem Ordner bereitgestellt; es kann hier nicht geändert werden", tr: "Birim bir klasöre bağlı; burada değiştirilemez", pl: "Wolumin jest zamontowany w folderze; nie można go tu zmienić"));
    }
    if !free_letter(&v) {
        return info(h, t!("Диск Windows и диск этой программы сохраняют свою букву", "The drive of Windows and the one of this program keep their letters"));
    }
    let Some(s) = prompt(h, t!("Новая буква (пусто — убрать)", "New letter (empty removes it)", ar: "الحرف الجديد (الفارغ يزيله)", zh: "新驱动器号 (留空则删除驱动器号)", tw: "新磁碟機代號 (留空以移除)", uk: "Нова літера (порожньо — прибрати)", es: "Nueva letra (vacío la quita)", fr: "Nouvelle lettre (vide pour la retirer)", de: "Neuer Buchstabe (leer entfernt ihn)", tr: "Yeni harf (boş bırakmak kaldırır)", pl: "Nowa litera (puste usuwa ją)"), v.mount.get(..1).unwrap_or("")) else { return };
    let new = if s.trim().is_empty() {
        None
    } else {
        match mount_point(&s) {
            Some(m) if unsafe { GetLogicalDrives() } & (1 << (m.as_bytes()[0] - b'A')) == 0 => Some(m),
            _ => return info(h, t!("Эта буква занята или не подходит", "That letter is taken or not valid", ar: "هذا الحرف مستخدم أو غير صالح", zh: "该驱动器号已被占用或无效", tw: "此磁碟機代號已被使用或無效", uk: "Ця літера зайнята або не підходить", es: "Esa letra está ocupada o no es válida", fr: "Cette lettre est déjà prise ou n’est pas valide", de: "Dieser Buchstabe ist vergeben oder ungültig", tr: "Bu harf kullanılıyor veya geçerli değil", pl: "Ta litera jest zajęta lub nieprawidłowa")),
        }
    };
    if !v.mount.is_empty() && !confirm(h, &tf!("Программы, которые обращаются к {}, перестанут находить файлы. Продолжить?", "Programs that use {} will no longer find their files. Continue?", ar: "لن تعثر البرامج التي تستخدم {} على ملفاتها بعد الآن. متابعة؟", zh: "使用 {} 的程序将无法再找到其文件。要继续吗？", tw: "使用 {} 的程式將無法再找到檔案。確定要繼續嗎？", uk: "Програми, які звертаються до {}, перестануть знаходити файли. Продовжити?", es: "Los programas que usan {} dejarán de encontrar sus archivos. ¿Continuar?", fr: "Les programmes qui utilisent {} ne trouveront plus leurs fichiers. Continuer ?", de: "Programme, die {} verwenden, finden ihre Dateien nicht mehr. Fortfahren?", tr: "{} kullanan programlar dosyalarını artık bulamayacak. Devam edilsin mi?", pl: "Programy korzystające z {} nie znajdą już swoich plików. Kontynuować?", v.mount)) {
        return;
    }
    if !v.mount.is_empty() && !still_there(h, &v) {
        return;
    }
    // a volume holds one letter here: free the old one first and give it back if the new one fails
    if !v.mount.is_empty() && unsafe { DeleteVolumeMountPointW(w(&v.mount).as_ptr()) } == 0 {
        return denied(h);
    }
    if let Some(m) = new {
        if unsafe { SetVolumeMountPointW(w(&m).as_ptr(), w(&v.guid).as_ptr()) } == 0 {
            denied(h);
            if !v.mount.is_empty() {
                unsafe { SetVolumeMountPointW(w(&v.mount).as_ptr(), w(&v.guid).as_ptr()) };
            }
        }
    }
    load();
}

pub(super) fn open(h: HWND) {
    let Some(v) = current(h) else { return };
    if !v.mount.is_empty() {
        unsafe { ShellExecuteW(h, w("open").as_ptr(), w(&v.mount).as_ptr(), null(), null(), SW_SHOW) };
    }
}

/// The letter of a volume that may get another one: "D:\\" that is neither the system drive nor the one holding `exe`.
pub fn movable(mount: &str, system: &str, exe: &str) -> Option<char> {
    let m = mount_point(mount).filter(|m| mount.len() == 3 && m.eq_ignore_ascii_case(mount))?;
    let on = |path: &str| path.get(..2).is_some_and(|p| p.eq_ignore_ascii_case(&m[..2]));
    (!on(system) && !on(exe)).then(|| m.as_bytes()[0] as char)
}

/// May the letter of `v` be changed? One that has none may get one.
pub(super) fn free_letter(v: &Volume) -> bool {
    let system = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into());
    let exe = std::env::current_exe().map(|p| p.display().to_string()).unwrap_or_default();
    v.mount.is_empty() || movable(&v.mount, &system, &exe).is_some()
}

/// The letter still leads to the volume that was picked: after a stick is swapped, the list still shows the old one.
pub(super) fn still_there(h: HWND, v: &Volume) -> bool {
    let mut guid = [0u16; 64];
    let same = unsafe { GetVolumeNameForVolumeMountPointW(w(&v.mount).as_ptr(), guid.as_mut_ptr(), 64) } != 0 && from_w(&guid).eq_ignore_ascii_case(&v.guid);
    if !same {
        info(h, &tf!("Диск {} сменился, список обновлён. Ничего не изменено.", "Drive {} has changed, the list was refreshed. Nothing was done.", ar: "تغيّر محرك الأقراص {}، وتم تحديث القائمة. لم يُنفّذ شيء.", zh: "驱动器 {} 已发生变化，列表已刷新。未执行任何操作。", tw: "磁碟機 {} 已變更，清單已重新整理。未進行任何修改。", uk: "Диск {} змінився, список оновлено. Нічого не змінено.", es: "La unidad {} ha cambiado, se actualizó la lista. No se hizo nada.", fr: "Le lecteur {} a changé, la liste a été actualisée. Rien n’a été fait.", de: "Laufwerk {} hat sich geändert, die Liste wurde aktualisiert. Es wurde nichts getan.", tr: "{} sürücüsü değişti, liste yenilendi. Hiçbir işlem yapılmadı.", pl: "Dysk {} zmienił się, lista została odświeżona. Nic nie zrobiono.", v.mount));
        load();
    }
    same
}

fn powershell_program() -> String {
    winrust_common::launch::system_program("powershell")
}

/// One Storage command; only numbers and a checked letter ever go into it.
pub(super) fn storage(h: HWND, command: String) {
    use std::os::windows::process::CommandExt;
    let script = format!("$ErrorActionPreference='Stop'; [Console]::OutputEncoding=[Text.Encoding]::UTF8; try {{ {command} | Out-Null }} catch {{ [Console]::Out.Write($_.Exception.Message); exit 1 }}");
    // the window waits for the command
    let out = std::process::Command::new(powershell_program())
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .creation_flags(0x0800_0000)
        .output();
    match out {
        Ok(o) if o.status.success() => {}
        Ok(o) => info(h, &format!("{}\n\n{}", String::from_utf8_lossy(&o.stdout).trim(), t!("Возможно, нужны права администратора: меню «Действие».", "Administrator rights may be needed: see the Action menu.", zh: "可能需要管理员权限：请使用“操作”菜单。", tw: "可能需要系統管理員權限：請見「動作」選單。", uk: "Можливо, потрібні права адміністратора: див. меню «Дія».", ar: "قد تكون حقوق المسؤول مطلوبة: راجع قائمة الإجراء.", es: "Pueden necesitarse derechos de administrador: consulte el menú Acción.", fr: "Les droits d’administrateur sont peut-être nécessaires : voir le menu Action.", de: "Möglicherweise sind Administratorrechte erforderlich: siehe Menü „Aktion“.", tr: "Yönetici hakları gerekebilir: Eylem menüsüne bakın.", pl: "Mogą być wymagane uprawnienia administratora: zobacz menu Akcja."))),
        Err(e) => info(h, &e.to_string()),
    }
    load();
}

/// "12,5" GB -> bytes.
pub fn gigabytes(s: &str) -> Option<u64> {
    let v: f64 = s.trim().replace(',', ".").parse().ok()?;
    (0.01..1e7).contains(&v).then_some((v * (1u64 << 30) as f64) as u64)
}

/// NTFS needs a little to begin with.
const SMALLEST: u64 = 16 << 20;

/// A new NTFS volume in the free space of the selected disk; nothing existing is touched.
pub(super) fn create(h: HWND) {
    let row = selected(list_h());
    let Some(n) = HEADS.with_borrow(|v| v.iter().find(|d| Some(d.0) == row).map(|d| d.1)) else {
        return info(h, t!("Выберите строку диска", "Select a disk line", ar: "تحديد سطر قرص", zh: "请选择磁盘所在的行", tw: "請選擇磁碟列", uk: "Виберіть рядок диска", es: "Seleccione una línea de disco", fr: "Sélectionnez la ligne d’un disque", de: "Wählen Sie die Zeile eines Datenträgers aus", tr: "Bir disk satırı seç", pl: "Wybierz wiersz dysku"));
    };
    // the largest stretch is what a new volume gets
    let room = super::map::room(n);
    if room < SMALLEST {
        return info(h, t!("На этом диске нет свободного места для нового тома", "This disk has no free space for a new volume: the space inside a partition does not count"));
    }
    let Some(s) = prompt(h, t!("Размер в гигабайтах (пусто — всё свободное)", "Size in gigabytes (empty = all free space)", ar: "الحجم بالغيغابايت (فارغ = كل المساحة الحرة)", zh: "大小 (GB，留空则使用全部可用空间)", tw: "大小 (GB，留空代表使用全部可用空間)", uk: "Розмір у гігабайтах (порожньо — усе вільне)", es: "Tamaño en gigabytes (vacío = todo el espacio libre)", fr: "Taille en gigaoctets (vide = tout l’espace libre)", de: "Größe in Gigabyte (leer = gesamter freier Platz)", tr: "Gigabayt olarak boyut (boş = tüm boş alan)", pl: "Rozmiar w gigabajtach (puste = całe wolne miejsce)"), "") else { return };
    let size = if s.trim().is_empty() {
        "-UseMaximumSize".to_string()
    } else {
        match gigabytes(&s) {
            Some(b) if b < SMALLEST || b > room => return info(h, &tf!("Свободно {}", "The free space is {}", super::size_text(room))),
            Some(b) => format!("-Size {b}"),
            None => return info(h, t!("Это не размер", "That is not a size", ar: "هذا ليس حجمًا", zh: "这不是有效的大小", tw: "這不是有效的大小", uk: "Це не розмір", es: "Ese no es un tamaño", fr: "Ce n’est pas une taille", de: "Ungültige Größe", tr: "Bu bir boyut değil", pl: "To nie jest rozmiar")),
        }
    };
    if confirm(h, &tf!("Создать новый том NTFS на диске {n}?", "Create a new NTFS volume on disk {n}?", ar: "إنشاء وحدة تخزين NTFS جديدة على القرص {n}؟", zh: "要在磁盘 {n} 上新建 NTFS 卷吗？", tw: "要在磁碟 {n} 上建立新的 NTFS 磁碟區嗎？", uk: "Створити новий том NTFS на диску {n}?", es: "¿Crear un nuevo volumen NTFS en el disco {n}?", fr: "Créer un nouveau volume NTFS sur le disque {n} ?", de: "Ein neues NTFS-Volume auf Datenträger {n} erstellen?", tr: "{n} numaralı diskte yeni bir NTFS birimi oluşturulsun mu?", pl: "Utworzyć nowy wolumin NTFS na dysku {n}?")) {
        // only the partition made here is formatted
        storage(h, format!("New-Partition -DiskNumber {n} {size} -AssignDriveLetter | Format-Volume -FileSystem NTFS -Confirm:$false"));
    }
}

/// What erases or moves data is left to Windows' own window.
pub(super) fn windows_own(h: HWND) {
    let file = winrust_common::launch::system_program("diskmgmt.msc");
    unsafe { ShellExecuteW(h, null(), w(&file).as_ptr(), null(), null(), SW_SHOW) };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_here_erases_a_drive() {
        let ours = [include_str!("mod.rs"), include_str!("map.rs"), include_str!("menu.rs"), include_str!("ops.rs")].concat();
        for (verb, what) in [("Remove", "-Partition"), ("Resize", "-Partition"), ("Clear", "-Disk"), ("Initialize", "-Disk"), ("SHFormat", "Drive")] {
            assert!(!ours.contains(&format!("{verb}{what}")), "{verb}{what}");
        }
        // the one format takes what New-Partition has just made, and nothing when that failed
        let format = format!("Format{}", "-Volume");
        assert_eq!(ours.matches(&format).count(), 1);
        assert!(ours.contains(&format!("-AssignDriveLetter | {format}")));
    }

    #[test]
    fn powershell_program_ignores_system_root_env() {
        let bogus = r"C:\winrust-bogus-systemroot";
        // in a process of its own: other tests start programs, and those need the real folder
        if !crate::alone("disks::ops::tests::powershell_program_ignores_system_root_env", &[("SystemRoot", bogus)]) {
            return;
        }
        assert_eq!(std::env::var("SystemRoot").as_deref(), Ok(bogus));
        let p = powershell_program();
        assert!(!p.to_ascii_lowercase().starts_with(&bogus.to_ascii_lowercase()), "{p}");
        assert!(p.to_ascii_lowercase().ends_with(r"\system32\windowspowershell\v1.0\powershell.exe"), "{p}");
        assert!(std::path::Path::new(&p).is_file(), "{p}");
    }
}

