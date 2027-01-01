//! Decide file-name conflicts before submitting the batch. Windows still confirms replacements and late conflicts.
use super::*;

pub(super) fn regular(m: &fs::Metadata) -> bool {
    m.is_file() && m.file_attributes() & windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT == 0
}

/// What a copy or move into a folder that has some of the names comes down to.
#[derive(Default, Debug)]
pub(super) struct Merge {
    /// A source, the folder it goes into, and whether a file of its name is there.
    pub steps: Vec<(PathBuf, PathBuf, bool)>,
    /// Source folders whose contents go into a folder that exists. Outer ones first.
    pub folders: Vec<PathBuf>,
}

/// Looks into the folders that exist on both sides, so that every question can be asked before anything is copied.
/// None: something in it is for Windows to decide (a link, a file in place of a folder, an item onto itself).
pub(super) fn merge(from: &[PathBuf], to: &Path) -> Option<Merge> {
    let mut m = Merge::default();
    look(from, to, &mut m)?;
    Some(m)
}
fn look(from: &[PathBuf], to: &Path, m: &mut Merge) -> Option<()> {
    use crate::exact as fs;
    let mut seen = std::collections::HashSet::with_capacity(from.len());
    for p in from {
        let name = p.file_name()?;
        if !p.is_absolute() || !seen.insert(name.to_string_lossy().to_lowercase()) { return None; } // twice the same name: leave to the Shell
        let (src, dst) = (fs::symlink_metadata(p).ok()?, to.join(name));
        let there = match fs::symlink_metadata(&dst) {
            Ok(d) => d,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => { m.steps.push((p.clone(), to.to_owned(), false)); continue; }
            Err(_) => return None,
        };
        if jobs::is_itself(p, &dst) { return None; }
        if regular(&src) && regular(&there) {
            m.steps.push((p.clone(), to.to_owned(), true));
        } else if folder(&src) && folder(&there) && !jobs::inside(to, p) {
            m.folders.push(p.clone());
            let inner: Vec<PathBuf> = fs::read_dir(p).ok()?.map(|e| e.map(|e| p.join(e.file_name()))).collect::<Result<_, _>>().ok()?;
            look(&inner, &dst, m)?;
        } else {
            return None;
        }
    }
    Some(())
}
fn folder(m: &fs::Metadata) -> bool {
    m.is_dir() && m.file_attributes() & windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT == 0
}

/// Asks about every taken name. None: all of it was called off.
pub(super) fn settle(h: HWND, steps: Vec<(PathBuf, PathBuf, bool)>) -> Result<Option<Vec<(PathBuf, PathBuf)>>, String> {
    let taken: Vec<bool> = steps.iter().map(|s| s.2).collect();
    let keep = select(&taken, |i| { let (p, dir, _) = &steps[i]; ask(h, p, &dir.join(p.file_name().unwrap_or_default()), taken[i + 1..].contains(&true)) })?;
    Ok(keep.map(|keep| {
        let mut keep = keep.into_iter().peekable();
        steps.into_iter().enumerate().filter(|(i, _)| keep.next_if_eq(i).is_some()).map(|(_, (p, dir, _))| (p, dir)).collect()
    }))
}

/// Return the indexes to copy in source order. None aborts the whole batch, not just the current file.
pub(super) fn select(taken: &[bool], mut ask: impl FnMut(usize) -> Result<Option<(bool, bool)>, String>) -> Result<Option<Vec<usize>>, String> {
    let mut all = None;
    let mut keep = Vec::new();
    for (i, &clash) in taken.iter().enumerate() {
        if clash && !match all {
            Some(copy) => copy,
            None => {
                let Some((copy, remaining)) = ask(i)? else { return Ok(None) };
                if remaining { all = Some(copy); }
                copy
            }
        } { continue; }
        keep.push(i);
    }
    Ok(Some(keep))
}

pub(super) fn prompt(h: HWND, paths: &[PathBuf], dir: &Path, taken: &[bool]) -> Result<Option<Vec<usize>>, String> {
    select(taken, |i| {
        let p = &paths[i];
        ask(h, p, &dir.join(p.file_name().expect("preflight requires file names")), taken[i + 1..].contains(&true))
    })
}

fn ask(h: HWND, source: &Path, target: &Path, more: bool) -> Result<Option<(bool, bool)>, String> {
    let labels = [
        t!("Пропустить", "Skip", ar: "تخطي", ja: "スキップ", pt: "Ignorar", zh: "跳过", cs: "Přeskočit", es: "Omitir", de: "Überspringen", fr: "Ignorer", tr: "Atla", tw: "略過", ko: "건너뛰기", uk: "Пропустити", pl: "Pomiń"),
        t!("Заменить", "Replace", ar: "استبدال", ja: "置き換える", pt: "Substituir", zh: "替换", cs: "Nahradit", es: "Reemplazar", de: "Ersetzen", fr: "Remplacer", tr: "Değiştir", tw: "取代", ko: "바꾸기", uk: "Замінити", pl: "Zastąp"),
    ];
    let verify = t!("Применить ко всем оставшимся конфликтам", "Apply to all remaining conflicts", ar: "تطبيق على كل التعارضات المتبقية", ja: "残りの競合すべてに適用", pt: "Aplicar a todos os conflitos restantes", zh: "应用于所有剩余冲突", cs: "Použít pro všechny zbývající konflikty", es: "Aplicar a todos los conflictos restantes", de: "Auf alle verbleibenden Konflikte anwenden", fr: "Appliquer à tous les conflits restants", tr: "Kalan tüm çakışmalara uygula", tw: "套用至所有剩餘衝突", ko: "남은 모든 충돌에 적용", uk: "Застосувати до всіх решти конфліктів", pl: "Zastosuj do wszystkich pozostałych konfliktów");
    let title = t!("Файл уже существует", "File already exists", ar: "الملف موجود مسبقًا", ja: "ファイルは既に存在します", pt: "O arquivo já existe", zh: "文件已存在", cs: "Soubor již existuje", es: "El archivo ya existe", de: "Datei ist bereits vorhanden", fr: "Le fichier existe déjà", tr: "Dosya zaten var", tw: "檔案已存在", ko: "파일이 이미 있습니다", uk: "Файл уже існує", pl: "Plik już istnieje");
    let lines = [source.display().to_string(), format!("→ {}", target.display())];
    let buttons = [labels[1], labels[0], ask_box::cancel_label()];
    let (picked, all) = ask_box::show(h, &ask_box::Ask { title: "SmoothRust", heading: title, lines: &lines, check: more.then_some(verify), buttons: &buttons, first: 1 });
    Ok(match picked { Some(0) => Some((true, all)), Some(1) => Some((false, all)), _ => None })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn local(from: &[PathBuf], to: &Path) -> Option<Vec<bool>> { merge(from, to).map(|m| m.steps.iter().map(|s| s.2).collect()) }

    #[test]
    fn folders_on_both_sides_are_looked_into() {
        let base = env::temp_dir().join(format!("winrust-merge-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let (src, to) = (base.join("album"), base.join("to"));
        fs::create_dir_all(src.join("same")).unwrap();
        fs::create_dir_all(src.join("new")).unwrap();
        fs::create_dir_all(to.join("album/same")).unwrap();
        for f in ["a", "same/b", "same/c", "new/d"] { fs::write(src.join(f), "x").unwrap(); }
        fs::write(to.join("album/same/b"), "old").unwrap();
        let m = merge(std::slice::from_ref(&src), &to).unwrap();
        let mut steps: Vec<_> = m.steps.iter().map(|(p, d, t)| (p.strip_prefix(&src).unwrap().to_string_lossy().replace('\\', "/"), d.strip_prefix(&to).unwrap().to_string_lossy().replace('\\', "/"), *t)).collect();
        steps.sort();
        assert_eq!(steps, [("a".into(), "album".into(), false), ("new".into(), "album".into(), false), ("same/b".into(), "album/same".into(), true), ("same/c".into(), "album/same".into(), false)]);
        assert_eq!(m.folders, [src.clone(), src.join("same")]);
        fs::write(to.join("album/new"), "a file").unwrap();
        assert!(merge(std::slice::from_ref(&src), &to).is_none(), "a file in place of a folder is for Windows");
        assert!(merge(std::slice::from_ref(&src), &base).is_none(), "onto itself");
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn collect_every_decision_before_copying_any_file() {
        // The same flat fixture through the filesystem and Shell folder paths. No global clipboard or explorer window.
        let base = env::temp_dir().join(format!("winrust-copy-conflicts-{}", std::process::id()));
        fs::create_dir(&base).unwrap(); // never reuse or clear a directory from a prior run
        let dest = base.join("Destination");
        fs::create_dir(&dest).unwrap();
        let files = [base.join("cover.txt"), base.join("cover.log")];
        for p in &files { fs::write(p, "new").unwrap(); }
        let old = dest.join("cover.log");
        fs::write(&old, "old").unwrap();
        let flags = local(&files, &dest);
        let shell = sh::test_provider_conflicts(&dest, &files);
        let unknown = local(&[files[1].clone(), base.join("missing")], &dest);
        let old_bytes = fs::read(&old).unwrap();
        for p in files.iter().chain([&old]) { fs::remove_file(p).unwrap(); }
        fs::remove_dir(&dest).unwrap();
        fs::remove_dir(&base).unwrap();
        assert_eq!(flags, Some(vec![false, true]));
        assert_eq!(shell, flags);
        assert_eq!(unknown, None); // unavailable source must defer, not prompt about the partial set
        assert_eq!(old_bytes, b"old");
        let taken = [false, true, true, false, true];
        for (choice, expected) in [(false, vec![0, 3]), (true, vec![0, 1, 2, 3, 4])] {
            assert_eq!(select(&taken, |i| { assert_eq!(i, 1); Ok(Some((choice, true))) }).unwrap(), Some(expected));
        }
        assert_eq!(select(&taken, |i| Ok(Some((i == 2, false)))).unwrap(), Some(vec![0, 2, 3]));
        assert_eq!(select(&taken, |i| Ok((i != 4).then_some((true, false)))).unwrap(), None);
    }

    #[test]
    fn intra_batch_duplicate_filenames_defer_to_shell() {
        let base = env::temp_dir().join(format!("winrust-copy-conflicts-dup-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let (a, b, dest) = (base.join("a"), base.join("b"), base.join("dest"));
        for dir in [&a, &b, &dest] { fs::create_dir_all(dir).unwrap(); }
        let (first, second) = (a.join("notes.txt"), b.join("NOTES.TXT"));
        fs::write(&first, "1").unwrap();
        fs::write(&second, "2").unwrap();
        assert_eq!(local(&[first.clone(), second.clone()], &dest), None);
        fs::write(dest.join("notes.txt"), "old").unwrap();
        assert_eq!(local(&[first, second], &dest), None);
        let _ = fs::remove_dir_all(&base);
    }
}