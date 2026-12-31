//! Pictures are copied while another thread reads them, as with a screenshot. On a clipboard of its own, not on
//! that of the user, which takes the whole process: so this is the only test here.
use smooth_platform::clipboard::{read, write, write_crop, Clip};
use smooth_platform::image::Pixels;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::time::{Duration, Instant};
use windows::core::w;
use windows::Win32::System::StationsAndDesktops::*;
use windows::Win32::UI::WindowsAndMessaging::*;

fn window() -> isize {
    unsafe { CreateWindowExW(Default::default(), w!("STATIC"), None, Default::default(), 0, 0, 0, 0, Some(HWND_MESSAGE), None, None, None) }.unwrap().0 as isize
}

#[test]
fn copying_and_reading_at_once() {
    unsafe {
        let station = CreateWindowStationW(None, 0, 0x37F, None).unwrap();
        SetProcessWindowStation(station).unwrap();
        CreateDesktopW(w!("clipboard"), None, None, Default::default(), 0x1FF, None).unwrap();
    }
    let desk = || unsafe { SetThreadDesktop(OpenDesktopW(w!("clipboard"), Default::default(), false, 0x1FF).unwrap()).unwrap() };
    let (w, h) = (1126u32, 895u32);
    let (wrote, got) = (AtomicUsize::new(0), AtomicUsize::new(0));
    let until = Instant::now() + Duration::from_secs(4);
    std::thread::scope(|s| {
        // One writer: whoever empties the clipboard waits for the window that filled it, and these answer nobody.
        s.spawn(|| {
            desk();
            let owner = window();
            for n in 0.. {
                if Instant::now() > until {
                    break;
                }
                let bgra = vec![40 + (n % 2) as u8; (w * h * 4) as usize];
                let done = if n % 2 == 0 { write_crop(owner, &bgra, w as usize * 4, w, h) } else { write(owner, &Clip::Image(Pixels { w, h, bgra })) };
                wrote.fetch_add(done as usize, Relaxed);
            }
        });
        for _ in 0..3 {
            s.spawn(|| {
                desk();
                while Instant::now() < until {
                    if let Some(c) = read(0) {
                        let Clip::Image(p) = c else { panic!("something else") };
                        assert_eq!((p.w, p.h, p.bgra.len()), (w, h, (w * h * 4) as usize));
                        // All of one picture, not a part of each.
                        assert!(p.bgra.iter().step_by(4).all(|b| *b == p.bgra[0]));
                        got.fetch_add(1, Relaxed);
                    }
                }
            });
        }
    });
    println!("{} written, {} read", wrote.load(Relaxed), got.load(Relaxed));
    assert!(wrote.load(Relaxed) > 10 && got.load(Relaxed) > 10);
}
