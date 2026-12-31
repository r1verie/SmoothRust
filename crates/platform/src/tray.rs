//! Notification-area icons. Programs send them to whatever window is called `Shell_TrayWnd`;
//! this one stands in front of Explorer's, keeps a copy, and passes every message on.
use crate::image::{self, Pixels};
use crate::util::{hwnd, id, text};
use crate::Post;
use std::cell::RefCell;
use std::ffi::c_void;
use std::sync::atomic::{AtomicIsize, AtomicU32, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::Diagnostics::ToolHelp::*;
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32};
use windows::Win32::System::Registry::HKEY_CURRENT_USER;
use windows::Win32::UI::Accessibility::{SetWinEventHook, HWINEVENTHOOK};
use windows::Win32::UI::Input::KeyboardAndMouse::GetDoubleClickTime;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Icon {
    pub hwnd: isize,
    pub uid: u32,
    guid: u128,
    /// Window handles, list positions and tooltips can all change during a session.
    pub pin_key: String,
    pub tip: String,
    pub image: Option<std::sync::Arc<Pixels>>,
    pub hidden: bool,
    callback: u32,
    version: u32,
    /// Its program did not tell us about it; Windows did. Then nobody knows how to pass a click on,
    /// and this is the program to open instead. Empty for a service, which there is no use in opening.
    pub stand_in: Option<String>,
}

impl Icon {
    pub fn available(&self) -> bool {
        !self.hidden && !self.of_windows() && self.image.is_some()
    }

    /// Volume, network, battery and notifications, which Windows itself puts there.
    pub fn of_windows(&self) -> bool {
        (0x7820_AE73..=0x7820_AE76).contains(&(self.guid as u32))
    }

    fn matches(&self, guid: u128, hwnd: isize, uid: u32) -> bool {
        if guid != 0 {
            self.guid == guid
        } else {
            self.hwnd == hwnd && self.uid == uid
        }
    }
}

fn pin_key(r: &Request, by_guid: bool) -> String {
    if by_guid {
        return format!("guid:{:032x}", r.guid);
    }
    let h = hwnd(r.hwnd);
    if let Some(path) = crate::util::process_path(crate::wins::pid(h)) {
        return format!("app:{}:{}", crate::util::file_stem(&path).to_lowercase(), r.uid);
    }
    // A higher-integrity process may not allow a query for its executable.
    let mut name = [0u16; 256];
    let len = unsafe { GetClassNameW(h, &mut name) };
    format!("class:{}:{}", String::from_utf16_lossy(&name[..len as usize]), r.uid)
}

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Icons(Vec<Icon>),
    /// An old-style balloon: icon owner, title, text.
    Balloon {
        hwnd: isize,
        title: String,
        body: String,
    },
}

/// One request to add, change or remove an icon, as it travels between processes.
#[derive(Debug, PartialEq)]
struct Request {
    what: u32,
    hwnd: isize,
    uid: u32,
    flags: u32,
    callback: u32,
    hicon: isize,
    tip: String,
    state: u32,
    mask: u32,
    info: String,
    version: u32,
    title: String,
    guid: u128,
}
fn parse(b: &[u8]) -> Option<Request> {
    let u = |at: usize| b.get(at..at + 4).map(|x| u32::from_le_bytes(x.try_into().unwrap()));
    let s = |at: usize, n: usize| b.get(at..at + n * 2).map(|x| text(&x.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).collect::<Vec<_>>())).unwrap_or_default();
    if u(0)? != 0x3475_3423 {
        return None;
    }
    const N: usize = 8;
    Some(Request {
        what: u(4)?,
        // Handles travel as 32 bits and are sign-extended.
        hwnd: u(N + 4)? as i32 as isize,
        uid: u(N + 8)?,
        flags: u(N + 12)?,
        callback: u(N + 16)?,
        hicon: u(N + 20)? as i32 as isize,
        tip: s(N + 24, 128),
        state: u(N + 280).unwrap_or(0),
        mask: u(N + 284).unwrap_or(0),
        info: s(N + 288, 256),
        version: u(N + 800).unwrap_or(0),
        title: s(N + 804, 64),
        guid: b.get(N + 936..N + 952).map_or(0, |x| u128::from_le_bytes(x.try_into().unwrap())),
    })
}

/// The icon clicked last and its place on screen.
struct Clicked {
    hwnd: isize,
    uid: u32,
    guid: u128,
    place: RECT,
}
static CLICKED: Mutex<Option<Clicked>> = Mutex::new(None);

/// A program asks where its icon is (`Shell_NotifyIconGetRect`), often to put a menu there. It asks
/// twice, for the corner and for the size. Explorer would name a place on its hidden taskbar.
/// Only the icon clicked last is known. Questions about others still go to Explorer.
fn whereabouts(b: &[u8], clicked: &Clicked) -> Option<isize> {
    let u = |at: usize| b.get(at..at + 4).map(|x| u32::from_le_bytes(x.try_into().unwrap()));
    if u(0)? != 0x3475_3423 {
        return None;
    }
    let guid = u128::from_le_bytes(b.get(24..40)?.try_into().unwrap());
    let same = if guid != 0 { guid == clicked.guid } else { (u(16)? as i32 as isize, u(20)?) == (clicked.hwnd, clicked.uid) };
    let (x, y) = match u(4)? {
        1 => (clicked.place.left, clicked.place.top),
        2 => (clicked.place.right - clicked.place.left, clicked.place.bottom - clicked.place.top),
        _ => return None,
    };
    same.then_some(((y as i16 as i32) << 16 | x as u16 as i32) as isize)
}

const ADD: u32 = 0;
const MODIFY: u32 = 1;
const DELETE: u32 = 2;
const SETVERSION: u32 = 4;

/// Apply a request. Returns whether the list changed, or `None` if there was no such icon.
fn apply(list: &mut Vec<Icon>, r: &Request, image: impl Fn(isize) -> Option<Pixels>, removed: impl FnOnce(Icon)) -> Option<bool> {
    let by_guid = r.flags & NIF_GUID.0 != 0 && r.guid != 0;
    let guid = if by_guid { r.guid } else { 0 };
    let at = list.iter().position(|i| i.matches(guid, r.hwnd, r.uid));
    match r.what {
        DELETE => at.map(|i| {
            removed(list.remove(i));
            true
        }),
        // Nothing to see, but whoever passes the clicks on has to know: with the wrong version Epic Games ignores them.
        SETVERSION => at.map(|i| std::mem::replace(&mut list[i].version, r.version) != r.version),
        ADD | MODIFY => {
            if r.what == MODIFY && at.is_none() {
                return None;
            }
            let i = at.unwrap_or_else(|| {
                list.push(Icon { hwnd: r.hwnd, uid: r.uid, guid, pin_key: pin_key(r, by_guid), ..Default::default() });
                list.len() - 1
            });
            let before = list[i].clone();
            let o = &mut list[i];
            // A program that names its icon by GUID may leave its window out of later requests.
            // Keep the one we know, or the icon is taken for dead and removed.
            if r.hwnd != 0 {
                (o.hwnd, o.uid) = (r.hwnd, r.uid);
            }
            if r.flags & NIF_MESSAGE.0 != 0 {
                o.callback = r.callback;
                o.stand_in = None;
            }
            if r.flags & NIF_TIP.0 != 0 {
                o.tip = r.tip.clone();
            }
            if r.flags & NIF_ICON.0 != 0 {
                if let Some(p) = image(r.hicon) {
                    if o.image.as_deref() != Some(&p) {
                        o.image = Some(p.into());
                    }
                }
            }
            if r.flags & NIF_STATE.0 != 0 && r.mask & NIS_HIDDEN.0 != 0 {
                o.hidden = r.state & NIS_HIDDEN.0 != 0;
            }
            Some(before != list[i] || at.is_none())
        }
        _ => Some(false),
    }
}

/// On TaskbarCreated some programs (e.g. Proton VPN) delete their icon before adding it
/// again. The delete can come to us and the add go to Explorer's new window.
#[derive(Default)]
struct Restart {
    bar: isize,
    wait: u8,
    removed: Vec<Removed>,
}
struct Removed {
    guid: u128,
    hwnd: isize,
    uid: u32,
    pid: u32,
}
impl Restart {
    fn remember(&mut self, i: &Icon, owner: impl Fn(isize) -> u32) {
        // A delete can precede the first tick of a restart. Ignore ordinary deletes
        // while the taskbar from the last tick is still alive.
        if !i.available() || (self.wait == 0 && owner(self.bar) != 0) {
            return;
        }
        let pid = owner(i.hwnd);
        if pid != 0 && pid != std::process::id() {
            self.removed.push(Removed { guid: i.guid, hwnd: i.hwnd, uid: i.uid, pid });
        }
    }

    /// Once the new taskbar has settled, ask only owners whose icons never came back.
    fn tick(&mut self, bar: isize, in_front: bool, icons: &[Icon], pid: impl Fn(isize) -> u32) -> Vec<isize> {
        if bar != self.bar {
            self.bar = bar;
            self.wait = 2;
            return vec![];
        }
        if self.wait == 0 {
            self.removed.clear();
            return vec![];
        }
        self.wait -= 1;
        if self.wait > 0 {
            return vec![];
        }
        let mut ask = vec![];
        for r in self.removed.drain(..) {
            if bar == 0 || !in_front || icons.iter().any(|i| i.matches(r.guid, r.hwnd, r.uid)) {
                continue;
            }
            if !ask.contains(&r.hwnd) && pid(r.hwnd) == r.pid {
                ask.push(r.hwnd);
            }
        }
        ask
    }
}

/// Where the clicks on an icon go. Programs tell it once, and some (NVIDIA's) not again when a bar that started anew asks.
#[derive(Clone, Debug, PartialEq)]
struct Address {
    pid: u32,
    hwnd: isize,
    uid: u32,
    guid: u128,
    callback: u32,
    version: u32,
    class: String,
}
impl Address {
    fn of(i: &Icon, owner: impl Fn(isize) -> (u32, String)) -> Option<Address> {
        let (pid, class) = owner(i.hwnd);
        (pid != 0 && i.callback != 0).then(|| Address { pid, hwnd: i.hwnd, uid: i.uid, guid: i.guid, callback: i.callback, version: i.version, class })
    }
    fn line(&self) -> String {
        format!("{} {} {} {:x} {} {} {}\n", self.pid, self.hwnd, self.uid, self.guid, self.callback, self.version, self.class)
    }
    fn read(line: &str) -> Option<Address> {
        let mut p = line.splitn(7, ' ');
        Some(Address {
            pid: p.next()?.parse().ok()?,
            hwnd: p.next()?.parse().ok()?,
            uid: p.next()?.parse().ok()?,
            guid: u128::from_str_radix(p.next()?, 16).ok()?,
            callback: p.next()?.parse().ok()?,
            version: p.next()?.parse().ok()?,
            class: p.next()?.into(),
        })
    }
    /// Its window is still there and has not gone to another program.
    fn holds(&self, owner: impl Fn(isize) -> (u32, String)) -> bool {
        let (pid, class) = owner(self.hwnd);
        pid == self.pid && class == self.class
    }
}
/// Keep an address in place of an older one. Returns whether it is news.
fn keep(known: &mut Vec<Address>, a: Address) -> bool {
    if known.contains(&a) {
        return false;
    }
    known.retain(|k| if a.guid != 0 { k.guid != a.guid } else { (k.hwnd, k.uid) != (a.hwnd, a.uid) });
    known.push(a);
    true
}
/// An icon that Windows told us about can be clicked after all if its program told an earlier bar how.
fn resume(i: &mut Icon, known: &[Address], owner: impl Fn(isize) -> (u32, String)) {
    if let Some(a) = known.iter().find(|a| i.matches(a.guid, a.hwnd, a.uid) && a.guid == i.guid && a.holds(&owner)) {
        (i.hwnd, i.uid, i.callback, i.version, i.stand_in) = (a.hwnd, a.uid, a.callback, a.version, None);
    }
}
fn owner_of(w: isize) -> (u32, String) {
    (window_pid(w), crate::wins::class_of(w))
}
fn note() -> std::path::PathBuf {
    crate::util::data_dir().join("tray.txt")
}

struct Host {
    icons: Vec<Icon>,
    known: Vec<Address>,
    /// `known` is to be written down at the next tick.
    news: bool,
    post: Post<Event>,
    restart: Restart,
}
thread_local!(static HOST: RefCell<Option<Host>> = const { RefCell::new(None) });
static WINDOW: AtomicIsize = AtomicIsize::new(0);

/// Looks through all windows, so not for every message.
fn explorer() -> Option<HWND> {
    let h = crate::taskbar::explorer_bars().into_iter().next();
    BAR.store(h.map_or(0, id), Relaxed);
    h
}
/// Some programs send dozens of messages a second. As long as the window is there it is the same one.
fn known_explorer() -> Option<HWND> {
    if crate::shell::active() {
        return None;
    }
    let h = hwnd(BAR.load(Relaxed));
    let there = !h.is_invalid() && unsafe { IsWindow(Some(h)) }.as_bool() && crate::wins::pid(h) != std::process::id();
    if there { Some(h) } else { explorer() }
}
static BAR: AtomicIsize = AtomicIsize::new(0);
/// Explorer sends this to whichever window is called `Shell_TrayWnd` while it starts its taskbar.
/// Forwarded with `SendMessage`, Explorer runs the startup inside our synchronous send and
/// aborts; posted, Explorer handles it in its own loop, as it expects.
const START_TASKBAR: u32 = 0x574;
fn forward(m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let Some(h) = known_explorer() else { return LRESULT(0) };
    if m == START_TASKBAR {
        let _ = unsafe { PostMessageW(Some(h), m, w, l) };
        return LRESULT(0);
    }
    let mut out = 0usize;
    unsafe {
        SendMessageTimeoutW(h, m, w, l, SMTO_ABORTIFHUNG | SMTO_NOTIMEOUTIFNOTHUNG, 1500, Some(&mut out));
    }
    LRESULT(out as isize)
}

#[repr(C)]
#[derive(Clone, Copy)]
struct AppBarDataV2 {
    size: u32,
    hwnd: u32,
    callback: u32,
    edge: u32,
    rect: RECT,
    param: i64,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct AppBarMsg {
    data: AppBarDataV2,
    message: u32,
    _pad0: u32,
    shared: i64,
    source_pid: u32,
    _pad1: u32,
}

type FarProc = unsafe extern "system" fn() -> isize;
type ShAllocSharedFn = unsafe extern "system" fn(*const c_void, u32, u32) -> *mut c_void;
type ShLockSharedFn = unsafe extern "system" fn(*mut c_void, u32) -> *mut c_void;
type ShUnlockSharedFn = unsafe extern "system" fn(*mut c_void) -> BOOL;
type ShFreeSharedFn = unsafe extern "system" fn(*mut c_void, u32) -> BOOL;

struct ShShared {
    alloc: ShAllocSharedFn,
    lock: ShLockSharedFn,
    unlock: ShUnlockSharedFn,
    free: ShFreeSharedFn,
}

fn sh_shared() -> Option<&'static ShShared> {
    static API: OnceLock<Option<ShShared>> = OnceLock::new();
    API.get_or_init(|| unsafe {
        let m = LoadLibraryExW(w!("shlwapi.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?;
        let alloc = std::mem::transmute::<FarProc, ShAllocSharedFn>(GetProcAddress(m, s!("SHAllocShared"))?);
        let lock = std::mem::transmute::<FarProc, ShLockSharedFn>(GetProcAddress(m, s!("SHLockShared"))?);
        let unlock = std::mem::transmute::<FarProc, ShUnlockSharedFn>(GetProcAddress(m, s!("SHUnlockShared"))?);
        let free = std::mem::transmute::<FarProc, ShFreeSharedFn>(GetProcAddress(m, s!("SHFreeShared"))?);
        Some(ShShared { alloc, lock, unlock, free })
    })
    .as_ref()
}

fn appbar_needs_remarshal(cb_data: u32, msg: &AppBarMsg) -> bool {
    cb_data as usize == size_of::<AppBarMsg>() && msg.data.size as usize == size_of::<AppBarDataV2>() && msg.shared != 0 && msg.source_pid != 0
}

/// `SHAppBarMessage` allocates its shared `APPBARDATA` block for whichever process owns the
/// topmost `Shell_TrayWnd` (us). Re-allocate it for Explorer's process before forwarding so
/// in-process, elevated, and third-party AppBar calls (`ABM_QUERYPOS`, `ABM_SETPOS`, etc.) all
/// succeed and receive Explorer's updated rectangle back.
unsafe fn forward_appbar(w: WPARAM, c: &COPYDATASTRUCT) -> LRESULT {
    let raw = || forward(WM_COPYDATA, w, LPARAM(c as *const _ as isize));
    if c.lpData.is_null() || c.cbData as usize != size_of::<AppBarMsg>() {
        return raw();
    }
    let mut msg = unsafe { std::ptr::read_unaligned(c.lpData as *const AppBarMsg) };
    if !appbar_needs_remarshal(c.cbData, &msg) {
        return raw();
    }
    let (Some(eh), Some(sh)) = (known_explorer(), sh_shared()) else {
        return raw();
    };
    let mut explorer_pid = 0u32;
    unsafe { GetWindowThreadProcessId(eh, Some(&mut explorer_pid)) };
    if explorer_pid == 0 {
        return raw();
    }
    let old = unsafe { (sh.lock)(msg.shared as *mut c_void, msg.source_pid) };
    if old.is_null() {
        return raw();
    }
    let new_h = unsafe { (sh.alloc)(old, size_of::<AppBarDataV2>() as u32, explorer_pid) };
    if new_h.is_null() {
        unsafe {
            let _ = (sh.unlock)(old);
        }
        return raw();
    }
    msg.shared = new_h as isize as i64;
    msg.source_pid = explorer_pid;
    let fwd = COPYDATASTRUCT { dwData: c.dwData, cbData: size_of::<AppBarMsg>() as u32, lpData: &mut msg as *mut _ as *mut c_void };
    let mut out = 0usize;
    let sent = unsafe { SendMessageTimeoutW(eh, WM_COPYDATA, w, LPARAM(&fwd as *const _ as isize), SMTO_ABORTIFHUNG | SMTO_NOTIMEOUTIFNOTHUNG, 1500, Some(&mut out)) };
    if sent.0 != 0 {
        let back = unsafe { (sh.lock)(new_h, explorer_pid) };
        if !back.is_null() {
            unsafe {
                std::ptr::copy_nonoverlapping(back as *const u8, old as *mut u8, size_of::<AppBarDataV2>());
                let _ = (sh.unlock)(back);
            }
        }
    }
    unsafe {
        let _ = (sh.free)(new_h, explorer_pid);
        let _ = (sh.unlock)(old);
    }
    LRESULT(out as isize)
}

/// Programs look on the first taskbar for the window that keeps the list of tasks. Without it `ITaskbarList` refuses to
/// work at all, which some programs do not survive. Explorer still has one, and a new one whenever it starts again.
unsafe fn lend_tasks(h: HWND) -> isize {
    const NAME: PCWSTR = w!("TaskbandHWND");
    unsafe {
        let bar = known_explorer();
        let real = bar.map(|e| GetPropW(e, NAME)).unwrap_or_default();
        if real != GetPropW(h, NAME) {
            let _ = if real.is_invalid() { RemovePropW(h, NAME).map(|_| ()) } else { SetPropW(h, NAME, Some(real)) };
        }
        bar.map_or(0, id)
    }
}

/// `VanguardTrayWindowClass`, `BackgroundModeTrayIconClass` and the like.
fn for_tray(h: HWND) -> bool {
    let mut name = [0u16; 256];
    let len = unsafe { GetClassNameW(h, &mut name) };
    let name = String::from_utf16_lossy(&name[..len as usize]).to_lowercase();
    ["traywindow", "trayicon", "notifyicon"].iter().any(|n| name.contains(n))
}
/// The names of all programs. Windows tells them even of services whose path it keeps to itself.
pub(crate) fn names() -> Vec<(u32, String)> {
    let mut out = vec![];
    unsafe {
        let Ok(s) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return out };
        let mut e = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut more = Process32FirstW(s, &mut e).is_ok();
        while more {
            out.push((e.th32ProcessID, text(&e.szExeFile)));
            more = Process32NextW(s, &mut e).is_ok();
        }
        let _ = CloseHandle(s);
    }
    out
}
/// Whether a record, its path in small letters and without the known folder, is of this program.
/// Of a service we know only the name.
fn is_of(exe: &str, end: &str) -> bool {
    let exe = exe.to_lowercase();
    if exe.contains('\\') { exe.ends_with(end) } else { !exe.is_empty() && end.rsplit('\\').next() == Some(&exe) }
}
/// A recorded path may start with the number of a known folder.
fn whole_path(path: &str) -> String {
    let Some((folder, rest)) = path.split_once('}') else { return path.into() };
    let Ok(folder) = GUID::try_from(folder.trim_start_matches('{')) else { return path.into() };
    let start = unsafe { SHGetKnownFolderPath(&folder, KF_FLAG_DEFAULT, None) }.map(crate::util::take).unwrap_or_default();
    format!("{start}{rest}")
}
/// Icons that programs gave to Explorer before we were there, or while its window was in front of ours.
/// Some ignore the request to send them again: Riot Vanguard and the Riot Client do. Windows keeps a
/// record of every icon there ever was, and tells which of them are there now.
fn recorded() -> Vec<Icon> {
    const LIST: &str = r"Control Panel\NotifyIconSettings";
    unsafe extern "system" fn add(h: HWND, l: LPARAM) -> BOOL {
        unsafe { (*(l.0 as *mut Vec<HWND>)).push(h) };
        true.into()
    }
    let mut windows: Vec<HWND> = vec![];
    unsafe {
        let _ = EnumWindows(Some(add), LPARAM(&mut windows as *mut _ as isize));
        let mut after = None;
        while let Ok(h) = FindWindowExW(Some(HWND_MESSAGE), after, None, None) {
            windows.push(h);
            after = Some(h);
        }
    }
    let names = names();
    let mut programs: Vec<(u32, String, Vec<HWND>)> = vec![];
    for h in windows {
        let pid = crate::wins::pid(h);
        match programs.iter_mut().find(|p| p.0 == pid) {
            Some(p) => p.2.push(h),
            None => {
                let name = || names.iter().find(|n| n.0 == pid).map(|n| n.1.clone());
                programs.push((pid, crate::util::process_path(pid).or_else(name).unwrap_or_default(), vec![h]));
            }
        }
    }
    programs.retain(|p| p.0 != std::process::id() && !p.1.is_empty() && !p.1.to_lowercase().ends_with("\\explorer.exe"));
    let there = |hwnd: HWND, uid: u32, guid: GUID| unsafe {
        let n = NOTIFYICONIDENTIFIER { cbSize: size_of::<NOTIFYICONIDENTIFIER>() as u32, hWnd: hwnd, uID: uid, guidItem: guid };
        // One that its program keeps hidden has no place.
        Shell_NotifyIconGetRect(&n).is_ok_and(|r| r.right > r.left)
    };
    let mut out: Vec<Icon> = vec![];
    for key in crate::util::reg_keys(HKEY_CURRENT_USER, LIST) {
        let key = format!("{LIST}\\{key}");
        let bytes = |n: &str| crate::util::reg_bytes(HKEY_CURRENT_USER, &key, n);
        let string = |n: &str| bytes(n).map(|b| text(&b.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).collect::<Vec<_>>())).unwrap_or_default();
        let path = string("ExecutablePath").to_lowercase();
        // It may start with the number of a known folder instead of its path.
        let end = path.split_once('}').map_or(path.as_str(), |p| p.1);
        if end.is_empty() {
            continue;
        }
        let guid = GUID::try_from(string("IconGuid").trim_matches(['{', '}'])).unwrap_or_default();
        let named = guid != GUID::zeroed();
        let uid = crate::util::reg_u32(HKEY_CURRENT_USER, &key, "UID").unwrap_or(0);
        for (_, exe, windows) in programs.iter().filter(|p| is_of(&p.1, end)) {
            // Two programs can share a name, so then only the word of Windows counts.
            let service = !exe.contains('\\');
            // When Explorer starts again it forgets these icons, as their programs do not send them twice.
            // A window made for the icon tells that it is still meant to be there.
            let made_for_it = || windows.iter().find(|h| !service && for_tray(**h));
            let owner = if named { made_for_it().or_else(|| windows.first().filter(|_| there(HWND::default(), 0, guid))) } else { windows.iter().find(|h| there(**h, uid, guid)).or_else(made_for_it) };
            let Some(owner) = owner else { continue };
            let Some(image) = bytes("IconSnapshot").and_then(|b| image::decode(&b, 64).ok()) else { continue };
            let (tip, name) = (string("InitialTooltip"), crate::util::file_stem(exe));
            let guid = if named { unsafe { std::mem::transmute::<GUID, u128>(guid) } } else { 0 };
            out.push(Icon {
                hwnd: id(*owner),
                uid,
                guid,
                pin_key: if named { format!("guid:{guid:032x}") } else { format!("app:{}:{uid}", name.to_lowercase()) },
                tip: if !tip.is_empty() { tip } else if service { crate::wins::describe(&whole_path(&string("ExecutablePath"))) } else { crate::wins::describe(exe) },
                image: Some(image.into()),
                stand_in: Some(if service { String::new() } else { exe.clone() }),
                ..Default::default()
            });
            break;
        }
    }
    out
}
/// Take over what is not known yet. Returns the windows it belongs to.
fn fill_in(list: &mut Vec<Icon>, found: Vec<Icon>) -> Vec<isize> {
    let mut new = vec![];
    for f in found {
        if !list.iter().any(|i| if f.guid != 0 { i.guid == f.guid } else { i.hwnd == f.hwnd && i.uid == f.uid }) {
            if !new.contains(&f.hwnd) {
                new.push(f.hwnd);
            }
            list.push(f);
        }
    }
    new
}
static FOUND: Mutex<Vec<Icon>> = Mutex::new(vec![]);
static TURN: AtomicU32 = AtomicU32::new(0);
static EXPLORER: AtomicIsize = AtomicIsize::new(0);

unsafe extern "system" fn idle(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe { DefWindowProcW(h, m, w, l) }
}
/// Without Explorer there is nobody to look out for, and Windows says which windows go: no timer.
unsafe extern "system" fn gone(_: HWINEVENTHOOK, _: u32, h: HWND, obj: i32, child: i32, _: u32, _: u32) {
    if obj != OBJID_WINDOW.0 || child != 0 {
        return;
    }
    let dead = HOST.with_borrow_mut(|host| {
        let host = host.as_mut()?;
        let n = host.icons.len();
        host.icons.retain(|i| i.hwnd != id(h));
        (n != host.icons.len()).then(|| (host.post.clone(), host.icons.clone()))
    });
    if let Some((p, i)) = dead {
        p(Event::Icons(i));
    }
}

const RAISE: usize = 1;
const FILL: usize = 2;

unsafe extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        match m {
            WM_COPYDATA => {
                let c = &*(l.0 as *const COPYDATASTRUCT);
                if c.dwData == 3 && !c.lpData.is_null() {
                    let bytes = std::slice::from_raw_parts(c.lpData as *const u8, c.cbData as usize);
                    if let Some(at) = CLICKED.lock().unwrap().as_ref().and_then(|i| whereabouts(bytes, i)) {
                        return LRESULT(at);
                    }
                }
                let through = if c.dwData == 0 { forward_appbar(w, c) } else { forward(m, w, l) };
                if c.dwData != 1 || c.lpData.is_null() {
                    return through;
                }
                let bytes = std::slice::from_raw_parts(c.lpData as *const u8, c.cbData as usize);
                let Some(r) = parse(bytes) else { return through };
                let mut ok = through;
                let mut events = vec![];
                HOST.with_borrow_mut(|host| {
                    let Some(host) = host else { return };
                    match apply(&mut host.icons, &r, |i| image::from_hicon(HICON(i as _)), |i| host.restart.remember(&i, window_pid)) {
                        Some(changed) => {
                            // Told that there is no such icon, many programs add it anew, and then we know all of it.
                            let half = r.what == MODIFY && host.icons.iter().any(|i| i.stand_in.is_some() && i.hwnd == r.hwnd && i.uid == r.uid);
                            ok = LRESULT(!half as isize);
                            if matches!(r.what, ADD | SETVERSION) || r.what == MODIFY && r.flags & NIF_MESSAGE.0 != 0 {
                                let guid = if r.flags & NIF_GUID.0 != 0 { r.guid } else { 0 };
                                let a = host.icons.iter().find(|i| i.matches(guid, r.hwnd, r.uid)).and_then(|i| Address::of(i, owner_of));
                                host.news |= a.is_some_and(|a| keep(&mut host.known, a));
                            }
                            if changed {
                                events.push((host.post.clone(), Event::Icons(host.icons.clone())));
                            }
                        }
                        None => ok = LRESULT(0),
                    }
                    if r.what <= MODIFY && r.flags & NIF_INFO.0 != 0 && !r.info.is_empty() {
                        events.push((host.post.clone(), Event::Balloon { hwnd: r.hwnd, title: r.title.clone(), body: r.info.clone() }));
                    }
                });
                for (p, e) in events {
                    p(e);
                }
                ok
            }
            WM_TIMER if w.0 == FILL => {
                let mut found = std::mem::take(&mut *FOUND.lock().unwrap());
                let news = HOST.with_borrow_mut(|host| {
                    let host = host.as_mut()?;
                    found.iter_mut().for_each(|i| resume(i, &host.known, owner_of));
                    let new = fill_in(&mut host.icons, found);
                    (!new.is_empty()).then(|| (host.post.clone(), host.icons.clone(), new))
                });
                if let Some((p, i, new)) = news {
                    p(Event::Icons(i));
                    // Most send all of it when asked, and then their icon can be clicked as well.
                    for owner in new {
                        let _ = PostMessageW(Some(hwnd(owner)), RegisterWindowMessageW(w!("TaskbarCreated")), WPARAM(0), LPARAM(0));
                    }
                }
                LRESULT(0)
            }
            WM_TIMER => {
                let bar = lend_tasks(h);
                // Once the programs have had time to answer, and again when Explorer has started again.
                if EXPLORER.swap(bar, Relaxed) != bar {
                    TURN.store(0, Relaxed);
                }
                if matches!(TURN.fetch_add(1, Relaxed), 0 | 4) {
                    let me = id(h);
                    crate::util::thread("tray record", move || {
                        let found = recorded();
                        *FOUND.lock().unwrap() = found;
                        let _ = PostMessageW(Some(hwnd(me)), WM_TIMER, WPARAM(FILL), LPARAM(0));
                    });
                }
                // Explorer raises its own window now and then; whoever is in front gets the icons.
                let mut first = FindWindowW(w!("Shell_TrayWnd"), None).ok();
                if first.is_some_and(|f| f != h) {
                    let _ = SetWindowPos(h, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
                    first = FindWindowW(w!("Shell_TrayWnd"), None).ok();
                    // What programs sent in the meantime went past us, so look at the record again.
                    if TURN.load(Relaxed) > 4 {
                        TURN.store(0, Relaxed);
                    }
                }
                let mut ask = vec![];
                let dead = HOST.with_borrow_mut(|host| {
                    let host = host.as_mut()?;
                    let n = host.icons.len();
                    host.icons.retain(|i| IsWindow(Some(hwnd(i.hwnd))).as_bool());
                    if std::mem::take(&mut host.news) {
                        host.known.retain(|a| a.holds(owner_of));
                        let _ = smooth_core::store::write_atomic(&note(), host.known.iter().map(Address::line).collect::<String>().as_bytes());
                    }
                    ask = host.restart.tick(bar, first == Some(h), &host.icons, window_pid);
                    (n != host.icons.len()).then(|| (host.post.clone(), host.icons.clone()))
                });
                if let Some((p, i)) = dead {
                    p(Event::Icons(i));
                }
                for owner in ask {
                    let _ = PostMessageW(Some(hwnd(owner)), RegisterWindowMessageW(w!("TaskbarCreated")), WPARAM(0), LPARAM(0));
                }
                LRESULT(0)
            }
            WM_CLOSE => {
                let _ = DestroyWindow(h);
                LRESULT(0)
            }
            WM_DESTROY => {
                let _ = RemovePropW(h, w!("TaskbandHWND"));
                PostQuitMessage(0);
                LRESULT(0)
            }
            // Everything else that programs ask of the taskbar goes to the real one.
            _ if m >= WM_USER => forward(m, w, l),
            _ => DefWindowProcW(h, m, w, l),
        }
    }
}

/// Start collecting icons. Programs are asked to send theirs again.
pub fn start(post: Post<Event>) {
    let round = ROUND.load(Relaxed) + 1;
    if round % 2 == 0 {
        return;
    }
    ROUND.store(round, Relaxed);
    crate::util::thread("tray", move || unsafe {
        if !crate::taskbar::after_explorer(std::time::Duration::from_secs(45), || ROUND.load(Relaxed) == round) {
            return;
        }
        // Its taskbar is better hidden before there is one of ours in between, but not at any price.
        crate::util::mark("Explorer is there");
        crate::taskbar::cover_again();
        crate::taskbar::finish(std::time::Duration::from_millis(300));
        let Ok(hi) = GetModuleHandleW(None) else { return };
        let wc = WNDCLASSW { lpfnWndProc: Some(proc), hInstance: hi.into(), lpszClassName: w!("Shell_TrayWnd"), ..Default::default() };
        RegisterClassW(&wc);
        let known = std::fs::read_to_string(note()).unwrap_or_default().lines().filter_map(Address::read).filter(|a| a.holds(owner_of)).collect();
        HOST.set(Some(Host { icons: vec![], known, news: false, post, restart: Restart::default() }));
        let Ok(h) = CreateWindowExW(WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, w!("Shell_TrayWnd"), None, WS_POPUP, 0, 0, 0, 0, None, None, Some(hi.into()), None) else { return };
        // Programs look for the notification area inside.
        let part = |name: PCWSTR| {
            let wc = WNDCLASSW { lpfnWndProc: Some(idle), hInstance: hi.into(), lpszClassName: name, ..Default::default() };
            RegisterClassW(&wc);
            CreateWindowExW(Default::default(), name, None, WS_CHILD, 0, 0, 0, 0, Some(h), None, Some(hi.into()), None)
        };
        let _ = part(w!("TrayNotifyWnd"));
        let alone = crate::shell::active();
        if alone {
            // And for the list of tasks, which there is no Explorer to lend (`lend_tasks`).
            if let Ok(tasks) = part(w!("MSTaskSwWClass")) {
                let _ = SetPropW(h, w!("TaskbandHWND"), Some(HANDLE(tasks.0)));
            }
            let e = EVENT_OBJECT_DESTROY;
            SetWinEventHook(e, e, None, Some(gone), 0, 0, WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS);
        }
        // Programs running as administrator are allowed to talk to us, and so are the ones below.
        let _ = ChangeWindowMessageFilterEx(h, WM_COPYDATA, MSGFLT_ALLOW, None);
        let bar = if alone { 0 } else { lend_tasks(h) };
        HOST.with_borrow_mut(|host| {
            if let Some(host) = host {
                host.restart.bar = bar;
            }
        });
        let _ = SetWindowPos(h, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        WINDOW.store(id(h), Relaxed);
        if ROUND.load(Relaxed) != round {
            let _ = PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
        TURN.store(0, Relaxed);
        if !alone {
            SetTimer(Some(h), RAISE, 2000, None);
        }
        let _ = SendNotifyMessageW(HWND_BROADCAST, RegisterWindowMessageW(w!("TaskbarCreated")), WPARAM(0), LPARAM(0));
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).as_bool() {
            DispatchMessageW(&m);
        }
        WINDOW.store(0, Relaxed);
        let _ = UnregisterClassW(w!("Shell_TrayWnd"), Some(hi.into()));
    });
}
/// Odd from start to stop, also while Explorer is being waited for.
static ROUND: AtomicU32 = AtomicU32::new(0);
pub fn stop() {
    if ROUND.load(Relaxed) % 2 == 1 {
        ROUND.fetch_add(1, Relaxed);
    }
    let h = WINDOW.load(Relaxed);
    if h != 0 {
        unsafe {
            let _ = PostMessageW(Some(hwnd(h)), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
        for _ in 0..100 {
            if WINDOW.load(Relaxed) == 0 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Click {
    Left,
    /// The second click; the first was already sent.
    Double,
    Right,
    Middle,
}

/// Tell the icon's owner it was clicked at a point on screen. `place`: where the icon itself is.
pub fn click(i: &Icon, c: Click, x: i32, y: i32, place: RECT) {
    unsafe {
        if i.callback == 0 || !IsWindow(Some(hwnd(i.hwnd))).as_bool() {
            return;
        }
        *CLICKED.lock().unwrap() = Some(Clicked { hwnd: i.hwnd, uid: i.uid, guid: i.guid, place });
        let mut pid = 0;
        GetWindowThreadProcessId(hwnd(i.hwnd), Some(&mut pid));
        let _ = AllowSetForegroundWindow(pid);
        let modern = i.version >= 4;
        let send = |msg: u32| {
            let (w, l) = if modern { (((y as u16 as usize) << 16) | x as u16 as usize, ((i.uid << 16) | msg) as isize) } else { (i.uid as usize, msg as isize) };
            let _ = SendNotifyMessageW(hwnd(i.hwnd), i.callback, WPARAM(w), LPARAM(l));
        };
        send(WM_MOUSEMOVE);
        match c {
            Click::Left => {
                send(WM_LBUTTONDOWN);
                send(WM_LBUTTONUP);
                if i.version >= 3 {
                    send(NIN_SELECT);
                }
            }
            Click::Double => {
                send(WM_LBUTTONDBLCLK);
                send(WM_LBUTTONUP);
            }
            Click::Right => {
                send(WM_RBUTTONDOWN);
                send(WM_RBUTTONUP);
                if i.version >= 3 {
                    send(WM_CONTEXTMENU);
                }
            }
            Click::Middle => {
                send(WM_MBUTTONDOWN);
                send(WM_MBUTTONUP);
            }
        }
    }
}
fn window_pid(w: isize) -> u32 {
    crate::wins::pid(hwnd(w))
}
pub fn owner_pid(i: &Icon) -> u32 {
    window_pid(i.hwnd)
}
pub fn double_click_time() -> std::time::Duration {
    std::time::Duration::from_millis(unsafe { GetDoubleClickTime() } as u64)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn wire(what: u32, uid: u32, flags: u32, tip: &str) -> Vec<u8> {
        let mut b = vec![0u8; 8 + 956];
        let mut put = |at: usize, v: u32| b[at..at + 4].copy_from_slice(&v.to_le_bytes());
        put(0, 0x3475_3423);
        put(4, what);
        put(8 + 4, 0xFFFF_FF00);
        put(8 + 8, uid);
        put(8 + 12, flags);
        put(8 + 16, 1234);
        for (i, u) in tip.encode_utf16().enumerate() {
            b[8 + 24 + i * 2..][..2].copy_from_slice(&u.to_le_bytes());
        }
        b
    }
    #[test]
    fn life_of_an_icon() {
        let mut l = vec![];
        let go = |l: &mut Vec<Icon>, b: Vec<u8>| apply(l, &parse(&b).unwrap(), |_| None, drop);
        assert_eq!(go(&mut l, wire(MODIFY, 7, 5, "x")), None, "changing an unknown icon fails");
        assert_eq!(go(&mut l, wire(ADD, 7, 5, "Zażółć")), Some(true));
        assert_eq!((l[0].tip.as_str(), l[0].hwnd, l[0].callback), ("Zażółć", -256, 1234));
        assert_eq!(go(&mut l, wire(MODIFY, 7, 4, "Zażółć")), Some(false), "same tip, nothing to redraw");
        let version = |v: u32| {
            let mut b = wire(SETVERSION, 7, 0, "");
            b[8 + 800..][..4].copy_from_slice(&v.to_le_bytes());
            b
        };
        assert_eq!(go(&mut l, version(4)), Some(true), "whoever passes clicks on has to hear of it");
        assert_eq!((go(&mut l, version(4)), l[0].version), (Some(false), 4));
        assert_eq!(go(&mut l, wire(DELETE, 7, 0, "")), Some(true));
        assert!(l.is_empty());
    }
    /// As Proton VPN does it: the window comes with the icon and is left out afterwards.
    #[test]
    fn an_icon_named_by_guid_keeps_its_window() {
        let named = |what: u32, window: u32, state: u32| {
            let mut b = wire(what, 0, NIF_GUID.0 | NIF_STATE.0, "");
            let mut put = |at: usize, v: u32| b[8 + at..][..4].copy_from_slice(&v.to_le_bytes());
            put(4, window);
            put(280, state);
            put(284, NIS_HIDDEN.0);
            put(936, 0x5048_7227);
            b
        };
        let mut l = vec![];
        let go = |l: &mut Vec<Icon>, b: Vec<u8>| apply(l, &parse(&b).unwrap(), |_| None, drop);
        assert_eq!(go(&mut l, named(ADD, 67296, NIS_HIDDEN.0)), Some(true));
        let key = l[0].pin_key.clone();
        assert_eq!(go(&mut l, named(MODIFY, 0, 0)), Some(true), "it comes out of hiding");
        assert_eq!((l.len(), l[0].hwnd, l[0].hidden), (1, 67296, false));
        go(&mut l, named(DELETE, 67296, 0));
        go(&mut l, named(ADD, 72951, 0));
        assert_eq!(l[0].pin_key, key);
    }
    #[test]
    fn what_windows_remembers_gives_way_to_the_program() {
        let old = Icon { hwnd: 7, uid: 1, stand_in: Some("a.exe".into()), ..Default::default() };
        let mut l = vec![];
        let other = Icon { uid: 2, ..old.clone() };
        assert_eq!(fill_in(&mut l, vec![old.clone(), other]), [7], "its window is asked once, even for two icons");
        assert!(fill_in(&mut l, vec![old]).is_empty(), "once is enough");
        apply(&mut l, &parse(&wire(ADD, 1, NIF_MESSAGE.0, "")).unwrap(), |_| None, drop);
        assert!(l.iter().any(|i| i.stand_in.is_none()));
    }
    #[test]
    fn a_new_bar_knows_where_clicks_went() {
        let owner = |h: isize| if h == 42 { (7, "Some Class".to_string()) } else { (0, String::new()) };
        let told = Icon { hwnd: 42, uid: 3, guid: 5, callback: 1234, version: 4, ..Default::default() };
        let mut known = vec![];
        assert!(keep(&mut known, Address { callback: 1, ..Address::of(&told, owner).unwrap() }));
        assert!(keep(&mut known, Address::of(&told, owner).unwrap()));
        assert!(!keep(&mut known, Address::of(&told, owner).unwrap()), "nothing new to write down");
        assert_eq!(known.len(), 1, "the older one is gone");
        let known: Vec<_> = known.iter().map(Address::line).collect::<String>().lines().filter_map(Address::read).collect();
        // Windows knows the icon, but perhaps by another window of its program.
        let found = Icon { hwnd: 40, guid: 5, stand_in: Some(String::new()), ..Default::default() };
        let mut i = found.clone();
        resume(&mut i, &known, owner);
        assert_eq!(i, told);
        for (h, class) in [(7, "Another"), (8, "Some Class")] {
            let mut i = found.clone();
            resume(&mut i, &known, |_| (h, class.to_string()));
            assert_eq!(i, found, "the window has gone to somebody else");
        }
        let mut other = Icon { guid: 0, hwnd: 42, uid: 4, ..found.clone() };
        resume(&mut other, &known, owner);
        assert!(other.stand_in.is_some(), "another icon of the same window");
        assert_eq!(Address::of(&found, owner), None);
        assert_eq!(Address::read("7 42 rubbish"), None);
    }
    #[test]
    fn a_service_is_known_by_its_name() {
        let end = r"\nvidia\display.nvcontainer\nvdisplay.container.exe";
        assert!(is_of("NVDisplay.Container.exe", end));
        assert!(is_of(r"C:\Windows\System32\NVIDIA\Display.NvContainer\NVDisplay.Container.exe", end));
        assert!(!is_of(r"C:\Other\NVDisplay.Container.exe", end), "a path that is known has to fit");
        assert!(!is_of("Container.exe", end), "the whole name and not its end");
        assert!(!is_of("", end));
    }
    #[test]
    fn a_known_folder_gets_its_path() {
        let path = whole_path(r"{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\kernel32.dll");
        assert!(std::path::Path::new(&path).is_file(), "{path}");
        assert_eq!(whole_path(r"C:\a.exe"), r"C:\a.exe");
    }
    #[test]
    #[ignore = "shows what is on this computer"]
    fn on_record() {
        let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
        for i in recorded() {
            println!("{} {:?} {:?} {:?}", i.pin_key, i.tip, i.stand_in, i.image.map(|p| (p.w, p.h)));
        }
    }
    #[test]
    fn ask_once_for_an_icon_that_went_to_explorer() {
        let mut restart = Restart { bar: 10, ..Default::default() };
        let owner = |h| if h == 42 { 7 } else { 0 };
        let icon = Icon { hwnd: 42, guid: 123, image: Some(Pixels { w: 1, h: 1, bgra: vec![0; 4] }.into()), ..Default::default() };
        let mut list = vec![icon.clone()];
        let mut delete = parse(&wire(DELETE, 0, NIF_GUID.0, "")).unwrap();
        delete.hwnd = 0;
        delete.guid = 123;
        // The old bar is gone, but we haven't had a timer tick yet.
        assert_eq!(apply(&mut list, &delete, |_| None, |i| restart.remember(&i, owner)), Some(true));
        assert!(list.is_empty());
        assert_eq!(restart.removed.len(), 1);
        assert!(restart.tick(0, true, &list, owner).is_empty());
        assert!(restart.tick(0, true, &list, owner).is_empty());
        assert!(restart.tick(11, false, &list, owner).is_empty());
        restart.remember(&Icon { guid: 456, ..icon }, owner);
        assert!(restart.tick(12, false, &list, owner).is_empty());
        assert!(restart.tick(12, true, &list, owner).is_empty());
        assert_eq!(restart.tick(12, true, &list, owner), [42], "one message even for two icons");
        assert!(restart.tick(12, true, &list, owner).is_empty());
    }
    #[test]
    fn skip_normal_deletes_returned_icons_and_reused_windows() {
        let mut restart = Restart { bar: 10, ..Default::default() };
        let icon = Icon { hwnd: 42, guid: 123, image: Some(Pixels { w: 1, h: 1, bgra: vec![0; 4] }.into()), ..Default::default() };
        restart.remember(&icon, |_| 7);
        assert!(restart.removed.is_empty(), "old taskbar still alive");
        let owner = |h| if h == 10 { 0 } else { 7 };
        restart.remember(&icon, owner);
        restart.remember(&Icon { hwnd: 43, guid: 0, ..icon.clone() }, owner);
        assert_eq!(restart.removed.len(), 2);
        let list = [Icon { hwnd: 44, ..icon }];
        for _ in 0..3 {
            assert!(restart.tick(11, true, &list, |h| if h == 43 { 8 } else { 7 }).is_empty());
        }
        assert!(restart.removed.is_empty());
    }
    #[test]
    fn a_program_learns_where_its_icon_was_clicked() {
        let ask = |what: u32, window: u32, uid: u32, guid: u128| {
            let mut b: Vec<u8> = [0x3475_3423, what, 40, 0, window, uid].iter().flat_map(|v: &u32| v.to_le_bytes()).collect();
            b.extend(guid.to_le_bytes());
            b
        };
        // On a screen to the left of the main one.
        let mut i = Clicked { hwnd: -256, uid: 7, guid: 0, place: RECT { left: -300, top: 1030, right: -268, bottom: 1062 } };
        let pair = |v: Option<isize>| v.map(|v| (v as i16, (v >> 16) as i16));
        assert_eq!(pair(whereabouts(&ask(1, 0xFFFF_FF00, 7, 0), &i)), Some((-300, 1030)));
        assert_eq!(pair(whereabouts(&ask(2, 0xFFFF_FF00, 7, 0), &i)), Some((32, 32)), "the size and not the other corner");
        assert_eq!(whereabouts(&ask(1, 0xFFFF_FF00, 8, 0), &i), None, "another icon");
        assert_eq!(whereabouts(&ask(1, 0, 0, 5), &i), None);
        i.guid = 5;
        assert_eq!(pair(whereabouts(&ask(1, 0, 0, 5), &i)), Some((-300, 1030)));
        assert_eq!(whereabouts(&ask(1, 0, 0, 5)[..30], &i), None);
        assert_eq!(whereabouts(&[], &i), None);
    }
    #[test]
    fn rubbish_is_refused() {
        assert_eq!(parse(&[]), None);
        assert_eq!(parse(&[1; 40]), None);
        assert!(parse(&wire(ADD, 1, 0, "a")[..40]).is_some_and(|r| r.tip.is_empty()));
    }
    #[test]
    fn appbar_wire_layout_matches_windows() {
        assert_eq!(size_of::<AppBarDataV2>(), 40);
        assert_eq!(size_of::<AppBarMsg>(), 64);
        assert_eq!(std::mem::offset_of!(AppBarDataV2, rect), 16);
        assert_eq!(std::mem::offset_of!(AppBarMsg, message), 40);
        assert_eq!(std::mem::offset_of!(AppBarMsg, shared), 48);
        assert_eq!(std::mem::offset_of!(AppBarMsg, source_pid), 56);
        let mut msg =
            AppBarMsg { data: AppBarDataV2 { size: 40, hwnd: 1, callback: 0, edge: 3, rect: RECT::default(), param: 0 }, message: ABM_SETPOS, _pad0: 0, shared: 0x1234, source_pid: 42, _pad1: 0 };
        assert!(appbar_needs_remarshal(64, &msg));
        assert!(!appbar_needs_remarshal(32, &msg));
        msg.shared = 0;
        assert!(!appbar_needs_remarshal(64, &msg));
        msg.shared = 0x1234;
        msg.data.size = 48;
        assert!(!appbar_needs_remarshal(64, &msg));
    }
}
