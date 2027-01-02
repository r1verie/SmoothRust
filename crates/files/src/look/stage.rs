//! What is seen of the card: the same glass as the bar, on a window over the whole screen that lets every click through.
//! The compositor of Windows moves it. It is made when a card opens, and goes with it.
use super::*;
use smooth_compose::{Align, Bitmap, Gfx, Glass, GlassStyle, Layer, Shape, TextStyle, glass::{Backdrop, Cast}};
use smooth_motion::Motion;
use smooth_shapes::color::{Color, Palette};
use std::rc::Rc;
use windows::{UI::Composition::{ContainerVisual, Desktop::DesktopWindowTarget}, core::{Interface, Result}, Win32::System::WinRT::{Composition::ICompositorDesktopInterop, CreateDispatcherQueueController, DQTAT_COM_STA, DQTYPE_THREAD_CURRENT, DispatcherQueueOptions}};
use windows_numerics::Vector3;

const ROUND: f32 = 16.0;
const NAME: f32 = 16.0;
const TEXT: f32 = 12.0;

struct Window(HWND);
impl Drop for Window { fn drop(&mut self) { unsafe { DestroyWindow(self.0); } } }

pub struct Stage {
    glass: Glass,
    holder: ContainerVisual,
    card: Layer,
    keys: Layer,
    pic: RefCell<Option<Rc<Bitmap>>>,
    pal: Palette,
    motion: Motion,
    gfx: Rc<Gfx>,
    _style: GlassStyle,
    _target: DesktopWindowTarget,
    _win: Window, // last: what is on it goes first
    pub scale: f32,
    pub origin: (i32, i32),
}

fn queue() {
    thread_local! { static QUEUE: Cell<bool> = const { Cell::new(false) }; }
    if !QUEUE.replace(true) {
        let how = DispatcherQueueOptions { dwSize: size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_STA };
        // for as long as the thread
        std::mem::forget(unsafe { CreateDispatcherQueueController(how) });
    }
}

// Reuse the graphics device between consecutive previews. Never cache the
// window, composition target, file bitmap or document.
thread_local! {
    static RECENT: RefCell<Option<Rc<Gfx>>> = const { RefCell::new(None) };
    static RELEASE: Cell<usize> = const { Cell::new(0) };
}
unsafe extern "system" fn release_device(_: HWND,_: u32,id:usize,_:u32) {
    if RELEASE.get()==id {
        unsafe { KillTimer(ptr::null_mut(),id); }
        RELEASE.set(0);
        RECENT.take();
    }
}
impl Drop for Stage {
    fn drop(&mut self) {
        unsafe {
            let old=RELEASE.replace(0);
            if old!=0 { KillTimer(ptr::null_mut(),old); }
            let id=SetTimer(ptr::null_mut(),0,6000,Some(release_device));
            RELEASE.set(id);
            if id!=0 {RECENT.set(Some(self.gfx.clone()));}
        }
    }
}

impl Stage {
    pub fn new(root: HWND, desk: bool, m: RECT) -> Result<Self> {
        queue();
        let (mw, mh) = (m.right - m.left, m.bottom - m.top);
        let win = unsafe {
            let (inst, class) = (GetModuleHandleW(ptr::null()), w("RxLookGlass"));
            RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(DefWindowProcW), hInstance: inst, lpszClassName: class.as_ptr(), ..std::mem::zeroed() });
            let ex = WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT | WS_EX_LAYERED | if desk { WS_EX_TOPMOST } else { 0 };
            let h = CreateWindowExW(ex, class.as_ptr(), ptr::null(), WS_POPUP, m.left, m.top, mw, mh, root, ptr::null_mut(), inst, ptr::null());
            SetLayeredWindowAttributes(h, 0, 255, LWA_ALPHA);
            // It covers the screen, but is no program in full screen.
            SetPropW(h, w("NonRudeHWND").as_ptr(), 1 as _);
            let on = 1i32;
            DwmSetWindowAttribute(h, 17, &on as *const _ as _, 4); // the blur of what is behind it
            DwmSetWindowAttribute(h, 12, &on as *const _ as _, 4);
            Window(h)
        };
        let look = winrust_common::home::look();
        let light = winrust_common::style::style().light();
        let a = ui::pal().accent;
        let byte = |i: u32| (a >> (i * 8) & 255) as f32 / 255.0;
        let pal = Palette::new(!light, Color { r: byte(0), g: byte(1), b: byte(2), a: 1.0 }, look.map_or(0.62, |l| l.tint));
        let scale = ui::scale();
        let gfx = if let Some(gfx)=RECENT.take() {
            gfx.recover();
            gfx
        } else { Gfx::new()? };
        let c = &gfx.compositor;
        let target = unsafe { c.cast::<ICompositorDesktopInterop>()?.CreateDesktopWindowTarget(windows::Win32::Foundation::HWND(win.0 as _), false)? };
        let all = c.CreateContainerVisual()?;
        target.SetRoot(&all)?;
        let style = GlassStyle::new(&gfx, if look.is_none_or(|l| l.glass) { Backdrop::Live } else { Backdrop::Solid }, scale, if light { 0.25 } else { 0.45 }, Default::default())?;
        let glass = Glass::new(&gfx, (mw as f32, mh as f32))?;
        glass.cast(Cast::Panel, 1.0);
        glass.style(&style, &pal, std::time::Duration::ZERO)?;
        glass.set_anchor(0.5, 0.5)?;
        all.Children()?.InsertAtTop(&glass.root)?;
        let holder = c.CreateContainerVisual()?;
        glass.content.Children()?.InsertAtTop(&holder)?;
        let (card, keys) = (gfx.layer()?, gfx.layer()?);
        holder.Children()?.InsertAtTop(&card.visual)?;
        holder.Children()?.InsertAtTop(&keys.visual)?;
        unsafe { ShowWindow(win.0, SW_SHOWNOACTIVATE); }
        let motion = Motion { reduced: !winrust_common::motion::enabled(), ..Default::default() };
        Ok(Self { glass, holder, card, keys, pic: RefCell::new(None), pal, motion, gfx, _style: style, _target: target, _win: win, scale, origin: (m.left, m.top) })
    }
    pub fn name_height(&self, s: &str, wide: f32) -> f32 { self.gfx.shared.measure(s, NAME, 400, Some(wide)).1.min(66.0).ceil() }
    /// In one line, with a little to spare, so that it is not broken after all.
    pub fn name_width(&self, s: &str) -> f32 { self.gfx.shared.measure(s, NAME, 400, None).0.ceil() + 2.0 }
    pub fn width(&self, s: &str) -> f32 { self.gfx.shared.measure(s, TEXT, 400, None).0.ceil() }
    pub fn picture(&self, p: Option<Pic>) {
        self.pic.replace(p.map(|p| Bitmap::from_words(p.w as u32, p.h as u32, p.bits)));
    }
    fn form(&self, r: Rect) -> Shape { Shape { rect: r, radius: (ROUND * self.scale).round() } }
    /// `from`: it comes out of there; else it changes from the card before.
    pub fn show(&self, r: Rect, all: Rect, from: Option<(f32, f32)>) {
        let _ = self.glass.pin(&self.holder, (all.w * self.scale).round(), (all.h * self.scale).round());
        let _ = self.glass.move_to(self.form(r), if from.is_some() { None } else { self.motion.follow() });
        if let Some(from) = from {
            let _ = self.glass.pop_in(from, self.motion.popover());
            let _ = self.glass.wake(true);
        }
    }
    pub fn put(&self, r: Rect) { let _ = self.glass.move_to(self.form(r), None); }
    /// How long that takes, in milliseconds.
    pub fn leave(&self) -> u32 {
        let t = self.motion.content_out().max(self.motion.popover() * 3 / 4);
        let _ = self.glass.pop_out(t);
        t.as_millis() as u32
    }
    pub fn card(&self, l: &Lay, f: &Loaded, hot: Option<Part>) {
        let c = &self.pal;
        let _ = self.card.paint(l.all.w, l.all.h, self.scale, |p| {
            let style = |size, color, align| TextStyle { size, weight: 400, align, color, wrap: false };
            if hot == Some(Part::Close) { p.fill(l.close, 12.0, c.track); }
            p.cross(l.close.cx(), l.close.cy(), 4.0, 1.2, if hot == Some(Part::Close) { c.text } else { c.dim });
            p.fill(l.open, 12.0, if hot == Some(Part::Open) { c.raised } else { c.track });
            p.text(&open_text(f.app.as_deref()), l.open.inset(10.0, 0.0), style(TEXT, c.text, Align::Center));
            if let Some(b) = &*self.pic.borrow() { p.image(b, l.pic, if f.own { 8.0 } else { 0.0 }, 1.0); }
            if l.text.w <= 0.0 { return; }
            p.text(&f.name, rect(l.text.x, l.text.y, l.text.w, l.name_h), TextStyle { wrap: true, ..style(NAME, c.text, Align::Left) });
            for (i, s) in f.lines.iter().enumerate() {
                p.text(s, rect(l.text.x, l.text.y + l.name_h + 6.0 + LINE * i as f32, l.text.w, LINE), style(TEXT, c.dim, Align::Left));
            }
        });
    }
    pub fn no_controls(&self) { let _ = self.keys.visual.SetIsVisible(false); }
    pub fn controls(&self, l: &Lay, sign: f32, part: f32, long: f64, hot: Option<Part>) {
        let c = &self.pal;
        let v = &self.keys.visual;
        let (x, y) = (l.play.x, l.play.y);
        let _ = v.SetIsVisible(true);
        let _ = v.SetOffset(Vector3 { X: (x * self.scale).round(), Y: (y * self.scale).round(), Z: 0.0 });
        let _ = self.keys.paint(l.bar.right() - x + 8.0, l.times.bottom() - y, self.scale, |p| {
            let k = l.play.offset(-x, -y);
            // no plate under it, only the sign itself
            let big = if hot == Some(Part::Play) { 1.0 } else { 0.0 };
            // Two bars that become the halves of a triangle. The rim of 1 makes their corners round.
            let bars = [[(-3.5, -5.0), (-2.0, -5.0), (-2.0, 5.0), (-3.5, 5.0)], [(2.0, -5.0), (3.5, -5.0), (3.5, 5.0), (2.0, 5.0)]];
            let play = [[(-3.0, -4.8), (0.8, -2.4), (0.8, 2.4), (-3.0, 4.8)], [(0.8, -2.4), (4.6, 0.0), (4.6, 0.0), (0.8, 2.4)]];
            let s = 1.0 + big * 0.1;
            for (a, b) in bars.iter().zip(&play) {
                let q: Vec<_> = a.iter().zip(b).map(|(a, b): (&(f32, f32), &(f32, f32))| (k.cx() + (a.0 + (b.0 - a.0) * sign) * s, k.cy() + (a.1 + (b.1 - a.1) * sign) * s)).collect();
                p.polygon(&q, 1.0, c.text);
            }
            let b = l.bar.offset(-x, -y);
            let line = rect(b.x, b.cy() - 1.5, b.w, 3.0);
            p.fill(line, 1.5, c.track);
            p.fill(rect(line.x, line.y, line.w * part, 3.0), 1.5, c.text);
            let r = if hot == Some(Part::Bar) { 5.0 } else { 4.0 };
            p.circle((b.x + b.w * part).clamp(b.x + r, b.right() - r), b.cy(), r, c.text);
            let t = l.times.offset(-x, -y);
            let style = |align| TextStyle { size: 11.0, weight: 400, align, color: c.dim, wrap: false };
            p.text(&clock(part as f64 * long), t, style(Align::Left));
            if long > 0.0 { p.text(&clock(long), t, style(Align::Right)); }
        });
        let _ = self.glass.renew(std::time::Duration::from_millis(60));
    }
}
