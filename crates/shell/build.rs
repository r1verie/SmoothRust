//! Gives the program its icons, its manifest and what Explorer says about it.
fn main() {
    println!("cargo:rerun-if-changed=res");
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
    // The map of a drive (3), the picture viewer (4), the text editor (5), the calculator (6), the player (7), the settings of Windows (8), the events (9), the devices (10), the registry (11) and the disks (12) have them for the dark and the light look, which are the ones we have.
    for (part, id) in [("disk", 320), ("photos", 420), ("notes", 520), ("calc", 620), ("play", 720), ("settings", 820), ("events", 920), ("devices", 1020), ("registry", 1120), ("disks", 1220)] {
        for look in 0..2 {
            r.set_icon_with_id(&format!("res/{part}/c{look}.ico"), &(id + look).to_string());
        }
    }
    if let Err(e) = r.compile() {
        // The program works without it, for those who build without the resource compiler.
        println!("cargo:warning=no icon: {e}");
    }
}
