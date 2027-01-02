//! Files and text dragged onto the bar from other programs.
use crate::win::{push, Ev};
use smooth_platform::clipboard;
use smooth_platform::util::hwnd;
use std::cell::{Cell, RefCell};
use std::sync::atomic::Ordering::Relaxed;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Ole::*;
use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
use windows::Win32::System::DataExchange::RegisterClipboardFormatW;
use windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
use windows::Win32::UI::Shell::*;

#[implement(IDropTarget)]
struct Target {
    win: isize,
    /// Whether there is anything we can keep in what is being dragged.
    good: Cell<bool>,
    /// Whether it is a program or a shortcut.
    app: Cell<bool>,
    /// Draws the dragged picture under the pointer, as Explorer does.
    helper: Option<IDropTargetHelper>,
    source: RefCell<Option<IDataObject>>,
    picture: Cell<isize>,
}

fn format(cf: CLIPBOARD_FORMAT) -> FORMATETC {
    FORMATETC { cfFormat: cf.0, ptd: std::ptr::null_mut(), dwAspect: DVASPECT_CONTENT.0, lindex: -1, tymed: TYMED_HGLOBAL.0 as u32 }
}
fn files(d: &IDataObject) -> Vec<String> {
    unsafe {
        let Ok(mut m) = d.GetData(&format(CF_HDROP)) else { return vec![] };
        let v = if m.tymed == TYMED_HGLOBAL.0 as u32 { clipboard::dropped(HDROP(m.u.hGlobal.0)) } else { vec![] };
        ReleaseStgMedium(&mut m);
        v
    }
}
fn text(d: &IDataObject) -> Option<String> {
    unsafe {
        let mut m = d.GetData(&format(CF_UNICODETEXT)).ok()?;
        let s = if m.tymed == TYMED_HGLOBAL.0 as u32 { clipboard::text_in(m.u.hGlobal) } else { None };
        ReleaseStgMedium(&mut m);
        s
    }
}

/// The Shell publishes its drag-image HWND as a 32-bit value even on x64.
fn drag_window(source: &IDataObject) -> Option<isize> {
    use windows::Win32::UI::WindowsAndMessaging::IsWindow;
    unsafe {
        let kind = RegisterClipboardFormatW(w!("DragWindow"));
        if kind == 0 { return None; }
        let mut medium = source.GetData(&format(CLIPBOARD_FORMAT(kind as u16))).ok()?;
        let image = (|| {
            if medium.tymed != TYMED_HGLOBAL.0 as u32 { return None; }
            let mem = medium.u.hGlobal;
            if GlobalSize(mem) < size_of::<u32>() { return None; }
            let data = GlobalLock(mem).cast::<u32>();
            if data.is_null() { return None; }
            let handle = data.read_unaligned() as isize;
            let _ = GlobalUnlock(mem);
            (IsWindow(Some(hwnd(handle))).as_bool() && smooth_platform::wins::class_of(handle) == "SysDragImage").then_some(handle)
        })();
        ReleaseStgMedium(&mut medium);
        image
    }
}

impl Target {
    fn raise_picture(&self) {
        let mut image = self.picture.get();
        if image == 0 {
            image = self.source.borrow().as_ref().and_then(drag_window).unwrap_or(0);
            self.picture.set(image);
        }
        if image != 0 { crate::win::raise(image); }
    }

    fn clear_picture(&self) {
        self.picture.set(0);
        self.source.replace(None);
    }
    fn effect(&self) -> DROPEFFECT {
        if self.good.get() {
            DROPEFFECT_COPY
        } else {
            DROPEFFECT_NONE
        }
    }
}
impl IDropTarget_Impl for Target_Impl {
    fn DragEnter(&self, d: Ref<IDataObject>, _: MODIFIERKEYS_FLAGS, pt: &POINTL, out: *mut DROPEFFECT) -> Result<()> {
        unsafe {
            let ok = !crate::take::OURS.load(Relaxed) && d.as_ref().is_some_and(|d| [CF_HDROP, CF_UNICODETEXT].iter().any(|f| d.QueryGetData(&format(*f)).is_ok()));
            self.good.set(ok);
            self.app.set(ok && d.as_ref().is_some_and(|d| files(d).iter().any(|f| smooth_platform::apps::may_start(f))));
            self.clear_picture();
            if ok { self.source.replace(d.as_ref().cloned()); }
            *out = self.effect();
            if let (Some(h), Some(d)) = (&self.helper, d.as_ref()) {
                let _ = h.DragEnter(hwnd(self.win), d, &POINT { x: pt.x, y: pt.y }, self.effect());
            }
        }
        if self.good.get() {
            self.raise_picture();
            push(Ev::Drag(self.win, Some((pt.x, pt.y)), self.app.get()));
        }
        Ok(())
    }
    fn DragOver(&self, _: MODIFIERKEYS_FLAGS, pt: &POINTL, out: *mut DROPEFFECT) -> Result<()> {
        unsafe {
            *out = self.effect();
            if let Some(h) = &self.helper {
                let _ = h.DragOver(&POINT { x: pt.x, y: pt.y }, self.effect());
            }
        }
        if self.good.get() {
            self.raise_picture();
            push(Ev::Drag(self.win, Some((pt.x, pt.y)), self.app.get()));
        }
        Ok(())
    }
    fn DragLeave(&self) -> Result<()> {
        self.clear_picture();
        if let Some(h) = &self.helper {
            unsafe {
                let _ = h.DragLeave();
            }
        }
        if self.good.get() {
            push(Ev::Drag(self.win, None, false));
        }
        Ok(())
    }
    fn Drop(&self, d: Ref<IDataObject>, _: MODIFIERKEYS_FLAGS, pt: &POINTL, out: *mut DROPEFFECT) -> Result<()> {
        self.clear_picture();
        unsafe { *out = self.effect() };
        if let Some(d) = d.as_ref().filter(|_| self.good.get()) {
            if let Some(h) = &self.helper {
                unsafe {
                    let _ = h.Drop(d, &POINT { x: pt.x, y: pt.y }, self.effect());
                }
            }
            let f = files(d);
            let t = if f.is_empty() { text(d) } else { None };
            push(Ev::Drop(self.win, f, t));
        }
        Ok(())
    }
}

/// Let things be dropped on a window.
pub fn accept(win: isize) {
    unsafe {
        let helper = CoCreateInstance(&CLSID_DragDropHelper, None, CLSCTX_INPROC_SERVER).ok();
        let t: IDropTarget = Target { win, good: Cell::new(false), app: Cell::new(false), helper, source: RefCell::new(None), picture: Cell::new(0) }.into();
        let _ = RegisterDragDrop(hwnd(win), &t);
    }
}
pub fn refuse(win: isize) {
    unsafe {
        let _ = RevokeDragDrop(hwnd(win));
    }
}
