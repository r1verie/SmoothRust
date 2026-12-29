//! What only a walk through the user's folder finds: build folders of projects nobody works on, and large files nobody opened.
use super::*;
use super::paths::{older, quiet_for};

const DAY: u64 = 86400;
const BUILD_IDLE: Duration = Duration::from_secs(30 * DAY);
/// Files somebody else keeps too: deleting them here deletes them there.
const CLOUD: [&str; 5] = ["onedrive", "google drive", "dropbox", "yandex", "icloud"];

#[derive(Default)]
pub(super) struct Found {
    pub target: Vec<PathBuf>,
    pub node: Vec<PathBuf>,
    pub files: Vec<(u64, PathBuf)>,
}

fn ext(p: &Path) -> String {
    p.extension().map(|x| x.to_string_lossy().to_lowercase()).unwrap_or_default()
}

/// The mark of a project next to its build folder.
fn mark(dir: &Path) -> Option<&'static str> {
    match dir.file_name()?.to_str()?.to_ascii_lowercase().as_str() {
        "target" => Some("Cargo.toml"),
        "node_modules" => Some("package.json"),
        _ => None,
    }
}

/// Still a build folder that nobody worked in.
pub(super) fn still(dir: &Path) -> bool {
    mark(dir).is_some_and(|m| dir.with_file_name(m).is_file()) && older(dir, BUILD_IDLE)
}

/// `plain`: folders where a program lies among other things. Anywhere else an .exe or .dll makes the folder, and all in it, a
/// program's own: its archives and films are parts of it.
pub(super) fn walk(dir: &Path, plain: &[&Path], downloads: &Path, large: u64, depth: usize, out: &mut Found) {
    let Ok(rd) = fs::read_dir(dir) else { return };
    let (mut dirs, mut files) = (vec![], vec![]);
    for e in rd.flatten() {
        match e.file_type() {
            Ok(t) if t.is_dir() => dirs.push(e.path()),
            Ok(t) if t.is_file() => files.push(e.path()),
            _ => {} // links are not followed
        }
    }
    if !plain.contains(&dir) && files.iter().any(|f| matches!(ext(f).as_str(), "exe" | "dll")) {
        return;
    }
    for f in files {
        let (x, down) = (ext(&f), dir == downloads);
        let film = matches!(x.as_str(), "mp4" | "mkv" | "avi" | "mov");
        let pack = matches!(x.as_str(), "exe" | "msi" | "msix" | "iso" | "zip" | "rar" | "7z");
        if !film && !pack {
            continue;
        }
        let Ok(m) = f.metadata() else { continue };
        if m.len() >= large && quiet_for(&m, 180) || down && pack && m.len() >= large / 20 && quiet_for(&m, 90) {
            out.files.push((m.len(), f));
        }
    }
    for d in dirs {
        let name = d.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
        // hidden folders and AppData belong to programs
        if name.starts_with('.') || name == "appdata" || CLOUD.iter().any(|c| name.contains(c)) || depth == 0 {
            continue;
        }
        if let Some(m) = mark(&d).filter(|m| d.with_file_name(m).is_file()) {
            if still(&d) {
                (if m == "Cargo.toml" { &mut out.target } else { &mut out.node }).push(d);
            }
        } else {
            walk(&d, plain, downloads, large, depth - 1, out);
        }
    }
}

pub(super) fn items(home: &Path, downloads: &Path) -> Vec<Item> {
    let mut found = Found::default();
    let (desk, docs, films) = (home.join("Desktop"), home.join("Documents"), home.join("Videos"));
    if !linked(home) {
        walk(home, &[home, downloads, &desk, &docs, &films], downloads, 1 << 30, 64, &mut found);
    }
    let folders = |id: &str, kind, name: &str, note: &str, paths: Vec<PathBuf>| {
        let bytes = Some(paths.iter().map(|p| size_of(p)).sum());
        let list = paths.iter().take(3).map(|p| p.display().to_string()).collect::<Vec<_>>().join(", ") + if paths.len() > 3 { "…" } else { "" };
        Item { id: id.into(), kind, how: How::Remove, name: format!("{name} ({})", paths.len()), note: format!("{note} {list}"), paths, bytes, apps: &[] }
    };
    let mut v = vec![
        folders("target", Kind::Cache, t!("Папки сборки Rust (target)", "Rust build folders (target)", ar: "مجلدات بناء Rust (target)", tw: "Rust 建置資料夾 (target)", uk: "Теки збірки Rust (target)", es: "Carpetas de compilación de Rust (target)", de: "Rust-Build-Ordner (target)", pl: "Foldery kompilacji Rust (target)"), t!("Пересоберутся при следующей сборке.", "They are rebuilt on the next build.", ar: "يُعاد بناؤها عند البناء التالي.", tw: "下次建置時會自動重新產生。", uk: "Перезберуться під час наступної збірки.", es: "Se reconstruyen en la siguiente compilación.", de: "Sie werden beim nächsten Build neu erstellt.", pl: "Zostaną odbudowane przy następnej kompilacji."), found.target),
        folders("node", Kind::Own, t!("Папки node_modules", "node_modules folders", ar: "مجلدات node_modules", tw: "node_modules 資料夾", uk: "Теки node_modules", es: "Carpetas node_modules", de: "node_modules-Ordner", pl: "Foldery node_modules"), t!("Проекты восстановят их через npm install, а переносные программы с такими папками перестанут работать.", "Projects get them back with npm install, portable programs that carry such folders stop working.", ar: "تستعيدها المشاريع بـnpm install، وتتوقف البرامج المحمولة التي تحمل مثل هذه المجلدات عن العمل.", tw: "專案可透過 npm install 還原，但內含此資料夾的可攜式程式將會無法運作。", uk: "Проєкти відновлять їх через npm install, а портативні програми з такими теками перестануть працювати.", es: "Los proyectos las recuperan con npm install; los programas portátiles que llevan esas carpetas dejan de funcionar.", de: "Projekte stellen sie mit npm install wieder her, portable Programme mit solchen Ordnern funktionieren nicht mehr.", pl: "Projekty odzyskają je przez npm install, a programy przenośne zawierające takie foldery przestaną działać."), found.node),
    ];
    found.files.sort_by_key(|f| std::cmp::Reverse(f.0));
    v.extend(found.files.into_iter().take(25).map(|(bytes, p)| Item {
        id: p.to_string_lossy().into(),
        kind: Kind::Own,
        how: How::Recycle,
        name: p.file_name().unwrap_or_default().to_string_lossy().into(),
        note: tf!("Давно не открывался, уйдёт в корзину. {}", "Not opened for months; goes to the Recycle Bin. {}", p.parent().unwrap_or(&p).display()),
        paths: vec![p],
        bytes: Some(bytes),
        apps: &[],
    }));
    v
}
