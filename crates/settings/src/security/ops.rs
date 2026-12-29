//! What this page changes for the whole computer. It only ever turns protection on; to turn some off, Windows Security opens.
//! The helper with administrator rights knows nothing else either.

use super::wmi::wmi_set_mp_u8;
use super::*;

pub(super) fn parse_op(args: &[String]) -> Option<SecOp> {
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    match words[..] {
        ["fw", "1"] => Some(SecOp::Firewall(1)),
        ["fw", "2"] => Some(SecOp::Firewall(2)),
        ["fw", "4"] => Some(SecOp::Firewall(4)),
        ["smartscreen"] => Some(SecOp::SmartScreen),
        ["pua"] => Some(SecOp::Pua),
        _ => None,
    }
}

pub(super) fn encode_op(op: SecOp) -> Vec<String> {
    match op {
        SecOp::Firewall(profile) => vec!["--protect".into(), "fw".into(), profile.to_string()],
        SecOp::SmartScreen => vec!["--protect".into(), "smartscreen".into()],
        SecOp::Pua => vec!["--protect".into(), "pua".into()],
    }
}

pub(super) fn is_defender_uri(uri: &str) -> bool {
    uri.starts_with("windowsdefender://")
}

/// True when `Win32_DeviceGuard.SecurityServicesRunning` includes service code `2` (HVCI / Memory integrity).
pub(super) fn is_hvci_running_services(services: &[i32]) -> bool {
    services.contains(&2)
}

/// True when the configured Memory integrity registry state differs from the currently running boot state.
pub(super) fn hvci_needs_restart(reg_on: Option<bool>, running_on: Option<bool>) -> bool {
    matches!((reg_on, running_on), (Some(r), Some(run)) if r != run)
}

/// `--protect ...`: the helper with administrator rights. 0 ok, 1 refused or failed, 2 not one of ours.
pub(crate) fn run_cli(args: &[String]) -> i32 {
    parse_op(args).map_or(2, |op| i32::from(!apply_op(op)))
}

/// Turns on a Windows Firewall profile through the documented `INetFwPolicy2` COM interface.
pub(super) fn firewall_on(profile: u8) -> bool {
    use windows::{
        Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance},
        core::{GUID, Interface},
    };
    // CLSID_NetFwPolicy2 and IID_INetFwPolicy2 from Windows SDK netfw.h (frozen since Vista).
    const CLSID_NET_FW_POLICY2: GUID = GUID::from_u128(0xE2B3_C97F_6AE1_41AC_817A_F6F9_2166_D7DD);
    const IID_INET_FW_POLICY2: GUID = GUID::from_u128(0x9832_5047_C671_4174_8D81_DEFC_D3F0_3186);
    if !matches!(profile, 1 | 2 | 4) {
        return false;
    }
    unsafe {
        crate::com::hold_mta();
        let raw: *mut c_void = match CoCreateInstance::<_, windows::core::IUnknown>(&CLSID_NET_FW_POLICY2, None, CLSCTX_INPROC_SERVER) {
            Ok(unk) => {
                let mut ppv: *mut c_void = std::ptr::null_mut();
                if unk.query(&IID_INET_FW_POLICY2, &mut ppv).is_err() || ppv.is_null() {
                    return false;
                }
                ppv
            }
            Err(_) => return false,
        };
        // Vtable: [0..2] IUnknown, [3..6] IDispatch, [7] get_CurrentProfileTypes, [8] get_FirewallEnabled, [9] put_FirewallEnabled.
        let vtbl = *(raw as *const *const *const c_void);
        let put_enabled: unsafe extern "system" fn(*mut c_void, i32, i16) -> i32 = std::mem::transmute(*vtbl.add(9));
        let release: unsafe extern "system" fn(*mut c_void) -> u32 = std::mem::transmute(*vtbl.add(2));
        let hr = put_enabled(raw, profile as i32, -1);
        release(raw);
        hr >= 0
    }
}

fn apply_op(op: SecOp) -> bool {
    match op {
        SecOp::Firewall(profile) => firewall_on(profile),
        SecOp::SmartScreen => sys::set_hklm_string(EXPLORER_KEY, "SmartScreenEnabled", "Warn"),
        SecOp::Pua => wmi_set_mp_u8("PUAProtection", 1),
    }
}

/// Turns it on, on a thread: Windows asks first when this window has no administrator rights.
pub(super) fn dispatch_op(op: SecOp, ok_msg: String, blocked_msg: String) {
    std::thread::spawn(move || {
        let ok = if winrust_common::proc::elevated() { Some(apply_op(op)) } else { crate::net::run_elevated_args(&encode_op(op)) };
        forget();
        note(match ok {
            Some(true) => ok_msg,
            Some(false) => blocked_msg,
            None => t!("Отменено", "Cancelled", ar: "أُلغي", ja: "キャンセルされました", pt: "Cancelado", zh: "已取消", es: "Cancelado", de: "Abgebrochen", fr: "Annulé", tr: "İptal edildi", tw: "已取消", ko: "취소됨", uk: "Скасовано", pl: "Anulowano").into(),
        });
    });
}
