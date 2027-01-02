//! In permanent mode Windows starts us whenever anything asks for `explorer.exe`. What it was to be told says what was
//! wanted: a folder, a file shown in its folder, an address. Explorer itself is not started for any of it.
//! Where we are not the shell, for another user or before the next sign-in, the real one is.
use crate::parts::FILES;
use smooth_platform::{shell, util};
use windows::core::{GUID, HSTRING, PCWSTR};
use windows::Win32::Foundation::HANDLE;
use windows::Win32::System::Environment::GetCommandLineW;
use winrust_common::launch;

#[derive(Debug, PartialEq)]
enum Wish {
    /// The file manager, where it opens by itself.
    Files,
    Folder(String),
    Select(String),
    /// A file, an address, or a place that is no folder.
    Open(String),
    /// Explorer as a helper of Windows for something that needs no window.
    Nothing,
}

/// The next word, which may be in quotes, and what comes after it.
fn word(s: &str) -> (&str, &str) {
    let s = s.trim_start();
    match s.strip_prefix('"') {
        Some(r) => r.split_once('"').unwrap_or((r, "")),
        None => s.split_once(char::is_whitespace).unwrap_or((s, "")),
    }
}
/// What stands after our own flag, exactly as it was written: Explorer has rules of its own for quotes and commas.
fn told(line: &str) -> Option<&str> {
    let at = line.find(crate::permanent::INTERCEPT)? + crate::permanent::INTERCEPT.len();
    // First the program that was asked for, then what it was to be told.
    let (program, rest) = word(line[at..].trim_start_matches('"'));
    program.to_lowercase().trim_end_matches(".exe").ends_with("explorer").then_some(rest.trim())
}
fn bare(s: &str) -> String {
    let s = s.trim().trim_matches('"').trim();
    // `C:\` in quotes comes as `C:"`, and more than one bar at the end means nothing.
    let t = s.trim_end_matches('\\');
    if t.len() == 2 && t.ends_with(':') { format!("{t}\\") } else if t.is_empty() { s.into() } else { t.into() }
}
fn read(rest: &str) -> Wish {
    let mut rest = rest.trim();
    // Some programs put all of it into one pair of quotes.
    if let Some(r) = rest.strip_prefix("\"/") {
        rest = &rest[1..rest.len() - r.ends_with('"') as usize];
    }
    let mut select = false;
    while let Some(r) = rest.strip_prefix(['/', '-']) {
        let end = r.find([',', ' ', '"']).unwrap_or(r.len());
        let flag = r[..end].to_lowercase();
        let after = r[end..].trim_start_matches([',', ' ']);
        match flag.as_str() {
            "select" => select = true,
            "factory" | "embedding" | "idlist" => return Wish::Nothing,
            _ => {}
        }
        // `/root` and `/e` without a place, `/n`, `/separate`, `/nouaccheck`: how, not what.
        rest = after;
    }
    let what = bare(rest);
    match what.as_str() {
        "" => Wish::Files,
        _ if select => Wish::Select(what),
        _ if address(&what) => Wish::Open(what),
        _ => {
            let path = util::expand(&what);
            if std::path::Path::new(&path).is_file() { Wish::Open(path) } else { Wish::Folder(path) }
        }
    }
}
/// `shell:startup`, `::{645FF040-…}`, `ms-settings:display`, `https://…`: not a drive, whose letter stands alone.
fn address(s: &str) -> bool {
    s.starts_with("::{") || s.split_once(':').is_some_and(|(a, _)| a.len() > 1 && a.chars().all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c)))
}

/// Started by Windows in the place of `explorer.exe`.
pub fn asked() {
    let line = unsafe { GetCommandLineW().to_string() }.unwrap_or_default();
    let rest = told(&line).unwrap_or_default();
    if !shell::there() {
        real(rest);
        return;
    }
    if let Some(id) = helper(rest) {
        return refuse(id);
    }
    // Something we open may ask for Explorer in turn. That ends here, or it would never end.
    const HOPS: &str = "SMOOTH_HOPS";
    let now = unsafe { windows::Win32::System::SystemInformation::GetTickCount64() };
    let hops = hops(&std::env::var(HOPS).unwrap_or_default(), now);
    unsafe { std::env::set_var(HOPS, format!("{} {now}", hops + 1)) };
    let _ = unsafe { windows::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(u32::MAX) };
    match read(rest) {
        Wish::Files => drop(ours(FILES)),
        Wish::Folder(p) => drop(ours(&format!("{FILES} {}", launch::quoted_arg(&p)))),
        Wish::Select(p) => drop(ours(&format!("{FILES} /select,\"{p}\""))),
        Wish::Open(_) if hops > 1 => {}
        Wish::Open(what) => match place(&what) {
            Some(Place::Folder(p)) => drop(ours(&format!("{FILES} {}", launch::quoted_arg(&p)))),
            Some(Place::Bin) => drop(ours(&format!("{FILES} --bin"))),
            Some(Place::Computer) => drop(ours(FILES)),
            None => open(&what),
        },
        Wish::Nothing => {}
    }
}
/// `/factory,{…} -Embedding`: COM wants Explorer to make an object, and waits until somebody offers it.
fn helper(rest: &str) -> Option<GUID> {
    let at = rest.to_lowercase().find("/factory,{")? + "/factory,".len();
    let id = rest.get(at..at + 38).filter(|s| s.ends_with('}'))?;
    unsafe { windows::Win32::System::Com::CLSIDFromString(&HSTRING::from(id)) }.ok()
}
/// We have no such object. Said at once, the program goes on; unsaid, it stands still for half a minute and longer.
fn refuse(id: GUID) {
    use windows::Win32::System::Com::*;
    use windows::Win32::System::Threading::{CreateEventW, SetEvent, WaitForSingleObject};
    #[windows::core::implement(IClassFactory)]
    struct Nothing(isize);
    impl IClassFactory_Impl for Nothing_Impl {
        fn CreateInstance(&self, _: windows::core::Ref<'_, windows::core::IUnknown>, _: *const GUID, _: *mut *mut std::ffi::c_void) -> windows::core::Result<()> {
            let _ = unsafe { SetEvent(HANDLE(self.0 as _)) };
            Err(windows::Win32::Foundation::E_NOTIMPL.into())
        }
        fn LockServer(&self, _: windows::core::BOOL) -> windows::core::Result<()> {
            Ok(())
        }
    }
    unsafe {
        let Ok(asked) = CreateEventW(None, true, false, None) else { return };
        if CoInitializeEx(None, COINIT_MULTITHREADED).is_err() {
            return;
        }
        let made: IClassFactory = Nothing(asked.0 as isize).into();
        if let Ok(cookie) = CoRegisterClassObject(&id, &made, CLSCTX_LOCAL_SERVER, REGCLS_MULTIPLEUSE) {
            WaitForSingleObject(asked, 10_000);
            // The answer is still on its way.
            std::thread::sleep(std::time::Duration::from_millis(200));
            let _ = CoRevokeClassObject(cookie);
        }
    }
}
/// How many of us stand before this one. Programs hand it on for as long as they run, so it counts for a moment only.
fn hops(kept: &str, now: u64) -> u32 {
    let (n, at) = kept.split_once(' ').unwrap_or_default();
    if at.parse::<u64>().is_ok_and(|t| now.saturating_sub(t) < 3000) { n.parse().unwrap_or(0) } else { 0 }
}
/// With the rights of the user, also when a program with more has asked for Explorer.
fn open(what: &str) {
    if winrust_common::proc::elevated() && launch::program(what) {
        return;
    }
    match winrust_common::apps::id_of(what) {
        Some(id) => drop(smooth_platform::apps::launch(id, false)),
        None => drop(util::open(what)),
    }
}
/// The program the user runs, as one of its parts. This one is a copy of it and may be older.
pub fn ours(args: &str) -> bool {
    let exe = crate::permanent::program().or_else(|| std::env::current_exe().ok());
    exe.is_some_and(|exe| launch::executable_cmdline(&exe, args))
}
/// Explorer itself, past the place we have taken.
pub fn real(args: &str) -> bool {
    let exe = format!(r"{}\explorer.exe", std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into()));
    rtaskmgr_win32::past_ifeo(&exe, format!("\"{exe}\" {args}").trim_end())
}

enum Place {
    Folder(String),
    Bin,
    Computer,
}
/// Names of Windows for places, such as `shell:downloads`. `None`: not one we can show.
fn place(address: &str) -> Option<Place> {
    use windows::Win32::System::Com::*;
    use windows::Win32::UI::Shell::*;
    let low = address.to_lowercase();
    if !low.starts_with("shell:") && !low.starts_with("::{") {
        return None;
    }
    if low.contains("recyclebin") || low.contains("645ff040-5081-101b-9f08-00aa002f954e") {
        return Some(Place::Bin);
    }
    if low.contains("mycomputer") || low.contains("20d04fe0-3aea-1069-a2d8-08002b30309d") {
        return Some(Place::Computer);
    }
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let name = HSTRING::from(if low.starts_with("::{") { format!("shell:{address}") } else { address.into() });
        let mut list = std::ptr::null_mut();
        SHParseDisplayName(PCWSTR(name.as_ptr()), None, &mut list, 0, None).ok()?;
        let path = SHGetNameFromIDList(list, SIGDN_FILESYSPATH).ok().map(|p| util::take(p));
        CoTaskMemFree(Some(list as _));
        path.filter(|p| std::path::Path::new(p).is_dir()).map(Place::Folder)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn wish(rest: &str) -> Wish {
        let line = format!(r#""C:\Program Files\Smooth\smooth-shell.exe" --intercept-explorer "C:\Windows\explorer.exe" {rest}"#);
        read(told(&line).unwrap())
    }
    #[test]
    fn what_programs_say_to_explorer() {
        let select = |s: &str| Wish::Select(s.into());
        let folder = |s: &str| Wish::Folder(s.into());
        assert_eq!(wish(""), Wish::Files);
        assert_eq!(wish(r#"/select,"C:\my files\a, b.txt""#), select(r"C:\my files\a, b.txt"));
        assert_eq!(wish(r"/select,C:\my files\a.txt"), select(r"C:\my files\a.txt"));
        assert_eq!(wish(r#"/select, "C:\a.txt""#), select(r"C:\a.txt"));
        assert_eq!(wish(r#""/select,C:\my files\a.txt""#), select(r"C:\my files\a.txt"));
        assert_eq!(wish(r#"/e,/select,"C:\a.txt""#), select(r"C:\a.txt"));
        assert_eq!(wish(r"/n,/e,D:\x y\"), folder(r"D:\x y"));
        assert_eq!(wish(r"/root,D:\x"), folder(r"D:\x"));
        assert_eq!(wish(r#""D:\""#), folder(r"D:\"));
        assert_eq!(wish(r"D:"), folder(r"D:\"));
        assert_eq!(wish(r"\\server\share\"), folder(r"\\server\share"));
        assert_eq!(wish(r"/factory,{75dff2b7-6936-4c06-a8bb-676a7b00b24b} -Embedding"), Wish::Nothing);
        assert_eq!(wish("-Embedding"), Wish::Nothing);
        assert_eq!(wish("/NOUACCHECK"), Wish::Files);
        for a in ["https://example.com/a?b=c,d", "ms-settings:display", r"shell:AppsFolder\X!App", "::{645FF040-5081-101B-9F08-00AA002F954E}"] {
            assert_eq!(wish(a), Wish::Open(a.into()));
        }
        let me = std::env::current_exe().unwrap().to_string_lossy().into_owned();
        assert_eq!(wish(&format!("\"{me}\"")), Wish::Open(me));
        assert_eq!(wish(r"%SystemRoot%\System32"), folder(&util::expand(r"%SystemRoot%\System32")));
    }
    #[test]
    fn a_helper_is_told_from_a_place() {
        let id = "{75dff2b7-6936-4c06-a8bb-676a7b00b24b}";
        assert_eq!(helper(&format!("/factory,{id} -Embedding")), Some(GUID::from_u128(0x75dff2b7_6936_4c06_a8bb_676a7b00b24b)));
        assert_eq!(helper(&format!("/Factory,{id}")).is_some(), true);
        for other in ["", "/select,\"C:\\a.txt\"", "/factory,{75dff2b7", "/factory,{ż}", "C:\\factory"] {
            assert_eq!(helper(other), None, "{other}");
        }
    }
    #[test]
    fn hops_are_forgotten() {
        assert_eq!((hops("", 9), hops("2 1000", 2000), hops("2 1000", 9000), hops("x", 1)), (0, 2, 0, 0));
        assert_eq!(winrust_common::permanent::MARK, shell::MARK);
    }
    #[test]
    fn only_what_stands_after_the_program() {
        assert_eq!(told(r#""x.exe" --intercept-explorer explorer.exe C:\a"#), Some(r"C:\a"));
        assert_eq!(told(r#""x.exe" --intercept-explorer C:\Windows\Explorer.EXE"#), Some(""));
        assert_eq!(told(r#""x.exe" --intercept-explorer"#), None);
        assert_eq!(told(r#""x.exe" --files explorer.exe"#), None);
    }
    #[test]
    fn places_have_names() {
        assert!(matches!(place("shell:RecycleBinFolder"), Some(Place::Bin)));
        assert!(matches!(place("::{20D04FE0-3AEA-1069-A2D8-08002B30309D}"), Some(Place::Computer)));
        assert!(matches!(place("shell:Windows"), Some(Place::Folder(p)) if p.to_lowercase().ends_with("windows")));
        assert!(place("https://example.com").is_none() && place(r"shell:AppsFolder\nothing").is_none());
    }
}
