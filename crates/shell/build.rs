//! Gives the program its icons, its manifest and what Explorer says about it.

/// Loaded when they are first needed. One program is the bar, the shell of Windows, the helper for the keys and more, and
/// most of these need next to none of it: right after the computer was switched on every library costs a look at the disk.
const LATER: [&str; 35] = [
    "bluetoothapis", "comdlg32", "crypt32", "d2d1", "d3d11", "dcomp", "dwrite", "dxgi", "dxva2", "gdiplus", "iphlpapi", "mpr", "msimg32", "netapi32", "oleacc", "pdh", "powrprof", "propsys",
    "psapi", "rstrtmgr", "secur32", "setupapi", "uiautomationcore", "userenv", "usp10", "version", "wevtapi", "winhttp", "winmm", "winsqlite3", "wintrust", "wlanapi", "wtsapi32",
    "ws2_32", "comctl32",
];

fn main() {
    println!("cargo:rerun-if-changed=res");
    if std::env::var("CARGO_CFG_TARGET_ENV").is_ok_and(|e| e == "msvc") {
        for dll in LATER {
            println!("cargo:rustc-link-arg-bins=/DELAYLOAD:{dll}.dll");
        }
        println!("cargo:rustc-link-arg-bins=delayimp.lib");
        // The others only from the folder of Windows, never from next to the program: see libraries.rs.
        println!("cargo:rustc-link-arg-bins=/DEPENDENTLOADFLAG:0x800");
        // With `crt-static` the part of the C library that Windows does not have is in the program, the rest is not.
        if std::env::var("CARGO_CFG_TARGET_FEATURE").is_ok_and(|f| f.split(',').any(|f| f == "crt-static")) {
            println!("cargo:rustc-link-arg-bins=/NODEFAULTLIB:libucrt.lib");
            println!("cargo:rustc-link-arg-bins=/DEFAULTLIB:ucrt.lib");
        }
    }
    let mut r = winresource::WindowsResource::new();
    r.set_icon("res/smooth-desktop.ico")
        .set_manifest_file("res/smooth-desktop.manifest")
        .set("ProductName", "Smooth Desktop")
        .set("FileDescription", "Smooth Desktop")
        .set("CompanyName", "Smooth Desktop")
        .set("OriginalFilename", "smooth-desktop.exe")
        .set("InternalName", "smooth-desktop")
        .set("LegalCopyright", "Smooth contributors, GPL-3.0. Files and Task Manager: (c) 2026 Lemxy, MIT or Apache-2.0");
    // The windows of the file manager (1) and the task manager (2), one icon for each look: see winrust_common::icons.
    for (part, id) in [("files", 120), ("tasks", 220)] {
        for look in 0..8 {
            r.set_icon_with_id(&format!("res/{part}/c{look}.ico"), &(id + look).to_string());
        }
    }
    // The map of a drive (3), the picture viewer (4), the text editor (5), the calculator (6), the player (7), the settings of Windows (8), the events (9), the devices (10), the registry (11), the disks (12) and the terminal (13) have them for the dark and the light look, which are the ones we have.
    for (part, id) in [("disk", 320), ("photos", 420), ("notes", 520), ("calc", 620), ("play", 720), ("settings", 820), ("events", 920), ("devices", 1020), ("registry", 1120), ("disks", 1220), ("terminal", 1320)] {
        for look in 0..2 {
            r.set_icon_with_id(&format!("res/{part}/c{look}.ico"), &(id + look).to_string());
        }
    }
    if let Err(e) = r.compile() {
        // The program works without it, for those who build without the resource compiler.
        println!("cargo:warning=no icon: {e}");
    }
}
