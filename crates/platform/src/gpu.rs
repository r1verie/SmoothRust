//! Whether the NVIDIA card of a laptop is awake.
//!
//! Anything that talks to the card or its driver wakes it, which is the very thing to be watched. So only
//! Windows is asked, for the power state it keeps about every device.
use crate::Post;
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Devices::DeviceAndDriverInstallation::*;
use windows::Win32::Devices::Properties::*;
use windows::Win32::Foundation::DEVPROPKEY;

#[derive(Clone, Debug, PartialEq)]
pub struct Gpu {
    /// `RTX 5090`
    pub name: String,
    pub awake: bool,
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
        loop {
            let heard = if on { rx.recv_timeout(EVERY) } else { rx.recv().map_err(|_| RecvTimeoutError::Disconnected) };
            match heard {
                Ok(v) => {
                    if v && !on {
                        settle = Settle::default();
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
            card = card.filter(|c| c.awake().is_some()).or_else(Card::find);
            let now = card.as_ref().and_then(|c| Some(Gpu { name: c.name.clone(), awake: settle.see(c.awake()?, Instant::now()) }));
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
    fn names_are_short() {
        assert_eq!(short("NVIDIA GeForce RTX 5090 Laptop GPU"), "RTX 5090");
    }
}
