//! Finding files with Everything, for those who have it. It has the names of all files in memory, and answers other programs
//! by messages between windows. Nothing of it comes with us: if it does not run, there is no answer.
use crate::files::{self, Hit};
use smooth_core::search::Only;
use std::cell::RefCell;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::UI::WindowsAndMessaging::*;

/// The window it listens with, also that of the version to come.
const WINDOWS: [PCWSTR; 2] = [w!("EVERYTHING_TASKBAR_NOTIFICATION"), w!("EVERYTHING_TASKBAR_NOTIFICATION_(1.5a)")];
/// `EVERYTHING_IPC_COPYDATAQUERYW`
const QUERY: usize = 2;
/// What its answer to us is called.
const ANSWER: u32 = 0x534D;
/// So many are looked through for the best ones: it knows no order but that of the names.
const MANY: u32 = 2000;
const PATIENCE: Duration = Duration::from_millis(600);

fn window() -> Option<HWND> {
    WINDOWS.iter().find_map(|w| unsafe { FindWindowW(*w, None) }.ok().filter(|h| !h.is_invalid()))
}
pub fn runs() -> bool {
    window().is_some()
}

thread_local! {
    static HEARD: RefCell<Option<Vec<Hit>>> = const { RefCell::new(None) };
}

/// The question as it goes over: who asks, how the answer is to be called, no flags, from the first one on, and the text.
fn question(me: u32, query: &str) -> Vec<u8> {
    let mut b: Vec<u8> = [me, ANSWER, 0, 0, MANY].iter().flat_map(|n| n.to_le_bytes()).collect();
    b.extend(query.encode_utf16().chain([0]).flat_map(|c| c.to_le_bytes()));
    b
}
/// The answer: seven numbers, the sixth is how many there are, then three for each: what it is, and where its name and its folder
/// are written. All of that comes from another program, so nothing in it is taken for granted.
fn read(b: &[u8]) -> Vec<Hit> {
    let number = |at: usize| b.get(at..at + 4).map(|n| u32::from_le_bytes([n[0], n[1], n[2], n[3]]));
    let text = |at: usize| -> Option<String> {
        let c: Vec<u16> = b.get(at..)?.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|c| *c != 0).take(32_768).collect();
        Some(String::from_utf16_lossy(&c))
    };
    let n = number(20).unwrap_or(0).min(MANY) as usize;
    (0..n)
        .map_while(|i| {
            let at = 28 + 12 * i;
            let (kind, name, dir) = (number(at)?, text(number(at + 4)? as usize)?, text(number(at + 8)? as usize)?);
            let path = if dir.is_empty() { name.clone() } else { format!("{}\\{name}", dir.trim_end_matches('\\')) };
            // 1 is a folder, 2 a drive.
            Some(Hit { name, path, folder: kind & 3 != 0 })
        })
        .filter(|h| !h.name.is_empty())
        .collect()
}
unsafe extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        if m == WM_COPYDATA && l.0 != 0 {
            let c = &*(l.0 as *const COPYDATASTRUCT);
            if c.dwData == ANSWER as usize && !c.lpData.is_null() {
                let found = read(std::slice::from_raw_parts(c.lpData as *const u8, c.cbData as usize));
                HEARD.set(Some(found));
                return LRESULT(1);
            }
        }
        DefWindowProcW(h, m, w, l)
    }
}
/// The best `max` answers. `None`: it does not run, or says nothing.
pub fn search(only: &Only, query: &str, max: usize) -> Option<Vec<Hit>> {
    let to = window()?;
    let asked = match only {
        Only::All | Only::Apps => query.to_string(),
        Only::Files => format!("file: {query}"),
        Only::Folders => format!("folder: {query}"),
        Only::Ending(e) => format!("ext:{} {query}", e.rsplit('.').next().unwrap_or(e)),
    };
    unsafe {
        let class = WNDCLASSW { lpfnWndProc: Some(proc), lpszClassName: w!("SmoothEverything"), ..Default::default() };
        RegisterClassW(&class);
        let me = CreateWindowExW(Default::default(), class.lpszClassName, None, Default::default(), 0, 0, 0, 0, Some(HWND_MESSAGE), None, None, None).ok()?;
        HEARD.set(None);
        let mut q = question(me.0 as usize as u32, &asked);
        let c = COPYDATASTRUCT { dwData: QUERY, cbData: q.len() as u32, lpData: q.as_mut_ptr() as _ };
        let since = Instant::now();
        let mut taken = 0usize;
        SendMessageTimeoutW(to, WM_COPYDATA, WPARAM(me.0 as usize), LPARAM(&c as *const _ as isize), SMTO_ABORTIFHUNG, PATIENCE.as_millis() as u32, Some(&mut taken));
        while taken != 0 && HEARD.with_borrow(|h| h.is_none()) && since.elapsed() < PATIENCE {
            MsgWaitForMultipleObjects(None, false, (PATIENCE.saturating_sub(since.elapsed())).as_millis() as u32 + 1, QS_ALLINPUT);
            let mut m = MSG::default();
            while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                DispatchMessageW(&m);
            }
        }
        let _ = DestroyWindow(me);
    }
    HEARD.take().map(|found| files::best(found, only, query, max))
}

#[cfg(test)]
mod tests {
    use super::*;
    /// An answer as Everything writes it.
    fn answer(items: &[(u32, &str, &str)]) -> Vec<u8> {
        let (mut head, mut words) = (vec![0u32; 7], Vec::<u8>::new());
        head[2] = items.len() as u32;
        head[5] = items.len() as u32;
        let base = 28 + 12 * items.len();
        let mut put = |t: &str| {
            let at = base + words.len();
            words.extend(t.encode_utf16().chain([0]).flat_map(|c| c.to_le_bytes()));
            at as u32
        };
        for (kind, name, dir) in items {
            let (a, b) = (put(name), put(dir));
            head.extend([*kind, a, b]);
        }
        head.iter().flat_map(|n| n.to_le_bytes()).chain(words).collect()
    }
    #[test]
    fn an_answer_is_read() {
        let b = answer(&[(0, "Żółw.txt", r"D:\a b"), (1, "Projects", r"C:\"), (2, "E:", "")]);
        let hit = |name: &str, path: &str, folder| Hit { name: name.into(), path: path.into(), folder };
        assert_eq!(read(&b), [hit("Żółw.txt", r"D:\a b\Żółw.txt", false), hit("Projects", r"C:\Projects", true), hit("E:", "E:", true)]);
    }
    #[test]
    fn a_broken_answer_does_no_harm() {
        let good = answer(&[(0, "a.txt", r"C:\x"), (0, "b.txt", r"C:\x")]);
        for cut in 0..good.len() {
            read(&good[..cut]);
        }
        let mut wild = good.clone();
        wild[20..24].fill(0xff);
        wild[32..36].fill(0xff);
        assert!(read(&wild).len() < 3);
    }
    #[test]
    #[ignore = "asks the Everything of this PC"]
    fn it_answers() {
        let since = Instant::now();
        println!("runs {} {:?} in {:?}", runs(), search(&Only::All, "smooth", 8), since.elapsed());
    }
    #[test]
    fn a_question_says_who_asks() {
        let q = question(0x1234, "a ż");
        assert_eq!((q.len(), &q[..4], &q[20..28]), (28, &[0x34, 0x12, 0, 0][..], &[b'a', 0, b' ', 0, 0x7c, 0x01, 0, 0][..]));
    }
}
