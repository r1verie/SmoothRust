//! The mouse and the keyboard.
use crate::acts::At;
use crate::app::{App, Tick};
use crate::peek::Peek;
use crate::overlay::{Cargo, Panel, Side, Slot};
use crate::state::*;
use crate::surface::{DragIcon, Place, Poke};
use crate::ui::{Role, Spot};
use crate::uia::Ask;
use crate::views::topic;
use crate::win::{self, Button, Ev};
use smooth_core::config::{Bar, Island, Shadow};
use smooth_core::edit::{Move, TextBox};
use smooth_core::i18n::tr;
use smooth_core::config::move_key;
use smooth_core::layout::{drop_index, move_item};
use smooth_core::start::{Drag, Target, Tile};
use smooth_core::{rect, Rect};
use smooth_platform::{audio, clipboard, keys, taskbar, util, wins};
use std::sync::atomic::Ordering::Relaxed;
use std::time::{Duration, Instant};
use windows::Win32::UI::Input::KeyboardAndMouse::*;

/// What the held mouse button is doing. Screens are given by their input window.
pub enum Grab {
    None,
    /// Pressed on a place; it counts when released on the same one.
    Press {
        win: isize,
        slot: Slot,
        place: Place,
        label: String,
        button: Button,
        x: f32,
        y: f32,
        drag: Option<String>,
        /// The pin of Start that it is, or an app from its list or from what was found. Then it is no pin.
        pin: Option<Tile>,
        app: bool,
        take: Option<u64>,
    },
    /// The slider and its box, and whether it is one of the thick ones.
    Slide(Slide, Rect, bool),
    Settings(f32, f32),
    /// A field, and whether the pointer selects letters in it: after a double click the word stays selected.
    Text(Field, Slot, bool),
    /// A pin of Start, and its picture on the pointer.
    Start {
        win: isize,
        slot: Slot,
        icon: Option<DragIcon>,
        tile: Tile,
    },
    /// An app being moved along the bar.
    App(String, isize),
    /// An icon of the tray being moved, on the bar or in the list.
    Tray(String, isize, Slot),
    /// How far from its middle it was taken.
    Island(Island, f32),
    /// A window hanging on the pointer by its picture.
    Window,
}

/// As long as the pill shows a volume, and a little more.
pub const WHEELED: Duration = Duration::from_millis(1800);
/// Pointer travel that turns a click into a drag.
const APP_DRAG: f32 = 5.0;
/// How long an app rests on another one before the folder of the two shows.
const GROUP_DELAY: u64 = 220;
const ISLAND_DRAG: f32 = 9.0;
const TAKE_DRAG: f32 = 6.0;
/// A click on a preview may be a hurried one.
const WINDOW_DRAG: f32 = 14.0;
/// How far one notch of the wheel scrolls.
const NOTCH: f32 = 92.0;

impl App {
    fn index(&self, win: isize) -> Option<usize> {
        self.screens.iter().position(|s| s.input == win)
    }

    pub fn input(&mut self, e: Ev) {
        match e {
            Ev::Move(h, x, y) => self.moved(h, x, y),
            Ev::Leave(h) => {
                // Automatic checks only pretend to have a pointer, so Windows says it is not here.
                if matches!(self.grab, Grab::None) && !self.run.hands_off {
                    if let Some(n) = self.index(h) {
                        self.point(n, None);
                    }
                }
            }
            Ev::Press(h, b, x, y) => self.press(h, b, x, y),
            Ev::Release(h, b, x, y) => self.release(h, b, x, y),
            // Letting go ourselves also reports this, perhaps after the next press.
            Ev::Lost if !win::captured() => self.let_go(),
            Ev::Wheel(h, d, x, y) => self.wheel(h, d, x, y),
            Ev::Pan(h, by, x, y) => self.pan(h, by, x, y),
            Ev::Key(k) => self.key_down(k),
            Ev::Char(c) => self.typed(c),
            Ev::Ime(ime) => self.ime(ime),
            _ => {}
        }
    }

    // The mouse.

    /// The pointer moved on screen `n`; if the bar is away, see whether it is being called.
    fn at_the_edge(&mut self, n: usize) {
        // What is full screen has the edge to itself: a video has buttons there, and in a game the
        // pointer goes anywhere without being seen.
        if self.game || self.off() || self.screens[n].side == Side::Here || self.waiting(Tick::Reveal) || self.covered.contains(&self.screens[n].m.id) {
            return;
        }
        // While the bar is away, a panel in the middle of the screen hears the pointer too.
        if !self.at_edge(&self.screens[n]) {
            return;
        }
        let along = self.screens[n].along(self.last.0, self.last.1);
        self.screens[n].touched(self.motion, along);
        self.after(Tick::Reveal, 30);
    }
    fn moved(&mut self, h: isize, sx: i32, sy: i32) {
        let Some(n) = self.index(h) else { return };
        let pos = (sx, sy);
        self.last = pos;
        if self.switch_cursor.is_some() && pointer_moved(&mut self.switch_cursor, pos) && matches!(self.hover, Some((_, Slot::Sheet, _))) {
            // Re-evaluate hover if a synthetic move already cached the spot under the still cursor.
            self.hover = None;
        }
        if matches!(self.grab, Grab::Window) {
            return self.haul();
        }
        self.at_the_edge(n);
        let (x, y) = self.screens[n].desktop_point(sx, sy);
        let edge = self.screens[n].edge;
        let along = edge.turn((x, y)).0;
        match &self.grab {
            Grab::Settings(dx, dy) => {
                self.shown.settings_pos = Some((x - dx, y - dy));
                self.dirty |= topic::POSITION;
            }
            Grab::None => {
                self.point(n, Some((x, y)));
                self.point_clip();
            }
            Grab::Press { slot, place, x: px, y: py, take: Some(id), button: Button::Left, .. } => {
                if (x - px).hypot(y - py) > TAKE_DRAG {
                    let (id, slot, place, scale) = (*id, *slot, *place, self.screens[n].scale);
                    self.grab = Grab::None;
                    self.squeeze(n, slot, false);
                    self.feel(n, slot, place, None);
                    self.point(n, None);
                    self.take_out(id, scale);
                }
            }
            Grab::Press { win, slot, place, x: px, y: py, pin: Some(pin), app, button: Button::Left, .. } => {
                if *win == h && (x - px).hypot(y - py) > APP_DRAG {
                    let (slot, place, pin, app) = (*slot, *place, pin.clone(), *app);
                    self.hide_tip();
                    self.feel(n, slot, place, None);
                    let icon = self.screens[n].with(&self.st, self.motion, slot, |cx, s| s.page.drag_icon(cx, &pin)).and_then(Result::ok);
                    self.point(n, None);
                    self.st.pin_drag = if app { None } else { Drag::new(&self.st.start_pins(), self.st.start_folder, &pin) };
                    self.grab = Grab::Start { win: h, slot, icon, tile: pin };
                    self.dirty |= topic::SEARCH;
                    self.drag_pin(n, x, y);
                }
            }
            Grab::Press { slot, place, x: px, y: py, drag, button, .. } => {
                let far = (x - px).hypot(y - py);
                if *button != Button::Left {
                    return;
                }
                match (slot, drag.clone()) {
                    // On the bar an icon goes along it, and across it the island is meant.
                    (_, Some(key)) if far > APP_DRAG && matches!(self.screens[n].spot(*slot, *place), Some((Spot { act: Act::Tray(_), .. }, _)) if !self.is_island(n, *slot) || edge.turn((x - px, y - py)).0.abs() >= edge.turn((x - px, y - py)).1.abs()) => {
                        let (slot, place) = (*slot, *place);
                        self.hide_tip();
                        self.feel(n, slot, place, None);
                        self.squeeze(n, slot, false);
                        self.unlight(n, slot);
                        let _ = self.screens[n].with(&self.st, self.motion, slot, |_, s| {
                            let key = format!("tray@{key}");
                            let up = s.page.lift(&key);
                            s.page.held = Some(key);
                            up
                        });
                        self.grab = Grab::Tray(key, h, slot);
                        self.drag_tray(n, x, y);
                    }
                    (Slot::Bar(Island::Apps), Some(key)) if far > APP_DRAG && edge.turn((x - px, y - py)).0.abs() >= edge.turn((x - px, y - py)).1.abs() => {
                        let place = *place;
                        self.hide_tip();
                        self.feel(n, Slot::Bar(Island::Apps), place, None);
                        self.unlight(n, Slot::Bar(Island::Apps));
                        self.grab = Grab::App(key, h);
                        self.drag_app(n, along);
                    }
                    (Slot::Bar(i), _) if far > ISLAND_DRAG && self.shown.panel.is_none() && !self.st.cfg.bar.locked => {
                        let (i, place, from) = (*i, *place, (*px, *py));
                        self.hide_tip();
                        self.squeeze(n, Slot::Bar(i), false);
                        self.feel(n, Slot::Bar(i), place, None);
                        let off = self.off_middle(n, i, from);
                        self.grab = Grab::Island(i, off);
                        self.drag_island(n, i, along - off);
                    }
                    (Slot::Pop, None) if far > WINDOW_DRAG && matches!(self.panel(), Some(What::Windows(_))) => {
                        let (place, px, py) = (*place, *px, *py);
                        let Some((Act::Window(win), r)) = self.screens[n].spot(Slot::Pop, place).map(|(s, r)| (s.act.clone(), r)) else { return };
                        let home = self.screens[n].nest().unwrap_or_default();
                        self.feel(n, Slot::Pop, place, None);
                        self.close(false);
                        self.point(n, None);
                        // An earlier press does not count.
                        util::pressed(VK_ESCAPE);
                        self.grab = Grab::Window;
                        self.shown.cargo = Some(Cargo { win, at: self.last, grip: (px - r.x, py - r.y), home, to: None });
                        self.haul();
                    }
                    _ => {}
                }
            }
            Grab::Slide(s, r, thick) => {
                let (s, r, thick) = (s.clone(), *r, *thick);
                self.slide(&s, r, thick, x);
            }
            Grab::Text(f, slot, letters) => {
                let (f, slot) = (*f, *slot);
                if *letters {
                    self.place_caret(n, slot, f, x, true);
                }
            }
            Grab::Start { .. } => self.drag_pin(n, x, y),
            Grab::App(..) => self.drag_app(n, along),
            Grab::Tray(..) => self.drag_tray(n, x, y),
            Grab::Island(i, off) => {
                let (i, off) = (*i, *off);
                self.drag_island(n, i, along - off);
            }
            Grab::Window => {}
        }
    }

    /// The window on the pointer follows it, and where it would go is marked.
    pub fn haul(&mut self) {
        let Some(mut c) = self.shown.cargo else { return };
        // The keyboard belongs to another program, so nobody tells us about its keys.
        self.later(Tick::Haul, 60);
        if util::pressed(VK_ESCAPE) || !wins::exists(c.win) {
            win::capture(None);
            return self.let_go();
        }
        c.at = self.last;
        let (x, y) = c.at;
        let glass = |s: &crate::overlay::Overlay| {
            let (x, y) = s.point(x - s.m.x, y - s.m.y);
            s.hit(&self.st, x, y).is_some()
        };
        let back = c.home.contains(x as f32, y as f32) || self.screens.iter().any(glass);
        c.to = if back { None } else { wins::landing(c.win, x, y) };
        self.shown.cargo = Some(c);
        if self.dirty == 0 {
            // Nothing else has changed, so there is no need to look at everything.
            self.aside();
            for s in &mut self.screens {
                if s.haul(&self.st, self.motion, Some(&c), 0).is_err() {
                    self.dirty |= topic::VIEW;
                }
            }
        }
    }
    fn drop_window(&mut self) {
        self.dirty |= topic::VIEW;
        let Some((win, to)) = self.shown.cargo.take().and_then(|c| Some((c.win, c.to?))) else { return };
        if wins::move_to(win, &to) {
            if !self.run.hands_off {
                wins::front(win);
            }
            self.after(Tick::Windows, 200);
        } else {
            self.say(tr("This window stays where it is"), tr("It runs as administrator, so Windows does not let others move it."));
        }
    }

    /// A folder of Start is open over it.
    pub fn in_folder(&self) -> bool {
        self.st.start_folder.is_some() && self.panel() == Some(&What::Start)
    }
    /// A menu, or an open folder, comes before all that is under it.
    fn reachable(&self, slot: Slot) -> bool {
        if self.shown.menu.is_some() {
            slot == Slot::Menu
        } else {
            !self.in_folder() || slot == Slot::Sheet
        }
    }
    /// The pointer is at a point of screen `n`, or has left it.
    pub fn point(&mut self, n: usize, at: Option<(f32, f32)>) {
        let win = self.screens[n].input;
        let hit = at.and_then(|(x, y)| self.screens[n].hit(&self.st, x, y)).filter(|(s, _)| self.reachable(*s)).map(|(s, p)| (win, s, p));
        self.pointer = at.map(|(x, y)| (win, x, y));
        let apps = at.filter(|(x, y)| matches!(hit, Some((_, Slot::Bar(Island::Apps), _))) && self.screens[n].on_apps(&self.st, *x, *y));
        let over = std::mem::replace(&mut self.over_apps, apps.map(|_| win));
        if let Some(k) = over.filter(|w| Some(*w) != self.over_apps).and_then(|w| self.index(w)) {
            self.screens[k].magnify(None, self.motion);
        }
        match apps {
            Some(at) if over == Some(win) => self.screens[n].lens_to(at),
            Some(at) => self.screens[n].magnify(Some(at), self.motion),
            None => {}
        }
        if hit == self.hover {
            return;
        }
        let was = std::mem::replace(&mut self.hover, hit);
        // Another surface than before: that one loses its highlight.
        if let Some((w, slot, _)) = was.filter(|w| hit.is_none_or(|h| (h.0, h.1) != (w.0, w.1))) {
            if let Some(k) = self.index(w) {
                let _ = self.screens[k].with(&self.st, self.motion, slot, |cx, s| s.page.hover(cx, None));
            }
        }
        if let Some((_, slot, place)) = hit {
            let _ = self.screens[n].with(&self.st, self.motion, slot, |cx, s| s.page.hover(cx, place));
        }
        let spot = hit.and_then(|(_, s, p)| self.screens[n].spot(s, p?)).map(|(s, _)| s.clone());
        win::text_cursor(spot.as_ref().is_some_and(|s| s.role == Role::Field));
        // Pointing chooses in the switcher only after the cursor has moved.
        if let (Some(What::Switcher), Some(Act::Window(w) | Act::CloseWindow(w))) = (self.panel(), spot.as_ref().map(|s| &s.act)) {
            if self.switch_cursor.is_none() {
                if let Some(i) = self.st.switch.iter().position(|x| x == w).filter(|i| *i != self.st.selected) {
                    self.st.selected = i;
                    self.dirty |= topic::VIEW;
                }
            }
        }
        self.previews(hit, spot.map(|s| (s.act, s.tip)));
    }

    /// After a repaint the button under the pointer may have moved, or gone: the highlight
    /// goes to what is there now.
    pub fn rehover(&mut self) {
        let Some((win, x, y)) = self.pointer.filter(|_| matches!(self.grab, Grab::None)) else { return };
        let Some(n) = self.index(win) else { return };
        let hit = self.screens[n].hit(&self.st, x, y).map(|(s, p)| (win, s, p));
        if hit != self.hover {
            return self.point(n, Some((x, y)));
        }
        if let Some((_, slot, place)) = hit {
            let _ = self.screens[n].with(&self.st, self.motion, slot, |cx, s| s.page.hover(cx, place));
        }
    }

    /// Tooltips, and pictures of an app's windows when pointing at it.
    /// The window whose preview the pointer is on.
    pub fn pointed(&self) -> Option<isize> {
        let (win, slot, place) = self.hover.filter(|h| h.1 == Slot::Pop)?;
        let on = self.st.cfg.bar.peek && matches!(self.panel(), Some(What::Windows(_)));
        match self.screens[self.index(win)?].spot(slot, place?).filter(|_| on)?.0.act {
            Act::Window(h) => Some(h),
            _ => None,
        }
    }
    /// Show a window as it is, without the others, or all as they were.
    pub fn peek(&mut self, h: Option<isize>) {
        self.cancel(Tick::Peek);
        if self.peeking.as_ref().map(|p| p.window) == h {
            return;
        }
        let time = self.motion.content_in();
        if let Some(mut p) = self.peeking.take() {
            p.leave(time);
            self.peeked.push(p);
            self.later(Tick::Peeked, time.as_millis() as u64 + 30);
        }
        let over = self.shown.panel.as_ref().and_then(|p| self.screen(p.monitor)).map(|s| s.lowest());
        self.peeking = h.zip(over).and_then(|(h, over)| Peek::new(h, over, time));
    }
    fn previews(&mut self, hit: Option<(isize, Slot, Option<Place>)>, spot: Option<(Act, Option<String>)>) {
        self.hide_tip();
        match self.pointed() {
            // From one to the next without waiting.
            Some(h) if self.peeking.is_some() => self.peek(Some(h)),
            Some(_) => self.after(Tick::Peek, 350),
            None => self.peek(None),
        }
        // Whoever has just called the bar is still looking for something, not pointing at it.
        let calling = self.revealed.is_some() && self.screens.iter().any(|s| self.at_edge(s));
        let rest = if calling { 1000 } else { 450 };
        let windows = match &spot {
            Some((Act::App(id), _)) if self.st.cfg.bar.previews && matches!(hit, Some((_, Slot::Bar(_), _))) => self.st.tasks.iter().find(|t| t.id == *id).filter(|t| !t.windows.is_empty()).map(|t| t.id.clone()),
            _ => None,
        };
        if self.soft {
            let over_it = matches!(hit, Some((_, s, _)) if s == Slot::Pop || matches!(s, Slot::Bar(i) if self.panel().and_then(|p| crate::overlay::panel_owner(&self.st, p)) == Some(i)));
            match (&windows, self.panel()) {
                (Some(a), Some(What::Windows(b))) if a == b => self.cancel(Tick::Unhover),
                // From one app to the next without waiting.
                (Some(_), Some(What::Windows(_))) => {
                    self.cancel(Tick::Unhover);
                    self.after(Tick::Tip, 60);
                }
                _ if over_it => self.cancel(Tick::Unhover),
                _ => self.after(Tick::Unhover, 260),
            }
            if windows.is_none() && spot.as_ref().is_some_and(|s| s.1.is_some()) {
                self.after(Tick::Tip, rest);
            }
        } else if self.shown.panel.is_none() && matches!(spot, Some((Act::Open(What::Shot), _))) {
            // Long enough for a pointer that only passes by.
            self.after(Tick::Tip, 140);
        } else if windows.is_some() && self.shown.panel.is_none() || (windows.is_none() || self.panel() == Some(&What::Start)) && spot.is_some_and(|s| s.1.is_some()) {
            self.after(Tick::Tip, rest);
        }
    }
    fn hide_tip(&mut self) {
        self.cancel(Tick::Tip);
        if self.shown.tip.take().is_some() {
            self.dirty |= topic::VIEW;
        }
    }
    /// The pointer has rested on something long enough.
    pub fn show_tip(&mut self) {
        let Some((win, slot, Some(place))) = self.hover else { return };
        let Some(n) = self.index(win) else { return };
        if !matches!(self.grab, Grab::None) || self.shown.menu.is_some() {
            return;
        }
        let Some((s, r)) = self.screens[n].spot(slot, place).map(|(s, r)| (s.clone(), r)) else { return };
        let mon = self.screens[n].m.id;
        if let (Act::App(id), Slot::Bar(_)) = (&s.act, slot) {
            // Over Start only the name: the pictures would take its place.
            if self.st.cfg.bar.previews && self.panel() != Some(&What::Start) && self.st.tasks.iter().any(|t| t.id == *id && !t.windows.is_empty()) {
                if self.soft || self.shown.panel.is_none() {
                    self.open_soft(What::Windows(id.clone()), mon, r);
                }
                return;
            }
        }
        if matches!(s.act, Act::Open(What::Shot)) && self.shown.panel.is_none() {
            return self.open_soft(What::Shot, mon, r);
        }
        if let Some(t) = s.tip.filter(|t| !t.is_empty()) {
            if self.soft {
                self.close(false);
            }
            self.shown.tip = Some(Panel { what: What::Tip(t), monitor: mon, from: r });
            self.dirty |= topic::VIEW;
        }
    }

    fn press(&mut self, h: isize, button: Button, sx: i32, sy: i32) {
        let Some(n) = self.index(h) else { return };
        if matches!(self.grab, Grab::Window) {
            // Any other button means "never mind".
            win::capture(None);
            return self.let_go();
        }
        let (x, y) = self.screens[n].desktop_point(sx, sy);
        self.point(n, Some((x, y)));
        self.hide_tip();
        self.show_focus(None);
        let hit = self.screens[n].hit(&self.st, x, y);
        if self.shown.menu.is_some() && !matches!(hit, Some((Slot::Menu, _))) {
            self.close_menu();
            // The menu was in the way of whatever is under it: this click only closed it.
            return;
        }
        // A click beside a folder closes only that, and starts nothing behind it.
        if self.in_folder() && !matches!(hit, Some((Slot::Sheet | Slot::Menu, _))) {
            return self.show_folder(None);
        }
        let Some((slot, place)) = hit else { return };
        // Whatever else is clicked, the name of the folder is done.
        if self.st.field == Some(Field::FolderName) && !place.and_then(|p| self.screens[n].spot(slot, p)).is_some_and(|(s, _)| matches!(s.act, Act::Field(Field::FolderName))) {
            self.set_field(None);
        }
        if slot == Slot::Sheet && place.is_none() && button == Button::Left
            && matches!(self.panel(), Some(What::Settings(_)))
        {
            if let Some(s) = self.screens[n].surface(slot).filter(|s| y - s.rect.y < 60.0) {
                self.grab = Grab::Settings(x - s.rect.x, y - s.rect.y);
                win::capture(Some(h));
                return;
            }
        }
        let Some((spot, r)) = place.and_then(|p| self.screens[n].spot(slot, p)).map(|(s, r)| (s.clone(), r)) else {
            if slot == Slot::Bar(Island::Apps) && button == Button::Left && self.is_island(n, slot) && self.shown.panel.is_none() && !self.st.cfg.bar.locked {
                win::capture(Some(h));
                self.grab = Grab::Island(Island::Apps, self.off_middle(n, Island::Apps, (x, y)));
                return;
            }
            // On an empty part of the bar the right button still means the bar's menu.
            if self.is_island(n, slot) && button == Button::Right {
                self.open_menu(What::Menu(Menu::Bar), self.screens[n].m.id, x, y);
            } else {
                self.set_field(self.home_field());
            }
            return;
        };
        let place = place.unwrap();
        // A tray right-click hands focus over on release, after the click is confirmed.
        if button != Button::Right || !matches!(spot.alt, Act::TrayMenu(_)) {
            self.resume_tray_input(h);
        }
        // Using a panel that opened by itself makes it stay, and gives it the keyboard.
        if self.soft && button == Button::Left && matches!(spot.act, Act::Field(_)) {
            self.keep_open(h);
        }
        // Back from another window to one of ours that stayed open.
        if slot == Slot::Sheet && matches!(self.panel(), Some(What::Settings(_) | What::Welcome(_))) && wins::foreground() != h {
            self.keep_open(h);
        }
        win::capture(Some(h));
        self.grab = match (&spot.act, button) {
            (Act::Slide(s), Button::Left) => {
                let thick = spot.r.h > 26.0;
                self.slide(s, r, thick, x);
                Grab::Slide(s.clone(), r, thick)
            }
            (Act::Field(f), Button::Left) => {
                self.set_field(Some(*f));
                let shift = win::held(VK_SHIFT);
                self.place_caret(n, slot, *f, x, shift);
                // Twice for a word, three times for all of it.
                let again = self.text_click.filter(|c| !shift && c.0 == *f && c.1.elapsed() < smooth_platform::tray::double_click_time() && (c.2 - x).abs() < 5.0).map_or(0, |c| c.3);
                let clicks = again % 3 + 1;
                self.text_click = Some((*f, Instant::now(), x, clicks));
                if let Some(t) = self.st.drafts.get_mut(f).filter(|_| clicks > 1) {
                    if clicks == 2 && *f != Field::WifiPassword { t.select_word(t.caret) } else { t.select_all() }
                }
                Grab::Text(*f, slot, clicks == 1)
            }
            _ => {
                if button == Button::Left && matches!(slot, Slot::Bar(_)) {
                    self.squeeze(n, slot, true);
                }
                self.feel(n, slot, place, Some((x, y)));
                // A plus or a minus works at once, and goes on for as long as it is held.
                self.cancel(Tick::Repeat);
                if let (Act::TimerPick(by), Button::Left) = (&spot.act, button) {
                    self.repeat = Some((*by, 0));
                    let at = self.keyboard();
                    self.act(Act::TimerPick(*by), at);
                    self.after(Tick::Repeat, 400);
                }
                Grab::Press { win: h, slot, place, label: spot.label.clone(), button, x, y, drag: if matches!(slot, Slot::Bar(Island::Apps | Island::Tray)) && self.is_island(n, slot) && ({
                    // Its outermost part belongs to the island. Icons of the tray are smaller.
                    let (from, to) = (self.screens[n].edge.turn((x - r.x, y - r.y)), self.screens[n].edge.turn((r.right() - x, r.bottom() - y)));
                    let rim = if slot == Slot::Bar(Island::Tray) { (3.0, 3.0) } else { (6.0, 7.0) };
                    from.0.min(to.0) <= rim.0 || from.1.min(to.1) <= rim.1
                } || win::held(VK_SHIFT)) {
                    None
                } else { spot.drag.clone() }, pin: self.tile_of(&spot.act), app: !matches!(spot.act, Act::StartTile(_)), take: spot.take }
            }
        };
    }
    pub fn repeat(&mut self) {
        let Some((by, times)) = self.repeat else { return };
        if !matches!(self.grab, Grab::Press { button: Button::Left, .. }) {
            self.repeat = None;
            return;
        }
        let at = self.keyboard();
        self.act(Act::TimerPick(by), at);
        self.repeat = Some((by, times + 1));
        // Faster the longer it is held.
        self.after(Tick::Repeat, if times < 10 { 100 } else { 45 });
    }
    /// What was pressed gives way and lights up at that point; `None` when it is let go.
    fn feel(&mut self, n: usize, slot: Slot, place: Place, at: Option<(f32, f32)>) {
        let _ = self.screens[n].with(&self.st, self.motion, slot, |cx, s| {
            s.page.press(cx, place, at.map(|(x, y)| (x - s.rect.x, y - s.rect.y)))?;
            match s.page.spot(place).and_then(|p| p.pic.as_ref()) {
                Some(key) => s.page.poke(cx, key, if at.is_some() { Poke::Down } else { Poke::Up }),
                None => Ok(()),
            }
        });
    }
    /// A panel that has grown out of an island takes its place, but is not the bar.
    fn is_island(&self, n: usize, slot: Slot) -> bool {
        matches!(slot, Slot::Bar(_)) && matches!(self.screens[n].surface(slot).map(|s| &s.what), Some(What::Island(_)))
    }
    /// The glass gives way a little under the finger.
    fn squeeze(&mut self, n: usize, slot: Slot, down: bool) {
        let on = if down { self.motion.feedback() } else { self.motion.bounce() };
        let island = matches!(self.screens[n].surface(slot).map(|s| &s.what), Some(What::Island(i)) if *i != Island::Apps);
        // Letting go always counts, whatever the island has become since.
        if !down || island && !self.motion.reduced {
            let _ = self.screens[n].with(&self.st, self.motion, slot, |_, s| s.glass.press(down, on));
        }
    }

    fn release(&mut self, h: isize, button: Button, sx: i32, sy: i32) {
        let Some(n) = self.index(h) else { return };
        // A quick drag can be over before the pointer was seen to move.
        if matches!(self.grab, Grab::Window | Grab::Start { .. } | Grab::Press { pin: Some(_), button: Button::Left, .. }) {
            self.moved(h, sx, sy);
        }
        let (x, y) = self.screens[n].desktop_point(sx, sy);
        let monitor = self.screens[n].m.id;
        let grab = std::mem::replace(&mut self.grab, Grab::None);
        win::capture(None);
        match grab {
            Grab::Press { win, slot, place, label, button: b, .. } if win == h && b == button => {
                self.squeeze(n, slot, false);
                self.feel(n, slot, place, None);
                let hit = self.screens[n].hit(&self.st, x, y);
                let Some((spot, from)) = self.screens[n].spot(slot, place).map(|(s, r)| (s.clone(), r)) else { return };
                // The page may have changed in the meantime; then this is a different button.
                if hit != Some((slot, Some(place))) || spot.label != label {
                    return;
                }
                let at = At { monitor, slot, from, x, y };
                match button {
                    // Done already, when it was pressed.
                    Button::Left if matches!(spot.act, Act::TimerPick(_)) => {}
                    // Ctrl+click on an app's button mutes that app, or unmutes it.
                    Button::Left if self.st.cfg.bar.app_volume && win::held(VK_CONTROL) && matches!(slot, Slot::Bar(_)) && matches!(spot.act, Act::App(_)) => {
                        if let Act::App(id) = spot.act {
                            if let Some(exe) = self.app_exe(&id, monitor) {
                                let _ = self.to.audio.send(audio::Cmd::SessionToggleMute(exe));
                            }
                        }
                    }
                    Button::Left => self.act(spot.act, at),
                    Button::Right => {
                        // The menu is about this one, so the card next to the results should be too.
                        if let Act::Result(i) = spot.act {
                            self.st.selected = i;
                            self.dirty |= topic::SEARCH;
                        }
                        let act = match (&spot.alt, slot) {
                            (Act::None, _) if self.is_island(n, slot) => Act::Open(What::Menu(Menu::Bar)),
                            (Act::TrayMenu(i), _) if win::held(VK_SHIFT) => {
                                let Some(icon) = self.st.tray.get(*i) else { return };
                                let pid = smooth_platform::tray::owner_pid(icon);
                                let end = (pid != 0 && !wins::is_shell(pid)).then_some(pid);
                                Act::Open(What::Menu(Menu::Tray(end, icon.pin_key.clone())))
                            }
                            _ => spot.alt,
                        };
                        self.act(act, at);
                    }
                    Button::Middle => match spot.act {
                        Act::App(id) if slot == Slot::Bar(Island::Apps) && self.st.cfg.bar.middle_click_closes => self.act(Act::CloseApp(id), at),
                        Act::App(id) => self.act(Act::NewWindow(id), at),
                        Act::Window(w) => self.act(Act::CloseWindow(w), at),
                        _ => {}
                    },
                }
            }
            Grab::Press { slot, place, .. } => {
                self.squeeze(n, slot, false);
                self.feel(n, slot, place, None);
            }
            Grab::Slide(s, ..) => self.slide_end(&s),
            Grab::App(id, _) => self.drop_app(n, &id),
            Grab::Tray(_, win, slot) => self.drop_tray(win, slot),
            Grab::Start { win, .. } => {
                self.cancel(Tick::StartGroup);
                self.dirty |= topic::SEARCH;
                if let Some(d) = self.st.pin_drag.take().filter(|d| win == h && button == Button::Left && d.folder == self.st.start_folder && self.panel() == Some(&What::Start)) {
                    let mut pins = self.st.start_pins();
                    if d.finish(&mut pins, tr("New folder")) {
                        self.arrange(|p| *p = pins);
                    }
                }
            }
            Grab::Island(..) => {
                self.shown.held = None;
                self.dirty |= topic::VIEW;
            }
            Grab::Window => self.drop_window(),
            _ => {}
        }
        // What was pressed may have taken the bar off this screen.
        if let Some(n) = self.screens.iter().position(|s| s.m.id == monitor) {
            self.point(n, Some((x, y)));
        }
    }
    /// The button was released where we could not see it.
    pub fn let_go(&mut self) {
        match std::mem::replace(&mut self.grab, Grab::None) {
            Grab::None => {}
            Grab::Press { win, slot, place, .. } => {
                if let Some(n) = self.index(win) {
                    self.squeeze(n, slot, false);
                    self.feel(n, slot, place, None);
                }
            }
            Grab::Slide(s, ..) => self.slide_end(&s),
            Grab::App(id, win) => {
                if let Some(n) = self.index(win) {
                    self.drop_app(n, &id);
                }
            }
            Grab::Tray(_, win, slot) => self.drop_tray(win, slot),
            Grab::Island(..) => {
                self.shown.held = None;
                self.dirty |= topic::VIEW;
            }
            Grab::Window => {
                self.shown.cargo = None;
                self.dirty |= topic::VIEW;
            }
            Grab::Start { win, .. } => {
                self.cancel(Tick::StartGroup);
                self.st.pin_drag = None;
                self.dirty |= topic::SEARCH;
                if let Some(n) = self.index(win) {
                    self.point(n, None);
                }
            }
            Grab::Text(..) | Grab::Settings(..) => {}
        }
    }

    fn slide(&mut self, s: &Slide, r: Rect, thick: bool, x: f32) {
        let v = if thick { (x - r.x - r.h / 2.0) / (r.w - r.h) } else { (x - r.x) / r.w };
        self.slide_to(s, v.clamp(0.0, 1.0));
    }
    pub fn slide_to(&mut self, s: &Slide, v: f32) {
        match s {
            Slide::Volume => {
                if self.st.pill() == Pill::Volume && self.st.brightness_hint.is_none() {
                    self.st.volume_until = Some(Instant::now() + Duration::from_millis(1500));
                }
                if self.st.sound.muted && v > 0.0 {
                    let _ = self.to.audio.send(audio::Cmd::ToggleMute);
                }
                (self.st.sound.volume, self.st.sound.muted) = (v, false);
                let _ = self.to.audio.send(audio::Cmd::Volume(v));
                self.dirty |= topic::SOUND;
            }
            Slide::App(exe) => {
                for x in self.st.sound.sessions.iter_mut().filter(|x| x.exe == *exe) {
                    x.volume = v;
                }
                let _ = self.to.audio.send(audio::Cmd::Session(exe.clone(), v));
                self.dirty |= topic::SOUND;
            }
            Slide::Brightness(m) => {
                for x in self.st.screens.iter_mut().filter(|x| x.monitor == *m) {
                    x.level = v;
                }
                let _ = self.to.light.send(smooth_platform::power::Cmd::Set(*m, v));
                self.dirty |= topic::SOUND;
            }
            Slide::Seek => {
                if let Some(t) = &mut self.st.track {
                    (t.position, t.at) = (t.duration * v as f64, Instant::now());
                    self.dirty |= topic::MEDIA;
                }
            }
            Slide::Tint => self.set_tint(0.3 + 0.65 * v),
            Slide::Corners => self.set(|c| c.look.corners = (v * 20.0).round() * 5.0),
            Slide::ShadowStrength => self.set(|c| c.look.shadow.strength = Shadow::at(v, Shadow::STRENGTH)),
            Slide::ShadowSize => self.set(|c| c.look.shadow.size = Shadow::at(v, Shadow::SIZE)),
            Slide::ShadowDrop => self.set(|c| c.look.shadow.drop = Shadow::at(v, Shadow::DROP)),
            Slide::WorkAreaGap => self.set(|c| c.bar.work_area_gap = (f32::from(Bar::GAP_MAX) * v).round() as u8),
            Slide::EdgeGap => self.set(|c| c.bar.edge_gap = (f32::from(Bar::GAP_MAX) * v).round() as u8),
            Slide::IconSize => self.set(|c| c.bar.icon_size = (Bar::ICON_SIZE_MIN + (Bar::ICON_SIZE_MAX - Bar::ICON_SIZE_MIN) * v).round()),
        }
    }
    fn slide_end(&mut self, s: &Slide) {
        // A song is moved once, when the finger lifts.
        if let (Slide::Seek, Some(t)) = (s, &self.st.track) {
            let _ = self.to.media.send(smooth_platform::media::Cmd::Seek(t.position));
        }
    }

    /// What of Start can be dragged: its pins and folders, and every app in its list or among what was found.
    fn tile_of(&self, act: &Act) -> Option<Tile> {
        match act {
            Act::StartTile(t) => return Some(t.clone()),
            _ if !matches!(self.panel(), Some(What::Start | What::Find)) => None,
            Act::Launch(id) => Some(id),
            Act::Result(i) => match &self.st.results.get(*i)?.act {
                Act::Launch(id) => Some(id),
                _ => None,
            },
            _ => None,
        }
        .map(|id| Tile::App(id.clone()))
    }
    /// A pin of Start is at that point: the others make room, or become a folder with it.
    fn drag_pin(&mut self, n: usize, x: f32, y: f32) {
        let Grab::Start { win, slot, icon, tile } = &self.grab else { return };
        let screen = &self.screens[n];
        // An app goes on to the desktop or into a folder, as a shortcut.
        if let Tile::App(id) = tile {
            if screen.input == *win && screen.hit(&self.st, x, y).is_none() && !screen.surface(*slot).is_some_and(|s| s.rect.contains(x, y)) {
                let (id, scale) = (id.clone(), screen.scale);
                self.grab = Grab::None;
                self.cancel(Tick::StartGroup);
                self.st.pin_drag = None;
                self.dirty |= topic::SEARCH;
                return self.take_app(&id, scale);
            }
        }
        let Some(s) = screen.surface(*slot).filter(|_| screen.input == *win) else { return };
        if let Some(icon) = icon {
            icon.move_to(x - s.rect.x, y - s.rect.y, screen.scale);
        }
        let cell = s.page.pin_cell(x - s.rect.x, y - s.rect.y);
        // Out of its folder, back into Start.
        let outside = self.st.start_folder.is_some() && !s.rect.contains(x, y) && screen.hit(&self.st, x, y).is_some_and(|(slot, _)| screen.surface(slot).is_some_and(|s| s.what == What::Start));
        let Some(d) = &mut self.st.pin_drag else { return };
        let old = (d.gap, d.target);
        d.aim(cell, outside);
        if old == (d.gap, d.target) {
            return;
        }
        let target = d.target;
        let groups = |t: Target| matches!(t, Target::Group(_));
        if let Some(icon) = icon.as_ref().filter(|_| groups(old.1) != groups(target)) {
            icon.grouping(groups(target), self.motion);
        }
        self.cancel(Tick::StartGroup);
        if matches!(target, Target::Wait(_)) {
            self.after(Tick::StartGroup, GROUP_DELAY);
        }
        self.dirty |= topic::SEARCH;
    }
    /// It has rested on another one for long enough to show the folder of the two.
    pub fn arm_start_group(&mut self) {
        let Grab::Start { icon, .. } = &self.grab else { return };
        let Some(d) = self.st.pin_drag.as_mut().filter(|d| matches!(d.target, Target::Wait(_))) else { return };
        d.arm();
        if let Some(icon) = icon {
            icon.grouping(true, self.motion);
        }
        self.dirty |= topic::SEARCH;
    }
    /// Ctrl and an arrow move the pin that has the focus.
    fn move_tile(&mut self, k: VIRTUAL_KEY) -> bool {
        let Some((w, slot, p)) = self.focus else { return false };
        let Some(Act::StartTile(tile)) = self.index(w).and_then(|n| self.screens[n].spot(slot, p)).map(|s| s.0.act.clone()) else { return false };
        let folder = self.st.start_folder;
        let row = crate::views::start::cols(folder.is_some()) as isize;
        let by = match k {
            VK_LEFT => -1,
            VK_RIGHT => 1,
            VK_UP => -row,
            _ => row,
        };
        self.arrange(|p| {
            p.shift(folder, &tile, by);
        });
        // The pins come first in the list, so the focus goes with it.
        let at = self.st.start_pins().tiles(folder).and_then(|t| t.iter().position(|t| *t == tile));
        self.focus = at.map(|i| (w, slot, Place::Body(i)));
        true
    }

    /// `x`: where along the bar the pointer is.
    fn drag_app(&mut self, n: usize, x: f32) {
        let Grab::App(id, _) = &self.grab else { return };
        let id = id.clone();
        let (scale, edge) = (self.screens[n].scale, self.screens[n].edge);
        let _ = self.screens[n].with(&self.st, self.motion, Slot::Bar(Island::Apps), |_, s| {
            s.page.held = Some(id.clone());
            s.page.carry(edge, &id, x - edge.turn((s.rect.x, s.rect.y)).0, scale)
        });
        // The others make room.
        let Some(s) = self.screens[n].surface(Slot::Bar(Island::Apps)) else { return };
        let centres: Vec<(String, f32)> = s.page.out.spots.iter().filter_map(|p| Some((p.drag.clone()?, edge.turn(p.r.offset(s.rect.x, s.rect.y).center_point()).0))).collect();
        let Some(from) = centres.iter().position(|c| c.0 == id) else { return };
        let to = drop_index(&centres.iter().map(|c| c.1).collect::<Vec<_>>(), from, x);
        if to != from {
            let place = |st: &State, k: &str| st.order.iter().position(|o| o == k);
            if let (Some(a), Some(b)) = (place(&self.st, &id), place(&self.st, &centres[to].0)) {
                move_item(&mut self.st.order, a, b);
                self.windows();
            }
        }
    }
    fn drop_app(&mut self, n: usize, _id: &str) {
        let _ = self.screens[n].with(&self.st, self.motion, Slot::Bar(Island::Apps), |_, s| s.page.held = None);
        self.dirty |= topic::APPS;
        let pins: Vec<String> = self.st.order.iter().filter(|o| self.st.pins().contains(o)).cloned().collect();
        if pins != self.st.pins() {
            self.set(|c| c.bar.pins = Some(pins));
        }
    }
    /// What is dragged takes its highlight along with it, that is, it has none.
    fn unlight(&mut self, n: usize, slot: Slot) {
        let _ = self.screens[n].with(&self.st, self.motion, slot, |cx, s| s.page.hover(cx, None));
        self.hover = None;
    }
    fn drag_tray(&mut self, n: usize, x: f32, y: f32) {
        let Grab::Tray(key, win, slot) = &self.grab else { return };
        // The pointer may be over another screen by now.
        let (key, slot) = (key.clone(), *slot);
        if self.screens[n].input != *win {
            return;
        }
        let (scale, edge) = (self.screens[n].scale, self.screens[n].edge);
        let on_bar = self.is_island(n, slot);
        let held = format!("tray@{key}");
        let _ = self.screens[n].with(&self.st, self.motion, slot, |_, s| {
            let at = (x - s.rect.x, y - s.rect.y);
            if on_bar { s.page.carry(edge, &held, edge.turn(at).0, scale) } else { s.page.carry_to(&held, at, scale) }
        });
        // The others make room.
        let Some(s) = self.screens[n].surface(slot) else { return };
        let places: Vec<(&String, Rect)> = s.page.out.spots.iter().filter_map(|p| Some((p.drag.as_ref()?, p.r.offset(s.rect.x, s.rect.y)))).collect();
        let Some(from) = places.iter().position(|p| *p.0 == key) else { return };
        let to = if on_bar {
            drop_index(&places.iter().map(|p| edge.turn(p.1.center_point()).0).collect::<Vec<_>>(), from, edge.turn((x, y)).0)
        } else {
            places.iter().position(|p| p.1.contains(x, y)).unwrap_or(from)
        };
        if to != from {
            let other = places[to].0.clone();
            // Icons that are shown but were never moved get their places with the first one that is.
            let mut order = self.st.tray_drag.take().unwrap_or_else(|| self.st.cfg.bar.tray_order.clone());
            for k in crate::views::bar::tray_line(&self.st, self.screens[n].ctx) {
                if !order.contains(&k) { order.push(k) }
            }
            move_key(&mut order, &key, &other);
            self.st.tray_drag = Some(order);
            self.dirty |= topic::TRAY;
        }
    }
    fn drop_tray(&mut self, win: isize, slot: Slot) {
        if let Some(n) = self.index(win) {
            let _ = self.screens[n].with(&self.st, self.motion, slot, |_, s| s.page.held = None);
        }
        self.dirty |= topic::TRAY;
        if let Some(order) = self.st.tray_drag.take() {
            self.set(|c| c.bar.tray_order = order);
        }
    }
    /// How far from the middle of an island a point is, along the bar.
    fn off_middle(&self, n: usize, i: Island, at: (f32, f32)) -> f32 {
        let s = &self.screens[n];
        s.island(i).map_or(0.0, |r| s.edge.turn(at).0 - s.edge.turn(r.center_point()).0)
    }
    fn drag_island(&mut self, n: usize, i: Island, x: f32) {
        self.shown.held = Some((i, x));
        self.dirty |= topic::VIEW;
        let bar = &self.st.cfg.bar;
        let mut order = bar.in_line();
        // One that is brought to an end of the bar, or to those who stand there, stays there. In between it is one of the row.
        let s = &self.screens[n];
        let screen = (s.ctx.w, s.ctx.h);
        let line: Vec<_> = order.iter().filter_map(|k| s.bar.iter().find(|b| b.0 == *k)).map(|b| (b.0, s.edge.seat(screen, b.1.rect), bar.stand(b.0))).collect();
        let (next, stand) = smooth_core::layout::held(&line, i, x, (crate::layout::MARGIN, s.edge.turn(screen).0 - crate::layout::MARGIN), crate::layout::GAP);
        order.retain(|o| *o != i);
        let at = next.and_then(|k| order.iter().position(|o| *o == k)).unwrap_or(order.len());
        order.insert(at, i);
        if order != self.st.cfg.bar.in_line() || stand != self.st.cfg.bar.stand(i) {
            self.set(|c| {
                c.bar.set_stand(i, stand);
                c.bar.order = order;
            });
        }
    }

    fn wheel(&mut self, h: isize, delta: i32, sx: i32, sy: i32) {
        let Some(n) = self.index(h) else { return };
        if let Some((id, ..)) = self.wheeled.clone().filter(|w| w.1 == h && (w.2 .0 - sx).abs().max((w.2 .1 - sy).abs()) < 12 && w.3.elapsed() < WHEELED) {
            self.wheeled = Some((id.clone(), h, (sx, sy), Instant::now()));
            return self.wheel_over(&id, self.screens[n].m.id, delta);
        }
        let (x, y) = self.screens[n].desktop_point(sx, sy);
        let Some((slot, place)) = self.screens[n].hit(&self.st, x, y) else { return };
        if place.and_then(|p| self.screens[n].spot(slot, p))
            .is_some_and(|(spot, _)| matches!(spot.act, Act::Slide(Slide::Tint))) {
            self.set_tint(self.st.cfg.look.tint + 0.0325 * delta as f32 / 120.0);
            return;
        }
        // Over an app's button on the bar, the wheel turns that app's own volume, not the master's.
        if self.st.cfg.bar.app_volume && self.is_island(n, slot) {
            if let Some(Act::App(id)) = place.and_then(|p| self.screens[n].spot(slot, p)).map(|(spot, _)| spot.act.clone()) {
                let monitor = self.screens[n].m.id;
                self.wheeled = Some((id.clone(), h, (sx, sy), Instant::now()));
                self.turned = 0;
                self.wheel_over(&id, monitor, delta);
                return;
            }
        }
        // The wheel sets the timer where it points.
        let step = match place.and_then(|p| self.screens[n].spot(slot, p)).map(|s| s.0.act.clone()) {
            Some(Act::TimerUnit(step)) => Some(step),
            Some(Act::TimerPick(by)) => Some(by.abs()),
            Some(Act::TimerExact) => Some(60),
            _ => None,
        };
        if let Some(step) = step {
            let at = self.keyboard();
            return self.act(Act::TimerPick(step * delta.signum() as i64), at);
        }
        let bar = matches!(self.screens[n].surface(slot).map(|s| &s.what), Some(What::Island(Island::Pill | Island::Status)));
        if bar {
            // Fine wheels send many small steps.
            self.turned += delta;
            // From one player to the next, where that is wanted and there is one.
            let pill = matches!(slot, Slot::Bar(Island::Pill)) && self.st.cfg.home.players && self.st.track.as_ref().is_some_and(|t| t.sources > 1);
            if pill {
                let steps = self.turned / 120;
                if steps != 0 {
                    self.turned -= steps * 120;
                    let _ = self.to.media.send(smooth_platform::media::Cmd::Step(-steps.signum()));
                }
                return;
            }
            let steps = self.turned / 60;
            if steps != 0 {
                self.turned -= steps * 60;
                self.volume(self.louder(steps));
            }
            return;
        }
        let _ = self.screens[n].with(&self.st, self.motion, slot, |cx, s| {
            let what = s.what.clone();
            s.page.scroll(cx, &what, -delta as f32 / 120.0 * NOTCH)
        });
        self.hover = None;
        self.point(n, Some((x, y)));
        self.point_clip();
    }
    /// The wheel over an app's button: that app's own volume, two hundredths for each step, shown in the pill.
    fn wheel_over(&mut self, id: &str, monitor: isize, delta: i32) {
        // Fine wheels send many small steps.
        self.turned += delta;
        let steps = self.turned / 60;
        if steps == 0 {
            return;
        }
        self.turned -= steps * 60;
        let Some(exe) = self.app_exe(id, monitor) else { return };
        let _ = self.to.audio.send(audio::Cmd::SessionStep(exe, self.louder(steps)));
    }
    /// What the wheel over the bar means for a volume.
    fn louder(&self, steps: i32) -> i32 {
        if self.st.cfg.bar.wheel_reversed { -steps } else { steps }
    }
    /// A list stays under the finger that moves it.
    fn pan(&mut self, h: isize, by: i32, sx: i32, sy: i32) {
        let Some(n) = self.index(h) else { return };
        let (x, y) = self.screens[n].desktop_point(sx, sy);
        let Some((slot, _)) = self.screens[n].hit(&self.st, x, y) else { return };
        self.hide_tip();
        // There is no pointer that could be on anything.
        self.point(n, None);
        let by = by as f32 / self.screens[n].scale;
        let _ = self.screens[n].with(&self.st, self.motion, slot, |cx, s| {
            let what = s.what.clone();
            s.page.drag(cx, &what, by)
        });
    }
    /// Louder or quieter, and show how much.
    pub fn volume(&mut self, steps: i32) {
        let _ = self.to.audio.send(audio::Cmd::Step(steps));
        self.st.sound.volume = (self.st.sound.volume + steps as f32 / 100.0).clamp(0.0, 1.0);
        if steps > 0 {
            self.st.sound.muted = false;
        }
        self.volume_shown();
    }
    pub fn volume_shown(&mut self) {
        self.st.brightness_hint = None;
        self.st.louder = None;
        self.st.volume_until = Some(Instant::now() + Duration::from_millis(1500));
        self.dirty |= topic::SOUND | topic::PILL;
    }

    // Text.

    /// The field that has the caret when nothing else does.
    fn home_field(&self) -> Option<Field> {
        match self.panel()? {
            What::Start if self.st.start_folder.is_some() => None,
            What::Start | What::Find => Some(Field::Search),
            What::Clips => Some(Field::Clips),
            What::Run => Some(Field::Run),
            What::Settings(_) => Some(Field::Find),
            _ => None,
        }
    }
    fn composing(&self) -> bool {
        self.st.field.and_then(|f| self.st.drafts.get(&f)).is_some_and(TextBox::composing)
    }
    fn cancel_ime(&mut self) {
        if let Some(f) = self.st.field {
            if let Some(t) = self.st.drafts.get_mut(&f) {
                if t.preedit.take().is_some() {
                    self.dirty |= topic::EDIT;
                }
            }
        }
        if let Some((n, _)) = self.front() {
            win::cancel_ime(self.screens[n].input);
        }
    }
    pub fn set_field(&mut self, f: Option<Field>) {
        if self.st.field == f {
            return;
        }
        self.cancel_ime();
        self.commit_field();
        self.st.field = f;
        if let Some(f) = f {
            self.st.drafts.entry(f).or_default();
        }
        self.dirty |= topic::EDIT;
    }
    fn place_caret(&mut self, n: usize, slot: Slot, f: Field, x: f32, select: bool) {
        if self.composing() {
            self.cancel_ime();
        }
        let Some((left, size)) = self.screens[n].surface(slot).and_then(|s| s.page.edit(f).map(|(r, q)| (r.x + s.rect.x, q))) else { return };
        let sh = self.gfx.shared.clone();
        let Some(t) = self.st.drafts.get_mut(&f) else { return };
        let shown = if f == Field::WifiPassword { "•".repeat(t.len()) } else { t.text.clone() };
        t.place(sh.char_at(&shown, size, 400, x - left), select);
        self.dirty |= topic::EDIT;
    }
    /// Typing into a field; `true` when it changed the text.
    fn edit_key(&mut self, f: Field, k: VIRTUAL_KEY, ctrl: bool, shift: bool) -> bool {
        let host = self.link_host();
        let t = self.st.drafts.entry(f).or_default();
        let before = t.text.clone();
        match k {
            VK_LEFT => t.go(if ctrl { Move::WordLeft } else { Move::Left }, shift),
            VK_RIGHT => t.go(if ctrl { Move::WordRight } else { Move::Right }, shift),
            VK_HOME => t.go(Move::Start, shift),
            VK_END => t.go(Move::End, shift),
            VK_BACK => t.delete(if ctrl { Move::WordLeft } else { Move::Left }),
            VK_DELETE => t.delete(if ctrl { Move::WordRight } else { Move::Right }),
            VK_A if ctrl => t.select_all(),
            VK_C | VK_X | VK_INSERT if ctrl => {
                let s = t.selected();
                // A password is never copied out.
                if !s.is_empty() && f != Field::WifiPassword {
                    clipboard::write(host, &clipboard::Clip::Text(s));
                    if k == VK_X {
                        t.insert("");
                    }
                }
            }
            VK_V if ctrl => {
                if let Some(clipboard::Clip::Text(s)) = clipboard::read(host) {
                    t.insert(&s);
                }
            }
            _ => return false,
        }
        self.dirty |= topic::EDIT;
        self.st.drafts[&f].text != before
    }
    pub fn ime(&mut self, ime: win::Ime) {
        if self.shown.menu.is_some() {
            return;
        }
        if self.st.field.is_none() {
            self.set_field(self.home_field());
        }
        let Some(f) = self.st.field else { return };
        self.show_focus(None);
        match ime {
            win::Ime::Preedit(s, cursor) => {
                self.st.drafts.entry(f).or_default().set_preedit(&s, cursor);
                self.dirty |= topic::EDIT;
            }
            win::Ime::Commit(s) => {
                let changed = !s.is_empty();
                self.st.drafts.entry(f).or_default().commit_preedit(&s);
                self.dirty |= topic::EDIT;
                if changed {
                    self.edited(f);
                }
            }
            win::Ime::End => {
                if let Some(t) = self.st.drafts.get_mut(&f) {
                    if t.preedit.take().is_some() {
                        self.dirty |= topic::EDIT;
                    }
                }
            }
        }
    }
    pub fn typed(&mut self, c: char) {
        if self.key_used || c.is_control() || win::held(VK_CONTROL) && !win::held(VK_MENU) {
            return;
        }
        if self.shown.menu.is_some() {
            return;
        }
        if self.st.field.is_none() {
            self.set_field(self.home_field());
        }
        let Some(f) = self.st.field else { return };
        self.show_focus(None);
        let t = self.st.drafts.entry(f).or_default();
        t.insert(c.encode_utf8(&mut [0; 4]));
        let last = self.st.typed.map_or(0, |t| t.2);
        self.st.typed = (t.caret == t.len()).then(|| (f, t.len() - 1, last.wrapping_add(1)));
        self.dirty |= topic::EDIT;
        self.edited(f);
    }
    /// The text of a field is different now.
    pub fn edited(&mut self, f: Field) {
        match f {
            Field::Search => {
                (self.st.results, self.st.selected) = (crate::search::results(&self.st, self.st.draft(f)), 0);
                crate::jobs::stop_files();
                (self.reveal, self.from_top) = (true, true);
                // Reading files is more work than looking up names, so it waits for the end of the word.
                self.later(Tick::Files, if crate::search::inside(&self.st, self.st.draft(f)) { 350 } else { 40 });
                self.dirty |= topic::SEARCH;
                self.st.pressed = None;
            }
            Field::Town => self.later(Tick::Towns, 350),
            Field::Filter => self.filter_switcher(),
            Field::Clips => self.first_clip(),
            _ => {}
        }
    }

    // The keyboard.

    fn key_down(&mut self, k: u16) {
        if self.panel() == Some(&What::Switcher)
            && matches!(VIRTUAL_KEY(k), VK_UP | VK_DOWN | VK_LEFT | VK_RIGHT | VK_TAB | VK_RETURN | VK_ESCAPE | VK_DELETE)
        {
            return self.switch_key(VIRTUAL_KEY(k));
        }
        let k = VIRTUAL_KEY(k);
        self.key_used = false;
        if self.composing() {
            return;
        }
        let (ctrl, shift) = (win::held(VK_CONTROL), win::held(VK_SHIFT));
        if self.shown.panel.is_none() && self.shown.menu.is_none() {
            return;
        }
        let menu = self.shown.menu.is_some();
        let searching = matches!(self.panel(), Some(What::Start | What::Find)) && !self.st.draft(Field::Search).trim().is_empty();
        match k {
            VK_ESCAPE if menu => return self.close_menu(),
            VK_ESCAPE if matches!(self.grab, Grab::Start { .. }) => {
                win::capture(None);
                return self.let_go();
            }
            VK_ESCAPE if self.in_folder() => {
                if self.st.field == Some(Field::FolderName) {
                    // As it was called before.
                    self.st.drafts.remove(&Field::FolderName);
                    return self.set_field(None);
                }
                return self.show_folder(None);
            }
            VK_ESCAPE if self.panel() == Some(&What::Run) && self.st.ran_open => {
                self.st.ran_open = false;
                self.dirty |= topic::VIEW;
                return;
            }
            VK_LEFT | VK_RIGHT | VK_UP | VK_DOWN if ctrl && !menu && self.move_tile(k) => return,
            VK_ESCAPE => {
                match self.st.field {
                    Some(f) if !self.st.draft(f).is_empty() && matches!(f, Field::Search | Field::Filter | Field::Clips | Field::Find) => {
                        self.st.drafts.insert(f, TextBox::default());
                        self.dirty |= topic::EDIT;
                        self.edited(f);
                    }
                    Some(Field::WifiPassword) => {
                        self.set_field(None);
                        self.forget_password();
                        self.dirty |= topic::VIEW;
                    }
                    _ => self.close(true),
                }
                return;
            }
            _ if self.clips_key(k, ctrl) => return,
            VK_F if ctrl && !menu && matches!(self.panel(), Some(What::Settings(_))) => {
                self.set_field(Some(Field::Find));
                self.show_focus(None);
                self.dirty |= topic::EDIT;
                return;
            }
            VK_TAB => return self.step(if shift { -1 } else { 1 }),
            VK_UP | VK_DOWN if menu => return self.step(if k == VK_UP { -1 } else { 1 }),
            VK_UP | VK_DOWN | VK_PRIOR | VK_NEXT if searching && self.focus.is_none() => {
                let n = self.st.results.len();
                let (down, by) = (matches!(k, VK_DOWN | VK_NEXT), if matches!(k, VK_UP | VK_DOWN) { 1 } else { crate::views::start::ROWS - 1 });
                if self.panel() == Some(&What::Find) {
                    self.st.selected = (0..by).fold(self.st.selected, |at, _| crate::views::find::step(&self.st.results, at, down));
                } else if n > 0 {
                    // It stops at both ends: a key held down would otherwise jump round and round.
                    self.st.selected = if down { (self.st.selected + by).min(n - 1) } else { self.st.selected.saturating_sub(by) };
                }
                self.reveal = true;
                self.dirty |= topic::SEARCH;
                return;
            }
            // Down the list of what was typed before, which shows itself, and up again.
            VK_UP | VK_DOWN if self.st.field == Some(Field::Run) && self.focus.is_none() && !self.st.ran.is_empty() => {
                let at = self.st.ran.iter().position(|l| l == self.st.draft(Field::Run));
                let last = self.st.ran.len() - 1;
                let to = match at {
                    Some(_) if !self.st.ran_open => at.unwrap_or(0),
                    Some(i) if k == VK_DOWN => (i + 1).min(last),
                    Some(i) => i.saturating_sub(1),
                    None => 0,
                };
                self.st.ran_open = true;
                let mut line = TextBox::new(&self.st.ran[to]);
                line.select_all();
                self.st.drafts.insert(Field::Run, line);
                self.dirty |= topic::EDIT | topic::VIEW;
                return;
            }
            VK_RETURN if self.focus.is_none() => {
                if searching {
                    let hit = self.st.results.get(self.st.selected).cloned();
                    if let Some(h) = hit {
                        let admin = h.more.iter().find(|m| ctrl && matches!(m.2, Act::Admin(_) | Act::Run(_, true))).map(|m| m.2.clone());
                        self.act(admin.unwrap_or(h.act), self.keyboard());
                    }
                } else if self.st.field == Some(Field::Run) && ctrl && shift {
                    self.act(Act::RunLine(self.st.draft(Field::Run).to_string(), true), self.keyboard());
                } else if let Some(f) = self.st.field {
                    self.submit(f);
                } else if let Some(What::Welcome(n)) = self.panel() {
                    let next = if *n < 2 { Act::Open(What::Welcome(n + 1)) } else { Act::Close };
                    self.act(next, self.keyboard());
                }
                return;
            }
            VK_RETURN | VK_SPACE if self.focus.is_some() => {
                self.key_used = true;
                return self.press_focus(false);
            }
            VK_APPS | VK_F10 if (k == VK_APPS || shift) && !menu => return self.press_focus(true),
            _ => {}
        }
        if let (Some(f), None) = (self.st.field, self.focus) {
            if self.edit_key(f, k, ctrl, shift) {
                self.edited(f);
            }
            if !matches!(k, VK_UP | VK_DOWN) {
                return;
            }
        }
        match k {
            VK_LEFT | VK_RIGHT if self.nudge(if k == VK_LEFT { -0.05 } else { 0.05 }) => {}
            VK_LEFT => self.go(-1.0, 0.0),
            VK_RIGHT => self.go(1.0, 0.0),
            VK_UP => self.go(0.0, -1.0),
            VK_DOWN => self.go(0.0, 1.0),
            _ => {}
        }
    }
    /// An action started from the keyboard happens on the open panel.
    pub fn keyboard(&self) -> At {
        let monitor = self.shown.panel.as_ref().map_or(self.st.monitor, |p| p.monitor);
        let r = self.screens.iter().find(|s| s.m.id == monitor).and_then(|s| s.island(Island::Pill)).unwrap_or_default();
        At { monitor, slot: Slot::Pop, from: r, x: r.cx(), y: r.y }
    }
    /// The surface that has the keyboard.
    pub fn front(&self) -> Option<(usize, Slot)> {
        let p = self.shown.menu.as_ref().or(self.shown.panel.as_ref())?;
        let n = self.screens.iter().position(|s| s.m.id == p.monitor)?;
        let slot = [Slot::Menu, Slot::Sheet, Slot::Pop].into_iter().find(|s| self.screens[n].surface(*s).is_some());
        Some((n, slot.or_else(|| crate::overlay::grows_from(&self.st, &p.what).map(Slot::Bar))?))
    }
    /// Move the focus along the reading order.
    fn step(&mut self, by: isize) {
        let Some((n, slot)) = self.front() else { return };
        let Some(s) = self.screens[n].surface(slot) else { return };
        let all = s.page.order();
        if all.is_empty() {
            return;
        }
        let now = self.focus.filter(|f| f.1 == slot).and_then(|f| all.iter().position(|p| *p == f.2));
        let next = match now {
            Some(i) => (i as isize + by).rem_euclid(all.len() as isize) as usize,
            None if by < 0 => all.len() - 1,
            // From a field to what comes after it.
            None => {
                let field = self.st.field.and_then(|f| all.iter().position(|p| matches!(s.page.spot(*p).map(|s| &s.act), Some(Act::Field(g)) if *g == f)));
                field.map_or(0, |i| (i + 1) % all.len())
            }
        };
        self.focus_on(n, slot, all[next]);
    }
    /// Move the focus to the nearest place in a direction.
    fn go(&mut self, dx: f32, dy: f32) {
        let Some((n, slot)) = self.front() else { return };
        let Some(s) = self.screens[n].surface(slot) else { return };
        let all: Vec<(Place, Rect)> = s.page.order().into_iter().filter_map(|p| Some((p, s.page.place(p)?))).collect();
        let here = match self.focus.filter(|f| f.1 == slot).and_then(|f| s.page.place(f.2)) {
            Some(r) => r,
            None => match self.st.field.and_then(|f| s.page.edit(f)) {
                Some((r, _)) => r,
                None => return self.step(1),
            },
        };
        // Up and down stay in the list while it goes on, past whatever lies under it out of sight.
        let listed = dy != 0.0 && self.focus.is_some_and(|f| matches!(f.2, Place::Body(_)));
        let on = |p: &(Place, Rect)| matches!(p.0, Place::Body(_)) && (p.1.cy() - here.cy()) * dy > 4.0;
        let listed = listed && all.iter().any(on);
        let best = all
            .into_iter()
            .filter(|p| !listed || on(p))
            .filter_map(|(p, r)| {
                let (ox, oy) = (r.cx() - here.cx(), r.cy() - here.cy());
                let (along, across) = if dx != 0.0 { (ox * dx, (oy.abs() - (r.h + here.h) / 2.0).max(0.0)) } else { (oy * dy, (ox.abs() - (r.w + here.w) / 2.0).max(0.0)) };
                let edge = if dx != 0.0 { along - (r.w + here.w) / 2.0 } else { along - (r.h + here.h) / 2.0 };
                (edge > -4.0 && along > 1.0).then(|| (p, edge.max(0.0) + across * 3.0 + if dx != 0.0 { oy.abs() } else { ox.abs() } * 0.2))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1));
        if let Some((p, _)) = best {
            self.focus_on(n, slot, p);
        }
    }
    fn focus_on(&mut self, n: usize, slot: Slot, p: Place) {
        let act = self.screens[n].spot(slot, p).map(|s| s.0.act.clone());
        if let Some(Act::Field(f)) = act {
            // A field shows its own caret.
            self.show_focus(None);
            self.set_field(Some(f));
            return;
        }
        if self.st.field.is_some() && self.st.field != self.home_field() {
            self.set_field(None);
        }
        self.show_focus(Some((self.screens[n].input, slot, p)));
    }
    /// The only way to change the focus: setting it alone leaves its frame on the screen.
    pub fn show_focus(&mut self, f: Option<(isize, Slot, Place)>) {
        if f.is_none() && self.focus.is_none() {
            return;
        }
        if let Some((w, slot, _)) = self.focus.filter(|o| f.is_none_or(|n| (n.0, n.1) != (o.0, o.1))) {
            if let Some(n) = self.index(w) {
                let _ = self.screens[n].with(&self.st, self.motion, slot, |cx, s| s.page.focus(cx, &s.what.clone(), None));
            }
        }
        self.focus = f;
        if let Some((w, slot, p)) = f {
            if let Some(n) = self.index(w) {
                let _ = self.screens[n].with(&self.st, self.motion, slot, |cx, s| s.page.focus(cx, &s.what.clone(), Some(p)));
                self.focus_name = self.screens[n].spot(slot, p).map(|s| s.0.label.clone()).unwrap_or_default();
            }
        }
        crate::uia::focused(self);
    }
    fn press_focus(&mut self, menu: bool) {
        let Some((w, slot, p)) = self.focus else { return };
        let Some(n) = self.index(w) else { return };
        let Some((s, r)) = self.screens[n].spot(slot, p).map(|(s, r)| (s.clone(), r)) else { return };
        // Shift+F10 opens the normal menu, never the Shift+right click action (End task).
        let act = if menu { s.alt } else { s.act };
        let (x, y) = if matches!(act, Act::Tray(_) | Act::TrayMenu(_)) { r.center_point() } else { (r.x, r.bottom()) };
        self.act(act, At { monitor: self.screens[n].m.id, slot, from: r, x, y });
    }
    /// Arrow keys on a slider change it.
    fn nudge(&mut self, by: f32) -> bool {
        let Some((w, slot, p)) = self.focus else { return false };
        let Some(n) = self.index(w) else { return false };
        let Some((Act::Slide(s), v)) = self.screens[n].spot(slot, p).map(|(s, _)| (s.act.clone(), s.value)) else { return false };
        self.slide_to(&s, (v + by).clamp(0.0, 1.0));
        self.slide_end(&s);
        true
    }
    /// After repainting: places have new numbers or are gone, and pages may be new.
    pub fn check_focus(&mut self) {
        // A list changed under its chrome: a place kept by number would be another control.
        let swapped: Vec<(isize, Slot)> = self.screens.iter_mut().flat_map(|s| s.swapped().into_iter().map(move |slot| (s.input, slot))).collect();
        if let Some((w, slot, p)) = self.focus.filter(|f| swapped.contains(&(f.0, f.1))) {
            // The tab that was pressed is still there, and the keyboard goes on from it.
            let name = self.index(w).and_then(|n| self.screens[n].spot(slot, p)).map(|s| s.0.label.as_str());
            if name != Some(self.focus_name.as_str()) {
                self.show_focus(None);
            }
        }
        if self.hover.is_some_and(|h| swapped.contains(&(h.0, h.1))) {
            self.hover = None;
        }
        if std::mem::take(&mut self.focus_tray) && self.panel() == Some(&What::Quick(Quick::Main)) && self.shown.menu.is_none() {
            if let Some((n, slot)) = self.front() {
                let p = self.screens[n].surface(slot).and_then(|s| first_tray(s.page.order().into_iter().filter_map(|p| Some((p, &s.page.spot(p)?.act)))));
                if let Some(p) = p {
                    self.focus_on(n, slot, p);
                }
            }
        } else if let Some((w, slot, p)) = self.focus {
            let there = self.index(w).is_some_and(|n| self.screens[n].spot(slot, p).is_some());
            self.show_focus(there.then_some((w, slot, p)));
        }
        if let (Some((w, x, y)), Grab::None) = (self.pointer, &self.grab) {
            if let Some(n) = self.index(w) {
                let over = self.hover;
                let hit = self.screens[n].hit(&self.st, x, y).map(|(s, p)| (w, s, p));
                if hit == over {
                    if let Some((_, slot, place)) = over {
                        let _ = self.screens[n].with(&self.st, self.motion, slot, |cx, s| s.page.hover(cx, place));
                    }
                } else {
                    self.point(n, Some((x, y)));
                }
            }
        }
        if self.st.field.is_some() {
            if let Some((n, slot)) = self.front() {
                let s = &self.screens[n];
                if let Some(r) = s.surface(slot).and_then(|f| Some(f.page.caret()?.offset(f.rect.x, f.rect.y))) {
                    let r = crate::surface::px(r, s.scale);
                    win::caret(s.input, r.x as i32 - s.input_bounds.0, r.y as i32 - s.input_bounds.1, r.h as i32);
                }
            }
        }
    }

    // Keys pressed anywhere, from the hook.

    pub fn gesture(&mut self, g: smooth_core::gesture::Gesture) {
        use smooth_core::gesture::{Dir, Gesture};
        match g {
            Gesture::Swipe(3, Dir::Up) => {
                if self.panel() == Some(&What::Switcher) {
                    self.end_switch(true);
                } else {
                    self.windows();
                    self.switch_all = self.st.wins.iter().map(|w| w.hwnd).collect();
                    self.st.switch = self.switch_all.clone();
                    self.st.selected = usize::from(self.st.switch.len() > 1);
                    self.st.drafts.remove(&Field::Filter);
                    if !self.switch_all.is_empty() {
                        self.open(What::Switcher, Some(self.here()), None);
                    }
                }
            }
            Gesture::Swipe(3, Dir::Down) => {
                if self.shown.panel.is_some() {
                    self.close(true);
                } else {
                    self.show_desktop();
                }
            }
            Gesture::Swipe(3, Dir::Left | Dir::Right) => {
                let back = matches!(g, Gesture::Swipe(3, Dir::Left));
                if self.panel() == Some(&What::Switcher) {
                    self.choose(if back { -1 } else { 1 });
                } else {
                    self.windows();
                    let list: Vec<isize> = self.st.wins.iter().filter(|w| !w.minimized).map(|w| w.hwnd).collect();
                    if list.len() > 1 {
                        let cur = wins::root_owner(wins::foreground());
                        let pos = list.iter().position(|&h| h == cur).unwrap_or(0);
                        let next = if back { (pos + list.len() - 1) % list.len() } else { (pos + 1) % list.len() };
                        self.raise(list[next]);
                    }
                }
            }
            Gesture::Tap(3) => {
                let target = if self.st.cfg.general.find_key { keys::Key::Find } else { keys::Key::Search };
                self.key(target);
            }
            Gesture::Swipe(4, Dir::Up) => self.key(keys::Key::Win),
            Gesture::Swipe(4, Dir::Down) => self.key(keys::Key::Quick),
            Gesture::Swipe(4, Dir::Left) => util::switch_desktop(true),
            Gesture::Swipe(4, Dir::Right) => util::switch_desktop(false),
            Gesture::Tap(4) => self.key(keys::Key::Notifications),
            _ => {}
        }
    }

    /// The new keys of the shortcut that waits for them, or nobody pressed any.
    pub fn chorded(&mut self, chord: Option<u16>) {
        let Some(i) = self.st.rebinding else { return };
        let new = match chord {
            None => None,
            Some(c) if c == VK_ESCAPE.0 => None,
            Some(c) if c == VK_BACK.0 => Some(0),
            Some(c) if keys::fits(c) => Some(c),
            // Not a shortcut: keep waiting.
            Some(_) => return,
        };
        self.st.rebinding = None;
        keys::CHORDING.store(false, Relaxed);
        self.cancel(Tick::Record);
        self.dirty |= topic::VIEW | topic::EDIT;
        if let Some(c) = new {
            self.set(|cfg| {
                let g = &mut cfg.general;
                if i == 1 {
                    // From before there were shortcuts of one's own.
                    g.settings_key = 0;
                }
                let all = [&mut g.find_chord, &mut g.settings_chord, &mut g.clips_chord, &mut g.snip_chord];
                // The same keys cannot mean two things.
                for (n, k) in all.into_iter().enumerate() {
                    if n == i { *k = c } else if *k == c { *k = 0 }
                }
            });
        }
        self.take_keys();
    }
    pub fn key(&mut self, k: keys::Key) {
        use keys::Key;
        let toggle = |a: &mut App, w: What, any: bool| {
            let here = a.here();
            let open = a.shown.panel.as_ref().filter(|_| !a.soft).map(|p| (&p.what, p.monitor));
            match answer(open, &w, here, any) {
                Answer::Close => a.close(true),
                Answer::Open => a.open(w, Some(here), None),
                Answer::Move => {
                    // The keyboard goes back to the same window as before.
                    let before = a.before;
                    a.close(false);
                    a.before = before;
                    a.open(w, Some(here), None)
                }
            }
        };
        match k {
            Key::Chord(c) => self.chorded(Some(c)),
            Key::Settings => toggle(self, What::Settings(Page::General), false),
            // Win again right after Win+E is no wish of its own, but what a slow keyboard or its program made of it.
            Key::Win if self.filed.is_some_and(|t| t.elapsed() < Duration::from_millis(400)) => {}
            Key::Win => {
                toggle(self, What::Start, true);
                self.tapped = (self.panel() == Some(&What::Start)).then(Instant::now);
            }
            Key::Search => toggle(self, What::Start, false),
            Key::Find => toggle(self, What::Find, false),
            Key::Run => toggle(self, What::Run, false),
            Key::Clips => toggle(self, What::Clips, false),
            Key::Sound => toggle(self, What::Quick(Quick::Sound), false),
            Key::Quick => toggle(self, What::Quick(Quick::Main), false),
            Key::Files => {
                self.filed = Some(Instant::now());
                self.act(Act::Files, self.keyboard())
            }
            Key::Tasks => self.act(Act::Tasks, self.keyboard()),
            Key::DeskMenu(x, y) => crate::parts::on_desktop(1, x, y),
            Key::DeskNear => crate::parts::on_desktop(0, 0, 0),
            Key::DeskKey => crate::parts::on_desktop(2, 0, 0),
            Key::DeskDismiss => crate::parts::on_desktop(6, 0, 0),
            Key::DeskLook(None) => crate::parts::on_desktop(4, 0, 0),
            Key::DeskLook(Some(held)) => crate::parts::on_desktop(5, held, 0),
            Key::DeskPaste => crate::parts::on_desktop(3, 0, 0),
            Key::Notifications => {
                if self.panel() == Some(&What::Home) && self.st.tab != Tab::Notes {
                    self.set_field(None);
                    self.st.tab = Tab::Notes;
                    self.open(What::Home, Some(self.here()), None);
                } else {
                    self.st.tab = Tab::Notes;
                    toggle(self, What::Home, false);
                }
            }
            Key::Tray => {
                self.open(What::Quick(Quick::Main), Some(self.here()), None);
                // The icons only have places once Quick settings has been painted.
                self.focus_tray = true;
            }
            Key::App(n, new) => {
                // Counted along the bar of the main screen, whatever the others show.
                let at = At { monitor: self.st.main, ..self.keyboard() };
                if let Some(id) = self.st.tasks_on(at.monitor).get(n).map(|t| t.id.clone()) {
                    self.act(if new { Act::NewWindow(id) } else { Act::App(id) }, at);
                }
            }
            Key::VolumeUp => self.volume(2),
            Key::VolumeDown => self.volume(-2),
            Key::Mute => {
                let _ = self.to.audio.send(audio::Cmd::ToggleMute);
                self.st.sound.muted ^= true;
                self.volume_shown();
            }
            Key::Switch(back) => {
                if self.st.switch.is_empty() {
                    self.windows();
                    self.switch_all = self.st.wins.iter().map(|w| w.hwnd).collect();
                    self.st.switch = self.switch_all.clone();
                    self.st.selected = self.st.switch.iter().position(|&h| h == self.st.active)
                        .unwrap_or_else(|| if back { 0 } else { self.st.switch.len().saturating_sub(1) });
                    self.st.drafts.remove(&Field::Filter);
                    // A quick press switches at once, without showing anything.
                    self.after(Tick::Switcher, 90);
                }
                self.choose(if back { -1 } else { 1 });
            }
            Key::Snip => self.snip(false),
            Key::Record => self.act(Act::Record(true), self.keyboard()),
            Key::Own(k) => self.own_key(k, self.keyboard()),
            Key::Recorded(k) => self.recorded(k),
            Key::SwitchOpen(back) => {
                let step = if back { -1 } else { 1 };
                if self.panel() == Some(&What::Switcher) && !self.st.switch.is_empty() {
                    self.choose(step);
                    return;
                }
                self.clear_switch();
                self.windows();
                self.switch_all = self.st.wins.iter().map(|w| w.hwnd).collect();
                self.st.switch.clone_from(&self.switch_all);
                if self.st.switch.is_empty() { return; }
                self.st.selected = self.st.switch.iter().position(|&h| h == self.st.active).unwrap_or(0);
                self.st.drafts.remove(&Field::Filter);
                self.choose(step);
                self.open(What::Switcher, Some(self.here()), None);
            }
            Key::Native(k, shift) => self.native(VIRTUAL_KEY(k), shift),
            Key::Layout => self.after(Tick::Layout, 60),
            Key::SwitchKey(k) => self.switch_key(VIRTUAL_KEY(k)),
            Key::SwitchDone => {
                let to = self.st.switch.get(self.st.selected).copied();
                self.end_switch(to.is_none());
                if let Some(h) = to {
                    self.raise(h);
                }
            }
        }
    }
    /// What Windows does with Win and a letter. Only asked for when Windows did not get to see the keys.
    pub(crate) fn native(&mut self, k: VIRTUAL_KEY, shift: bool) {
        let program = match k {
            VK_L => return util::session::lock(),
            VK_SPACE => return self.next_layout(shift, true),
            VK_UP | VK_DOWN | VK_LEFT | VK_RIGHT => {
                let dir = if k == VK_LEFT { -1 } else { (k == VK_RIGHT) as i32 };
                return wins::snap(wins::foreground(), dir, k == VK_UP);
            }
            VK_S if shift => return self.snip(false),
            VK_G => "ms-gamebar:",
            VK_I => "ms-settings:",
            VK_P => "DisplaySwitch.exe",
            VK_E => {
                let own = self.st.general().own_files;
                return util::thread("open", move || crate::parts::open(true, own));
            }
            VK_R if self.st.general().run_window => return self.key(keys::Key::Run),
            VK_R => {
                self.close(false);
                return util::thread("run", || {
                    if smooth_platform::shell::active() {
                        smooth_platform::shell::run_dialog();
                    } else {
                        taskbar::run_dialog();
                    }
                });
            }
            VK_D | VK_M => return self.show_desktop(),
            _ => return,
        };
        self.close(false);
        util::thread("open", move || {
            util::run(program, "", false);
        });
    }
    fn choose(&mut self, by: isize) {
        let n = self.st.switch.len();
        if n > 0 {
            self.st.selected = (self.st.selected as isize + by).rem_euclid(n as isize) as usize;
            self.dirty |= topic::VIEW;
        }
    }
    pub fn open_switcher(&mut self) {
        if keys::SWITCHING.load(Relaxed) && !self.switch_all.is_empty() {
            self.open(What::Switcher, Some(self.here()), None);
        }
    }
    fn end_switch(&mut self, back: bool) {
        if self.panel() == Some(&What::Switcher) {
            self.close(back);
        } else {
            self.clear_switch();
        }
    }
    pub fn clear_switch(&mut self) {
        self.cancel(Tick::Switcher);
        keys::SWITCHING.store(false, Relaxed);
        self.st.switch.clear();
        self.switch_all.clear();
    }
    fn switch_key(&mut self, k: VIRTUAL_KEY) {
        let filter = !self.st.draft(Field::Filter).is_empty();
        match k {
            VK_ESCAPE => return self.end_switch(true),
            VK_LEFT => return self.choose(-1),
            VK_RIGHT | VK_TAB => return self.choose(1),
            VK_UP | VK_DOWN => return self.go_switcher(if k == VK_UP { -1.0 } else { 1.0 }),
            VK_DELETE => {
                if let Some(h) = self.st.switch.get(self.st.selected).copied() {
                    self.close_window(h);
                    self.st.wins.retain(|x| x.hwnd != h);
                    self.st.switch.retain(|x| *x != h);
                    self.switch_all.retain(|x| *x != h);
                    self.st.selected = self.st.selected.min(self.st.switch.len().saturating_sub(1));
                    self.dirty |= topic::ALL;
                }
                return;
            }
            VK_RETURN => return self.key(keys::Key::SwitchDone),
            VIRTUAL_KEY(0x31..=0x39) if !filter => {
                let i = (k.0 - VK_1.0) as usize;
                if i < self.st.switch.len() {
                    self.st.selected = i;
                    self.key(keys::Key::SwitchDone);
                }
                return;
            }
            VK_BACK => self.st.drafts.entry(Field::Filter).or_default().delete(Move::Left),
            _ => {
                let c = unsafe { char::from_u32(MapVirtualKeyW(k.0 as u32, MAPVK_VK_TO_CHAR) & 0xffff) };
                let Some(c) = c.filter(|c| c.is_alphanumeric() || *c == ' ') else { return };
                self.st.drafts.entry(Field::Filter).or_default().insert(&c.to_lowercase().to_string());
            }
        }
        self.filter_switcher();
    }
    /// One row up or down.
    fn go_switcher(&mut self, dy: f32) {
        let Some((n, slot)) = self.front() else { return };
        let Some(s) = self.screens[n].surface(slot) else { return };
        // Between them are the buttons that close.
        let tiles = || s.page.out.spots.iter().filter(|s| matches!(s.act, Act::Window(_)));
        let Some(here) = tiles().nth(self.st.selected).map(|s| s.r) else { return };
        let best = tiles().enumerate().filter(|(_, s)| (s.r.y - here.y) * dy > 1.0).min_by(|a, b| {
            let d = |r: &Rect| (r.y - here.y).abs() * 10.0 + (r.cx() - here.cx()).abs();
            d(&a.1.r).total_cmp(&d(&b.1.r))
        });
        if let Some((i, _)) = best {
            self.st.selected = i;
            self.dirty |= topic::VIEW;
        }
    }
    fn filter_switcher(&mut self) {
        let q = self.st.draft(Field::Filter).trim().to_string();
        let st = &self.st;
        let fits = |h: &isize| {
            let Some(w) = st.wins.iter().find(|w| w.hwnd == *h) else { return false };
            let app = st.owner.get(h).map(|o| st.app_name(o)).unwrap_or_default();
            q.is_empty() || smooth_core::search::score(&q, &app).max(smooth_core::search::score(&q, &w.title)).is_some()
        };
        let v: Vec<isize> = self.switch_all.iter().filter(|h| fits(h)).copied().collect();
        self.st.switch = v;
        self.st.selected = 0;
        self.dirty |= topic::VIEW | topic::EDIT;
        if self.waiting(Tick::Switcher) {
            self.later(Tick::Switcher, 0);
        }
    }

    /// Put a panel that opened by itself under the user's control.
    fn keep_open(&mut self, h: isize) {
        self.soft = false;
        self.cancel(Tick::Unhover);
        if !self.run.hands_off {
            let front = wins::foreground();
            if !self.screens.iter().any(|s| s.input == front) {
                self.before = front;
            }
            win::focus(h);
        }
    }

    // Dragging from other programs.

    pub fn dragged(&mut self, h: isize, at: Option<(i32, i32)>, app: bool) {
        let Some(n) = self.index(h) else { return };
        match at {
            Some((sx, sy)) => {
                self.last = (sx, sy);
                self.at_the_edge(n);
                let (x, y) = self.screens[n].desktop_point(sx, sy);
                let screen = &self.screens[n];
                let hit = screen.hit(&self.st, x, y);
                let on_pill = matches!(hit, Some((Slot::Bar(Island::Pill), _)));
                use crate::app::DragTarget;
                let (l,t,r,b) = screen.area(&self.st);
                let target = if hit.is_none() && (l..r).contains(&sx) && (t..b).contains(&sy) { Some(DragTarget::Desktop(screen.m.id)) } else { hit.and_then(|(slot, place)| {
                    if !matches!(slot, Slot::Bar(_)) { return None; }
                    let (spot, _) = screen.spot(slot, place?)?;
                    match &spot.act {
                        // A program is to go beside it, and not to be opened with it.
                        Act::App(_) if app => None,
                        Act::Toggle(What::Start) if app => Some(DragTarget::Start(screen.m.id)),
                        Act::App(id) => self.windows_of(id, screen.m.id).first().copied().map(DragTarget::Window),
                        Act::ShowDesktop => Some(DragTarget::Desktop(screen.m.id)),
                        _ => None,
                    }
                }) };
                if self.drag_target != target {
                    self.drag_target = target;
                    self.cancel(Tick::DragActivate);
                    if target.is_some() { self.after(Tick::DragActivate, 450); }
                }
                if on_pill && self.shown.panel.is_none() && self.st.cfg.home.stash {
                    (self.st.tab, self.st.day) = (Tab::Stash, self.st.today());
                    if let (m, Some(r)) = (self.screens[n].m.id, self.screens[n].island(Island::Pill)) {
                        self.open_soft(What::Home, m, r);
                    }
                }
                self.cancel(Tick::Unhover);
            }
            None => {
                self.drag_target = None;
                self.cancel(Tick::DragActivate);
                self.after(Tick::Unhover, 350);
            }
        }
    }
    pub fn dropped(&mut self, _h: isize, files: Vec<String>, text: Option<String>) {
        use smooth_core::stash::StashKind;
        let desktop = matches!(self.drag_target, Some(crate::app::DragTarget::Desktop(_)));
        self.drag_target = None;
        self.cancel(Tick::DragActivate);
        if desktop { return; }
        let to = self.pins_at();
        let (apps, files): (Vec<String>, Vec<String>) = files.into_iter().partition(|f| to.is_some() && smooth_platform::apps::may_start(f));
        if let Some(to) = to.filter(|_| !apps.is_empty()) {
            // Reading a shortcut can take a moment, on a network.
            let link = self.link.clone();
            util::thread("pins", move || {
                let (mut pins, mut others) = (vec![], vec![]);
                for f in apps {
                    match smooth_platform::apps::to_pin(&f) {
                        Some(s) => pins.push(s),
                        None => others.push(f),
                    }
                }
                link.send(crate::jobs::Msg::Pinned(pins, to, others));
            });
        }
        if !files.is_empty() {
            self.keep(StashKind::Files(files));
        } else if let Some(t) = text.filter(|t| !t.trim().is_empty()) {
            self.keep(StashKind::Text(t));
        }
        self.after(Tick::Unhover, 1200);
    }
    /// Where a program is pinned that is dropped at the pointer.
    fn pins_at(&self) -> Option<crate::jobs::PinTo> {
        use crate::jobs::PinTo;
        let (sx, sy) = self.last;
        let s = self.screens.iter().find(|s| s.m.id == util::monitor_at(sx, sy))?;
        let (x, y) = s.desktop_point(sx, sy);
        let (slot, place) = s.hit(&self.st, x, y)?;
        let on = s.surface(slot)?;
        match &on.what {
            What::Start | What::StartFolder(_) if !(slot == Slot::Bar(Island::Apps) && s.on_apps(&self.st, x, y)) => Some(PinTo::Start),
            // Or its row along the edge of Start.
            What::Start | What::Island(Island::Apps) => {
                if place.and_then(|p| s.spot(slot, p)).is_some_and(|p| matches!(p.0.act, Act::Toggle(What::Start))) {
                    return Some(PinTo::Start);
                }
                let (edge, along) = (s.edge, s.along(sx, sy));
                let next = on.page.out.spots.iter().filter_map(|p| match &p.act {
                    Act::App(id) => Some((edge.turn(p.r.offset(on.rect.x, on.rect.y).center_point()).0, id)),
                    _ => None,
                });
                Some(PinTo::Bar(next.filter(|n| n.0 > along).min_by(|a, b| a.0.total_cmp(&b.0)).map(|n| n.1.clone())))
            }
            _ => None,
        }
    }
    /// Pin what was dropped.
    pub fn pin_dropped(&mut self, ids: Vec<String>, to: crate::jobs::PinTo) {
        use crate::jobs::PinTo;
        use smooth_core::tasks::put_pin;
        if ids.is_empty() {
            return;
        }
        match to {
            PinTo::Start => self.arrange(|p| ids.iter().for_each(|id| p.set_pin(id, true))),
            PinTo::Bar(next) => {
                let mut pins = self.st.pins().to_vec();
                for id in &ids {
                    put_pin(&mut self.st.order, id, next.as_deref());
                    // The next one may only be running. Then it goes before the pin that follows.
                    let after = next.as_ref().and_then(|n| self.st.order.iter().skip_while(|o| *o != n).find(|o| pins.contains(o)).cloned());
                    put_pin(&mut pins, id, after.as_deref());
                }
                self.set(|c| {
                    c.bar.pins = Some(pins);
                    c.bar.hidden_apps.retain(|h| !ids.contains(h));
                });
                self.windows();
            }
        }
    }
    /// Asked for by a screen reader.
    pub fn asked(&mut self, h: isize, id: usize, what: Ask) {
        let Some((slot, place)) = crate::uia::decode(id) else { return };
        let Some(n) = self.index(h) else { return };
        let Some((s, r)) = self.screens[n].spot(slot, place).map(|(s, r)| (s.clone(), r)) else { return };
        match (what, &s.act) {
            (Ask::Focus, _) => self.focus_on(n, slot, place),
            (Ask::Value(v), Act::Slide(x)) => {
                self.slide_to(x, v);
                self.slide_end(x);
            }
            (Ask::Text(t), Act::Field(f)) => {
                self.set_field(Some(*f));
                self.st.drafts.insert(*f, TextBox::new(&t));
                self.dirty |= topic::EDIT;
                self.edited(*f);
            }
            _ => self.act(s.act, At { monitor: self.screens[n].m.id, slot, from: r, x: r.x, y: r.bottom() }),
        }
    }

    /// Beside the pointer, far enough for its shadow not to change the colour being picked.
    pub fn cursor_tip(&mut self, text: String, x: i32, y: i32) {
        let id = util::monitor_at(x, y);
        let Some(s) = self.screens.iter().find(|s| s.m.id == id) else { return };
        let (ux, uy) = s.point(x - s.m.x, y - s.m.y);
        let side = if ux + 180.0 > s.ctx.w { -90.0 } else { 90.0 };
        self.shown.picker = Some(Panel { what: What::Tip(text), monitor: id, from: rect(ux + side - 20.0, uy + 10.0, 40.0, 20.0) });
        self.dirty |= topic::VIEW;
    }
}

fn first_tray<'a>(mut spots: impl Iterator<Item = (Place, &'a Act)>) -> Option<Place> {
    spots.find_map(|(p, a)| matches!(a, Act::Tray(_)).then_some(p))
}

/// What a key for a panel does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Answer {
    Open,
    Close,
    /// What is open is on another screen than the pointer.
    Move,
}
/// `open`: the panel that is open and its screen. `any`: the key closes every panel, not only its own.
fn answer(open: Option<(&What, isize)>, key: &What, here: isize, any: bool) -> Answer {
    match open {
        Some((w, _)) if !any && w != key => Answer::Open,
        Some((_, screen)) if screen == here => Answer::Close,
        Some(_) => Answer::Move,
        None => Answer::Open,
    }
}

fn pointer_moved(origin: &mut Option<(i32, i32)>, at: (i32, i32)) -> bool {
    match *origin {
        Some(start) if (at.0 - start.0).abs().max((at.1 - start.1).abs()) <= 4 => false,
        Some(_) => {
            *origin = None;
            true
        }
        None => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn win_b_skips_controls_and_hidden_icons() {
        let controls = [(Place::Chrome(0), &Act::Wifi(true))];
        assert_eq!(first_tray(controls.into_iter()), None);
        let icons = [(Place::Chrome(1), &Act::Tray(3)), (Place::Chrome(2), &Act::Tray(6))];
        assert_eq!(first_tray(controls.into_iter().chain(icons)), Some(Place::Chrome(1)));
    }

    #[test]
    fn a_key_opens_its_panel_where_the_pointer_is() {
        let (start, home, clips) = (What::Start, What::Home, What::Clips);
        assert_eq!(answer(None, &start, 1, true), Answer::Open);
        assert_eq!(answer(Some((&start, 1)), &start, 1, true), Answer::Close);
        assert_eq!(answer(Some((&start, 1)), &start, 2, true), Answer::Move);
        // The Windows key closes whatever is open, but only on its own screen.
        assert_eq!(answer(Some((&home, 1)), &start, 1, true), Answer::Close);
        assert_eq!(answer(Some((&home, 1)), &start, 2, true), Answer::Move);
        assert_eq!(answer(Some((&start, 1)), &clips, 1, false), Answer::Open);
        assert_eq!(answer(Some((&clips, 1)), &clips, 2, false), Answer::Move);
    }

    #[test]
    fn switcher_ignores_still_cursor_until_it_moves() {
        let mut origin = Some((500, 300));
        assert!(!pointer_moved(&mut origin, (500, 300)));
        assert!(!pointer_moved(&mut origin, (504, 297)));
        assert_eq!(origin, Some((500, 300)));
        assert!(pointer_moved(&mut origin, (505, 300)));
        assert_eq!(origin, None);
        assert!(pointer_moved(&mut origin, (500, 300)));
    }
}
