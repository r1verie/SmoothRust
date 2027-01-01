//! A program of the command line in a console of its own that nobody sees (Windows calls it a pseudo console). What it
//! writes comes to `read`, as text with the signs a terminal knows; what is typed goes to it the same way.
use crate::gui::w;
use std::io::{Error, Result};
use std::path::Path;
use std::ptr::{null, null_mut};
use std::sync::mpsc::{Receiver, sync_channel};
use windows_sys::Win32::{
    Foundation::*,
    Security::TOKEN_QUERY,
    Storage::FileSystem::{ReadFile, WriteFile},
    System::{
        Console::*,
        Environment::{CreateEnvironmentBlock, DestroyEnvironmentBlock},
        Pipes::CreatePipe,
        Threading::*,
    },
};

/// At most that much is taken at once. The console gives much at once when it has much, and waits until all of it is taken.
const PORTION: usize = 1024 * 1024;
/// At most that much is read at once: in between the window gets its turn.
const BITE: usize = 64 * 1024;

pub struct Pty {
    console: HPCON,
}

impl Pty {
    pub fn resize(&self, (columns, lines): (usize, usize)) {
        unsafe { ResizePseudoConsole(self.console, size(columns, lines)) };
    }
}

/// Ends the program and those it started in its console.
impl Drop for Pty {
    fn drop(&mut self) {
        unsafe { ClosePseudoConsole(self.console) };
    }
}

fn size(columns: usize, lines: usize) -> COORD {
    COORD { X: columns.clamp(1, 32_000) as i16, Y: lines.clamp(1, 32_000) as i16 }
}

fn check(ok: i32) -> Result<()> {
    if ok == 0 { Err(Error::last_os_error()) } else { Ok(()) }
}

struct Owned(HANDLE);
unsafe impl Send for Owned {}
impl Drop for Owned {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.0) };
    }
}

fn pipe() -> Result<(Owned, Owned)> {
    let (mut from, mut to) = (null_mut(), null_mut());
    check(unsafe { CreatePipe(&mut from, &mut to, null(), 2 * BITE as u32) })?;
    Ok((Owned(from), Owned(to)))
}

/// What to do with what the program writes, and with the number it ends with.
pub struct Hear<R, E> {
    pub read: R,
    pub ended: E,
}

/// Starts `command` in `folder`. What comes from `typed` is typed into it.
pub fn start(command: &str, folder: Option<&Path>, (columns, lines): (usize, usize), typed: Receiver<Vec<u8>>, hear: Hear<impl FnMut(&[u8]) + Send + 'static, impl FnOnce(u32) + Send + 'static>) -> Result<Pty> {
    let (keys_from, keys_to) = pipe()?;
    let (text_from, text_to) = pipe()?;
    let mut console: HPCON = 0;
    let hr = unsafe { CreatePseudoConsole(size(columns, lines), keys_from.0, text_to.0, 0, &mut console) };
    if hr < 0 {
        return Err(Error::from_raw_os_error(hr));
    }
    let pty = Pty { console };
    drop((keys_from, text_to)); // the console has its own
    let Hear { mut read, ended } = hear;
    // Before the program starts: the console waits for somebody who reads when it is closed again because of an error.
    // While one portion is read the next one is fetched already.
    let (fetched, portions) = sync_channel::<Vec<u8>>(1);
    std::thread::spawn(move || {
        let from = text_from;
        let mut buf = vec![0u8; PORTION];
        let mut n = 0;
        while unsafe { ReadFile(from.0, buf.as_mut_ptr(), buf.len() as u32, &mut n, null_mut()) } != 0 && n > 0 {
            if fetched.send(buf[..n as usize].to_vec()).is_err() {
                return;
            }
        }
    });
    std::thread::spawn(move || portions.iter().for_each(|p| p.chunks(BITE).for_each(&mut read)));
    let process = begin(console, command, folder)?;
    std::thread::spawn(move || {
        let to = keys_to;
        for bytes in typed {
            let mut rest = &bytes[..];
            while !rest.is_empty() {
                let mut n = 0;
                if unsafe { WriteFile(to.0, rest.as_ptr(), rest.len() as u32, &mut n, null_mut()) } == 0 {
                    return;
                }
                rest = &rest[n as usize..];
            }
        }
    });
    std::thread::spawn(move || {
        let process = process;
        let mut code = 0;
        unsafe {
            WaitForSingleObject(process.0, INFINITE);
            GetExitCodeProcess(process.0, &mut code);
        }
        ended(code);
    });
    Ok(pty)
}

fn begin(console: HPCON, command: &str, folder: Option<&Path>) -> Result<Owned> {
    unsafe {
        let mut len = 0;
        InitializeProcThreadAttributeList(null_mut(), 1, 0, &mut len);
        let mut list = vec![0usize; len.div_ceil(size_of::<usize>())];
        let mut info: STARTUPINFOEXW = std::mem::zeroed();
        info.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
        // With none given, it does not take those this program was started with.
        info.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
        info.lpAttributeList = list.as_mut_ptr().cast();
        check(InitializeProcThreadAttributeList(info.lpAttributeList, 1, 0, &mut len))?;
        check(UpdateProcThreadAttribute(info.lpAttributeList, 0, PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE as usize, console as *const _, size_of::<HPCON>(), null_mut(), null()))?;
        let mut command = w(command);
        let folder = folder.map(|f| w(&f.to_string_lossy()));
        let env = environment();
        let mut made: PROCESS_INFORMATION = std::mem::zeroed();
        let ok = CreateProcessW(
            null(), command.as_mut_ptr(), null(), null(), 0,
            EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT,
            env.as_ref().map_or(null(), |e| e.as_ptr().cast()),
            folder.as_ref().map_or(null(), |f| f.as_ptr()),
            &info.StartupInfo, &mut made,
        );
        let failed = check(ok);
        DeleteProcThreadAttributeList(info.lpAttributeList);
        failed?;
        CloseHandle(made.hThread);
        Ok(Owned(made.hProcess))
    }
}

/// Programs look there for how many colours there are, and for where they are.
const OURS: [(&str, &str); 2] = [("COLORTERM", "truecolor"), ("TERM_PROGRAM", "SmoothTerminal")];

/// The variables as they are now, not as they were when this program or the bar was started: something installed since
/// then is found. `None`: those of this program.
fn environment() -> Option<Vec<u16>> {
    unsafe {
        let mut token = null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return None;
        }
        let token = Owned(token);
        let mut block = null_mut();
        if CreateEnvironmentBlock(&mut block, token.0, 0) == 0 || block.is_null() {
            return None;
        }
        let p = block as *const u16;
        let mut end = 0;
        while *p.add(end) != 0 || *p.add(end + 1) != 0 {
            end += 1;
        }
        let all = with_ours(std::slice::from_raw_parts(p, end + 1));
        DestroyEnvironmentBlock(block);
        Some(all)
    }
}

/// `block`: every variable with a zero after it.
fn with_ours(block: &[u16]) -> Vec<u16> {
    let names = OURS.map(|(name, _)| format!("{name}="));
    let mut out = vec![];
    for one in block.split(|&c| c == 0).filter(|s| !s.is_empty()) {
        let text = String::from_utf16_lossy(&one[..one.len().min(40)]).to_ascii_uppercase();
        if !names.iter().any(|n| text.starts_with(n)) {
            out.extend(one);
            out.push(0);
        }
    }
    for (name, value) in OURS {
        out.extend(w(&format!("{name}={value}")));
    }
    out.push(0);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;
    use std::time::Duration;

    #[test]
    fn our_variables_are_there_once() {
        let block: Vec<u16> = "A=1\0ColorTerm=old\0Path=C:\\x\0".encode_utf16().collect();
        assert_eq!(String::from_utf16(&with_ours(&block)).unwrap(), "A=1\0Path=C:\\x\0COLORTERM=truecolor\0TERM_PROGRAM=SmoothTerminal\0\0");
    }

    #[test]
    fn a_program_is_heard_typed_to_and_ends() {
        let (type_, typed) = channel();
        let (say, said) = channel();
        let (end, over) = channel();
        let cmd = format!(r"{}\cmd.exe /d /q /k prompt $g", winrust_common::launch::system32_dir());
        let answers = type_.clone();
        let pty = start(&cmd, None, (80, 25), typed, Hear {
            read: move |b: &[u8]| {
                // the console asks who is there before it says anything
                if b.windows(3).any(|w| w == b"\x1b[c") { let _ = answers.send(b"\x1b[?6c".to_vec()); }
                let _ = say.send(b.to_vec());
            },
            ended: move |code| _ = end.send(code),
        }).unwrap();
        type_.send(b"echo %COLORTERM%_%OS%\r".to_vec()).unwrap();
        let mut all = String::new();
        while !all.contains("truecolor_Windows_NT") {
            all += &String::from_utf8_lossy(&said.recv_timeout(Duration::from_secs(10)).expect(&all));
        }
        type_.send(b"exit 7\r".to_vec()).unwrap();
        assert_eq!(over.recv_timeout(Duration::from_secs(10)), Ok(7));
        drop(pty);
    }

    #[test]
    fn what_is_not_there_is_an_error() {
        let (_type, typed) = channel();
        assert!(start("no-such-program-of-ours.exe", None, (80, 25), typed, Hear { read: |_: &[u8]| {}, ended: |_| {} }).is_err());
    }
}
