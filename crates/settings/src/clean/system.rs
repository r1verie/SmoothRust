//! What belongs to Windows. A helper with administrator rights cleans it; it takes words, never a path.
use super::*;

pub(super) const FLAG: &str = "--clean";
const WORDS: [&str; 3] = ["temp", "updates", "components"];

fn windows() -> PathBuf {
    PathBuf::from(winrust_common::launch::windows_dir())
}

fn folders(word: &str) -> Vec<PathBuf> {
    match word {
        "temp" => vec![windows().join("Temp"), windows().join("Minidump"), PathBuf::from(winrust_common::launch::program_data_dir()).join("Microsoft/Windows/WER/ReportArchive"), PathBuf::from(winrust_common::launch::program_data_dir()).join("Microsoft/Windows/WER/ReportQueue")],
        "updates" => vec![windows().join("SoftwareDistribution/Download")],
        _ => vec![],
    }
}

/// An update waits for a restart: its files are not leftovers yet.
fn restart_due() -> bool {
    let there = |key: &str| unsafe {
        let mut h = null_mut();
        let ok = windows_sys::Win32::System::Registry::RegOpenKeyExW(HKEY_LOCAL_MACHINE, wide(key).as_ptr(), 0, windows_sys::Win32::System::Registry::KEY_READ, &mut h) == 0;
        if ok {
            windows_sys::Win32::System::Registry::RegCloseKey(h);
        }
        ok
    };
    there(r"SOFTWARE\Microsoft\Windows\CurrentVersion\WindowsUpdate\Auto Update\RebootRequired") || there(r"SOFTWARE\Microsoft\Windows\CurrentVersion\Component Based Servicing\RebootPending")
}

pub(super) fn items() -> Vec<Item> {
    let ask = t!("Windows спросит разрешение.", "Windows asks for permission.");
    let item = |word: &'static str, kind, name: &str, note: &str, bytes| Item { id: format!("windows-{word}"), kind, how: How::Windows(word), name: name.into(), note: format!("{note} {ask}"), paths: vec![], bytes, apps: &[] };
    // None when a folder is closed to us; what can be read is shown
    let size = |word: &str| folders(word).iter().filter(|p| p.exists()).map(|p| fs::read_dir(p).ok().map(|_| leftovers(p).iter().map(|q| size_of(q)).sum::<u64>())).sum::<Option<u64>>();
    let mut v = vec![item("temp", Kind::Junk, t!("Временные файлы и отчёты Windows", "Temporary files and reports of Windows"), t!("Старше двух дней.", "Older than two days."), size("temp"))];
    if !restart_due() {
        v.push(item("updates", Kind::Junk, t!("Кеш обновлений Windows", "Windows Update cache", ar: "ذاكرة Windows Update المؤقتة", ja: "Windows Update のキャッシュ", pt: "Cache do Windows Update", zh: "Windows 更新缓存", es: "Caché de Windows Update", de: "Windows-Update-Cache", fr: "Cache de Windows Update", tr: "Windows Update önbelleği", tw: "Windows Update 快取", uk: "Кеш оновлень Windows", pl: "Pamięć podręczna Windows Update"), t!("Уже установленные обновления. Что понадобится, Windows скачает заново.", "Updates that are already installed. Windows re-downloads what it needs.", ar: "التحديثات المثبّتة بالفعل. يعيد Windows تنزيل ما يحتاجه.", ja: "インストール済みの更新プログラムです。必要なものは Windows が再ダウンロードします。", pt: "Atualizações já instaladas. O Windows baixa de novo o que precisar.", zh: "已安装的更新。Windows 会重新下载所需内容。", es: "Actualizaciones que ya están instaladas. Windows vuelve a descargar lo que necesite.", de: "Bereits installierte Updates. Was benötigt wird, lädt Windows erneut herunter.", fr: "Mises à jour déjà installées. Windows retéléchargera ce dont il a besoin.", tr: "Zaten yüklenmiş güncellemeler. Gerekeni Windows yeniden indirir.", tw: "已安裝的更新。Windows 需要時會重新下載。", uk: "Уже встановлені оновлення. Усе потрібне Windows завантажить повторно.", pl: "Aktualizacje, które są już zainstalowane. Windows pobierze ponownie to, czego potrzebuje."), size("updates")));
        v.push(item("components", Kind::Own, t!("Старые версии компонентов Windows (WinSxS)", "Old versions of Windows components (WinSxS)", ar: "الإصدارات القديمة لمكونات Windows (WinSxS)", ja: "Windows コンポーネントの古いバージョン (WinSxS)", pt: "Versões antigas de componentes do Windows (WinSxS)", zh: "Windows 组件的旧版本 (WinSxS)", es: "Versiones antiguas de componentes de Windows (WinSxS)", de: "Alte Versionen von Windows-Komponenten (WinSxS)", fr: "Anciennes versions des composants de Windows (WinSxS)", tr: "Windows bileşenlerinin eski sürümleri (WinSxS)", tw: "Windows 元件的舊版本 (WinSxS)", uk: "Старі версії компонентів Windows (WinSxS)", pl: "Stare wersje składników Windows (WinSxS)"), t!("Остались от обновлений; удалить последние обновления после этого нельзя. Занимает несколько минут.", "Left by updates; updates installed before cannot be removed any more. Takes minutes."), None));
    }
    v
}

/// `--clean <words>`: the helper. 0 done, 1 not all of it, 2 not one of ours.
pub(crate) fn run_cli(args: &[String]) -> i32 {
    if args.is_empty() || !args.iter().all(|a| WORDS.contains(&a.as_str())) {
        return 2;
    }
    if !winrust_common::proc::elevated() {
        return 1;
    }
    let mut ok = true;
    for word in args {
        if word != "temp" && restart_due() {
            ok = false;
        } else if word == "components" {
            use std::os::windows::process::CommandExt;
            let dism = std::process::Command::new(winrust_common::launch::system_program("dism.exe")).args(["/Online", "/Cleanup-Image", "/StartComponentCleanup"]).creation_flags(0x0800_0000).status();
            ok &= dism.is_ok_and(|s| s.success());
        } else {
            for dir in folders(word).iter().filter(|d| !linked(d)) {
                for p in leftovers(dir) {
                    // users can write here: remove_dir_all holds the folders open, so no link put in between leads it away
                    let _ = if p.symlink_metadata().is_ok_and(|m| m.is_dir()) { fs::remove_dir_all(&p) } else { fs::remove_file(&p) };
                }
            }
        }
    }
    i32::from(!ok)
}
