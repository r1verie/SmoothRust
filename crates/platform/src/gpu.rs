//! Whether the NVIDIA card of a laptop is awake, and which programs use it.
//!
//! Anything that talks to the card or its driver wakes it, which is the very thing to be watched. So only
//! Windows is asked, for the power state it keeps about every device and the memory it hands out on every card.
use crate::Post;
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Devices::DeviceAndDriverInstallation::*;
use windows::Win32::Devices::Properties::*;
use windows::Win32::Foundation::DEVPROPKEY;
use windows::Win32::System::Performance::*;
use windows::Win32::System::Registry::HKEY_LOCAL_MACHINE;

#[derive(Clone, Debug, PartialEq)]
pub struct Gpu {
    /// `RTX 5090`
    pub name: String,
    pub awake: bool,
    /// The programs that have memory on the card, each once: its path, or only its name.
    pub apps: Vec<String>,
}

/// `DEVPKEY_Device_PowerData`; its value is a `CM_POWER_DATA`.
const POWER: DEVPROPKEY = DEVPROPKEY { fmtid: GUID::from_u128(0xa45c254e_df1c_4efd_8020_67d146a850e0), pid: 32 };
const NAME: DEVPROPKEY = DEVPROPKEY { fmtid: GUID::from_u128(0xa45c254e_df1c_4efd_8020_67d146a850e0), pid: 14 };
const DESCRIPTION: DEVPROPKEY = DEVPROPKEY { fmtid: GUID::from_u128(0xa45c254e_df1c_4efd_8020_67d146a850e0), pid: 2 };
const DISPLAY: PCWSTR = w!("{4d36e968-e325-11ce-bfc1-08002be10318}");

fn property(dev: u32, key: &DEVPROPKEY) -> Option<Vec<u8>> {
    let (mut kind, mut b, mut n) = (DEVPROPTYPE::default(), [0u8; 512], 512u32);
    let r = unsafe { CM_Get_DevNode_PropertyW(dev, key, &mut kind, Some(b.as_mut_ptr()), &mut n, 0) };
    (r == CR_SUCCESS).then(|| b[..n as usize].to_vec())
}
/// The second number of `CM_POWER_DATA` is the state: 1 is D0, awake; 2 to 4 are D1 to D3; 0 is unknown.
fn awake(data: &[u8]) -> Option<bool> {
    match u32::from_le_bytes(data.get(4..8)?.try_into().ok()?) {
        1 => Some(true),
        2..=4 => Some(false),
        _ => None,
    }
}
fn short(name: &str) -> String {
    let s = ["NVIDIA", "GeForce", "Laptop GPU"].iter().fold(name.to_string(), |s, w| s.replace(w, ""));
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The first NVIDIA card there is.
pub struct Card {
    dev: u32,
    pub name: String,
}
impl Card {
    pub fn find() -> Option<Card> {
        unsafe {
            let how = CM_GETIDLIST_FILTER_CLASS | CM_GETIDLIST_FILTER_PRESENT;
            let mut n = 0;
            if CM_Get_Device_ID_List_SizeW(&mut n, DISPLAY, how) != CR_SUCCESS {
                return None;
            }
            let mut ids = vec![0u16; n as usize];
            if CM_Get_Device_ID_ListW(DISPLAY, &mut ids, how) != CR_SUCCESS {
                return None;
            }
            let id = ids.split(|c| *c == 0).find(|id| String::from_utf16_lossy(id).to_uppercase().starts_with(r"PCI\VEN_10DE"))?;
            let id: Vec<u16> = id.iter().copied().chain([0]).collect();
            let mut dev = 0;
            if CM_Locate_DevNodeW(&mut dev, PCWSTR(id.as_ptr()), CM_LOCATE_DEVNODE_NORMAL) != CR_SUCCESS {
                return None;
            }
            let name = property(dev, &NAME).or_else(|| property(dev, &DESCRIPTION)).unwrap_or_default();
            let name: Vec<u16> = name.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).collect();
            Some(Card { dev, name: short(&crate::util::text(&name)) })
        }
    }
    /// At this very moment.
    pub fn awake(&self) -> Option<bool> {
        awake(&property(self.dev, &POWER)?)
    }
}

/// The number Windows gave the card at this start, as it stands in the names of its counters.
fn number() -> Option<String> {
    const LIST: &str = r"SOFTWARE\Microsoft\DirectX";
    const NVIDIA: u32 = 0x10DE;
    let long = |key: &str, name: &str| Some(u64::from_le_bytes(crate::util::reg_bytes(HKEY_LOCAL_MACHINE, key, name)?.try_into().ok()?));
    let keys = crate::util::reg_keys(HKEY_LOCAL_MACHINE, LIST).into_iter().map(|k| format!("{LIST}\\{k}"));
    let cards = keys.filter(|k| crate::util::reg_u32(HKEY_LOCAL_MACHINE, k, "VendorId") == Some(NVIDIA));
    // Entries of earlier starts can still be there.
    let luid = cards.filter_map(|k| Some((long(&k, "LastSeen")?, long(&k, "AdapterLuid")?))).max()?.1;
    Some(format!("luid_0x{:08x}_0x{:08x}_", luid >> 32, luid as u32))
}
/// `pid_1234_luid_0x00000000_0x00015f1d_phys_0`: the program, if it is about this card.
fn user(instance: &str, number: &str) -> Option<u32> {
    let instance = instance.to_lowercase();
    let (pid, rest) = instance.strip_prefix("pid_")?.split_once('_')?;
    rest.starts_with(number).then(|| pid.parse().ok())?
}
/// Windows itself, which has a little on every card.
fn of_windows(pid: u32, exe: &str) -> bool {
    pid <= 4 || ["csrss", "dwm"].contains(&crate::util::file_stem(exe).to_lowercase().as_str())
}

/// The counters of who has how much memory on which card.
struct Users {
    query: PDH_HQUERY,
    counter: PDH_HCOUNTER,
    number: String,
}
impl Users {
    fn new() -> Option<Users> {
        let mut u = Users { query: Default::default(), counter: Default::default(), number: number()? };
        unsafe {
            if PdhOpenQueryW(None, 0, &mut u.query) != 0 {
                return None;
            }
            (PdhAddEnglishCounterW(u.query, w!(r"\GPU Process Memory(*)\Dedicated Usage"), 0, &mut u.counter) == 0).then_some(u)
        }
    }
    fn pids(&self) -> Vec<u32> {
        unsafe {
            if PdhCollectQueryData(self.query) != 0 {
                return vec![];
            }
            let (mut size, mut n) = (0u32, 0u32);
            PdhGetFormattedCounterArrayW(self.counter, PDH_FMT_LARGE, &mut size, &mut n, None);
            // The names stand behind the items in the same memory.
            let mut b = vec![PDH_FMT_COUNTERVALUE_ITEM_W::default(); (size as usize).div_ceil(size_of::<PDH_FMT_COUNTERVALUE_ITEM_W>())];
            if b.is_empty() || PdhGetFormattedCounterArrayW(self.counter, PDH_FMT_LARGE, &mut size, &mut n, Some(b.as_mut_ptr())) != 0 {
                return vec![];
            }
            let used = b[..n as usize].iter().filter(|i| i.FmtValue.CStatus <= PDH_CSTATUS_NEW_DATA && i.FmtValue.Anonymous.largeValue > 0);
            used.filter_map(|i| user(&i.szName.to_string().ok()?, &self.number)).collect()
        }
    }
    fn apps(&self) -> Vec<String> {
        let pids = self.pids();
        if pids.iter().all(|p| *p <= 4) {
            return vec![];
        }
        let names = crate::tray::names();
        let exe = |pid: u32| crate::util::process_path(pid).or_else(|| Some(names.iter().find(|n| n.0 == pid)?.1.clone()));
        let mut out: Vec<String> = pids.into_iter().filter_map(|p| exe(p).filter(|e| !of_windows(p, e))).collect();
        out.sort();
        out.dedup();
        out
    }
}
impl Drop for Users {
    fn drop(&mut self) {
        unsafe { PdhCloseQuery(self.query) };
    }
}
/// The programs on the card at this very moment.
pub fn apps() -> Vec<String> {
    Users::new().map_or(vec![], |u| u.apps())
}

/// Asking who uses the card costs far more than a look at the card itself, so only every so many looks, and
/// at once when it wakes or falls asleep. While it sleeps hardly anything changes.
const AWAKE: u32 = 7;
const ASLEEP: u32 = 43;

/// Short enough to notice a card that something wakes every two seconds for less than one.
const EVERY: Duration = Duration::from_millis(700);
/// A card that is woken again and again gets no real sleep. It counts as asleep after this long without waking.
const CALM: Duration = Duration::from_secs(5);

/// Makes a steady answer out of single looks.
#[derive(Default)]
struct Settle {
    shown: Option<bool>,
    quiet: Option<Instant>,
}
impl Settle {
    fn see(&mut self, awake: bool, now: Instant) -> bool {
        if awake {
            (self.shown, self.quiet) = (Some(true), None);
        } else if self.shown != Some(true) || now - *self.quiet.get_or_insert(now) >= CALM {
            self.shown = Some(false);
        }
        self.shown == Some(true)
    }
}

/// Watches while it is told `true`, and tells when the answer is another one. The interface sleeps in between.
pub fn start(post: Post<Option<Gpu>>) -> Sender<bool> {
    let (tx, rx) = channel::<bool>();
    crate::util::thread("gpu", move || {
        let (mut card, mut said, mut settle, mut on) = (None::<Card>, None, Settle::default(), false);
        let (mut users, mut apps, mut looks) = (None::<Users>, vec![], 0);
        let mut was = None;
        loop {
            let heard = if on { rx.recv_timeout(EVERY) } else { rx.recv().map_err(|_| RecvTimeoutError::Disconnected) };
            match heard {
                Ok(v) => {
                    if v && !on {
                        (settle, looks) = (Settle::default(), 0);
                    }
                    on = v;
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
            if !on {
                continue;
            }
            // Gone after a change of its driver, for example: look for it anew.
            if card.as_ref().is_none_or(|c| c.awake().is_none()) {
                (card, users, looks) = (Card::find(), None, 0);
            }
            let awake = card.as_ref().and_then(|c| Some(settle.see(c.awake()?, Instant::now())));
            if let Some(awake) = awake {
                if was.replace(awake) != Some(awake) {
                    looks = 0;
                }
                if looks % if awake { AWAKE } else { ASLEEP } == 0 {
                    users = users.or_else(Users::new);
                    apps = users.as_ref().map_or(vec![], Users::apps);
                }
                looks = looks.wrapping_add(1);
            }
            let now = card.as_ref().and_then(|c| Some(Gpu { name: c.name.clone(), awake: awake?, apps: apps.clone() }));
            if said.as_ref() != Some(&now) {
                said = Some(now.clone());
                post(now);
            }
        }
    });
    tx
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn power_data_is_read_and_garbage_is_not() {
        let data = |s: u8| [56, 0, 0, 0, s, 0, 0, 0, 9, 9];
        assert_eq!([0, 1, 2, 4, 7].map(|s| awake(&data(s))), [None, Some(true), Some(false), Some(false), None]);
        assert_eq!(awake(&[56, 0, 0, 0, 1]), None);
    }
    #[test]
    fn a_card_that_keeps_waking_is_awake() {
        let (mut s, t) = (Settle::default(), Instant::now());
        let at = |ms| t + Duration::from_millis(ms);
        assert!(!s.see(false, at(0)));
        assert!(s.see(true, at(700)));
        assert!(s.see(false, at(1400)) && s.see(false, at(2100)) && s.see(true, at(2800)));
        assert!(s.see(false, at(3500)) && s.see(false, at(8400)));
        assert!(!s.see(false, at(8500)) && !s.see(false, at(9200)));
        assert!(s.see(true, at(9900)));
    }
    #[test]
    fn counters_tell_who_uses_which_card() {
        let card = "luid_0x00000000_0x00015f1d_";
        assert_eq!(user("pid_1234_luid_0x00000000_0x00015F1D_phys_0", card), Some(1234));
        assert_eq!(user("pid_1234_luid_0x00000000_0x00014314_phys_0", card), None, "the other card");
        assert_eq!(user("pid_x_luid_0x00000000_0x00015f1d_phys_0", card), None);
        assert_eq!(user("_total", card), None);
        assert!(of_windows(4, "System") && of_windows(900, "csrss.exe") && of_windows(901, r"C:\Windows\System32\dwm.exe"));
        assert!(!of_windows(902, r"C:\Games\game.exe"));
    }
    #[test]
    fn names_are_short() {
        assert_eq!(short("NVIDIA GeForce RTX 5090 Laptop GPU"), "RTX 5090");
    }
}
