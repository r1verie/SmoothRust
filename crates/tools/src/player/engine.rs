//! What plays: the player of Windows (MFPlay), so whatever codecs Windows has.
use crate::gui::*;
use std::cell::Cell;
use std::path::Path;
use std::rc::Rc;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::{Com::StructuredStorage::PROPVARIANT, Variant::VT_CLSID};
use windows::core::{BOOL, GUID, HSTRING, Interface, implement};

/// Posted to the window when there is something new about the file that plays.
pub(super) const NEWS: u32 = WM_APP + 30;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum State {
    Idle,
    Loading,
    Playing,
    Paused,
    Ended,
    Failed,
}

pub(super) struct Stream {
    pub(super) id: i32,
    pub(super) name: String,
}

/// The part of a file that cannot be played here.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Trouble {
    None,
    /// Picture or sound: Windows does not say which.
    Part,
    All,
}

#[derive(Clone)]
pub(super) struct Engine {
    p: IMFPMediaPlayer,
    trouble: Rc<Cell<Trouble>>,
    /// It has played: "stopped" is then the end.
    began: Rc<Cell<bool>>,
    /// Where to go on, in ms, once the file has been set anew.
    again: Rc<Cell<i64>>,
}

#[implement(IMFPMediaPlayerCallback)]
struct Told {
    main: isize,
    trouble: Rc<Cell<Trouble>>,
    again: Rc<Cell<i64>>,
}

impl IMFPMediaPlayerCallback_Impl for Told_Impl {
    fn OnMediaPlayerEvent(&self, e: *const MFP_EVENT_HEADER) {
        let Some(e) = (unsafe { e.as_ref() }) else { return };
        if e.hrEvent.is_err() {
            self.trouble.set(Trouble::All);
        } else if e.eEventType == MFP_EVENT_TYPE_MEDIAITEM_SET && e.hrEvent.0 == 1 {
            self.trouble.set(Trouble::Part);
        }
        let again = self.again.get();
        if let Some(p) = e.pMediaPlayer.as_ref().filter(|_| e.eEventType == MFP_EVENT_TYPE_MEDIAITEM_SET && again >= 0) {
            self.again.set(-1);
            unsafe {
                let _ = p.SetPosition(TIME, &PROPVARIANT::from(again * 10_000));
                let _ = p.Play();
            }
        }
        unsafe { PostMessageW(self.main as HWND, NEWS, 0, 0) };
    }
}

type Create = unsafe extern "system" fn(*const u16, BOOL, MFP_CREATION_OPTIONS, *mut std::ffi::c_void, windows::Win32::Foundation::HWND, *mut *mut std::ffi::c_void) -> windows::core::HRESULT;

/// Media Foundation's player is missing in some editions. Nothing here imports mfplay.dll, so the rest starts without it.
fn create() -> Option<Create> {
    use windows_sys::Win32::System::LibraryLoader::*;
    static FN: std::sync::OnceLock<Option<Create>> = std::sync::OnceLock::new();
    *FN.get_or_init(|| unsafe {
        let h = LoadLibraryExW(w("mfplay.dll").as_ptr(), std::ptr::null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32);
        if h.is_null() {
            return None;
        }
        let p = GetProcAddress(h, c"MFPCreateMediaPlayer".as_ptr() as *const u8)?;
        Some(std::mem::transmute::<unsafe extern "system" fn() -> isize, Create>(p))
    })
}

const TIME: &GUID = &GUID::zeroed(); // MFP_POSITIONTYPE_100NS

impl Engine {
    pub(super) fn open(file: &Path, screen: HWND, main: HWND) -> Result<Self, String> {
        let create = create().ok_or("This system has no Media Foundation (mfplay.dll).")?;
        let (trouble, again) = (Rc::new(Cell::new(Trouble::None)), Rc::new(Cell::new(-1)));
        let told: IMFPMediaPlayerCallback = Told { main: main as isize, trouble: trouble.clone(), again: again.clone() }.into();
        let mut raw = std::ptr::null_mut();
        unsafe {
            let r = create(HSTRING::from(file).as_ptr(), true.into(), MFP_OPTION_NONE, told.as_raw(), windows::Win32::Foundation::HWND(screen), &mut raw);
            let player = (!raw.is_null()).then(|| IMFPMediaPlayer::from_raw(raw));
            r.ok().map_err(|_| String::new())?;
            Ok(Self { p: player.ok_or("")?, trouble, began: Rc::new(Cell::new(false)), again })
        }
    }

    pub(super) fn state(&self) -> State {
        if self.trouble.get() == Trouble::All {
            return State::Failed;
        }
        match unsafe { self.p.GetState() }.unwrap_or(MFP_MEDIAPLAYER_STATE_EMPTY) {
            MFP_MEDIAPLAYER_STATE_PLAYING => {
                self.began.set(true);
                State::Playing
            }
            MFP_MEDIAPLAYER_STATE_PAUSED => State::Paused,
            MFP_MEDIAPLAYER_STATE_STOPPED if self.began.get() => State::Ended,
            MFP_MEDIAPLAYER_STATE_SHUTDOWN => State::Idle,
            _ => State::Loading,
        }
    }

    /// Tells it once: what is missing of the file.
    pub(super) fn trouble(&self) -> Trouble {
        let now = self.trouble.get();
        if now == Trouble::Part {
            self.trouble.set(Trouble::None);
        }
        now
    }

    pub(super) fn pause(&self, on: bool) {
        let _ = unsafe { if on { self.p.Pause() } else { self.p.Play() } };
    }

    /// The file is free afterwards.
    pub(super) fn close(&self) {
        let _ = unsafe { self.p.Shutdown() };
    }

    /// Position and length in milliseconds.
    pub(super) fn time(&self) -> (i64, i64) {
        let of = |v: windows::core::Result<PROPVARIANT>| v.ok().and_then(|v| i64::try_from(&v).ok()).unwrap_or(0) / 10_000;
        unsafe { (of(self.p.GetPosition(TIME)), of(self.p.GetDuration(TIME))) }
    }

    pub(super) fn seek(&self, ms: i64) {
        let _ = unsafe { self.p.SetPosition(TIME, &PROPVARIANT::from(ms * 10_000)) };
    }

    pub(super) fn volume(&self, v: f32) {
        let _ = unsafe { self.p.SetVolume(v) };
    }

    pub(super) fn rate(&self, rate: f32) {
        let _ = unsafe { self.p.SetRate(rate) };
    }

    /// The picture again. False = there is none.
    pub(super) fn repaint(&self) -> bool {
        unsafe { self.p.UpdateVideo() }.is_ok()
    }

    /// The sound tracks, and which of them plays (-1 = none).
    pub(super) fn sounds(&self) -> (Vec<Stream>, i32) {
        let (mut all, mut now) = (vec![], -1);
        let Ok(item) = (unsafe { self.p.GetMediaItem() }) else { return (all, now) };
        for i in 0..unsafe { item.GetNumberOfStreams() }.unwrap_or(0) {
            unsafe {
                let kind = item.GetStreamAttribute(i, &MF_MT_MAJOR_TYPE).ok().and_then(|v| {
                    let v = &v.Anonymous.Anonymous;
                    (v.vt == VT_CLSID).then(|| *v.Anonymous.puuid)
                });
                if kind != Some(MFMediaType_Audio) {
                    continue;
                }
                let lang = item.GetStreamAttribute(i, &MF_SD_LANGUAGE).map(|v| v.to_string()).unwrap_or_default();
                all.push(Stream { id: i as i32, name: format!("Track {} {lang}", all.len() + 1).trim_end().to_string() });
                if item.GetStreamSelection(i).is_ok_and(|on| on.as_bool()) {
                    now = i as i32;
                }
            }
        }
        (all, now)
    }

    /// Windows takes another stream only with the file set anew, so it goes back to where it was.
    pub(super) fn choose(&self, id: i32) {
        let at = self.time().0;
        unsafe {
            let Ok(item) = self.p.GetMediaItem() else { return };
            for s in self.sounds().0 {
                let _ = item.SetStreamSelection(s.id as u32, s.id == id);
            }
            self.began.set(false);
            self.again.set(at);
            let _ = self.p.SetMediaItem(&item);
        }
    }
}
