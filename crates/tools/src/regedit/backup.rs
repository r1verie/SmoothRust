//! What a change takes away is kept as a .reg file first: "Import" puts it back. A key is kept whole, a value alone.
use super::{order::Value, ops::reg_exe, value::{readable, same_name}};
use crate::gui::*;
use std::path::PathBuf;
use windows_sys::Win32::System::SystemInformation::GetLocalTime;
use winrust_common::{reg, t};

pub(super) fn dir() -> Option<PathBuf> {
    Some(PathBuf::from(winrust_common::home::local()?).join("registry-backups"))
}

/// A new file, named after the time.
fn file() -> Option<PathBuf> {
    let dir = dir()?;
    std::fs::create_dir_all(&dir).ok()?;
    let mut n: SYSTEMTIME = unsafe { std::mem::zeroed() };
    unsafe { GetLocalTime(&mut n) };
    let name = format!("{}-{:02}-{:02} {:02}.{:02}.{:02}.{:03}", n.wYear, n.wMonth, n.wDay, n.wHour, n.wMinute, n.wSecond, n.wMilliseconds);
    (0..100).map(|i| dir.join(if i == 0 { format!("{name}.reg") } else { format!("{name} {i}.reg") })).find(|f| !f.exists())
}

fn told(h: HWND, ok: bool) -> bool {
    if !ok {
        info(h, t!("Не удалось сохранить копию, ничего не изменено", "Could not save a backup, nothing was changed"));
    }
    ok
}

/// The key with everything in it. false = no backup, so do not go on.
pub(super) fn key(h: HWND, path: &str) -> bool {
    told(h, file().is_some_and(|f| reg_exe(&["export".as_ref(), path.as_ref(), f.as_os_str(), "/y".as_ref()])))
}

/// One value as it is now, `shown` as the list has it. false = no backup, so do not go on.
pub(super) fn value(h: HWND, path: &str, shown: &Value) -> bool {
    let now = reg::values(&readable(path)).into_iter().find(|v| same_name(&v.0, &shown.0));
    let text = text(path, now.as_ref().unwrap_or(shown));
    told(h, file().is_some_and(|f| std::fs::write(f, text).is_ok()))
}

/// The .reg file of one value, whatever its type: UTF-16 with its mark, as Windows writes it.
fn text(path: &str, (name, ty, data): &Value) -> Vec<u8> {
    let name = if name.is_empty() { "@".into() } else { format!("\"{}\"", name.replace('\\', r"\\").replace('"', "\\\"")) };
    let data = data.iter().map(|b| format!("{b:02x}")).collect::<Vec<_>>().join(",");
    let s = format!("\u{feff}Windows Registry Editor Version 5.00\r\n\r\n[{path}]\r\n{name}=hex({ty:x}):{data}\r\n\r\n");
    s.encode_utf16().flat_map(u16::to_le_bytes).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_kept_value_comes_back_as_it_was() {
        let key = format!(r"HKEY_CURRENT_USER\Software\SmoothRegistryTest{}", std::process::id());
        let file = std::env::temp_dir().join(format!("smooth-registry-{}.reg", std::process::id()));
        let long: Vec<u8> = (0..5000u32).map(|i| (i * 7) as u8).collect();
        for (name, ty, data) in [("", 1, vec![97, 0, 0, 0]), (r#"a\b "c" é]="#, 7, vec![97, 0, 0, 0, 0, 0]), ("n", 4, vec![1, 2, 3, 4]), ("odd", 1, vec![97, 0, 7]), ("none", 0, vec![]), ("long", 3, long), ("q", 11, vec![9; 8])] {
            let was: Value = (name.into(), ty, data);
            std::fs::write(&file, text(&key, &was)).unwrap();
            assert!(reg_exe(&["import".as_ref(), file.as_os_str()]), "{name}");
            let now = reg::values(&key).into_iter().find(|v| v.0 == was.0).unwrap();
            // of a damaged text Windows drops the half letter, everything else is the same to the byte
            assert!(now == was || name == "odd" && now.1 == 1 && now.2.starts_with(&was.2[..2]), "{name}: {now:?}");
        }
        assert_eq!(reg::values(&key).len(), 7);
        reg::delete_tree(&key).unwrap();
        std::fs::remove_file(file).unwrap();
    }
}
