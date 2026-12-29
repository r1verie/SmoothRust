//! The refresh rate of each screen.
use crate::util::{monitors, Monitor};
use crate::Post;
use smooth_core::refresh::{offered, pick};
use std::sync::mpsc::{channel, Sender};
use windows::core::*;
use windows::Win32::Graphics::Gdi::*;

#[derive(Clone, Debug, PartialEq)]
pub struct Rates {
    pub monitor: isize,
    pub now: u32,
    /// At the resolution that is on, lowest first.
    pub all: Vec<u32>,
}
#[derive(Clone, Copy, Debug)]
pub enum Cmd {
    Look,
    Set(isize, u32),
    /// The rates for the laptop's own screen. Set once each time the charger comes or goes, so that whatever is
    /// picked by hand in between stays.
    Auto { plugged: bool, battery: u32, mains: u32 },
    /// The rates to choose from are different ones now: the next `Auto` counts even if the charger did not move.
    Forget,
}

fn mode(name: &HSTRING, i: ENUM_DISPLAY_SETTINGS_MODE) -> Option<DEVMODEW> {
    let mut m = DEVMODEW { dmSize: size_of::<DEVMODEW>() as u16, ..Default::default() };
    unsafe { EnumDisplaySettingsW(name, i, &mut m) }.as_bool().then_some(m)
}
fn rates(m: &Monitor) -> Option<Rates> {
    let name = HSTRING::from(&m.name);
    let on = mode(&name, ENUM_CURRENT_SETTINGS)?;
    let like = |m: &DEVMODEW| (m.dmPelsWidth, m.dmPelsHeight, m.dmBitsPerPel, unsafe { m.Anonymous2.dmDisplayFlags });
    let all = (0..).map_while(|i| mode(&name, ENUM_DISPLAY_SETTINGS_MODE(i))).filter(|x| like(x) == like(&on)).map(|x| x.dmDisplayFrequency).collect();
    Some(Rates { monitor: m.id, now: on.dmDisplayFrequency, all: offered(all, on.dmDisplayFrequency) })
}
/// Resolution, place and colours stay as they are. Windows remembers it, as from its own settings.
fn set(m: &Monitor, hz: u32) -> bool {
    let name = HSTRING::from(&m.name);
    let Some(mut to) = mode(&name, ENUM_CURRENT_SETTINGS) else { return false };
    if to.dmDisplayFrequency == hz {
        return true;
    }
    to.dmDisplayFrequency = hz;
    to.dmFields = DM_PELSWIDTH | DM_PELSHEIGHT | DM_BITSPERPEL | DM_DISPLAYFREQUENCY;
    let change = |how| unsafe { ChangeDisplaySettingsExW(&name, Some(&to), None, how, None) } == DISP_CHANGE_SUCCESSFUL;
    change(CDS_TEST) && change(CDS_UPDATEREGISTRY)
}

/// Changing a rate takes up to a second, so all of it happens away from the interface.
pub fn start(post: Post<Vec<Rates>>) -> Sender<Cmd> {
    let (tx, rx) = channel::<Cmd>();
    crate::util::thread("refresh", move || {
        // Whether the charger was in when the laptop's own screen was last seen to.
        let mut done: Option<bool> = None;
        while let Ok(c) = rx.recv() {
            let all = monitors();
            match c {
                Cmd::Look => {}
                Cmd::Forget => {
                    done = None;
                    continue;
                }
                Cmd::Set(id, hz) => {
                    if let Some(m) = all.iter().find(|m| m.id == id) {
                        set(m, hz);
                    }
                }
                Cmd::Auto { plugged, battery, mains } => {
                    let own = crate::power::built_in_names().unwrap_or_default();
                    let Some(m) = all.iter().find(|m| own.contains(&m.name)) else {
                        // The lid is shut. Once it opens, the screen may need another rate.
                        done = None;
                        continue;
                    };
                    if done == Some(plugged) {
                        continue;
                    }
                    if let Some(hz) = rates(m).and_then(|r| pick(if plugged { mains } else { battery }, &r.all)) {
                        if set(m, hz) {
                            done = Some(plugged);
                        }
                    }
                }
            }
            post(all.iter().filter_map(rates).collect());
        }
    });
    tx
}
