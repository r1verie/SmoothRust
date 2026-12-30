//! All but the smallest need Windows' encoders, a desktop or a sound device, so they run only when asked for:
//! `--ignored recording_ --test-threads 1`
use super::*;

pub(super) static ON_GPU: AtomicBool = AtomicBool::new(false); // which way the last recording went
pub(super) static MIC_REFUSED: AtomicBool = AtomicBool::new(false); // as when there is none, or Windows blocks it
pub(super) static CARD_FAILS_AT: AtomicI64 = AtomicI64::new(i64::MAX); // the picture from which the graphics card's encoder fails
const QUARTERS: [[i32; 3]; 4] = [[0, 0, 255], [0, 255, 0], [255, 0, 0], [255, 255, 255]]; // BGR

fn file(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!("smooth-{name}.mp4"))
}
unsafe fn ready() -> mp4::Mf {
    SetThreadDpiAwarenessContext(-4isize as _);
    let _ = CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
    mp4::Mf::load().unwrap()
}

/// Pictures made in memory keep their colours and their way up, on both ways into the encoder. Nothing is shown.
#[test]
#[ignore]
fn recording_keeps_the_colours() {
    unsafe {
        let mf = ready();
        for (w, h, on_gpu, fps) in [(642usize, 360usize, false, 30), (642, 360, true, 60), (1282, 720, false, 60), (1282, 720, true, 30)] {
            let px: Vec<u8> = (0..w * h).flat_map(|i| { let q = QUARTERS[i / w * 2 / h * 2 + i % w * 2 / w]; [q[0] as u8, q[1] as u8, q[2] as u8, 255] }).collect();
            let path = file(&format!("colours-{h}-{on_gpu}"));
            let gpu = on_gpu.then(|| gpu::Gpu::prepare(&mf, (0, 0, w as i32, h as i32), (w as i32, h as i32)).expect("Direct3D 11"));
            let out = mp4::Mp4::create(&mf, &path, (w as i32, h as i32), fps, false, gpu.as_ref().map(|g| &g.manager)).unwrap();
            for n in 0..fps {
                match &gpu {
                    Some(g) => out.frame_on_gpu(&g.upload(&px).unwrap(), n).unwrap(),
                    None => out.frame(&px, n).unwrap(),
                }
            }
            out.finish().unwrap();
            let film = mp4::play(&mf, &path, 5_000_000).unwrap();
            let bytes = std::fs::read(&path).unwrap();
            let _ = std::fs::remove_file(&path);
            let header = bytes.windows(4).rposition(|b| b == b"avcC").unwrap() + 4;
            assert_eq!(bytes[header + 1], 77, "the encoder must take the Main profile");
            assert_eq!((film.size, film.frames), ((w, h), fps as usize));
            assert!((film.end - (fps - 1) * 10_000_000 / fps).abs() < 400_000, "a second long, give or take a picture: {}", film.end);
            // everywhere but close to the borders between the colours: rows read at a wrong width would come out slanted
            for (x, y) in (0..h).step_by(7).flat_map(|y| (0..w).step_by(7).map(move |x| (x, y))) {
                if x.abs_diff(w / 2) < 8 || y.abs_diff(h / 2) < 8 {
                    continue;
                }
                let (want, got) = (QUARTERS[y * 2 / h * 2 + x * 2 / w], &film.px[(y * w + x) * 4..][..3]);
                assert!((0..3).all(|c| (got[c] as i32 - want[c]).abs() < 24), "{w}x{h} gpu={on_gpu} at {x},{y}: {got:?} for {want:?}");
            }
        }
    }
}

/// How many made-up pictures a second the graphics card's encoder takes, and whether files get as large as they should.
#[test]
#[ignore]
fn recording_is_fast_enough_for_sixty() {
    unsafe {
        let mf = ready();
        for fps in [30, 60] {
            let (w, h) = (1920, 1080);
            let path = file(&format!("speed-{fps}"));
            let g = gpu::Gpu::prepare(&mf, (0, 0, w, h), (w, h)).unwrap();
            let out = mp4::Mp4::create(&mf, &path, (w, h), fps, false, Some(&g.manager)).unwrap();
            let shots: Vec<Vec<u8>> = (0..4).map(|k| (0..w * h).flat_map(|i| [(i % w + k * 40) as u8, (i / w) as u8, ((i % w) ^ (i / w)) as u8, 255]).collect()).collect();
            let shots: Vec<_> = shots.iter().map(|s| g.upload(s).unwrap()).collect();
            out.frame_on_gpu(&shots[0], 0).unwrap();
            let begin = Instant::now();
            for n in 1..=300 {
                out.frame_on_gpu(&shots[n as usize % 4], n).unwrap();
            }
            out.finish().unwrap();
            let rate = 300.0 / begin.elapsed().as_secs_f32();
            let bits = std::fs::metadata(&path).unwrap().len() as i64 * 8 * fps / 301;
            println!("{fps} asked for: {rate:.0} pictures a second, {} kbit/s of {}", bits / 1000, plan::bitrate(w, h, fps) / 1000);
            let _ = std::fs::remove_file(&path);
            assert!(rate > 60.0);
            assert!(bits < plan::bitrate(w, h, fps) as i64 * 5 / 4, "larger than asked for");
        }
    }
}

/// Records a window of its own for `secs` and reads the file back. The window has a red, a green, a blue and a white
/// quarter and a black bar that moves.
unsafe fn record_a_window(name: &str, gpu: bool, fps: i64, secs: f32) {
    let path = file(name);
    SetThreadDpiAwarenessContext(-4isize as _);
    let (x, y, w, h) = (80, 80, 643, 361); // odd on purpose
    let hw = CreateWindowExW(WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, wide("STATIC").as_ptr(), null(), WS_POPUP | WS_VISIBLE, x, y, w, h, null_mut(), null_mut(), null_mut(), null());
    let begin = Instant::now();
    let draw = || {
        let mut m: MSG = zeroed();
        while PeekMessageW(&mut m, null_mut(), 0, 0, PM_REMOVE) != 0 {
            DispatchMessageW(&m);
        }
        let dc = GetDC(hw);
        let at = (begin.elapsed().as_millis() as i32 / 10) % w;
        for (i, c) in [0x0000FFu32, 0x00FF00, 0xFF0000, 0xFFFFFF].into_iter().enumerate() {
            let (l, t) = (i as i32 % 2 * w / 2, i as i32 / 2 * h / 2);
            let br = CreateSolidBrush(c);
            FillRect(dc, &RECT { left: l, top: t, right: l + w / 2 + 1, bottom: t + h / 2 + 1 }, br);
            DeleteObject(br);
        }
        FillRect(dc, &RECT { left: at, top: 0, right: at + 8, bottom: h }, GetStockObject(BLACK_BRUSH));
        ReleaseDC(hw, dc);
        thread::sleep(Duration::from_millis(8));
    };
    for _ in 0..10 {
        draw();
    }
    let ring = frame::Frame::around((x + 40, y + 40, x + 200, y + 200)); // lies over it and must not be in the picture
    TIME.store(0, Relaxed);
    let until: &'static AtomicBool = Box::leak(Box::new(AtomicBool::new(false)));
    let to = path.clone();
    let asked = Instant::now();
    let how = How { fps, sound: Sound { computer: true, mic: false } };
    let worker = thread::spawn(move || capture((x, y, x + w, y + h), how, &to, until, gpu));
    while TIME.load(Relaxed) == 0 && asked.elapsed() < Duration::from_secs(20) && !worker.is_finished() {
        draw();
    }
    let opened = asked.elapsed();
    while (TIME.load(Relaxed) as f32) < secs * 1e7 && !worker.is_finished() {
        draw();
    }
    until.store(true, Relaxed);
    let result = worker.join().unwrap();
    drop(ring);
    DestroyWindow(hw);
    // put back before anything here fails: the next test runs in the same process
    let gpu = gpu && CARD_FAILS_AT.swap(i64::MAX, Relaxed) == i64::MAX;
    capture::CARD_REFUSED.store(false, Relaxed);
    assert_eq!(result, Ok(None));
    assert_eq!(ON_GPU.load(Relaxed), gpu, "the other way was taken (is the computer locked?)");
    let film = mp4::play(&ready(), &path, (secs * 0.5e7) as i64).unwrap();
    println!("{name}: opened in {opened:?}, {} pictures, ends at {} ms, {} sound frames, {} bytes", film.frames, film.end / 10_000, film.sound, std::fs::metadata(&path).unwrap().len());
    let _ = std::fs::remove_file(&path);
    assert_eq!(film.size, (642, 360));
    assert!((film.end as f32 / 1e7 - secs).abs() < 0.2, "as long as it was recorded");
    assert!(film.frames as f32 > secs * fps as f32 * 0.9, "{} pictures in {secs} s", film.frames);
    assert!((film.sound as f32 / 48_000.0 - secs).abs() < 0.3, "sound as long as the picture");
    // of 9 points in each quarter most have its colour (the moving bar and the real pointer may cover some)
    for (q, want) in QUARTERS.into_iter().enumerate() {
        let good = (0..9).filter(|i| {
            let (px, py) = (q % 2 * 321 + 60 + i % 3 * 90, q / 2 * 180 + 40 + i / 3 * 50);
            let at = (py * 642 + px) * 4;
            (0..3).all(|c| (film.px[at + c] as i32 - want[c]).abs() < 24)
        });
        assert!(good.count() >= 5, "{name}: quarter {q} has not the colour {want:?}");
    }
}

#[test]
#[ignore]
fn recording_a_window() {
    unsafe {
        record_a_window("gpu-60", true, 60, 3.0);
        record_a_window("gpu-30", true, 30, 2.0);
        record_a_window("gdi-30", false, 30, 2.0);
        // the graphics card's encoder takes three pictures and fails then: the recording is there all the same
        CARD_FAILS_AT.store(3, Relaxed);
        record_a_window("card-fails", true, 60, 2.0);
    }
}

/// What was in between is in neither picture nor sound.
#[test]
#[ignore]
fn recording_leaves_a_pause_out() {
    unsafe {
        let path = file("pause");
        TIME.store(0, Relaxed);
        let until: &'static AtomicBool = Box::leak(Box::new(AtomicBool::new(false)));
        let to = path.clone();
        let how = How { fps: 60, sound: Sound { computer: true, mic: false } };
        let worker = thread::spawn(move || capture((80, 80, 480, 380), how, &to, until, true));
        let wait = |t: i64| {
            while TIME.load(Relaxed) < t && !worker.is_finished() {
                thread::sleep(Duration::from_millis(5));
            }
        };
        wait(10_000_000);
        PAUSED.store(true, Relaxed);
        thread::sleep(Duration::from_millis(60)); // the round in progress
        let held = TIME.load(Relaxed);
        thread::sleep(Duration::from_millis(1200));
        let still = TIME.load(Relaxed);
        PAUSED.store(false, Relaxed);
        wait(20_000_000);
        until.store(true, Relaxed);
        assert_eq!((worker.join().unwrap(), still), (Ok(None), held));
        let film = mp4::play(&ready(), &path, 0).unwrap();
        let _ = std::fs::remove_file(&path);
        assert!((film.end as f32 / 1e7 - 2.0).abs() < 0.2 && (film.sound as f32 / 48_000.0 - 2.0).abs() < 0.3, "{} {}", film.end, film.sound);
    }
}

/// Windows blocks the microphone, or there is none: the recording is there all the same, and it says so. Opens none.
#[test]
#[ignore]
fn recording_goes_on_without_the_microphone() {
    unsafe {
        MIC_REFUSED.store(true, Relaxed);
        TIME.store(0, Relaxed);
        let path = file("no-mic");
        let until: &'static AtomicBool = Box::leak(Box::new(AtomicBool::new(false)));
        let to = path.clone();
        let worker = thread::spawn(move || capture((80, 80, 400, 300), How { fps: 30, sound: Sound { computer: false, mic: true } }, &to, until, false));
        while TIME.load(Relaxed) < 10_000_000 && !worker.is_finished() {
            thread::sleep(Duration::from_millis(5));
        }
        until.store(true, Relaxed);
        assert_eq!(worker.join().unwrap(), Ok(None));
        MIC_REFUSED.store(false, Relaxed);
        let film = mp4::play(&ready(), &path, 0).unwrap();
        let _ = std::fs::remove_file(&path);
        assert!(NO_MIC.load(Relaxed) && film.peak == 0 && film.sound > 40_000);
    }
}

/// Where the time goes before the first picture. Nothing of the screen is taken.
#[test]
#[ignore]
fn recording_begins_soon() {
    unsafe {
        let t = Instant::now();
        let mf = ready();
        println!("encoders loaded {:?}", t.elapsed());
        for turn in 0..2 {
            let g = gpu::Gpu::prepare(&mf, (0, 0, 1920, 1080), (1920, 1080)).unwrap();
            println!("{turn}: card {:?}", t.elapsed());
            let path = file("begins");
            let out = mp4::Mp4::create(&mf, &path, (1920, 1080), 60, true, Some(&g.manager)).unwrap();
            println!("{turn}: file {:?}", t.elapsed());
            let px = g.upload(&vec![90; 1920 * 1080 * 4]).unwrap();
            for n in 0..60 {
                out.frame_on_gpu(&px, n).unwrap();
                if n == 0 {
                    println!("{turn}: first picture {:?}", t.elapsed());
                }
            }
            println!("{turn}: sixty {:?}", t.elapsed());
            out.finish().unwrap();
            let _ = std::fs::remove_file(&path);
        }
    }
}

#[test]
#[ignore]
fn recording_gets_ready_and_leaves_nothing() {
    let t = Instant::now();
    unsafe { capture::get_ready() };
    println!("ready after {:?}", t.elapsed());
    assert!(!std::env::temp_dir().join(format!("smooth-recorder-{}.mp4", std::process::id())).exists());
}
