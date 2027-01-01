//! Small programs in place of those that come with Windows, from WinRust's wintools (see licenses/winrust) in our look.
//! They are the text editor, the calculator, the player, and what happens in Windows and what is built in: events, devices, disks and the registry. `gui`, `theme`, `draw` and `anim` are what they share.
mod anim;
pub mod calc;
pub mod devices;
pub mod disks;
mod draw;
pub mod events;
mod gui;
mod look_order;
pub mod notepad;
pub mod player;
pub mod record;
pub mod regedit;
pub mod terminal;
mod regperm;
mod regsearch;
mod richedit;
mod theme;

/// Runs the test `name` once more in a process of its own, for what tests on other threads would disturb: true in that process.
#[cfg(test)]
fn alone(name: &str, env: &[(&str, &str)]) -> bool {
    const MARK: &str = "WINTOOLS_TEST_ALONE";
    if std::env::var_os(MARK).is_some() {
        return true;
    }
    let out = std::process::Command::new(std::env::current_exe().unwrap()).args(["--exact", name]).env(MARK, "1").envs(env.iter().copied()).output().unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success() && text.contains(" 1 passed;"), "{:?}\n{text}{}", out.status, String::from_utf8_lossy(&out.stderr));
    false
}
