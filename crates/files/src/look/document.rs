//! A controller belongs to exactly one preview. Late callbacks only hold weak references.
use std::{cell::RefCell, path::Path, rc::Rc};
use webview2_com::{Microsoft::Web::WebView2::Win32::*, *};
use windows::{
    Win32::{
        Foundation::{HWND, RECT},
        UI::Shell::UrlCreateFromPathW,
    },
    core::{HSTRING, Interface, PCWSTR, PWSTR},
};

pub(super) fn supported(path: &Path) -> bool {
    path.extension().is_some_and(|s| matches!(s.to_string_lossy().to_ascii_lowercase().as_str(), "html" | "htm" | "pdf"))
}

// Only the environment is shared. Pages, handlers and controllers die with their card.
thread_local! {
    static ENV: RefCell<Option<ICoreWebView2Environment>> = const { RefCell::new(None) };
    static TIMER: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}
unsafe extern "system" fn expire(_: windows_sys::Win32::Foundation::HWND, _: u32, id: usize, _: u32) {
    if TIMER.get() == id {
        unsafe {
            windows_sys::Win32::UI::WindowsAndMessaging::KillTimer(std::ptr::null_mut(), id);
        }
        TIMER.set(0);
        ENV.take();
    }
}
fn keep(env: &ICoreWebView2Environment) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{KillTimer, SetTimer};
    let old = TIMER.replace(0);
    unsafe {
        if old != 0 {
            KillTimer(std::ptr::null_mut(), old);
        }
        let id = SetTimer(std::ptr::null_mut(), 0, 15_000, Some(expire));
        TIMER.set(id);
        ENV.set((id != 0).then(|| env.clone()));
    }
}
pub(super) struct Viewer(Rc<RefCell<Option<ICoreWebView2Controller>>>);
impl Drop for Viewer {
    fn drop(&mut self) {
        if let Some(c) = self.0.take() {
            unsafe {
                if let Ok(web) = c.CoreWebView2() {
                    if let Ok(web) = windows::core::Interface::cast::<ICoreWebView2_2>(&web) {
                        if let Ok(env) = web.Environment() {
                            keep(&env);
                        }
                    }
                }
                let _ = c.Close();
            }
        }
    }
}

impl Viewer {
    pub(super) fn start(parent: windows_sys::Win32::Foundation::HWND, path: &Path, r: super::Rect) -> Option<Self> {
        let folder = std::path::PathBuf::from(winrust_common::home::local()?).join("SmoothPreview");
        let parent = HWND(parent);
        let path = path.to_owned();
        let viewer = Self(Rc::default());
        let target = Rc::downgrade(&viewer.0);
        let attach = move |env: ICoreWebView2Environment| unsafe {
            if target.strong_count() == 0 {
                return Ok(());
            }
            keep(&env);
            let created = CreateCoreWebView2ControllerCompletedHandler::create(Box::new(move |status, controller| {
                status?;
                let Some(c) = controller else { return Ok(()) };
                let Some(slot) = target.upgrade() else { return c.Close() };
                *slot.borrow_mut() = Some(c.clone());
                c.SetBounds(RECT { left: r.x as i32, top: r.y as i32, right: r.right() as i32, bottom: r.bottom() as i32 })?;
                let web = c.CoreWebView2()?;
                let settings = web.Settings()?;
                settings.SetIsScriptEnabled(false)?;
                settings.SetIsWebMessageEnabled(false)?;
                settings.SetAreDevToolsEnabled(false)?;
                settings.SetAreDefaultContextMenusEnabled(false)?;
                let mut token = 0;
                #[cfg(test)]
                web.add_NavigationCompleted(
                    &NavigationCompletedEventHandler::create(Box::new(|_, args| {
                        if let Some(args) = args {
                            let mut ok = windows_core::BOOL::default();
                            args.IsSuccess(&mut ok)?;
                            NAV_DONE.set(Some(ok.as_bool()));
                        }
                        Ok(())
                    })),
                    &mut token,
                )?;
                c.add_AcceleratorKeyPressed(
                    &AcceleratorKeyPressedEventHandler::create(Box::new(move |_, args| {
                        let Some(a) = args else { return Ok(()) };
                        let mut key = 0;
                        let mut kind = COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN;
                        a.VirtualKey(&mut key)?;
                        a.KeyEventKind(&mut kind)?;
                        if matches!(key, 27 | 32) {
                            a.SetHandled(true)?;
                            // Leave the WebView callback before destroying its controller.
                            if kind == COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN {
                                windows_sys::Win32::UI::WindowsAndMessaging::PostMessageW(parent.0, super::DISMISS_DOC, 0, 0);
                            }
                        }
                        Ok(())
                    })),
                    &mut token,
                )?;
                web.add_NewWindowRequested(
                    &NewWindowRequestedEventHandler::create(Box::new(|_, args| {
                        if let Some(a) = args {
                            a.SetHandled(true)?;
                        }
                        Ok(())
                    })),
                    &mut token,
                )?;
                let first = std::cell::Cell::new(true);
                web.add_NavigationStarting(
                    &NavigationStartingEventHandler::create(Box::new(move |_, args| {
                        if let Some(a) = args {
                            if !first.replace(false) {
                                a.SetCancel(true)?;
                            }
                        }
                        Ok(())
                    })),
                    &mut token,
                )?;
                if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("pdf")) {
                    let mut buf = vec![0u16; path.as_os_str().len().saturating_mul(3).saturating_add(32).min(65536)];
                    let mut len = buf.len() as u32;
                    UrlCreateFromPathW(&HSTRING::from(path.as_os_str()), PWSTR(buf.as_mut_ptr()), &mut len, 0)?;
                    web.Navigate(PCWSTR(buf.as_ptr()))?;
                } else {
                    // Supply a light canvas beneath author CSS, including transparent pages.
                    if let Ok(canvas) = c.cast::<ICoreWebView2Controller2>() {
                        let _ = canvas.SetDefaultBackgroundColor(COREWEBVIEW2_COLOR { A: 255, R: 255, G: 255, B: 255 });
                    }
                    // Render static markup only. No remote resources, forms, scripts or nested documents.
                    let body = std::fs::metadata(&path)
                        .ok()
                        .filter(|m| m.len() < 1_000_000)
                        .and_then(|_| std::fs::read_to_string(&path).ok())
                        .unwrap_or_else(|| "Preview unavailable. Use Open to view this file.".into());
                    let html = format!(
                        r#"<!doctype html><meta charset="utf-8"><meta name="color-scheme" content="light"><meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'; img-src data:; form-action 'none'; base-uri 'none'"><style>@layer previewDefaults {{ :where(html) {{ background-color: white; color-scheme: light; }} }}</style>{body}"#
                    );
                    web.NavigateToString(&HSTRING::from(html))?;
                }
                c.SetIsVisible(true)
            }));
            env.CreateCoreWebView2Controller(parent, &created)
        };
        let cached = ENV.with_borrow(Clone::clone);
        if let Some(env) = cached {
            attach(env).ok()?;
            return Some(viewer);
        }
        let ready = CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(move |status, env| {
            status?;
            if let Some(env) = env {
                attach(env)?;
            }
            Ok(())
        }));
        unsafe {
            CreateCoreWebView2EnvironmentWithOptions(PCWSTR::null(), &HSTRING::from(folder.as_os_str()), None, &ready).ok()?;
        }
        Some(viewer)
    }
}

#[cfg(test)]
thread_local! { static NAV_DONE:std::cell::Cell<Option<bool>>=const{std::cell::Cell::new(None)}; }

#[cfg(test)]
#[test]
#[ignore = "Local WebView2 runtime smoke test with hidden host"]
fn consecutive_documents() {
    use std::{
        ptr::{null, null_mut},
        time::{Duration, Instant},
    };
    use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
    use windows_sys::Win32::UI::WindowsAndMessaging::*;
    let dir = std::env::temp_dir().join(format!("smooth-doc-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let html = dir.join("sample.html");
    let pdf = dir.join("sample.pdf");
    std::fs::write(&html, "<h1>Smooth</h1>").unwrap();
    let mut body = "%PDF-1.4\n".to_string();
    let mut xref = "xref\n0 4\n0000000000 65535 f \n".to_string();
    for (i, s) in ["/Type /Catalog /Pages 2 0 R", "/Type /Pages /Kids [3 0 R] /Count 1", "/Type /Page /Parent 2 0 R /MediaBox [0 0 640 480] /Resources << >>"].iter().enumerate() {
        xref += &format!("{:010} 00000 n \n", body.len());
        body += &format!("{} 0 obj\n<< {} >>\nendobj\n", i + 1, s);
    }
    std::fs::write(&pdf, format!("{body}{xref}trailer\n<< /Size 4 /Root 1 0 R >>\nstartxref\n{}\n%%EOF\n", body.len())).unwrap();
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().unwrap();
        let host = CreateWindowExW(0, windows_sys::w!("STATIC"), null(), WS_POPUP, 0, 0, 640, 480, null_mut(), null_mut(), null_mut(), null());
        assert!(!host.is_null());
        for path in [&html, &pdf, &html, &pdf] {
            let now = Instant::now();
            NAV_DONE.set(None);
            let viewer = Viewer::start(host, path, super::rect(0., 0., 640., 480.)).unwrap();
            let mut msg = MSG::default();
            while NAV_DONE.get().is_none() && now.elapsed() < Duration::from_secs(10) {
                if PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) != 0 {
                    DispatchMessageW(&msg);
                } else {
                    std::thread::sleep(Duration::from_millis(1));
                }
            }
            eprintln!("{:?} navigation {:?}", path.file_name(), now.elapsed());
            assert_eq!(NAV_DONE.get(), Some(true));
            drop(viewer);
        }
        DestroyWindow(host);
        expire(null_mut(), 0, TIMER.get(), 0);
    }
    for p in [html, pdf] {
        let _ = std::fs::remove_file(p);
    }
    let _ = std::fs::remove_dir(dir);
}
