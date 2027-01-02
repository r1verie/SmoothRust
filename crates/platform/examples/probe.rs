//! Print what the modules see. `cargo run -p smooth-platform --example probe -- wins apps`
use smooth_platform::*;
use std::time::Instant;
fn show<T: std::fmt::Debug>(what: &'static str) -> Post<T> {
    std::sync::Arc::new(move |v| println!("{what}: {v:?}"))
}
fn wait(ms: u64) {
    std::thread::sleep(std::time::Duration::from_millis(ms));
}
fn main() {
    unsafe {
        let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
    }
    for a in std::env::args().skip(1) {
        let t = Instant::now();
        println!("== {a}");
        match a.as_str() {
            "sys" => {
                println!("{:?}", util::system_look());
                for m in util::monitors() {
                    println!("{m:?}");
                }
                println!("local-utc {} idle {} name set: {}", util::local_now() - util::now(), util::idle_seconds(), !util::user_name().is_empty());
            }
            "sounding" => {
                for _ in 0..3 {
                    let t = Instant::now();
                    println!("{:?} in {:?}", audio::sounding(), t.elapsed());
                    wait(1500);
                }
            }
            "wins" => {
                let l = wins::Lister::default();
                for w in l.list() {
                    println!("{} [{}] {} min={} full={:?}", w.title.chars().take(24).collect::<String>(), w.aumid, w.exe, w.minimized, wins::fullscreen(w.hwnd));
                }
                let t = Instant::now();
                l.list();
                println!("second listing {:?}", t.elapsed());
            }
            "apps" => {
                let v = apps::installed();
                println!("{} apps, {:?}", v.len(), t.elapsed());
                for a in v.iter().step_by((v.len() / 12).max(1)) {
                    println!("{a:?}");
                }
                for a in v.iter().filter(|a| std::env::args().skip(2).any(|n| a.name.to_lowercase().contains(&n.to_lowercase()) || a.target.to_lowercase().contains(&n.to_lowercase()))) {
                    println!("asked for {a:?}");
                }
                println!("games: {:?}", apps::steam().iter().map(|a| &a.name).collect::<Vec<_>>());
                println!("pins: {:#?}", apps::taskbar_pins());
                println!("recent: {}", apps::recent(8).len());
            }
            "icons" => {
                for id in
                    apps::taskbar_pins().into_iter().map(|p| p.id).chain(apps::installed().into_iter().rev().take(std::env::var("ICONS").ok().and_then(|n| n.parse().ok()).unwrap_or(24)).map(|a| a.id))
                {
                    let t = Instant::now();
                    println!("{id}: {:?} {:?}", apps::icon(&id, 64), t.elapsed());
                }
            }
            "audio" => {
                let tx = audio::start(show("sound"));
                let _ = tx.send(audio::Cmd::Watch(true));
                audio::listen(String::new(), show("levels"));
                wait(700);
                audio::stop_listening();
            }
            "media" => {
                let _tx = media::start(show("track"), show("players"));
                wait(900);
            }
            "net" => {
                let tx = net::start(show("net"));
                let _ = tx.send(net::Cmd::Scan);
                let _ = tx.send(net::Cmd::Devices);
                wait(4000);
            }
            "power" => {
                println!("{:?} {:?}", power::battery(), power::mode());
                println!("{:?}", power::plans());
                let tx = power::brightness(show("screens"));
                let _ = tx.send(power::Cmd::Refresh);
                wait(2500);
            }
            "stats" => {
                let mut s = stats::Sampler::default();
                s.sample(true, true);
                s.top(5);
                wait(500);
                let t = Instant::now();
                println!("{:?} in {:?}", s.sample(true, true), t.elapsed());
                let t = Instant::now();
                println!("{:#?} in {:?}", s.top(4), t.elapsed());
            }
            "clip" => println!(
                "{}",
                match clipboard::read(0) {
                    Some(clipboard::Clip::Text(t)) => format!("text, {} characters", t.chars().count()),
                    Some(clipboard::Clip::Files(f)) => format!("{} files", f.len()),
                    Some(clipboard::Clip::Image(p)) => format!("{p:?}"),
                    Some(clipboard::Clip::Png(b)) => format!("PNG, {} bytes", b.len()),
                    None => "nothing".into(),
                }
            ),
            "notes" => {
                let _tx = notify::start(std::sync::Arc::new(|e| match e {
                    notify::Event::Denied => println!("denied"),
                    notify::Event::All(v, new) => println!("{} notes from {:?}, new {new:?}", v.len(), v.iter().map(|n| &n.app).collect::<Vec<_>>()),
                }), std::env::temp_dir().join("smooth-probe-dismissed.txt"));
                wait(2500);
            }
            "files" => {
                for q in ["smooth", "zdj", "pdf"] {
                    let t = Instant::now();
                    let r = files::search(&smooth_core::search::Only::All, q, 8);
                    println!("{q}: {:?} in {:?}", r.map(|v| v.len()), t.elapsed());
                    let t = Instant::now();
                    println!("  elsewhere: {} in {:?}", files::elsewhere(&smooth_core::search::Only::All, q, 8).len(), t.elapsed());
                    let t = Instant::now();
                    println!("  our own list: {} in {:?}", files::quick(&smooth_core::search::Only::All, q, 8).len(), t.elapsed());
                }
            }
            "tidy" => util::give_back(),
            // Time to look at the process from outside.
            "pause" => wait(4000),
            "tray" => {
                let (tx, rx) = std::sync::mpsc::channel();
                tray::start(std::sync::Arc::new(move |e| {
                    let _ = tx.send(e);
                }));
                wait(3000);
                tray::stop();
                let last = rx.try_iter().filter_map(|e| if let tray::Event::Icons(v) = e { Some(v) } else { None }).last().unwrap_or_default();
                for i in last {
                    let exe = util::process_path(tray::owner_pid(&i)).unwrap_or_default();
                    println!("{} uid={} hidden={} of windows={} picture={}", exe.rsplit('\\').next().unwrap_or(""), i.uid, i.hidden, i.of_windows(), i.image.is_some());
                }
            }
            "wall" => {
                let p = wallpaper::current(100, 100);
                if let wallpaper::Picture::File(f) = &p {
                    println!("{f}");
                }
                let mut x = wallpaper::pixels(&p, 320, 180);
                println!("accent {:?}", smooth_core::color::accent(&x.rgba()).map(|c| c.hex()));
                x.blur(8);
                println!("{} choices", wallpaper::choices(60).len());
            }
            "web" => println!("{:?}", web::get("https://api.open-meteo.com/v1/forecast?latitude=52&longitude=21&current=temperature_2m").map(|t| t.len())),
            // GPU_MS: how long between two looks. The times of the changes must not depend on it, or looking wakes the card.
            // The files are in the variable WALLS, with ; in between.
            "walls" => {
                for f in std::env::var("WALLS").unwrap_or_default().split(';') {
                    let p = smooth_platform::wallpaper::pixels(&smooth_platform::wallpaper::Picture::File(f.into()), 320, 180);
                    println!("{f}: {:?}", smooth_core::color::accent(&p.rgba()).map(|c| [c.r, c.g, c.b].map(|v| (v * 255.0) as u8)));
                }
            }
            "gpu" => {
                let ms = std::env::var("GPU_MS").ok().and_then(|n| n.parse().ok()).unwrap_or(1000);
                let card = gpu::Card::find().expect("no NVIDIA card");
                println!("used by {:?}, {:?}", gpu::apps(), t.elapsed());
                let (mut was, mut wakes, mut looks, mut cost) = (None, 0, 0, std::time::Duration::ZERO);
                while t.elapsed().as_secs() < 12 {
                    let l = Instant::now();
                    let now = card.awake();
                    (looks, cost) = (looks + 1, cost + l.elapsed());
                    if now != was {
                        println!("{:>6} ms: awake {now:?}", t.elapsed().as_millis());
                        wakes += (now == Some(true) && was.is_some()) as u32;
                        was = now;
                    }
                    wait(ms);
                }
                println!("{} woke {wakes} times; a look takes {:?}", card.name, cost / looks);
            }
            "gpu-watch" => {
                let tx = gpu::start(show("card"));
                let _ = tx.send(true);
                wait(20000);
            }
            "refresh" => {
                let tx = refresh::start(show("rates"));
                let _ = tx.send(refresh::Cmd::Look);
                wait(1000);
            }
            "privacy" => {
                privacy::watch(show("in use"));
                wait(200);
            }
            _ => println!("unknown"),
        }
        println!("   {:?}", t.elapsed());
    }
}
