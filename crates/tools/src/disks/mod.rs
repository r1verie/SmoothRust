//! Disks, partitions and volumes; open, rename, re-letter, and a new volume in free space (all but open need administrator).
//! Nothing here formats, deletes or resizes: those are left to Windows' own window, which a button opens.
//! `map.rs` draws the same disks as a picture below the list.
use crate::gui::*;
use std::cell::{Cell, RefCell};
use std::ptr::{null, null_mut};
use windows_sys::Win32::{
    Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE},
    Storage::FileSystem::*,
    System::{IO::DeviceIoControl, Ioctl::*},
};
use winrust_common::{t, tf};

mod map;
mod menu;
mod ops;

use ops::{create, letter, open, rename, windows_own};

#[derive(Clone, Default)]
pub(super) struct Volume {
    pub(super) guid: String, // \\?\Volume{..}\
    pub(super) mount: String, // "C:\" or empty
    pub(super) label: String,
    pub(super) fs: String,
    pub(super) free: u64,
    pub(super) disk: Option<(u32, i64)>, // disk number, starting offset
    pub(super) hidden: bool, // on a partition for starting or recovering the computer
}

thread_local! {
    pub(super) static ROWS: RefCell<Vec<Option<Volume>>> = const { RefCell::new(Vec::new()) }; // one per list row
    pub(super) static LIST: Cell<isize> = const { Cell::new(0) };
    pub(super) static HEADS: RefCell<Vec<(usize, u32)>> = const { RefCell::new(Vec::new()) }; // (list row, disk number) of disk lines
}

pub(super) fn list_h() -> HWND {
    LIST.get() as HWND
}

pub fn size_text(n: u64) -> String {
    let units = ["B", "KB", "MB", "GB", "TB", "PB"];
    let mut v = n as f64;
    let mut u = 0;
    while v >= 1024.0 && u < units.len() - 1 {
        v /= 1024.0;
        u += 1;
    }
    if u == 0 { format!("{n} B") } else { format!("{v:.1} {}", units[u]) }
}

/// Opened with no access rights: the queries below need none, so no administrator either.
pub(super) fn device(path: &str) -> Option<HANDLE> {
    let h = unsafe { CreateFileW(w(path).as_ptr(), 0, FILE_SHARE_READ | FILE_SHARE_WRITE, null(), OPEN_EXISTING, 0, null_mut()) };
    (h != INVALID_HANDLE_VALUE).then_some(h)
}

/// The result of an ioctl in a buffer aligned for its structures.
pub(super) fn ioctl(h: HANDLE, code: u32, input: &[u8]) -> Option<Vec<u64>> {
    let mut out = vec![0u64; 4096];
    let mut n = 0;
    let ok = unsafe { DeviceIoControl(h, code, input.as_ptr().cast(), input.len() as u32, out.as_mut_ptr().cast(), (out.len() * 8) as u32, &mut n, null_mut()) };
    (ok != 0).then_some(out)
}

pub(super) fn volumes() -> Vec<Volume> {
    let mut all = vec![];
    let mut name = [0u16; 64];
    let find = unsafe { FindFirstVolumeW(name.as_mut_ptr(), 64) };
    if find == INVALID_HANDLE_VALUE {
        return all;
    }
    loop {
        let mut v = Volume { guid: from_w(&name), ..Default::default() };
        let mut paths = [0u16; 1024];
        let mut n = 0;
        if unsafe { GetVolumePathNamesForVolumeNameW(name.as_ptr(), paths.as_mut_ptr(), 1024, &mut n) } != 0 {
            v.mount = from_w(&paths);
        }
        let (mut label, mut fs) = ([0u16; 261], [0u16; 261]);
        if unsafe { GetVolumeInformationW(name.as_ptr(), label.as_mut_ptr(), 261, null_mut(), null_mut(), null_mut(), fs.as_mut_ptr(), 261) } != 0 {
            (v.label, v.fs) = (from_w(&label), from_w(&fs));
        }
        unsafe { GetDiskFreeSpaceExW(name.as_ptr(), &mut v.free, null_mut(), null_mut()) };
        if let Some(h) = device(v.guid.trim_end_matches('\\')) {
            if let Some(b) = ioctl(h, IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS, &[]) {
                let e = unsafe { &*(b.as_ptr() as *const VOLUME_DISK_EXTENTS) };
                if e.NumberOfDiskExtents > 0 {
                    v.disk = Some((e.Extents[0].DiskNumber, e.Extents[0].StartingOffset));
                }
            }
            unsafe { CloseHandle(h) };
        }
        all.push(v);
        if unsafe { FindNextVolumeW(find, name.as_mut_ptr(), 64) } == 0 {
            break;
        }
    }
    unsafe { FindVolumeClose(find) };
    all
}

pub(super) fn device_offline(h: HANDLE) -> bool {
    ioctl(h, IOCTL_DISK_GET_DISK_ATTRIBUTES, &[]).is_some_and(|b| unsafe { (*(b.as_ptr() as *const GET_DISK_ATTRIBUTES)).Attributes } & DISK_ATTRIBUTE_OFFLINE != 0)
}

pub(super) fn model(h: HANDLE) -> String {
    let mut q: STORAGE_PROPERTY_QUERY = unsafe { std::mem::zeroed() };
    q.PropertyId = StorageDeviceProperty;
    q.QueryType = PropertyStandardQuery;
    let q = unsafe { std::slice::from_raw_parts(&q as *const _ as *const u8, size_of::<STORAGE_PROPERTY_QUERY>()) };
    let Some(b) = ioctl(h, IOCTL_STORAGE_QUERY_PROPERTY, q) else { return String::new() };
    let off = unsafe { (*(b.as_ptr() as *const STORAGE_DEVICE_DESCRIPTOR)).ProductIdOffset } as usize;
    let bytes = unsafe { std::slice::from_raw_parts(b.as_ptr() as *const u8, b.len() * 8) };
    if off == 0 || off >= bytes.len() {
        return String::new();
    }
    String::from_utf8_lossy(bytes[off..].split(|&c| c == 0).next().unwrap_or(&[])).trim().to_string()
}

pub(super) fn load() {
    let mut volumes = volumes();
    let mut rows: Vec<Option<Volume>> = vec![];
    clear(list_h());
    let mut add = |cells: [&str; 6], v: Option<Volume>| {
        row(list_h(), &cells);
        rows.push(v);
    };
    let mut heads = vec![];
    let mut disks = vec![];
    let mut at = 0;
    let volume_cells = |v: &Volume| (v.mount.clone(), v.label.clone(), v.fs.clone(), if v.fs.is_empty() { String::new() } else { size_text(v.free) });
    for n in 0..64u32 {
        let Some(h) = device(&format!(r"\\.\PhysicalDrive{n}")) else { continue };
        let size = ioctl(h, IOCTL_DISK_GET_DRIVE_GEOMETRY_EX, &[]).map_or(0, |b| unsafe { (*(b.as_ptr() as *const DISK_GEOMETRY_EX)).DiskSize } as u64);
        let head = at;
        heads.push((at, n));
        add([&tf!("Диск {n}: {}", "Disk {n}: {}", ar: "القرص {n}: {}", zh: "磁盘 {n}: {}", tw: "磁碟 {n}: {}", uk: "Диск {n}: {}", es: "Disco {n}: {}", fr: "Disque {n} : {}", de: "Datenträger {n}: {}", tr: "Disk {n}: {}", pl: "Dysk {n}: {}", model(h)), "", "", "", &size_text(size), ""], None);
        at += 1;
        let (mut parts, mut style) = (vec![], None);
        if let Some(b) = ioctl(h, IOCTL_DISK_GET_DRIVE_LAYOUT_EX, &[]) {
            let layout = b.as_ptr() as *const DRIVE_LAYOUT_INFORMATION_EX;
            style = Some(unsafe { (*layout).PartitionStyle } as i32);
            let count = unsafe { (*layout).PartitionCount as usize }.min(128);
            let first = unsafe { std::ptr::addr_of!((*layout).PartitionEntry) as *const PARTITION_INFORMATION_EX };
            for i in 0..count {
                let p = unsafe { &*first.add(i) };
                if p.PartitionLength == 0 || p.PartitionNumber == 0 {
                    continue;
                }
                let v = volumes.iter().position(|v| v.disk == Some((n, p.StartingOffset))).map(|i| Volume { hidden: map::hidden(p), ..volumes.remove(i) });
                parts.push(map::part(p, v.as_ref(), at));
                let (mount, label, fs, free) = v.as_ref().map(volume_cells).unwrap_or_default();
                add([&format!("    {} {}", t!("Раздел", "Partition", ar: "القسم", zh: "分区", tw: "磁碟分割", uk: "Розділ", es: "Partición", fr: "Partition", de: "Partition", tr: "Bölüm", pl: "Partycja"), p.PartitionNumber), &mount, &label, &fs, &size_text(p.PartitionLength as u64), &free], v);
                at += 1;
            }
        }
        // a volume straight on the disk, with no partition: the picture must not call that space free
        if parts.is_empty() && volumes.iter().any(|v| v.disk.is_some_and(|d| d.0 == n)) {
            style = None;
        }
        disks.push(map::disk(h, n, size, style, head, parts));
        unsafe { CloseHandle(h) };
    }
    // optical drives, RAM disks: volumes on no listed disk
    for v in volumes {
        let (mount, label, fs, free) = volume_cells(&v);
        add([t!("Другой том", "Other volume", ar: "وحدة تخزين أخرى", zh: "其他卷", tw: "其他磁碟區", uk: "Інший том", es: "Otro volumen", fr: "Autre volume", de: "Anderes Volume", tr: "Diğer birim", pl: "Inny wolumin"), &mount, &label, &fs, "", &free], Some(v));
    }
    ROWS.set(rows);
    HEADS.set(heads);
    map::set(disks);
}

pub(super) fn current(h: HWND) -> Option<Volume> {
    let v = selected(list_h()).and_then(|i| ROWS.with_borrow(|r| r.get(i).cloned().flatten()));
    if v.is_none() {
        info(h, t!("Выберите том", "Select a volume", ar: "تحديد وحدة تخزين", zh: "请选择一个卷", tw: "請選擇磁碟區", uk: "Виберіть том", es: "Seleccione un volumen", fr: "Sélectionnez un volume", de: "Wählen Sie ein Volume aus", tr: "Bir birim seç", pl: "Wybierz wolumin"));
    }
    v
}


unsafe extern "system" fn proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_CREATE => {
            LIST.set(list(h, 1, &[(t!("Диск / раздел", "Disk / partition", ar: "القرص / القسم", zh: "磁盘 / 分区", tw: "磁碟 / 磁碟分割", uk: "Диск / розділ", es: "Disco / partición", fr: "Disque / partition", de: "Datenträger / Partition", tr: "Disk / bölüm", pl: "Dysk / partycja"), 260), (t!("Буква", "Letter", ar: "الحرف", zh: "驱动器号", tw: "代號", uk: "Літера", es: "Letra", fr: "Lettre", de: "Buchst.", tr: "Harf", pl: "Litera"), 60), (t!("Метка", "Label", ar: "التسمية", zh: "卷标", tw: "標籤", uk: "Мітка", es: "Etiqueta", fr: "Nom", de: "Bezeichnung", tr: "Etiket", pl: "Etykieta"), 150), (t!("Файловая система", "File system", ar: "نظام الملفات", zh: "文件系统", tw: "檔案系統", uk: "Файлова система", es: "Sistema de archivos", fr: "Système de fichiers", de: "Dateisystem", tr: "Dosya sistemi", pl: "System plików"), 110), (t!("Размер", "Size", ar: "الحجم", zh: "大小", tw: "大小", uk: "Розмір", es: "Tamaño", fr: "Taille", de: "Größe", tr: "Boyut", pl: "Rozmiar"), 90), (t!("Свободно", "Free", ar: "حر", zh: "可用空间", tw: "可用空間", uk: "Вільно", es: "Libre", fr: "Libre", de: "Frei", tr: "Boş", pl: "Wolne"), 90)]) as isize);
            map::create(h);
            own_title(h, false);
            let mut items: Vec<Item> = vec![
                (1, t!("Открыть", "Open", ar: "فتح", zh: "打开", tw: "開啟", uk: "Відкрити", es: "Abrir", fr: "Ouvrir", de: "Öffnen", tr: "Aç", pl: "Otwórz")),
                (2, t!("Изменить метку…", "Change label…", ar: "تغيير التسمية…", zh: "更改卷标…", tw: "變更標籤…", uk: "Змінити мітку…", es: "Cambiar etiqueta…", fr: "Modifier le nom…", de: "Bezeichnung ändern…", tr: "Etiketi değiştir…", pl: "Zmień etykietę…")),
                (3, t!("Изменить букву…", "Change letter…", ar: "تغيير الحرف…", zh: "更改驱动器号…", tw: "變更磁碟機代號…", uk: "Змінити літеру…", es: "Cambiar letra…", fr: "Modifier la lettre…", de: "Buchstaben ändern…", tr: "Harfi değiştir…", pl: "Zmień literę…")),
                (0, ""),
                (8, t!("Создать том на диске…", "New volume on disk…", ar: "وحدة تخزين جديدة على القرص…", zh: "在磁盘上新建卷…", tw: "在磁碟上建立新磁碟區…", uk: "Створити том на диску…", es: "Nuevo volumen en el disco…", fr: "Nouveau volume sur le disque…", de: "Neues Volume auf dem Datenträger…", tr: "Diskte yeni birim…", pl: "Nowy wolumin na dysku…")),
                (6, t!("Управление дисками Windows", "Windows Disk Management")),
                (0, ""),
                (4, t!("Обновить\tF5", "Refresh\tF5", ar: "تحديث\tF5", zh: "刷新\tF5", tw: "重新整理\tF5", uk: "Оновити\tF5", es: "Actualizar\tF5", fr: "Actualiser\tF5", de: "Aktualisieren\tF5", tr: "Yenile\tF5", pl: "Odśwież\tF5")),
            ];
            if !winrust_common::proc::elevated() {
                items.push((5, t!("Перезапустить от администратора", "Restart as administrator", ar: "إعادة التشغيل كمسؤول", zh: "以管理员身份重新启动", tw: "以系統管理員身分重新啟動", uk: "Перезапустити від адміністратора", es: "Reiniciar como administrador", fr: "Redémarrer en tant qu’administrateur", de: "Als Administrator neu starten", tr: "Yönetici olarak yeniden başlat", pl: "Uruchom ponownie jako administrator")));
            }
            command_row_of(h, &[(t!("Действие", "Action", ar: "الإجراء", zh: "操作", tw: "動作", uk: "Дія", es: "Acción", fr: "Action", de: "Aktion", tr: "Eylem", pl: "Akcja"), &items)], quick());
            load();
        }
        WM_SIZE => {
            let (cx, cy) = client(h);
            let bar = winrust_common::caption::height(h);
            place_commands(h, quick(), bar + px(4));
            let top = bar + px(36);
            let list = (cy - top) * 11 / 20;
            place(list_h(), 0, top, cx, list);
            place(map::map_h(), 0, top + list, cx, cy - top - list);
        }
        WM_NOTIFY => {
            match notification(lp) {
                (1, NM_DBLCLK) => open(h),
                (1, LVN_ITEMCHANGED) => map::follow(),
                _ => {}
            }
        }
        WM_CONTEXTMENU if [list_h(), map::map_h()].contains(&(wp as HWND)) => menu::open(h, lp),
        WM_GETMINMAXINFO => no_smaller(lp, 640, 420),
        WM_COMMAND if lp != 0 => {
            if let Some(cmd) = row_command(h, wp, list_h()) {
                send(h, WM_COMMAND, cmd, 0);
            }
        }
        WM_COMMAND => match wp & 0xffff {
            1 => open(h),
            2 => rename(h),
            3 => letter(h),
            4 => load(),
            5 => elevate(h),
            6 => windows_own(h),
            8 => create(h),
            _ => {}
        },
        WM_DESTROY => unsafe { PostQuitMessage(0) },
        _ => return unsafe { DefWindowProcW(h, msg, wp, lp) },
    }
    0
}

/// Which commands have a button of their own.
fn quick() -> &'static [usize] {
    if winrust_common::proc::elevated() { &[8, 6] } else { &[8, 6, 5] }
}

pub const CLASS: &str = "SmoothDisks";

/// `name`: that of the program. `icon`: the number of its icon.
pub fn run(name: &'static str, icon: u16) {
    if already_open(CLASS) {
        return;
    }
    ICON.store(icon, std::sync::atomic::Ordering::Relaxed);
    let _ = TITLE.set(name);
    let h = window(CLASS, &admin_title(name), 860, 640, proc, MAIN, 0);
    keep_focus(h);
    crate::gui::run(h, &[(false, VK_F5, 4)]);
}

#[cfg(test)]
mod tests {
    use super::ops::{movable, gigabytes, mount_point};
    use super::size_text;

    #[test]
    fn sizes_and_letters() {
        assert_eq!(movable("D:\\", "C:", r"C:\a\w.exe"), Some('D'));
        for (mount, exe) in [("C:\\", r"C:\w.exe"), ("c:\\", "x"), ("E:\\", r"e:\w.exe"), ("", "x"), ("D:\\mnt\\", "x"), ("A:\\", "x")] {
            assert_eq!(movable(mount, "C:", exe), None, "{mount}");
        }
        assert_eq!(gigabytes("1,5"), Some(3 << 29));
        for bad in ["", "-1", "0", "1; format c:", "inf", "nan"] {
            assert_eq!(gigabytes(bad), None, "{bad}");
        }
        assert_eq!(size_text(512), "512 B");
        assert_eq!(size_text(1536), "1.5 KB");
        assert_eq!(size_text(2 << 40), "2.0 TB");
        assert_eq!(mount_point(" d: ").as_deref(), Some("D:\\"));
        for bad in ["", "a", "dd", "1", "ё"] {
            assert_eq!(mount_point(bad), None);
        }
    }
}
