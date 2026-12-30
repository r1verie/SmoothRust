//! Keys that Windows needs to start or to sign in: they are neither deleted nor renamed, nor are their permissions changed.

const SYSTEM: [&str; 9] = ["currentcontrolset", "select", "setup", "mounteddevices", "wpa", r"currentcontrolset\control", r"currentcontrolset\services", r"currentcontrolset\enum", r"currentcontrolset\hardware profiles"];
const SOFTWARE: [&str; 9] = ["microsoft", "classes", "policies", "wow6432node", r"microsoft\windows", r"microsoft\windows nt", r"microsoft\windows\currentversion", r"microsoft\windows nt\currentversion", r"microsoft\windows nt\currentversion\winlogon"];

/// The roots and their first level are among them.
pub(super) fn needed(path: &str) -> bool {
    let path = path.to_lowercase();
    let mut p = path.splitn(3, '\\');
    let (Some(root), Some(first), Some(rest)) = (p.next(), p.next(), p.next()) else { return true };
    // another user's keys are one level deeper
    let (first, rest) = match (root, rest.split_once('\\')) {
        ("hkey_users", Some(v)) => v,
        ("hkey_users", None) => return true,
        _ => (first, rest),
    };
    match first {
        "software" => SOFTWARE.contains(&rest),
        "system" if root == "hkey_local_machine" => {
            // ControlSet001 and the like are what CurrentControlSet stands for
            let (set, below) = rest.split_once('\\').map_or((rest, ""), |v| v);
            let set = if set.strip_prefix("controlset").is_some_and(|n| n.parse::<u32>().is_ok()) { "currentcontrolset" } else { set };
            SYSTEM.contains(&(if below.is_empty() { set.to_string() } else { format!(r"{set}\{below}") }).as_str())
        }
        _ => root == "hkey_local_machine" && ["sam", "security", "hardware", "bcd00000000"].contains(&first),
    }
}

#[test]
fn what_windows_needs_stays() {
    for path in [
        "HKEY_LOCAL_MACHINE", r"HKEY_LOCAL_MACHINE\SYSTEM", r"HKEY_LOCAL_MACHINE\SYSTEM\CurrentControlSet", r"HKEY_LOCAL_MACHINE\System\ControlSet001\Services",
        r"HKEY_LOCAL_MACHINE\SOFTWARE\Microsoft\Windows NT\CurrentVersion", r"HKEY_LOCAL_MACHINE\SAM\SAM", r"HKEY_CURRENT_USER\Software\Microsoft\Windows",
        r"HKEY_USERS\S-1-5-21-1", r"HKEY_USERS\S-1-5-21-1\Software", r"HKEY_USERS\S-1-5-21-1\Software\Classes", r"HKEY_CLASSES_ROOT\.txt",
    ] {
        assert!(needed(path), "{path}");
    }
    for path in [
        r"HKEY_CURRENT_USER\Software\Some program", r"HKEY_LOCAL_MACHINE\SOFTWARE\Some program", r"HKEY_LOCAL_MACHINE\SYSTEM\CurrentControlSet\Services\Some driver",
        r"HKEY_CURRENT_USER\Software\Microsoft\Windows\CurrentVersion\Run", r"HKEY_USERS\S-1-5-21-1\Software\Some program", r"HKEY_CLASSES_ROOT\.txt\shell",
    ] {
        assert!(!needed(path), "{path}");
    }
}
