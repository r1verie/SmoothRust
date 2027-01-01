//! Settings of Windows in a window of our own: WinRust's rust-settings (see licenses/winrust) in our look. Its pages
//! are listed in rows/pages.rs; `page_for` finds one by a word or an
//! ms-settings: address. A page changes nothing until something on it is clicked.
//! Esc goes back to the overview and closes from it, Up/Down change the page, Ctrl+K searches, Tab goes through a page.
//! A new resolution, refresh rate, scale or arrangement is temporary: Enter keeps it, Esc or 15 s without a key goes back.
//! Only Win32 and WinRT calls, no strings run as commands. Documented ones but for the default sound device
//! (audio.rs), the power mode (winrust_common::power_mode) and the scale of a display (DisplayConfig type -4).
#[macro_use]
extern crate winrust_common;
mod handlers;
use handlers::*;
mod audio;
mod backdrop;
mod bright;
mod bt;
mod chrome;
mod clean;
mod debloat;
mod com;
mod default_apps;
mod deskicon_rows;
mod disk;
mod display;
mod events;
use events::*;
mod ext;
mod fields;
use fields::*;
mod find;
mod frame;
mod fx;
mod glass;
mod hotspot;
mod menu;
mod net;
mod netdata;
mod overview;
mod power;
mod power_mode;
mod security;
mod sys;
mod wall;
mod wifi;
mod wu;
mod labels;
mod rows;
mod sidebar;
mod draw;
mod input;
mod keys;
mod pick_keys;
mod prompts;
use labels::*;
use rows::*;
use draw::*;
use input::*;
use prompts::*;
mod state;
mod types;
mod wndproc;
use state::*;
use types::*;
use winrust_common::style::rgb;
use wndproc::proc;
use std::{
    cell::RefCell,
    ptr::{null, null_mut},
};
use sys::wide;
use windows_sys::Win32::{
    Foundation::*,
    Graphics::{Dwm::{DWMWA_CLOAK, DwmSetWindowAttribute}, Gdi::*},
    System::{
        LibraryLoader::GetModuleHandleW,
        Registry::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE},
        SystemInformation::*,
    },
    UI::{HiDpi::{GetDpiForSystem, GetDpiForWindow}, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};


/// The page index a CLI argument selects, or None for the overview (no arg, blank, or bare `ms-settings:` in any case).
fn start_page(arg: Option<&str>) -> Option<usize> {
    let a = arg?.trim();
    (!a.is_empty() && !a.eq_ignore_ascii_case("ms-settings:")).then(|| page_for(a))
}

/// Optional initial Installed apps search query from CLI arguments (only for the Apps page).
fn start_app_query(start: Option<usize>, arg: Option<&str>) -> Option<String> {
    (start == Some(APPS_PAGE))
        .then(|| arg.map(normalize_app_query))
        .flatten()
        .filter(|s| !s.is_empty())
}

/// Windows is as it was: what the right-click menu page blocked is there again. For when we are removed.
pub fn give_back() {
    menu::unblock_all();
}

pub const CLASS: &str = "SmoothSettings";
static REVEAL: std::sync::OnceLock<fn(&str)> = std::sync::OnceLock::new();
static ICON: std::sync::atomic::AtomicU16 = std::sync::atomic::AtomicU16::new(1);

/// The window, until it closes; one that is open comes to the front instead. `args`: a page, or what a helper with
/// administrator rights is to set. `icon`: see winrust_common::icons. `show`: shows a file in its folder.
pub fn run(args: &[String], icon: u16, show: fn(&str)) {
    match args.first().map(String::as_str) {
        Some("--set-dns") => std::process::exit(net::dns::run_cli(&args[1..])),
        Some("--set-ip") => std::process::exit(net::ip::run_cli(&args[1..])),
        Some("--protect") => std::process::exit(security::run_cli(&args[1..])),
        Some("--debloat") => std::process::exit(debloat::run_cli(&args[1..])),
        Some("--clean") => std::process::exit(clean::run_cli(&args[1..])),
        Some("--wu-install") => std::process::exit(wu::run_cli(&args[1..])),
        _ => {}
    }
    let _ = REVEAL.set(show);
    ICON.store(icon, std::sync::atomic::Ordering::Relaxed);
    let start = start_page(args.first().map(String::as_str));
    let app_query = start_app_query(start, args.get(1).map(String::as_str));
    let class = wide(CLASS);
    unsafe {
        let old = FindWindowW(class.as_ptr(), null());
        if !old.is_null() {
            PostMessageW(old, WM_PAGE, start.map_or(0, |p| p + 1), 0);
            winrust_common::fg::force(old);
            return;
        }
    }
    audio::init();
    unsafe {
        let (mut token, mut input): (usize, windows_sys::Win32::Graphics::GdiPlus::GdiplusStartupInput) = (0, std::mem::zeroed());
        input.GdiplusVersion = 1;
        windows_sys::Win32::Graphics::GdiPlus::GdiplusStartup(&mut token, &input, null_mut()); // for the smooth rounded shapes
        let _ = winrust_common::dpi::per_monitor_aware_v2();
        let dpi = GetDpiForSystem() as i32;
        // the overview takes some labels from Display and Sound; the other pages are read after the first paint
        let (pg, lay) = (pages_for(|i| start.is_none() && i < 2), display::layout()); // read before the borrow: COM calls inside can run the window procedure
        APP.with_borrow_mut(|a| (a.pages, a.page, a.dpi, a.layout) = (pg, start.unwrap_or(0), dpi, lay));
        APP.with_borrow_mut(|a| a.home = start.is_none());
        overview::read_display();
        refresh_fonts();
        let inst = GetModuleHandleW(null());
        let wc = WNDCLASSW { lpfnWndProc: Some(proc), hInstance: inst, hCursor: LoadCursorW(null_mut(), IDC_ARROW), lpszClassName: class.as_ptr(), ..std::mem::zeroed() };
        RegisterClassW(&wc);
        let p = winrust_common::place::centered(1010 * dpi / 96, 790 * dpi / 96);
        let hwnd = CreateWindowExW(0, class.as_ptr(), wide(t!("Параметры", "Settings", ar: "الإعدادات", ja: "設定", pt: "Configurações", zh: "设置", es: "Configuración", de: "Einstellungen", fr: "Paramètres", tr: "Ayarlar", tw: "設定", uk: "Параметри", pl: "Ustawienia")).as_ptr(), WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN, p.x, p.y, p.w, p.h, null_mut(), null_mut(), inst, null());
        frame(hwnd);
        winrust_common::icons::apply(hwnd, icon);
        MAIN.store(hwnd as isize, std::sync::atomic::Ordering::Relaxed);
        SetWindowPos(hwnd, null_mut(), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_FRAMECHANGED);
        // GetDpiForSystem reads the primary monitor: if the window opened on another monitor with its own scale, follow it at once
        let win_dpi = GetDpiForWindow(hwnd) as i32;
        if win_dpi > 0 && win_dpi != dpi {
            APP.with_borrow_mut(|a| a.dpi = win_dpi);
            refresh_fonts();
            let q = winrust_common::place::centered(1010 * win_dpi / 96, 790 * win_dpi / 96);
            SetWindowPos(hwnd, null_mut(), q.x, q.y, q.w, q.h, SWP_NOZORDER | SWP_NOACTIVATE);
        }
        let show = winrust_common::window_memory::restore(hwnd, "smooth-settings");
        // Windows puts a window up at once, plain white until it is painted, and the first time that takes a while.
        // One that is cloaked counts as visible, so it is painted before anybody sees it.
        let cloak = |on: i32| _ = DwmSetWindowAttribute(hwnd, DWMWA_CLOAK as u32, &on as *const _ as _, 4);
        cloak(1);
        ShowWindow(hwnd, show);
        if let Some(page) = start {
            goto(hwnd, page); // reads the page fresh and starts what it needs (a Wi-Fi scan, the Bluetooth lists)
            if let Some(q) = app_query.as_deref() {
                apply_app_query(hwnd, q);
            }
        }
        UpdateWindow(hwnd);
        cloak(0);
        winrust_common::fg::force(hwnd);
        overview::refresh();
        bt::refresh(ping);
        wifi::watch(hwnd);
        bright::refresh(ping); // only now: while a monitor on a cable answers, nothing on the screen moves
        SetTimer(hwnd, 2, 4000, None);
        warm_up();
        let mut m: MSG = std::mem::zeroed();
        while winrust_common::msg::next(&mut m) {
            TranslateMessage(&m);
            DispatchMessageW(&m);
        }
    }
}

/// Read the pages that are not on screen once in a thread, for nothing but the time it takes: what Windows has to load or
/// to ask a disk for is then at hand when the window reads them itself (`FILL_TIMER`), and it does not stand still for that.
fn warm_up() {
    let hwnd = MAIN.load(std::sync::atomic::Ordering::Relaxed);
    std::thread::spawn(move || {
        com::hold_mta();
        drop(pages_for(|i| i != NET_PAGE)); // the network is read in a thread of its own anyway
        unsafe { PostMessageW(hwnd as HWND, WM_WARM, 0, 0) };
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn program(name: &str, date: &str) -> ext::App {
        ext::App {
            name: name.into(), search_name: name.to_lowercase(), date: date.into(),
            uninstall: format!("remove {name}"), version: String::new(), kb: 0, location: String::new(), icon: None,
        }
    }

    #[test]
    fn app_search_keeps_actions_with_their_names_and_resets_confirmation() {
        let apps = [program("Alpha Éditeur", "20240101"), program("Beta", ""), program("Éditeur Pro", "20250101")];
        let mut a = App { scroll: 120, armed: Some("Beta".into()), hover: Some(2), ..App::default() };
        filter_apps(&mut a, "  ÉDIT  ");
        assert_eq!((a.scroll, a.armed, a.hover), (0, None, None));
        for (order, first) in [(AppOrder::Name, "Alpha Éditeur"), (AppOrder::Date, "Éditeur Pro")] {
            let rows = apps_rows(&apps, &a.app_query, order);
            assert_eq!(rows.len(), 4);
            assert!(matches!(&rows[0], Row::Header(s) if s.contains("2 / 3")));
            assert!(matches!(&rows[2], Row::Item(name, _, Cmd::Uninstall(cmd, _)) if name == first && cmd == &format!("remove {first}")));
        }
    }

    #[test]
    fn date_order_reads_dashes_and_puts_impossible_dates_last() {
        let apps = [program("Discord", "20262031"), program("Old", "20261115"), program("Roblox", "2026-12-20"), program("Undated", "")];
        let rows = apps_rows(&apps, "", AppOrder::Date);
        let names: Vec<_> = rows[2..].iter().map(|r| if let Row::Item(name, ..) = r { name.as_str() } else { "" }).collect();
        assert_eq!(names, ["Roblox", "Old", "Discord", "Undated"]);
    }

    #[test]
    fn size_order_puts_the_largest_first_and_unknown_sizes_last() {
        let sized = |name: &str, kb: u32| ext::App { kb, ..program(name, "") };
        let apps = [sized("Alpha", 0), sized("Beta", 20), sized("Gamma", 3000), sized("Omega", 20)];
        let rows = apps_rows(&apps, "", AppOrder::Size);
        let names: Vec<_> = rows[2..].iter().map(|r| if let Row::Item(name, ..) = r { name.as_str() } else { "" }).collect();
        assert_eq!(names, ["Gamma", "Beta", "Omega", "Alpha"]); // the same size: by name
        assert_eq!([AppOrder::Name, AppOrder::Date, AppOrder::Size].map(AppOrder::next), [AppOrder::Date, AppOrder::Size, AppOrder::Name]);
    }

    #[test]
    fn search_includes_late_entries_and_no_match_is_inert() {
        let apps: Vec<_> = (0..501).map(|i| program(&format!("Tool {i:03}"), "")).collect();
        assert_eq!(apps_rows(&apps, "", AppOrder::Name).len(), 503);
        assert!(matches!(&apps_rows(&apps, "500", AppOrder::Name)[2], Row::Item(name, _, _) if name == "Tool 500"));
        assert!(matches!(&apps_rows(&apps, "missing", AppOrder::Name)[..], [Row::Header(_), Row::Item(_, _, Cmd::AppsSort), Row::Info(_, _)]));
    }

    #[test]
    fn search_stays_in_the_title_area_at_different_scales() {
        for dpi in [96, 120, 144, 192] {
            for width in [680, 720, 940, 1600] {
                let cw = width * dpi / 96;
                let (r, e) = search_rect(cw, dpi);
                assert!(r.left > col(cw, dpi).0 && r.right <= cw && r.bottom <= HEAD * dpi / 96);
                assert!(r.left < e.left && e.left < e.right && e.right < r.right && r.top < e.top && e.bottom < r.bottom);
            }
        }
    }

    #[test]
    fn toggle_state_follows_value_and_default() {
        assert!(is_on(Some(0), 0, 1)); // dark theme: value 0 is "on"
        assert!(!is_on(Some(1), 0, 1));
        assert!(!is_on(None, 0, 1)); // no value: light theme
        assert!(!is_on(None, 1, 0)); // accent on title bars is off by default
    }

    #[test]
    fn rows_are_hit_by_position() {
        let rows: Vec<Row> = (0..3).map(|_| Row::Info(String::new(), String::new())).collect();
        let p = |v: i32| v;
        assert_eq!(row_at(&rows, 10, 76, 0, &p), None); // above the first row
        assert_eq!(row_at(&rows, 76, 76, 0, &p), Some(0));
        assert_eq!(row_at(&rows, 76 + 52 * 2 + 51, 76, 0, &p), Some(2));
        assert_eq!(row_at(&rows, 76 + 52 * 3, 76, 0, &p), None); // below the last row
    }

    #[test]
    fn short_pages_do_not_scroll_and_long_ones_stop_at_the_end() {
        let rows = |n: usize| -> Vec<Row> { (0..n).map(|_| Row::Info(String::new(), String::new())).collect() };
        assert_eq!(max_scroll(&rows(3), 620), 0);
        assert_eq!(max_scroll(&rows(20), 620), ROWS_TOP + ROW_H * 20 + 24 - 620);
    }

    #[test]
    fn every_page_has_its_keys() {
        assert_eq!(pages().len(), PAGE_KEYS.len());
        assert_eq!(page_for("ms-settings:network-status"), 3);
        for (word, page) in [("ms-settings:defaultapps", DEFAULT_APPS_PAGE), ("ms-settings:appsfeatures", APPS_PAGE), ("ms-settings:windowsupdate", WU_PAGE), ("ms-settings:windowsdefender", SECURITY_PAGE),
            ("ms-settings:personalization-background", WALL_PAGE), ("ms-settings:lockscreen", WALL_PAGE), ("wallpaper", WALL_PAGE), ("ms-settings:personalization-colors", PERSONAL_PAGE), ("ms-settings:themes", PERSONAL_PAGE), ("menu", MENU_PAGE), ("cleanup", CLEAN_PAGE), ("debloat", DEBLOAT_PAGE)] {
            assert_eq!(page_for(word), page, "{word}");
        }
    }

    #[test]
    fn the_arrangement_picture_maps_both_ways_and_keeps_displays_inside() {
        let mons = [display::Mon { x: 0, y: 0, w: 1920, h: 1080, primary: true }, display::Mon { x: 1920, y: 0, w: 1280, h: 1024, primary: false }];
        let bx = RECT { left: 100, top: 20, right: 500, bottom: 180 };
        let m = arr_map(&mons, bx);
        let (x0, y0) = m.dev(0, 0);
        let (x1, y1) = m.dev(3200, 1080);
        assert!(x0 >= bx.left && y0 >= bx.top && x1 <= bx.right && y1 <= bx.bottom);
        let (bx2, by2) = m.dev(1920, 500);
        assert!((m.desk(bx2, by2).0 - 1920).abs() <= 8 && (m.desk(bx2, by2).1 - 500).abs() <= 8); // round trip within a few pixels
    }

    #[test]
    fn slider_maps_position_to_whole_percent() {
        assert_eq!(slider_value(100, 100, 300), 0.0);
        assert_eq!(slider_value(200, 100, 300), 0.5);
        assert_eq!(slider_value(900, 100, 300), 1.0); // dragged past the end
        assert_eq!(slider_value(-5, 100, 300), 0.0);
    }

    #[test]
    fn names_and_pages() {
        assert_eq!(os_name("Windows 10 Pro", 26100), "Windows 11 Pro");
        assert_eq!(os_name("Windows 10 Pro", 19045), "Windows 10 Pro");
        assert_eq!(gb(16 << 30), "16.0 GB");
        assert_eq!((page_for("ms-settings:about"), page_for("more"), page_for("ms-settings:display"), page_for("")), (ABOUT_PAGE, 0, 0, 0));
        assert_eq!((page_for("ms-settings:sound"), page_for("bluetooth"), page_for("apps"), page_for("network")), (1, BT_PAGE, APPS_PAGE, NET_PAGE));
        assert_eq!((page_for("ms-settings:powersleep"), page_for("ms-settings:storagesense")), (2, 2));
        assert_eq!((start_page(None), start_page(Some("")), start_page(Some("  ")), start_page(Some("ms-settings:")), start_page(Some(" MS-Settings: "))), (None, None, None, None, None));
        assert_eq!((start_page(Some("ms-settings:display")), start_page(Some("sound"))), (Some(0), Some(1)));
    }

    #[test]
    fn start_app_query_normalizes_and_scopes_to_apps_page() {
        assert_eq!(start_app_query(Some(APPS_PAGE), Some("  Firefox\r\n ")).as_deref(), Some("Firefox"));
        assert_eq!(start_app_query(Some(APPS_PAGE), Some("   ")), None);
        assert_eq!(start_app_query(Some(0), Some("Firefox")), None);
        assert_eq!(start_app_query(None, Some("Firefox")), None);
        let long = "a".repeat(300);
        assert_eq!(normalize_app_query(&long).len(), 256);
    }

    #[test]
    fn auto_app_query_falls_back_to_full_list_only_when_unmatched() {
        let apps = [program("Mozilla Firefox", "20250101"), program("7-Zip", "")];
        let mut a = App { scroll: 40, armed: Some("7-Zip".into()), hover: Some(1), ..App::default() };
        filter_apps(&mut a, "Firefox");
        a.app_query_auto = true;
        assert!(!fallback_unmatched_auto_query(&mut a, &apps));
        assert_eq!(a.app_query, "firefox");
        assert!(!a.app_query_auto);

        let mut b = App { scroll: 40, armed: Some("7-Zip".into()), hover: Some(1), ..App::default() };
        filter_apps(&mut b, "Portable Tool");
        b.app_query_auto = true;
        assert!(fallback_unmatched_auto_query(&mut b, &apps));
        assert_eq!(b.app_query, "");
        assert!(!b.app_query_auto);
        assert_eq!((b.scroll, b.hover, b.armed), (0, None, None));

        // Manual searches with no matches keep the query so "No matching apps" stays shown.
        let mut c = App::default();
        filter_apps(&mut c, "Portable Tool");
        assert!(!fallback_unmatched_auto_query(&mut c, &apps));
        assert_eq!(c.app_query, "portable tool");
    }
}
