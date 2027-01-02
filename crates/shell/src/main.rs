#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod acts;
mod app;
mod autostart;
mod clips;
mod drop;
mod gentle;
mod goals;
mod guard;
mod hotkeys;
mod icons;
mod input;
mod libraries;
mod install;
mod instead;
mod intercept;
mod jobs;
mod layout;
mod overlay;
mod parts;
mod peek;
mod permanent;
mod pick;
mod record;
mod render;
mod safety;
mod search;
mod snip;
mod state;
mod surface;
mod take;
mod tools;
mod ui;
mod uia;
mod update;
mod views;
mod win;
mod wrapper;

use smooth_platform::{shell, taskbar, util};
use std::time::{Duration, Instant};
use windows::Win32::System::Console::{AttachConsole, ATTACH_PARENT_PROCESS};
use windows::Win32::UI::HiDpi::*;

const HELP: &str = "SmoothRust [option]
  (nothing)     start, or open the settings of the running copy
  --try         start beside the Windows taskbar: nothing is hidden, no keys are taken
  --files [path]  the file manager
  --tasks       the task manager
  --settings [page]  the settings of Windows
  --quit        end the running copy
  --restore     bring the Windows taskbar and Explorer's folders back
  --install     copy to your programs, with a shortcut
  --uninstall   remove that copy
  --keys-install, --keys-remove
                also answer the keys over programs that run as administrator (asks for one)
  --version";

/// How long to wait for Explorer where there is nothing else to do.
const PATIENCE: Duration = Duration::from_secs(2);

fn main() {
    // One that reads a document for the search and ends, see `extract`.
    if winrust_common::extract::serve_filter() {
        return;
    }
    winrust_common::content::keep_in(util::data_dir());
    libraries::only_ours();
    on_panic();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let arg = |i: usize| args.get(i).map_or("", |s| s.as_str());
    // Windows starts its shell by the name of the file alone.
    let first = if args.is_empty() && wrapper::is_me() { permanent::SHELL } else { arg(0) };
    match first {
        "--capture-desktop-layout" => {
            winrust_common::home::set(util::data_dir().join("apps"));
            std::process::exit(if rust_explorer::capture_windows_layout() { 0 } else { 1 });
        }
        permanent::INTERCEPT => return intercept::asked(),
        permanent::SHELL => return wrapper::be(),
        autostart::FLAG => return autostart::run(),
        permanent::ON => std::process::exit(permanent::turn_on(arg(1)) as i32),
        permanent::RENEW => std::process::exit(permanent::renew(arg(1)) as i32),
        permanent::OFF => std::process::exit(permanent::turn_off() as i32),
        _ => {}
    }
    if matches!(first, "--render" | "--help" | "-h" | "/?" | "--version") {
        // A program without a console can still write to the one it was started from.
        let _ = unsafe { AttachConsole(ATTACH_PARENT_PROCESS) };
    }
    let end = |r: windows::core::Result<()>| {
        if let Err(e) = r {
            install::failed(&e);
            std::process::exit(1);
        }
    };
    if let Some(part) = parts::asked(first) {
        return parts::be(part);
    }
    let _ = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    smooth_core::i18n::set_language(util::system_look().language);
    match first {
        "" | "--try" => run(first == "--try"),
        "--render" => {
            if let Err(e) = render::run(&args[1..]) {
                eprintln!("{e}");
                std::process::exit(1);
            }
        }
        record::FLAG => record::be(&args[1..]),
        "--guard" => guard::detach(arg(1).parse().unwrap_or(0)),
        "--watch" => guard::watch(arg(1).parse().unwrap_or(0)),
        "--restore" => {
            parts::give_folders();
            taskbar::restore();
        }
        "--quit" => {
            // Come back only when it is gone, so that whatever follows can start a new one.
            if let Some(pid) = win::call(win::Call::Quit) {
                guard::ended(pid, Duration::from_secs(10));
            }
        }
        "--handover" => update::hand_over(arg(1).parse().unwrap_or(0), arg(2), args.get(3..).unwrap_or_default()),
        "--keys" => win::keys_above(),
        instead::FLAG => instead::asked(&args[1..]),
        // asked for by the line above, with the rights that the one of Windows needs
        "--real-taskmgr" => {
            rtaskmgr_win32::real_taskmgr(&args[1..].join(" "), false);
        }
        "--keys-install" => end(install::keys_install()),
        "--keys-remove" => end(install::keys_remove()),
        "--install" => end(install::install()),
        "--uninstall" => end(install::uninstall()),
        "--version" => println!("{} {}", smooth_core::APP, env!("CARGO_PKG_VERSION")),
        "--help" | "-h" | "/?" => println!("{HELP}"),
        other => {
            eprintln!("unknown option: {other}\n{HELP}");
            std::process::exit(2);
        }
    }
}

/// A panic would end all of the program at once. When it is not the main thread that has one, only that stands still from then on.
/// The explorer and the task manager put a hook of their own in this place.
fn on_panic() {
    let (main, before) = (std::thread::current().id(), std::panic::take_hook());
    std::panic::set_hook(Box::new(move |p| {
        before(p);
        if std::thread::current().id() == main {
            std::process::exit(guard::PANIC as i32);
        }
        loop {
            std::thread::park();
        }
    }));
}

fn run(trial: bool) {
    util::mark("main");
    let since = Instant::now();
    while !guard::alone() {
        // The other copy may be about to end. Then this one takes its place.
        match win::call(win::Call::Show) {
            Some(pid) if !guard::ended(pid, Duration::from_millis(1500)) => return,
            _ if since.elapsed() > Duration::from_secs(5) => return,
            _ => std::thread::sleep(Duration::from_millis(50)),
        }
    }
    let var = |k: &str| std::env::var(k).ok();
    let screens = var("SMOOTH_SCREEN").map_or(0, |s| s.split(',').filter_map(|n| n.trim().parse::<u32>().ok()).filter(|n| *n < 32).fold(0, |bits, n| bits | 1 << n));
    let how = app::Run { trial, hands_off: var("SMOOTH_TEST").is_some(), screens };
    if !trial && !shell::active() {
        install::renamed();
        guard::start();
        if smooth_core::config::Config::load(&util::data_dir().join("config.toml")).general.replace_taskbar {
            taskbar::hide_early();
        } else {
            // A copy that did not end properly may have left it hidden.
            taskbar::give_back(PATIENCE);
        }
        util::mark("taskbar of Windows");
        std::thread::spawn(install::renamed_autostart);
    }
    let (main, before) = (std::thread::current().id(), std::panic::take_hook());
    std::panic::set_hook(Box::new(move |p| {
        let text = format!("{} {}\n{p}\n{}\n", smooth_core::APP, env!("CARGO_PKG_VERSION"), std::backtrace::Backtrace::force_capture());
        let _ = std::fs::write(util::data_dir().join("crash.txt"), text);
        if std::thread::current().id() == main {
            taskbar::give_strips();
            taskbar::give_back(PATIENCE);
        }
        before(p);
    }));
    if let Err(e) = app::start(how) {
        taskbar::give_back(PATIENCE);
        install::failed(&e);
        std::process::exit(1);
    }
}
