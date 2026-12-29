//! The Default apps page. Windows lets only the user change what opens a kind of file, so this page says what does now and
//! opens Windows' own Settings at the right place, where one click makes the change.
//! The viewer, the editor and the player are found in the registry, where the bar puts them (shell/src/parts.rs).

use super::*;
use windows_sys::Win32::UI::Shell::{ASSOCF_NONE, ASSOCSTR, ASSOCSTR_FRIENDLYAPPNAME, ASSOCSTR_PROGID, AssocQueryStringW};

/// Our own kinds of files, as registered apps.
const OURS: [&str; 3] = ["SmoothDesktop.Picture", "SmoothDesktop.Text", "SmoothDesktop.Media"];

/// The ProgId the user picked for a type: UserChoiceLatest\ProgId on Windows 11 24H2+, else UserChoiceLatest or UserChoice.
fn choice(ext: &str) -> Option<String> {
    let base = format!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts\.{ext}");
    sys::string(HKEY_CURRENT_USER, &format!(r"{base}\UserChoiceLatest\ProgId"), "ProgId")
        .or_else(|| sys::string(HKEY_CURRENT_USER, &format!(r"{base}\UserChoiceLatest"), "ProgId"))
        .or_else(|| sys::string(HKEY_CURRENT_USER, &format!(r"{base}\UserChoice"), "ProgId"))
}

/// What Windows says of the program for a type (".jpg") or an address ("http").
fn ask(what: &str, about: ASSOCSTR) -> Option<String> {
    let mut buf = [0u16; 512];
    let mut n = buf.len() as u32;
    let done = unsafe { AssocQueryStringW(ASSOCF_NONE, about, wide(what).as_ptr(), null(), buf.as_mut_ptr(), &mut n) } == 0;
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    (done && end > 0).then(|| String::from_utf16_lossy(&buf[..end]))
}

/// Files of this type open in ours: what the user picked counts, then what Windows would take.
fn is_ours(id: &str, picked: Option<&str>, taken: Option<&str>) -> bool {
    picked.or(taken).is_some_and(|p| p.eq_ignore_ascii_case(id))
}

fn default_text() -> String {
    t!("По умолчанию", "Default", ar: "افتراضي", ja: "既定", pt: "Padrão", zh: "默认", es: "Predeterminada", de: "Standard", fr: "Par défaut", tr: "Varsayılan", tw: "預設", ko: "기본값", uk: "За замовчуванням", pl: "Domyślne").into()
}

fn other_app() -> String {
    t!("Другая программа", "Other app", ar: "تطبيق آخر", ja: "別のアプリ", pt: "Outro aplicativo", zh: "其他应用", es: "Otra aplicación", de: "Andere App", fr: "Autre application", tr: "Başka uygulama", tw: "其他應用程式", ko: "다른 앱", uk: "Інша програма", pl: "Inna aplikacja").into()
}

/// "Default", "Default for 4 of 6" or "Other app".
fn status_text(ours: usize, total: usize) -> String {
    if ours == total {
        default_text()
    } else if ours == 0 {
        other_app()
    } else {
        tf!("По умолчанию: {} из {}", "Default for {} of {}", ar: "افتراضي لـ{} من {}", ja: "既定: {} / {}", pt: "Padrão para {} de {}", zh: "已默认 {} / {} 项", es: "Predeterminada para {} de {}", de: "Standard für {} von {}", fr: "Par défaut pour {} sur {}", tr: "{} / {} için varsayılan", tw: "預設：{} / {} 項", ko: "{} / {}개 기본값", uk: "За замовчуванням: {} із {}", pl: "Domyślna dla {} z {}", ours, total)
    }
}

/// Windows' page of one registered app, or the top of its Default apps page.
fn address(app: Option<&str>) -> String {
    app.map_or_else(|| "ms-settings:defaultapps".into(), |a| format!("ms-settings:defaultapps?registeredAppUser={a}"))
}

pub(super) fn open(app: Option<&str>) {
    winrust_common::settings::open_native(&address(app));
}

/// Name and types of one of ours; None while the bar does not offer it.
fn registered(id: &str) -> Option<(String, Vec<String>)> {
    let key = sys::string(HKEY_CURRENT_USER, r"Software\RegisteredApplications", id)?;
    let types = sys::string_long(HKEY_CURRENT_USER, &key, "Types")?;
    let name = sys::string(HKEY_CURRENT_USER, &key, "ApplicationName")?;
    Some((name, types.split(';').filter(|t| !t.is_empty()).map(String::from).collect()))
}

pub(super) fn rows() -> Vec<Row> {
    let mut rows = vec![];
    for id in OURS {
        let Some((name, types)) = registered(id) else { continue };
        if rows.is_empty() {
            rows.push(Row::Header("Smooth Desktop".into()));
        }
        let ours = types.iter().filter(|t| is_ours(id, choice(t).as_deref(), ask(&format!(".{t}"), ASSOCSTR_PROGID).as_deref())).count();
        rows.push(Row::Hint(
            Box::new(Row::Item(name, status_text(ours, types.len()), Cmd::DefaultApps(Some(id), ours == types.len()))),
            types.iter().take(8).map(|t| t.as_str()).collect::<Vec<_>>().join(", ") + if types.len() > 8 { "…" } else { "" },
        ));
    }
    rows.push(Row::Header(t!("Другие программы", "Other apps").into()));
    for (label, what) in [(t!("Веб-браузер", "Web browser"), "http"), (t!("Почта", "Email"), "mailto"), (t!("Файлы PDF", "PDF files"), ".pdf"), (t!("Архивы ZIP", "ZIP archives"), ".zip")] {
        let program = ask(what, ASSOCSTR_FRIENDLYAPPNAME).unwrap_or_else(|| t!("Не выбрано", "Not chosen").into());
        rows.push(Row::Item(label.into(), program, Cmd::DefaultApps(None, false)));
    }
    rows.push(Row::Item(t!("Все приложения по умолчанию…", "All default apps…").into(), String::new(), Cmd::WindowsPage("ms-settings:defaultapps")));
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_the_user_picked_comes_first() {
        assert!(is_ours("SmoothDesktop.Text", Some("smoothdesktop.text"), None));
        assert!(is_ours("SmoothDesktop.Text", None, Some("SmoothDesktop.Text")));
        assert!(!is_ours("SmoothDesktop.Text", Some("AppXother"), Some("SmoothDesktop.Text")));
        assert!(!is_ours("SmoothDesktop.Text", None, None));
    }

    #[test]
    fn status_names_whether_our_app_is_the_default() {
        let some = status_text(4, 6);
        assert!(some.contains('4') && some.contains('6'));
        assert_eq!(status_text(6, 6), default_text());
        assert_eq!(status_text(0, 6), other_app());
    }

    #[test]
    fn windows_opens_at_the_app() {
        assert_eq!(address(Some(OURS[0])), "ms-settings:defaultapps?registeredAppUser=SmoothDesktop.Picture");
        assert_eq!(address(None), "ms-settings:defaultapps");
    }
}
