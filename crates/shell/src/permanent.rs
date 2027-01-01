//! Permanent mode: we are the shell of Windows, and neither Explorer nor its Task Manager is ever started.
//!
//! Windows is told so in the registry only; no file of its own is touched. What it is told to start is a copy of this
//! program in a folder that only an administrator can change: Windows starts no shell from anywhere else, and what stands
//! in place of `explorer.exe` for the whole computer must not be open to every program. All of it is done in one go, by
//! a process that has been allowed to, and all of it is undone if one step fails.
//!
//! The way back does not need that permission again: a task holds it. And there are three ways that do not need us at all:
//! the protected rollback script, a task of Windows that looks at every sign-in whether our file is still there, and Windows itself,
//! which starts Explorer for every user who has not chosen this.
use crate::install;
use smooth_core::i18n::tr;
use smooth_platform::{task, util};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;
use windows::core::{Error, Result, HSTRING};
use windows::Win32::Foundation::*;
use windows::Win32::System::Registry::*;
use windows::Win32::System::Threading::CREATE_NO_WINDOW;

pub const SHELL: &str = "--shell";
pub const INTERCEPT: &str = "--intercept-explorer";
pub const ON: &str = "--permanent-on";
pub const OFF: &str = "--permanent-off";
/// The shell that is set up becomes one of this version, and runs this file from the next sign-in on.
pub const RENEW: &str = "--permanent-renew";
const TASKMGR: &str = crate::instead::FLAG;

const NT: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion";
const WINLOGON: &str = r"Software\Microsoft\Windows NT\CurrentVersion\Winlogon";
/// Where Windows looks for the name of the shell: for all users the same, or in the settings of each.
const EVERYONE: &str = r"SYS:Microsoft\Windows NT\CurrentVersion\Winlogon";
const EACH: &str = r"USR:Software\Microsoft\Windows NT\CurrentVersion\Winlogon";
/// Ours, in the settings of the user: which program to run, and how things were before.
const OWN: &str = r"Software\Smooth Desktop\Permanent";
/// There as long as nobody has said that it is to stay: 2 before the first sign-in, 1 from then on.
const TRIAL: &str = "Trial";
/// What opens a folder, for this user.
const FOLDERS: [&str; 3] = ["Directory", "Folder", "Drive"];
const ROLLBACK: &str = "Smooth Desktop rollback";
const RESCUE: &str = "Smooth Desktop rescue";
const INSTALL_LOG: &str = "permanent-install.log";

fn log_install(message: &str) {
    let _ = std::fs::write(install::protected(INSTALL_LOG), message);
}

fn stage<T>(name: &str, result: Result<T>) -> Result<T> {
    result.map_err(|error| wrong(format!("{name}: {} ({:#010x})", error.message(), error.code().0 as u32)))
}

/// Which part of the registry: the real one, or a small one for tests.
struct Reg {
    machine: (HKEY, String),
    user: (HKEY, String),
}
impl Reg {
    fn real() -> Self {
        Self { machine: (HKEY_LOCAL_MACHINE, String::new()), user: (HKEY_CURRENT_USER, String::new()) }
    }
    fn ini(&self) -> String {
        format!(r"{}{NT}\IniFileMapping\system.ini\boot", self.machine.1)
    }
    fn options(&self, program: &str) -> String {
        format!(r"{}{NT}\Image File Execution Options\{program}", self.machine.1)
    }
    fn shell_of_all(&self) -> String {
        format!(r"{}{NT}\Winlogon", self.machine.1)
    }
    fn mine(&self, key: &str) -> String {
        format!("{}{key}", self.user.1)
    }
    fn folder(&self, class: &str) -> String {
        self.mine(&format!(r"Software\Classes\{class}\shell\open"))
    }
    fn debugger(&self, program: &str) -> Option<String> {
        util::reg_text(self.machine.0, &self.options(program), "Debugger")
    }
    fn mapped(&self) -> Option<String> {
        util::reg_text(self.machine.0, &self.ini(), "Shell")
    }
    fn shell(&self) -> Option<String> {
        util::reg_text(self.user.0, &self.mine(WINLOGON), "Shell")
    }
}

/// The copy that Windows starts.
pub fn wrapper() -> PathBuf {
    install::protected("smooth-shell.exe")
}
fn named(line: &str) -> bool {
    line.to_lowercase().contains(r"\smooth-shell.exe")
}
/// The program this user runs, as the copy above has to know it.
pub fn program() -> Option<PathBuf> {
    util::reg_text(HKEY_CURRENT_USER, OWN, "Program").map(PathBuf::from).filter(|p| p.is_file())
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Trial {
    /// This is the first time.
    New,
    /// We have been the shell once, and were not asked to stay.
    Unanswered,
    Kept,
}
impl Reg {
    fn trial(&self) -> Trial {
        match util::reg_u32(self.user.0, &self.mine(OWN), TRIAL) {
            None => Trial::Kept,
            Some(2) => Trial::New,
            Some(_) => Trial::Unanswered,
        }
    }
    fn set_trial(&self, t: Trial) -> Result<()> {
        let key = self.mine(OWN);
        match t {
            Trial::New => util::reg_set_u32(self.user.0, &key, TRIAL, 2),
            Trial::Unanswered => util::reg_set_u32(self.user.0, &key, TRIAL, 1),
            Trial::Kept => {
                util::reg_delete(self.user.0, &key, TRIAL);
                Ok(())
            }
        }
    }
    /// The one that counts, or the one for trying things out next to it (`wrapper::DRY`).
    fn here() -> Self {
        let mut r = Self::real();
        if cfg!(feature = "dry") {
            r.user.1 = "Software\\Smooth Desktop dry\\".into();
        }
        r
    }
}
pub fn trial() -> Trial {
    Reg::here().trial()
}
pub fn begun() {
    let _ = Reg::here().set_trial(Trial::Unanswered);
}
/// All is well, it stays.
pub fn keep() {
    let _ = Reg::here().set_trial(Trial::Kept);
}
/// Is it set up for this user? It counts from the next sign-in on.
pub fn chosen() -> bool {
    let r = Reg::real();
    r.shell().is_some_and(|s| named(&s)) && r.mapped().is_some_and(|m| m.eq_ignore_ascii_case(EACH))
}
/// Is Windows told of us in any place, for whichever user?
pub fn taken() -> bool {
    left(&Reg::real())
}
fn left(r: &Reg) -> bool {
    r.debugger("explorer.exe").is_some_and(|l| named(&l)) || r.debugger("taskmgr.exe").is_some_and(|l| named(&l)) || r.mapped().is_some_and(|m| m.eq_ignore_ascii_case(EACH)) || r.shell().is_some_and(|s| named(&s))
}

fn wrong(m: impl std::fmt::Display) -> Error {
    Error::new(E_FAIL, m.to_string())
}

/// Something else may already stand in one of these places. Then it belongs to somebody, and nothing is changed.
fn free(r: &Reg) -> Result<()> {
    let all = util::reg_text(r.machine.0, &r.shell_of_all(), "Shell");
    let others = |l: Option<String>, ours: fn(&str) -> bool| l.is_some_and(|l| !ours(&l));
    if !all.is_some_and(|s| s.trim().eq_ignore_ascii_case("explorer.exe"))
        || others(r.mapped(), |m| m.eq_ignore_ascii_case(EVERYONE) || m.eq_ignore_ascii_case(EACH))
        || others(r.shell(), named)
        || others(r.debugger("explorer.exe"), named)
        // The one of the ordinary mode ends in the same word.
        || others(r.debugger("taskmgr.exe"), |l| named(l) || l.ends_with(&format!("\" {TASKMGR}")))
    {
        return Err(Error::new(ERROR_ALREADY_ASSIGNED.to_hresult(), ""));
    }
    Ok(())
}
/// Only what does not need the next step to work comes before it: whenever this stops, Windows still starts.
fn take(r: &Reg, wrapper: &Path, program: &Path, autostart: bool) -> Result<()> {
    let w = wrapper.display();
    let set = |key: &str, name: &str, v: &str| util::reg_set_text(r.user.0, key, name, v);
    set(&r.mine(OWN), "Program", &program.to_string_lossy())?;
    util::reg_set_u32(r.user.0, &r.mine(OWN), "Autostart", autostart as u32)?;
    r.set_trial(Trial::New)?;
    for (name, line) in [("explorer.exe", format!("\"{w}\" {INTERCEPT}")), ("taskmgr.exe", format!("\"{w}\" {TASKMGR}"))] {
        let key = r.options(name);
        // The ordinary mode makes a key that goes when Windows is shut down. This one has to stay.
        if r.debugger(name).is_some() {
            util::reg_delete(r.machine.0, &key, "Debugger");
        }
        empty_out(r.machine.0, &key);
        stage(&format!("Configure {name} registration"), util::reg_set_text(r.machine.0, &key, "Debugger", &line))?;
    }
    stage("Configure per-user shell", set(&r.mine(WINLOGON), "Shell", &format!("\"{w}\"")))?;
    stage("Configure shell selection", util::reg_set_text(r.machine.0, &r.ini(), "Shell", EACH))?;
    for class in FOLDERS {
        let (key, kept) = (r.folder(class), r.mine(&format!(r"{OWN}\Before\{class}")));
        // What we have put there ourselves for as long as we run is nothing to keep.
        if crate::parts::ours(r.user.0, &key) == Some(true) {
            util::reg_delete_tree(r.user.0, &key);
        } else if crate::parts::ours(r.user.0, &key) == Some(false) {
            util::reg_delete_tree(r.user.0, &kept);
            copy(r.user.0, &key, &kept)?;
            util::reg_delete_tree(r.user.0, &key);
        }
        let command = format!(r"{key}\command");
        // Without the empty DelegateExecute Windows would go on asking Explorer.
        let handler = set(&command, "DelegateExecute", "")
            .and_then(|()| set(&command, "", &format!("\"{}\" {} \"%1\"", program.display(), crate::parts::FILES)));
        match handler {
            Ok(()) => {}
            Err(e) if e.code() == ERROR_CHILD_MUST_BE_VOLATILE.to_hresult() => {
                // Older builds can leave a volatile association parent until Windows
                // restarts. Explorer interception still routes folder launches.
                util::reg_delete_tree(r.user.0, &key);
                if crate::parts::ours(r.user.0, &kept).is_some() {
                    copy(r.user.0, &kept, &key)?;
                }
            }
            Err(e) => stage(&format!("Configure {class} folder handler"), Err(e))?,
        }
    }
    let done = r.debugger("explorer.exe").is_some_and(|l| named(&l)) && r.debugger("taskmgr.exe").is_some_and(|l| named(&l)) && r.mapped().as_deref() == Some(EACH) && r.shell().is_some_and(|s| named(&s));
    if done { Ok(()) } else { Err(wrong("Windows did not retain the shell configuration")) }
}
/// The way back, in this order: first Explorer and the Task Manager can be started again, then Windows starts them again,
/// then folders are as they were. To start Explorer is up to the caller, and never before this. One step that fails keeps
/// none of the others from being done.
fn give(r: &Reg) -> Result<()> {
    // 1
    for name in ["explorer.exe", "taskmgr.exe"] {
        if r.debugger(name).is_some_and(|l| named(&l)) {
            util::reg_delete(r.machine.0, &r.options(name), "Debugger");
            empty_out(r.machine.0, &r.options(name));
        }
    }
    // 2
    if r.mapped().is_some_and(|m| m.eq_ignore_ascii_case(EACH)) {
        let _ = util::reg_set_text(r.machine.0, &r.ini(), "Shell", EVERYONE);
    }
    if r.shell().is_some_and(|s| named(&s)) {
        util::reg_delete(r.user.0, &r.mine(WINLOGON), "Shell");
    }
    let all = r.shell_of_all();
    if !util::reg_text(r.machine.0, &all, "Shell").is_some_and(|s| !s.trim().is_empty() && !named(&s)) {
        let _ = util::reg_set_text(r.machine.0, &all, "Shell", "explorer.exe");
    }
    // 3
    if util::reg_text(r.user.0, &r.mine(OWN), "Program").is_some() {
        for class in FOLDERS {
            let (key, kept) = (r.folder(class), r.mine(&format!(r"{OWN}\Before\{class}")));
            if crate::parts::ours(r.user.0, &key) != Some(false) {
                util::reg_delete_tree(r.user.0, &key);
                if !util::reg_keys(r.user.0, &kept).is_empty() {
                    let _ = copy(r.user.0, &kept, &key);
                }
            }
        }
    }
    if left(r) { Err(wrong("")) } else { Ok(()) }
}
fn forget(r: &Reg) {
    util::reg_delete_tree(r.user.0, &r.mine(OWN));
}
/// A key with nothing in it any more.
fn empty_out(root: HKEY, key: &str) {
    let _ = unsafe { windows::Win32::UI::Shell::SHDeleteEmptyKeyW(root, &HSTRING::from(key)) };
}
fn copy(root: HKEY, from: &str, to: &str) -> Result<()> {
    unsafe {
        let mut k = HKEY::default();
        RegCreateKeyExW(root, &HSTRING::from(to), None, None, REG_OPTION_NON_VOLATILE, KEY_ALL_ACCESS, None, &mut k, None).ok()?;
        let done = RegCopyTreeW(root, &HSTRING::from(from), k).ok();
        let _ = RegCloseKey(k);
        done
    }
}

/// The user this process runs for, as Windows writes it in the registry.
pub fn user() -> Option<String> {
    use windows::Win32::Security::{Authorization::ConvertSidToStringSidW, *};
    use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
    unsafe {
        let mut t = HANDLE::default();
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut t).ok()?;
        let (mut b, mut n) = ([0u64; 32], 0);
        let got = GetTokenInformation(t, TokenUser, Some(b.as_mut_ptr() as _), size_of_val(&b) as u32, &mut n);
        let _ = CloseHandle(t);
        got.ok()?;
        let mut s = windows::core::PWSTR::null();
        ConvertSidToStringSidW((*(b.as_ptr() as *const TOKEN_USER)).User.Sid, &mut s).ok()?;
        let text = s.to_string().ok();
        let _ = LocalFree(Some(HLOCAL(s.0 as _)));
        text
    }
}

/// The same four steps for a console, without a line of ours: for when nothing else works. It is run by hand, and by a
/// task of Windows, as Windows itself (then with `/look`), whenever somebody signs in.
fn script(sid: &str, exe: &Path) -> String {
    let look = look(exe, 90);
    let classes: String = FOLDERS
        .iter()
        .map(|c| {
            format!(
                "reg delete \"%ME%\\Software\\Classes\\{c}\\shell\\open\" /f >nul 2>&1\r\n\
                 reg query \"%OWN%\\Before\\{c}\" >nul 2>&1 && reg copy \"%OWN%\\Before\\{c}\" \"%ME%\\Software\\Classes\\{c}\\shell\\open\" /s /f >nul 2>&1\r\n"
            )
        })
        .collect();
    format!(
        "@echo off\r\n\
         rem SmoothRust, permanent mode: this brings Windows Explorer and its Task Manager back.\r\n\
         rem Run it from anywhere, also from a command prompt. It changes the registry only.\r\n\
         setlocal\r\n\
         set \"PATH=%SystemRoot%\\System32;%SystemRoot%\\System32\\WindowsPowerShell\\v1.0\"\r\n\
         {look}\
         fltmc >nul 2>&1 || (\r\n\
         \x20 echo An administrator is needed. Please confirm.\r\n\
         \x20 powershell -NoProfile -Command \"Start-Process -FilePath '%~f0' -Verb RunAs\"\r\n\
         \x20 exit /b\r\n\
         )\r\n\
         set \"NT=HKLM\\{NT}\"\r\n\
         set \"ME=HKU\\{sid}\"\r\n\
         set \"OWN=HKU\\{sid}\\{OWN}\"\r\n\
         \r\n\
         rem 1. Explorer and the Task Manager can be started again\r\n\
         reg delete \"%NT%\\Image File Execution Options\\explorer.exe\" /v Debugger /f >nul 2>&1\r\n\
         reg delete \"%NT%\\Image File Execution Options\\taskmgr.exe\" /v Debugger /f >nul 2>&1\r\n\
         \r\n\
         rem 2. Windows starts Explorer again\r\n\
         reg add \"%NT%\\IniFileMapping\\system.ini\\boot\" /v Shell /t REG_SZ /d \"{EVERYONE}\" /f >nul\r\n\
         reg delete \"%ME%\\{WINLOGON}\" /v Shell /f >nul 2>&1\r\n\
         reg add \"%NT%\\Winlogon\" /v Shell /t REG_SZ /d explorer.exe /f >nul\r\n\
         \r\n\
         rem 3. Folders open as they did before\r\n\
         reg query \"%OWN%\" /v Program >nul 2>&1 || goto explorer\r\n\
         {classes}\
         reg delete \"%OWN%\" /f >nul 2>&1\r\n\
         \r\n\
         :explorer\r\n\
         rem 4. Only now\r\n\
         if defined AUTO (\r\n\
         \x20 shutdown /r /t 8 /c \"SmoothRust did not start. Windows restarts with its own desktop.\"\r\n\
         \x20 exit /b\r\n\
         )\r\n\
         taskkill /f /im smooth-shell.exe >nul 2>&1\r\n\
         taskkill /f /im ShellAppRuntime.exe >nul 2>&1\r\n\
         taskkill /f /im SmoothRust.exe >nul 2>&1\r\n\
         taskkill /f /im smooth-desktop.exe >nul 2>&1\r\n\
         start \"\" \"%SystemRoot%\\explorer.exe\"\r\n\
         echo Windows Explorer is back. It is best to sign out once.\r\n"
    )
}
/// Written so that only an administrator can change it: it is run with their rights.
fn guard_file(p: &Path, text: &str) -> Result<()> {
    // Nothing that somebody else may have put there, not even its rights.
    if p.exists() {
        std::fs::remove_file(p).map_err(wrong)?;
    }
    std::fs::write(p, text).map_err(wrong)?;
    let ok = Command::new(system("icacls.exe")).arg(p).args(["/inheritance:r", "/grant", "*S-1-5-18:F", "*S-1-5-32-544:F", "*S-1-5-32-545:RX"]).creation_flags(CREATE_NO_WINDOW.0).output();
    let output = ok.map_err(wrong)?;
    if output.status.success() {
        Ok(())
    } else {
        let detail = String::from_utf8_lossy(&output.stderr);
        Err(wrong(format!("icacls exited with {}: {}", output.status, detail.trim())))
    }
}
fn system(name: &str) -> PathBuf {
    PathBuf::from(std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into())).join("System32").join(name)
}

/// What the process with the rights ends with.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Outcome {
    Done = 0,
    Failed = 1,
    /// Another program has taken one of the places.
    Other = 2,
    /// Whoever gave the permission is somebody else: this user has no right to ways back.
    Account = 3,
    /// The question of Windows was answered with no.
    Refused = 4,
}
impl Outcome {
    pub fn text(self) -> &'static str {
        match self {
            Outcome::Done => "",
            Outcome::Failed => tr("Windows did not allow all of the changes, so all of them were taken back."),
            Outcome::Other => tr("Another program already stands in for Explorer or Task Manager. Nothing was changed."),
            Outcome::Account => tr("This needs an account that is itself an administrator. Nothing was changed."),
            Outcome::Refused => tr("Nothing was changed."),
        }
    }
}

/// With the rights of an administrator: set all of it up, or leave everything as it was.
pub fn turn_on(sid: &str) -> Outcome {
    if !winrust_common::proc::elevated() || user().as_deref() != Some(sid) {
        return Outcome::Account;
    }
    let r = Reg::real();
    match free(&r).and_then(|()| set_up(&r, sid)) {
        Ok(()) => {
            log_install("SmoothRust Shell configured.");
            Outcome::Done
        }
        Err(e) if e.code() == ERROR_ALREADY_ASSIGNED.to_hresult() => Outcome::Other,
        Err(e) => {
            let restored = undo(&r);
            log_install(&format!("{}
Rollback completed: {restored}", e.message()));
            Outcome::Failed
        }
    }
}
fn set_up(r: &Reg, sid: &str) -> Result<()> {
    let (me, to) = (std::env::current_exe()?, wrapper());
    std::fs::create_dir_all(to.parent().unwrap_or(&to)).map_err(wrong)?;
    stage("Copy shell executable", install::put(&me, &to))?;
    // Something that guards the computer may not let it run. Better to hear of that now than at the next sign-in.
    let fine = |n: u32| {
        std::thread::sleep(Duration::from_millis(700 * n as u64));
        crate::update::works(&to)
    };
    if !(0..3).all(fine) {
        return Err(wrong("the copy does not start"));
    }
    let text = script(sid, &to);
    let kept = install::protected("rollback.bat");
    stage("Protect rollback script", guard_file(&kept, &text))?;
    stage("Register rollback task", task::add_high(ROLLBACK, &to.to_string_lossy(), OFF))?;
    let cmd = system("cmd.exe");
    stage("Register sign-in recovery task", task::add_system(RESCUE, &cmd.to_string_lossy(), &rescue(&kept)))?;
    // The helper creates the Task Manager entry as a volatile key. Stop it before
    // removing that key so it cannot recreate it in the middle of the migration.
    install::keys_end();
    let autostart = install::autostart() || util::reg_u32(r.user.0, &r.mine(OWN), "Autostart") == Some(1);
    let setup = take(r, &to, &me, autostart);
    install::keys_renew();
    setup?;
    if autostart {
        stage("Disable ordinary autostart", install::set_autostart(false))?;
    }
    Ok(())
}

/// With the rights of an administrator. What Windows is told about its shell stays as it is; if anything fails the shell
/// that was there goes on.
pub fn renew(sid: &str) -> Outcome {
    if !winrust_common::proc::elevated() || user().as_deref() != Some(sid) {
        return Outcome::Account;
    }
    if !chosen() {
        return Outcome::Refused;
    }
    match bring_up_to_date(sid) {
        Ok(()) => {
            log_install("SmoothRust Shell renewed.");
            Outcome::Done
        }
        Err(e) => {
            log_install(&format!("Not renewed: {}", e.message()));
            Outcome::Failed
        }
    }
}
fn bring_up_to_date(sid: &str) -> Result<()> {
    let (me, to) = (std::env::current_exe()?, wrapper());
    let next = to.with_extension("new.exe");
    std::fs::copy(&me, &next).map_err(wrong)?;
    if !(0..3).any(|_| crate::update::works(&next)) {
        let _ = std::fs::remove_file(&next);
        return Err(wrong("the copy does not start"));
    }
    stage("Replace shell executable", replace(&next, &to))?;
    let kept = install::protected("rollback.bat");
    stage("Protect rollback script", guard_file(&kept, &script(sid, &to)))?;
    stage("Register rollback task", task::add_high(ROLLBACK, &to.to_string_lossy(), OFF))?;
    stage("Register sign-in recovery task", task::add_system(RESCUE, &system("cmd.exe").to_string_lossy(), &rescue(&kept)))?;
    stage("Set the program", point(&Reg::real(), &me))?;
    install::keys_renew();
    Ok(())
}
/// Both lie in the same folder, so the place is never left with half a file. The one that runs can be renamed.
fn replace(next: &Path, to: &Path) -> Result<()> {
    let old = to.with_extension("old.exe");
    let _ = std::fs::remove_file(&old);
    std::fs::rename(to, &old).map_err(wrong)?;
    std::fs::rename(next, to).map_err(|e| {
        let _ = std::fs::rename(&old, to);
        wrong(e)
    })
}
/// The program that the shell runs, and that opens folders where ours does.
fn point(r: &Reg, program: &Path) -> Result<()> {
    for class in FOLDERS {
        let key = r.folder(class);
        if crate::parts::ours(r.user.0, &key) == Some(true) {
            util::reg_set_text(r.user.0, &format!(r"{key}\command"), "", &format!("\"{}\" {} \"%1\"", program.display(), crate::parts::FILES))?;
        }
    }
    util::reg_set_text(r.user.0, &r.mine(OWN), "Program", &program.to_string_lossy())
}
/// At sign-in Windows invokes the protected recovery script to check the shell.
fn rescue(script: &Path) -> String {
    let s = script.display();
    format!("/d /s /c \"\"{s}\" /look\"")
}
/// The part of the script for that. If our file is gone, broken or kept from running (it is asked three times), or if a
/// while after the sign-in neither we nor Explorer run, it goes on and brings Explorer back. Without it such a user would
/// see nothing, not even a Task Manager.
fn look(exe: &Path, seconds: u32) -> String {
    let exe = exe.display();
    format!(
        "set AUTO=\r\n\
         if /i not \"%~1\"==\"/look\" goto undo\r\n\
         set AUTO=1\r\n\
         for /l %%i in (1,1,3) do (\"{exe}\" --version >nul 2>&1 && goto runs) & ping -n 3 127.0.0.1 >nul\r\n\
         goto undo\r\n\
         :runs\r\n\
         ping -n {seconds} 127.0.0.1 >nul\r\n\
         tasklist /nh | findstr /i /b \"smooth-shell.exe explorer.exe\" >nul && exit /b\r\n\
         rem nobody is signed in any more\r\n\
         tasklist /nh | findstr /i /b \"sihost.exe\" >nul || exit /b\r\n\
         :undo\r\n"
    )
}
/// With the rights of an administrator: everything as it was before.
pub fn turn_off() -> Outcome {
    if undo(&Reg::real()) { Outcome::Done } else { Outcome::Failed }
}
fn undo(r: &Reg) -> bool {
    let own = |name: &str| util::reg_u32(r.user.0, &r.mine(OWN), name);
    let (autostart, program) = (own("Autostart") == Some(1), util::reg_text(r.user.0, &r.mine(OWN), "Program"));
    let ok = give(r).is_ok();
    if let Some(p) = program.filter(|_| autostart) {
        let _ = install::start_with_windows(&p);
    }
    if ok {
        forget(r);
        let _ = task::remove(RESCUE);
        // The file of the shell stays for as long as it may be running; Windows does not start it any more.
    }
    ok
}
/// Nothing of it is left on the computer, once it is off.
pub fn clean() {
    if !taken() {
        let _ = task::remove(ROLLBACK);
        for f in ["smooth-shell.exe", "smooth-shell.old.exe", "smooth-shell.new.exe", "rollback.bat"] {
            let _ = std::fs::remove_file(install::protected(f));
        }
    }
}

/// Asks Windows for the permission and has it done. Waits for the answer.
pub fn ask(on: bool) -> Outcome {
    let line = if on { format!("{ON} {}", user().unwrap_or_default()) } else { OFF.to_string() };
    match std::env::current_exe().map_err(Error::from).and_then(|me| elevated(&me, &line)) {
        Ok(0) => Outcome::Done,
        Ok(2) => Outcome::Other,
        Ok(3) => Outcome::Account,
        Ok(_) => Outcome::Failed,
        Err(e) if e.code() == ERROR_CANCELLED.to_hresult() => Outcome::Refused,
        Err(_) => Outcome::Failed,
    }
}
/// Runs a program with the rights of an administrator, once Windows has asked, and tells how it ended.
pub fn elevated(exe: &Path, line: &str) -> Result<u32> {
    use windows::Win32::System::Threading::*;
    use windows::Win32::UI::Shell::*;
    let exe = HSTRING::from(exe.as_os_str());
    let args = HSTRING::from(line);
    unsafe {
        let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED);
        let mut i = SHELLEXECUTEINFOW {
            cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
            lpVerb: windows::core::w!("runas"),
            lpFile: windows::core::PCWSTR(exe.as_ptr()),
            lpParameters: windows::core::PCWSTR(args.as_ptr()),
            ..Default::default()
        };
        ShellExecuteExW(&mut i)?;
        let mut code = 1;
        WaitForSingleObject(i.hProcess, INFINITE);
        let _ = GetExitCodeProcess(i.hProcess, &mut code);
        let _ = CloseHandle(i.hProcess);
        Ok(code)
    }
}
/// The way back without a question, by the task that has the permission. False if that did not work in time; then at least
/// what belongs to the user is as it was, and Windows starts Explorer for them again.
pub fn back() -> bool {
    if task::run(ROLLBACK).is_ok() {
        for _ in 0..150 {
            if !taken() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
    let _ = give(&Reg::real());
    !taken()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_renewed_shell_runs_the_new_file_and_nothing_else_changes() {
        let t = Small::new("renew");
        take(&t.0, Path::new(r"C:\Program Files\Smooth\smooth-shell.exe"), Path::new(r"C:\Some folder\smooth-desktop.exe"), true).unwrap();
        t.0.set_trial(Trial::Kept).unwrap();
        let before = t.all();
        point(&t.0, Path::new(r"C:\Some folder\SmoothRust.exe")).unwrap();
        // Only these four say something else now.
        let after = t.all();
        assert_eq!(after.iter().filter(|l| !before.contains(l)).count(), 4);
        assert!(after.len() == before.len() && t.0.trial() == Trial::Kept);
        let text = |key: &str, name: &str| util::reg_text(HKEY_CURRENT_USER, key, name);
        assert_eq!(text(&t.0.mine(OWN), "Program").as_deref(), Some(r"C:\Some folder\SmoothRust.exe"));
        for class in FOLDERS {
            assert_eq!(text(&format!(r"{}\command", t.0.folder(class)), "").as_deref(), Some(r#""C:\Some folder\SmoothRust.exe" --files "%1""#));
        }
    }
    #[test]
    fn the_file_of_the_shell_is_replaced_or_stays() {
        let d = std::env::temp_dir().join(format!("smooth-renew-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let (next, to) = (d.join("s.new.exe"), d.join("s.exe"));
        std::fs::write(&to, "1").unwrap();
        assert!(replace(&next, &to).is_err() && std::fs::read(&to).unwrap() == b"1");
        std::fs::write(&next, "2").unwrap();
        replace(&next, &to).unwrap();
        assert!(std::fs::read(&to).unwrap() == b"2" && !next.exists() && std::fs::read(d.join("s.old.exe")).unwrap() == b"1");
        let _ = std::fs::remove_dir_all(d);
    }

    struct Small(Reg, String);
    impl Small {
        /// A registry like that of a new Windows, in a corner of the real one.
        fn new(name: &str) -> Self {
            let root = format!(r"Software\SmoothTest-{name}-{}", std::process::id());
            let r = Reg { machine: (HKEY_CURRENT_USER, format!(r"{root}\Machine\")), user: (HKEY_CURRENT_USER, format!(r"{root}\User\")) };
            util::reg_set_text(HKEY_CURRENT_USER, &r.ini(), "Shell", EVERYONE).unwrap();
            util::reg_set_text(HKEY_CURRENT_USER, &r.shell_of_all(), "Shell", "explorer.exe").unwrap();
            Small(r, root)
        }
        fn all(&self) -> Vec<String> {
            fn walk(k: &str, out: &mut Vec<String>) {
                for (n, _, v) in winrust_common::reg::values(&format!(r"HKCU\{k}")) {
                    out.push(format!("{k}|{n}|{v:?}"));
                }
                for s in util::reg_keys(HKEY_CURRENT_USER, k) {
                    walk(&format!(r"{k}\{s}"), out);
                }
            }
            let mut out = vec![];
            walk(&self.1, &mut out);
            out.sort();
            out
        }
    }
    impl Drop for Small {
        fn drop(&mut self) {
            util::reg_delete_tree(HKEY_CURRENT_USER, &self.1);
        }
    }
    fn files() -> (PathBuf, PathBuf) {
        (r"C:\Program Files\Smooth\smooth-shell.exe".into(), r"C:\Some folder\smooth-desktop.exe".into())
    }

    #[test]
    fn everything_comes_back_as_it_was() {
        let s = Small::new("back");
        let r = &s.0;
        // Another file manager opens folders here, and Windows has notes of its own on Explorer.
        let other = format!(r"{}\command", r.folder("Folder"));
        util::reg_set_text(HKEY_CURRENT_USER, &other, "", "other.exe \"%1\"").unwrap();
        util::reg_set_u32(HKEY_CURRENT_USER, &r.options("explorer.exe"), "Kept", 7).unwrap();
        let before = s.all();
        let (w, p) = files();
        free(r).unwrap();
        take(r, &w, &p, true).unwrap();
        assert!(left(r));
        assert_eq!(r.debugger("explorer.exe").as_deref(), Some(r#""C:\Program Files\Smooth\smooth-shell.exe" --intercept-explorer"#));
        assert_eq!(r.debugger("taskmgr.exe").as_deref(), Some(r#""C:\Program Files\Smooth\smooth-shell.exe" --taskmgr"#));
        assert_eq!(r.shell().as_deref(), Some(r#""C:\Program Files\Smooth\smooth-shell.exe""#));
        assert_eq!(util::reg_text(HKEY_CURRENT_USER, &r.shell_of_all(), "Shell").as_deref(), Some("explorer.exe"), "other users keep theirs");
        assert_eq!(util::reg_text(HKEY_CURRENT_USER, &other, "").as_deref(), Some(r#""C:\Some folder\smooth-desktop.exe" --files "%1""#));
        // It has to be kept once, and is not asked about again.
        let mut seen = vec![r.trial()];
        for t in [Trial::Unanswered, Trial::Kept] {
            r.set_trial(t).unwrap();
            seen.push(r.trial());
        }
        assert_eq!(seen, [Trial::New, Trial::Unanswered, Trial::Kept]);
        // Twice is as good as once: what was there before is not forgotten for it.
        free(r).unwrap();
        take(r, &w, &p, true).unwrap();
        give(r).unwrap();
        forget(r);
        assert!(!left(r));
        assert_eq!(s.all(), before);
        // And once more when there is nothing to give back.
        give(r).unwrap();
        assert_eq!(s.all(), before);
    }
    #[test]
    fn it_can_stop_anywhere_and_go_back() {
        let s = Small::new("stop");
        let r = &s.0;
        let before = s.all();
        let (w, _) = files();
        // Only the first steps were done.
        util::reg_set_text(HKEY_CURRENT_USER, &r.options("explorer.exe"), "Debugger", &format!("\"{}\" {INTERCEPT}", w.display())).unwrap();
        assert!(left(r));
        give(r).unwrap();
        assert_eq!(s.all(), before);
        util::reg_set_text(HKEY_CURRENT_USER, &r.ini(), "Shell", EACH).unwrap();
        give(r).unwrap();
        assert_eq!(s.all(), before);
        // Whatever happened to the entry for everybody, it names Explorer in the end.
        util::reg_delete(HKEY_CURRENT_USER, &r.shell_of_all(), "Shell");
        give(r).unwrap();
        assert_eq!(s.all(), before);
    }
    #[test]
    fn what_belongs_to_others_is_left_alone() {
        let s = Small::new("others");
        let r = &s.0;
        for (key, name, value) in [
            (r.options("taskmgr.exe"), "Debugger", r#""C:\Tools\procexp64.exe""#),
            (r.options("explorer.exe"), "Debugger", "x.exe"),
            (r.mine(WINLOGON), "Shell", "cairo.exe"),
            (r.shell_of_all(), "Shell", "kiosk.exe"),
            (r.ini(), "Shell", "SYS:Something\\Else"),
        ] {
            let was = util::reg_text(HKEY_CURRENT_USER, &key, name);
            util::reg_set_text(HKEY_CURRENT_USER, &key, name, value).unwrap();
            let there = s.all();
            assert_eq!(free(r).unwrap_err().code(), ERROR_ALREADY_ASSIGNED.to_hresult(), "{value}");
            give(r).unwrap();
            assert_eq!(s.all(), there, "{value}");
            match was {
                Some(v) => util::reg_set_text(HKEY_CURRENT_USER, &key, name, &v).unwrap(),
                None => util::reg_delete(HKEY_CURRENT_USER, &key, name),
            }
        }
        // Ours from the ordinary mode is no obstacle.
        util::reg_set_text(HKEY_CURRENT_USER, &r.options("taskmgr.exe"), "Debugger", r#""C:\Program Files\Smooth\smooth-keys.exe" --taskmgr"#).unwrap();
        free(r).unwrap();
    }
    #[test]
    fn the_script_goes_in_the_right_order() {
        let t = script("S-1-5-21-1-2-3-1001", &files().0);
        let at = |s: &str| t.find(s).unwrap_or_else(|| panic!("{s}\n{t}"));
        let steps = [
            at(r#"Options\explorer.exe" /v Debugger"#),
            at(r#"Options\taskmgr.exe" /v Debugger"#),
            at(r#"boot" /v Shell /t REG_SZ /d "SYS:Microsoft"#),
            at(r#"%ME%\Software\Microsoft\Windows NT\CurrentVersion\Winlogon" /v Shell /f"#),
            at(r#"%NT%\Winlogon" /v Shell /t REG_SZ /d explorer.exe"#),
            at(r"%ME%\Software\Classes\Folder\shell\open"),
            at(r#"start "" "%SystemRoot%\explorer.exe""#),
        ];
        assert!(steps.is_sorted(), "{steps:?}");
        assert!(t.contains(r"HKU\S-1-5-21-1-2-3-1001") && t.lines().all(|l| !l.contains('\n')) && t.is_ascii());
    }
    #[test]
    fn windows_looks_after_a_broken_file() {
        let d = std::env::temp_dir().join(format!("smooth rescue {}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let (bat, told) = (d.join("roll back.bat"), d.join("told"));
        let run = |exe: &Path| {
            std::fs::write(&bat, format!("@echo off\r\n{}(echo %AUTO%)> \"{}\"\r\n", look(exe, 2), told.display())).unwrap();
            Command::new(system("cmd.exe")).raw_arg(rescue(&bat)).creation_flags(CREATE_NO_WINDOW.0).status().unwrap();
            let it = std::fs::read_to_string(&told).ok();
            let _ = std::fs::remove_file(&told);
            it
        };
        let broken = d.join("broken file.exe");
        std::fs::write(&broken, "no program").unwrap();
        let (fine, gone, bad) = (run(&system("curl.exe")), run(&d.join("not there.exe")), run(&broken));
        let _ = std::fs::remove_dir_all(&d);
        assert_eq!(fine, None, "a program that works is left alone");
        assert_eq!((gone.as_deref().map(str::trim), bad.as_deref().map(str::trim)), (Some("1"), Some("1")));
    }
    #[test]
    fn who_we_are() {
        assert!(user().is_some_and(|s| s.starts_with("S-1-5-")));
        assert!(!named(r"C:\Program Files\Smooth\smooth-keys.exe") && named(r#""C:\Program Files\Smooth\Smooth-Shell.exe" --x"#));
    }
}
