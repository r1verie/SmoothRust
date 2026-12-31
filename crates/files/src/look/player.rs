//! Sound and video of a preview, played by Windows. Its library is loaded only when something is played, and all of it is
//! done on a thread of its own: to open a file, to stop and to say where it is can each take a while, and the card never
//! waits for that.
use super::*;
use std::sync::Arc;
use windows::{core::{GUID, Interface}, Win32::{Media::MediaFoundation::{IMFPMediaPlayer, MFP_MEDIAPLAYER_STATE_PLAYING, MFP_MEDIAPLAYER_STATE_STOPPED, MFP_POSITIONTYPE_100NS}, System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize, StructuredStorage::PROPVARIANT}}};
use windows_sys::Win32::{Foundation::{CloseHandle, HANDLE}, System::{LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW}, Threading::{CreateEventW, SetEvent}}};

type Create = unsafe extern "system" fn(*const u16, i32, i32, *mut std::ffi::c_void, HWND, *mut *mut std::ffi::c_void) -> i32;
const UNIT: GUID = MFP_POSITIONTYPE_100NS;

enum Do { Toggle, Seek(f64), End }
/// How it was when it was last looked at.
#[derive(Clone, Copy)]
struct Now { playing: bool, at: f64, long: f64, when: Instant, failed: bool }
struct Shared { todo: Mutex<Vec<Do>>, now: Mutex<Now>, wake: HANDLE }
unsafe impl Send for Shared {}
unsafe impl Sync for Shared {}
impl Drop for Shared { fn drop(&mut self) { unsafe { CloseHandle(self.wake); } } }

pub struct Player(Arc<Shared>);
impl Drop for Player { fn drop(&mut self) { self.say(Do::End); } }
impl Player {
    /// Starts to play. `on`: the window for the picture; it goes with the player.
    pub fn new(p: &Path, on: HWND) -> Self {
        let now = Now { playing: false, at: 0.0, long: 0.0, when: Instant::now(), failed: false };
        let s = Arc::new(Shared { todo: Mutex::default(), now: Mutex::new(now), wake: unsafe { CreateEventW(ptr::null(), 0, 0, ptr::null()) } });
        let (its, p, on) = (s.clone(), p.to_path_buf(), on as usize);
        if std::thread::Builder::new().name("preview player".into()).spawn(move || unsafe { run(&its, &p, on as HWND) }).is_err() { s.now.lock().unwrap().failed = true; }
        Self(s)
    }
    fn say(&self, what: Do) {
        self.0.todo.lock().unwrap().push(what);
        unsafe { SetEvent(self.0.wake); }
    }
    fn now(&self) -> Now { *self.0.now.lock().unwrap() }
    pub fn failed(&self) -> bool { self.now().failed }
    pub fn playing(&self) -> bool { self.now().playing }
    pub fn toggle(&self) { self.say(Do::Toggle); }
    /// In seconds. Between two looks it goes on by the clock.
    pub fn at(&self) -> f64 { self.now().at() }
    pub fn long(&self) -> f64 { self.now().long }
    pub fn seek(&self, s: f64) { self.say(Do::Seek(s)); }
}
impl Now {
    fn at(&self) -> f64 { if self.playing && self.at > 0.0 { (self.at + self.when.elapsed().as_secs_f64()).min(self.long.max(self.at)) } else { self.at } }
}

/// How long until it has to be looked at again, in milliseconds. At rest never.
fn pause(asked: u128, now: &Now) -> u32 {
    if asked < 800 { 25 } else if now.playing || now.long == 0.0 { 250 } else { u32::MAX }
}
unsafe fn run(s: &Shared, p: &Path, on: HWND) {
    let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    if let Some(it) = open(p, on) {
        let mut asked = Instant::now();
        'on: loop {
            for what in std::mem::take(&mut *s.todo.lock().unwrap()) {
                asked = Instant::now();
                match what { Do::Toggle => toggle(&it), Do::Seek(to) => seek(&it, to), Do::End => break 'on }
            }
            let (at, long) = (it.GetPosition(&UNIT), it.GetDuration(&UNIT));
            let now = Now { playing: playing(&it), at: at.map_or(0.0, |v| seconds(&v)), long: long.map_or(0.0, |v| seconds(&v)), when: Instant::now(), failed: false };
            *s.now.lock().unwrap() = now;
            MsgWaitForMultipleObjects(1, &s.wake, 0, pause(asked.elapsed().as_millis(), &now), QS_ALLINPUT);
            let mut m: MSG = std::mem::zeroed();
            while PeekMessageW(&mut m, ptr::null_mut(), 0, 0, PM_REMOVE) != 0 { DispatchMessageW(&m); }
        }
        let _ = it.Shutdown();
    } else { s.now.lock().unwrap().failed = true; }
    if !on.is_null() { PostMessageW(on, WM_CLOSE, 0, 0); }
    CoUninitialize();
}
unsafe fn open(p: &Path, on: HWND) -> Option<IMFPMediaPlayer> {
    let lib = LoadLibraryExW(w("mfplay.dll").as_ptr(), ptr::null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32);
    if lib.is_null() { return None; } // Windows N without its media parts
    let create: Create = std::mem::transmute(GetProcAddress(lib, c"MFPCreateMediaPlayer".as_ptr().cast())?);
    let mut out = ptr::null_mut();
    if create(w(&p.to_string_lossy()).as_ptr(), 1, 0, ptr::null_mut(), on, &mut out) < 0 || out.is_null() { return None; }
    Some(IMFPMediaPlayer::from_raw(out))
}
unsafe fn playing(it: &IMFPMediaPlayer) -> bool { it.GetState().is_ok_and(|s| s == MFP_MEDIAPLAYER_STATE_PLAYING) }
unsafe fn toggle(it: &IMFPMediaPlayer) {
    if playing(it) { let _ = it.Pause(); return; }
    if it.GetState().is_ok_and(|s| s == MFP_MEDIAPLAYER_STATE_STOPPED) { seek(it, 0.0); }
    let _ = it.Play();
}
unsafe fn seek(it: &IMFPMediaPlayer, s: f64) { let _ = it.SetPosition(&UNIT, &PROPVARIANT::from((s.max(0.0) * 1e7) as i64)); }
fn seconds(v: &PROPVARIANT) -> f64 { u64::try_from(v).unwrap_or(0) as f64 / 1e7 }

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn it_goes_on_by_the_clock_and_rests_when_paused() {
        let when = Instant::now() - std::time::Duration::from_secs(2);
        let now = Now { playing: true, at: 5.0, long: 60.0, when, failed: false };
        assert!((now.at() - 7.0).abs() < 0.1 && Now { long: 6.0, ..now }.at() == 6.0);
        assert_eq!(Now { playing: false, ..now }.at(), 5.0);
        assert_eq!((pause(0, &now), pause(900, &now), pause(900, &Now { playing: false, ..now })), (25, 250, u32::MAX));
    }
}
