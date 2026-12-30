//! The pop-ups in which Windows shows a new notification. The pill shows it as well, so while the user wants only that,
//! their window is hidden the moment it comes. No setting of Windows is changed: without us the next one shows as ever, and
//! the sound is that of Windows either way.
//!
//! Hidden is only what the pill will show. A call or an alarm has buttons the pill does not have, and what Windows does not
//! write into its list never gets to the pill.
use crate::notify::{newest, Newest};
use crate::Post;
use smooth_core::toast::needs_answer;
use std::cell::RefCell;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::*;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// Windows has until then to write the notification down.
const PATIENCE: Duration = Duration::from_millis(900);
/// One in the list is the one that shows if it is not older than that, in seconds.
const FRESH: i64 = 4;

/// The thread that listens. While it starts it has no number yet.
static LISTENER: Mutex<Option<u32>> = Mutex::new(None);

#[derive(Default)]
struct Watch {
    post: Option<Post<()>>,
    /// Hidden, and not yet known whether rightly so.
    open: Option<(HWND, Instant)>,
    /// The notification whose pop-up stays, and whose is known to be in the pill.
    stays: Option<i64>,
    told: Option<i64>,
}
thread_local! {
    static WATCH: RefCell<Watch> = RefCell::default();
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Verdict {
    Hide,
    Leave,
    /// It is not in the list yet.
    Wait,
}
fn judge(newest: Option<&Newest>, now: i64, waited: Duration) -> Verdict {
    match newest.filter(|n| now - n.at <= FRESH) {
        Some(n) if n.unlisted || needs_answer(&n.xml) => Verdict::Leave,
        Some(_) => Verdict::Hide,
        None if waited < PATIENCE => Verdict::Wait,
        None => Verdict::Leave,
    }
}

/// Windows does not say what the window is for except by its name, which is an English one here.
fn banner(h: HWND) -> bool {
    crate::wins::class(h) == "Windows.UI.Core.CoreWindow" && crate::wins::title(crate::util::id(h)) == "New notification"
}

fn look(h: HWND, since: Instant) {
    let n = newest();
    let verdict = judge(n.as_ref(), crate::util::now(), since.elapsed());
    let id = n.map(|n| n.order);
    let post = WATCH.with_borrow_mut(|w| {
        if verdict == Verdict::Leave && w.stays.is_some() && w.stays == id {
            // It is on the screen already: hiding or showing it again would only make it flicker.
            w.open = None;
            return None;
        }
        unsafe {
            // Not waiting for the other program.
            let _ = ShowWindowAsync(h, if verdict == Verdict::Leave { SW_SHOWNA } else { SW_HIDE });
        }
        w.open = (verdict == Verdict::Wait).then_some((h, since));
        if verdict == Verdict::Leave {
            w.stays = id.or(Some(0));
        }
        let news = verdict == Verdict::Hide && w.told != id;
        if news {
            w.told = id;
        }
        w.post.clone().filter(|_| news)
    });
    if let Some(post) = post {
        post(());
    }
}
unsafe extern "system" fn hook(_: HWINEVENTHOOK, _: u32, h: HWND, obj: i32, child: i32, _: u32, _: u32) {
    if obj == OBJID_WINDOW.0 && child == 0 && banner(h) {
        let since = WATCH.with_borrow(|w| w.open.map(|o| o.1)).unwrap_or_else(Instant::now);
        look(h, since);
    }
}

/// Hide them from now on, or no longer. `post` hears of each that was hidden: there is something new for the pill.
pub fn only_in_pill(on: bool, post: impl FnOnce() -> Post<()>) {
    let mut listener = LISTENER.lock().unwrap();
    if on == listener.is_some() {
        return;
    }
    if let Some(id) = listener.take() {
        unsafe {
            let _ = PostThreadMessageW(id, WM_QUIT, WPARAM(0), LPARAM(0));
        }
        return;
    }
    let (tx, rx) = std::sync::mpsc::channel();
    let post = post();
    crate::util::thread("banners", move || unsafe {
        WATCH.with_borrow_mut(|w| w.post = Some(post));
        let mut m = MSG::default();
        // Now there is a queue for the message that ends this.
        let _ = PeekMessageW(&mut m, None, 0, 0, PM_NOREMOVE);
        let _ = tx.send(GetCurrentThreadId());
        let hooks = [EVENT_OBJECT_SHOW, EVENT_OBJECT_UNCLOAKED].map(|e| SetWinEventHook(e, e, None, Some(hook), 0, 0, WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS));
        let mut timer = 0;
        while GetMessageW(&mut m, None, 0, 0).as_bool() {
            DispatchMessageW(&m);
            if m.message == WM_TIMER {
                if let Some((h, since)) = WATCH.with_borrow(|w| w.open) {
                    look(h, since);
                }
            }
            // Only while one is in question.
            let open = WATCH.with_borrow(|w| w.open.is_some());
            if open && timer == 0 {
                timer = SetTimer(None, 0, 60, None);
            } else if !open && timer != 0 {
                let _ = KillTimer(None, timer);
                timer = 0;
            }
        }
        for h in hooks {
            let _ = UnhookWinEvent(h);
        }
    });
    *listener = rx.recv().ok();
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_what_the_pill_will_show_is_hidden() {
        let n = |at, xml: &str, unlisted| Newest { order: 1, at, xml: xml.into(), unlisted };
        let (soon, late) = (Duration::from_millis(50), Duration::from_secs(1));
        let plain = n(100, "<toast><visual/></toast>", false);
        assert_eq!(judge(Some(&plain), 101, soon), Verdict::Hide);
        // The newest is an old one: this one is not written down yet, or never will be.
        assert_eq!(judge(Some(&plain), 200, soon), Verdict::Wait);
        assert_eq!(judge(Some(&plain), 200, late), Verdict::Leave);
        assert_eq!(judge(None, 200, late), Verdict::Leave);
        assert_eq!(judge(Some(&n(100, "<toast scenario=\"incomingCall\"/>", false)), 101, soon), Verdict::Leave);
        assert_eq!(judge(Some(&n(100, "<toast/>", true)), 101, soon), Verdict::Leave);
    }

    /// By hand, while something sends notifications. Prints when one was hidden.
    #[test]
    #[ignore]
    fn banners_for_a_while() {
        let began = Instant::now();
        only_in_pill(true, || std::sync::Arc::new(move |()| println!("hidden at {} ms", began.elapsed().as_millis())));
        std::thread::sleep(Duration::from_secs(24));
        only_in_pill(false, || unreachable!());
        assert!(LISTENER.lock().unwrap().is_none());
        println!("over at {} ms", began.elapsed().as_millis());
    }
}
