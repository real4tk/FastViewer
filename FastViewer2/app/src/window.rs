// The window shell: our own title bar (Windows still does moving, snapping, resizing edges, the maximize button's snap
// layouts on Windows 11, the system menu), DPI changes, dark frame, cloaked test windows. And the event loop: input
// goes to the UI, frames are built only when something changed and are paced by the screen's refresh.
use crate::a11y::{self, A11y, WM_APP_A11Y};
use crate::util::ClampOk;
use crate::anim;
use crate::gfx::{Done, Gfx, Msg, Pacer};
use crate::ui::{Cursor, Ev, HitKind, Ui};
use crate::util::{self, Rect};
use std::{cell::RefCell, sync::Arc, sync::atomic::Ordering};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::{Dwm::*, Gdi::*},
        System::{LibraryLoader::GetModuleHandleW, Threading::INFINITE},
        UI::{
            Controls::*,
            HiDpi::*,
            Input::{Ime::*, KeyboardAndMouse::*},
            WindowsAndMessaging::*,
        },
    },
    core::*,
};

pub const WM_APP_IMAGE: u32 = WM_APP + 1;
/// The rounded region again, just after an activation change has been drawn (corner bars, 4 Dec 2026).
const WM_APP_REROUND: u32 = WM_APP + 22;
/// Tests (vtest_behind): nudge the glass now, as a change behind the window does.
pub const WM_APP_GLASSPOKE: u32 = WM_APP + 47;
/// A full-screen window that isn't exactly its screen any more (moved by Win+Shift+arrow, its screen changed): again.
const WM_APP_REFIT: u32 = WM_APP + 50;
/// The screens changed (one switched off, unplugged, another size) and Windows is done moving windows: is this one
/// still where it can be seen? Asked by timer 7, a moment after the last change.
pub const WM_APP_SCREENS: u32 = WM_APP + 51;
const SCREENS_TIMER: usize = 7;
/// The acrylic switched off and on again once the rounded region is in place (apply_round).
const WM_APP_REACCENT: u32 = WM_APP + 48;
pub static RESIZE_N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
pub static RESIZE_US: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
pub static RESIZE_MAX_US: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

pub enum Act {
    Minimize,
    MaxRestore,
    Close,
    SetPos(RECT),
    /// The window takes a new shape by itself (the mini player on the next file): the picture for the new size is
    /// drawn and handed over first, the window is resized right after, so both reach the screen together.
    /// (Resized first, the window showed the old picture in the new shape for 20-30 ms.)
    Reshape(RECT),
    Raise(accesskit_windows::QueuedEvents),
    SetDark(bool),
    SetTitle(String),
    FullScreen(bool),
    /// The window becomes something else (the mini player, back): as `Call`, but nothing in between is seen
    /// (`Unseen`), also when full screen comes right before or after it.
    Shape(Box<dyn FnOnce(HWND)>),
    /// The inside again for the window's size and scale now (after a move to a screen with another scale).
    Rescale,
    Topmost(bool),
    /// Runs with the window handle outside the UI borrow (modal dialogs: Open, Save as, Open with).
    Call(Box<dyn FnOnce(HWND)>),
}

/// What an app (the demo now, FastViewer later) can use while handling an event.
pub struct Ctx<'a> {
    pub ui: &'a mut Ui,
    pub acts: &'a mut Vec<Act>,
    pub maxed: bool,
    pub gfx: &'a Gfx,
    pub hwnd: HWND,
}

pub trait App {
    fn title(&self) -> String;
    /// The first picture is ready to draw (the window is shown once it is, or after 400 ms).
    fn ready(&self) -> bool {
        true
    }
    /// The window changed size (after the UI's layout).
    fn resized(&mut self, _c: &mut Ctx) {}
    fn as_viewer(&mut self) -> Option<&mut crate::viewer::Viewer> {
        None
    }
    fn event(&mut self, c: &mut Ctx, ev: Ev);
    /// Keys the UI did not use (shortcuts).
    fn key(&mut self, _c: &mut Ctx, _vk: u16, _shift: bool, _ctrl: bool) -> bool {
        false
    }
    /// A key with Alt held that no control wanted (true = used; false leaves it to Windows: Alt+F4, the menu).
    fn key_alt(&mut self, _c: &mut Ctx, _vk: u16, _shift: bool, _ctrl: bool) -> bool {
        false
    }
    fn wheel(&mut self, _c: &mut Ctx, _notches: f32) {}
    /// Pointer moved anywhere in the window (controls fading in again).
    fn activity(&mut self, _c: &mut Ctx) {}
    /// The pointer left the window (client and frame both).
    fn pointer_left(&mut self, _c: &mut Ctx) {}
    fn timers(&mut self, _c: &mut Ctx) {}
    /// After each round of input, events and timers (window.rs `kick`).
    fn after_input(&mut self, _c: &mut Ctx) {}
    /// A frame is about to be drawn (what depends on where the bars stand gets its place).
    fn before_frame(&mut self, _c: &mut Ctx) {}
    fn next_timer(&self) -> f64 {
        f64::INFINITY
    }
    fn image_ready(&mut self, _c: &mut Ctx, _id: u32, _w: u32, _h: u32) {}
    /// The graphics card was lost and its devices made again: every picture this window had on it must be made
    /// again (the window draws everything again by itself).
    fn device_reset(&mut self, _c: &mut Ctx) {}
    /// Every frame tick (tests drive themselves from here). Return true to keep ticking.
    fn tick(&mut self, _c: &mut Ctx) -> bool {
        false
    }
    /// The app has work for the next ticks of its own (a playing video, a video due to start), whatever the UI
    /// draws: checked after every input, timer and message, so nothing waits for the mouse to move.
    fn wants_ticks(&self) -> bool {
        false
    }
    /// The app wants every click, also outside the window, with a crosshair (the colour picker's eyedropper).
    fn captures_pointer(&self) -> bool {
        false
    }
    /// A press here goes to the app's drag_begin first, even over a panel of the UI (the trim bar's filmstrip and
    /// handles lie on the bar's glass panel, which would otherwise take the press: 6 Dec 2026, found by the visible
    /// test with the real mouse; the hidden tests called drag_begin directly).
    fn takes_press(&self, _ui: &Ui, _x: f32, _y: f32) -> bool {
        false
    }
    /// A key the app handles before the UI's focused control (Space while trimming: only play / pause, never a
    /// button of the trim bar that has the keyboard focus; the user, 6 Dec 2026).
    fn takes_key(&self, _ui: &Ui, _vk: u16) -> bool {
        false
    }
    /// The cursor while the app has the pointer: 0 = a crosshair, 1 = the arrow, 2 = the move cross.
    fn capture_cursor(&self) -> u8 {
        0
    }
    /// The app's own cursor at a point (DIPs) over the client area: 0 = the UI's; 2 move cross, 3 NW-SE, 4 NE-SW,
    /// 5 W-E, 6 N-S, 7 crosshair, 8 the hand (round 6: the crop frame's sides and corners, as in 1.32.1).
    fn cursor_at(&self, _ui: &Ui, _x: f32, _y: f32) -> u8 {
        0
    }
    fn maximized_changed(&mut self, _c: &mut Ctx, _maxed: bool) {}
    /// Any window message first (the app's own WM_APP messages, dropped files, show/hide); Some = handled.
    fn msg(&mut self, _c: &mut Ctx, _msg: u32, _wp: WPARAM, _lp: LPARAM) -> Option<LRESULT> {
        None
    }
    /// Left button pressed where no control takes it (e.g. on the picture): true = the app drags from here
    /// (it then gets `drag_move` / `drag_end` until the button goes up). `clicks` = 2 for a double-click.
    fn drag_begin(&mut self, _c: &mut Ctx, _x: f32, _y: f32, _clicks: u32) -> bool {
        false
    }
    fn drag_move(&mut self, _c: &mut Ctx, _x: f32, _y: f32) {}
    fn drag_end(&mut self, _c: &mut Ctx, _x: f32, _y: f32) {}
    /// The top bar was pulled in full screen: leaves full screen (true), or nothing happens (false).
    fn pull_out(&mut self, _c: &mut Ctx) -> bool {
        false
    }
}

pub struct Win {
    pub hwnd: HWND,
    pub ui: Ui,
    pub gfx: Gfx,
    pub pacer: Pacer,
    pub app: Box<dyn App>,
    a11y: Option<A11y>,
    acts: Vec<Act>,
    pub ticking: bool,
    timer_at: f64,
    tracking: bool,
    nc_tracking: bool,
    in_sizemove: bool,
    pub maxed: bool,
    pub dpi: u32,
    high_surrogate: Option<u16>,
    pub frames_sent: u64,
    /// The screen's composed frames counted while this window animates (Settings > About > Screen, phase 5):
    /// (when it began, DWM's frame number then); 0 = not animating.
    pub anim_from: (f64, u64),
    pub app_ticks: bool,
    /// The app is dragging (panning the picture) since a press it took.
    app_drag: bool,
    /// The last left press went to the picture (the app's own press path), not to a control, a dialog or a menu.
    last_press_free: bool,
    /// Where the pointer last counted as moved by a person (`moved_enough`).
    still_at: (f32, f32),
    /// A double-click's second press was dropped: its button-up is dropped too.
    drop_up: bool,
    /// The size (pixels) the window's inside was last laid out and drawn for.
    drawn_px: (i32, i32),
}

thread_local! { pub static WIN: RefCell<Option<Win>> = const { RefCell::new(None) }; }

thread_local! {
    /// The key being handled is held down and Windows repeats it.
    pub static KEY_HELD: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

fn lo(l: isize) -> i32 {
    (l & 0xffff) as i16 as i32
}
fn hi(l: isize) -> i32 {
    ((l >> 16) & 0xffff) as i16 as i32
}

/// More than 2 pixels away from there.
fn really_moved(from: (f32, f32), to: (f32, f32), scale: f32) -> bool {
    (to.0 - from.0).abs() * scale > 2.5 || (to.1 - from.1).abs() * scale > 2.5
}
#[cfg(test)]
#[test]
fn a_shaken_desk_is_not_a_move() {
    let still = (100.0, 100.0);
    for (x, y) in [(101.0, 100.0), (102.0, 98.0), (99.0, 102.0)] {
        assert!(!really_moved(still, (x, y), 1.0));
    }
    assert!(really_moved(still, (103.0, 100.0), 1.0));
    // the same pixels on a 200% screen are half the DIPs
    assert!(!really_moved(still, (101.0, 100.0), 2.0) && really_moved(still, (101.5, 100.0), 2.0));
    // the first move after the pointer came in
    assert!(really_moved((f32::NEG_INFINITY, 0.0), still, 1.0));
}

impl Win {
    fn s(&self) -> f32 {
        if let Some(f) = forced_scale() {
            return f;
        }
        self.dpi as f32 / 96.0
    }

    /// Runs `f` with the app and a context (before `run`: the first file is opened this way).
    pub fn with_app(&mut self, f: impl FnOnce(&mut dyn App, &mut Ctx)) {
        self.ctx_do(f);
    }

    fn ctx_do(&mut self, f: impl FnOnce(&mut dyn App, &mut Ctx)) {
        let mut c = Ctx { ui: &mut self.ui, acts: &mut self.acts, maxed: self.maxed, gfx: &self.gfx, hwnd: self.hwnd };
        f(self.app.as_mut(), &mut c);
    }

    fn drain_events(&mut self) {
        for _ in 0..8 {
            if self.ui.events.is_empty() {
                break;
            }
            let evs = std::mem::take(&mut self.ui.events);
            for e in evs {
                self.ctx_do(|a, c| a.event(c, e.clone()));
            }
        }
    }

    /// After input or a timer: start ticking if anything must be drawn, and book the next timer.
    pub fn kick(&mut self) {
        self.drain_events();
        self.ctx_do(|a, c| a.after_input(c));
        self.drain_events();

        if !self.app_ticks && self.app.wants_ticks() {
            self.app_ticks = true;
        }
        if self.ui.needs_frame() || self.app_ticks {
            if !self.ticking {
                self.ticking = true;
                self.pacer.want(true);
            }
        }
        self.schedule_timer();
    }

    fn schedule_timer(&mut self) {
        // A wake time from the last frame (e.g. "a compositor fade ends then") that has passed with nothing left to
        // draw: forget it. Kept, it re-armed a 1 ms timer forever (~64 wake-ups a second after the bars faded:
        // the 0.2% idle CPU of phase 1a).
        if self.ui.wake <= anim::clock() && !self.ui.needs_frame() {
            self.ui.wake = f64::INFINITY;
        }
        let at = self.ui.wake.min(self.ui.next_timer()).min(self.app.next_timer());
        if at.is_finite() {
            if (at - self.timer_at).abs() > 0.001 {
                let ms = ((at - anim::clock()) * 1000.0).ceil().max(1.0) as u32;
                unsafe {
                    SetTimer(Some(self.hwnd), 1, ms, None);
                }
                self.timer_at = at;
            }
        } else if self.timer_at.is_finite() {
            unsafe {
                let _ = KillTimer(Some(self.hwnd), 1);
            }
            self.timer_at = f64::INFINITY;
        }
    }

    /// One screen refresh: run app ticks, build a frame if needed.
    pub fn tick(&mut self) {
        let t = self.pacer.last_vblank();
        anim::set_now(if t > 0.0 { t.max(anim::now()) } else { anim::clock() });
        let mut keep = false;
        self.ctx_do(|a, c| keep = a.tick(c));
        self.app_ticks = keep;
        self.drain_events();
        self.frame(None);
        if !self.ticking {
            self.pacer.want(false);
        }
    }

    pub fn frame(&mut self, done: Option<Arc<Done>>) {
        if !self.ui.needs_frame() && done.is_none() {
            self.ticking = self.app_ticks;
            self.schedule_timer();
            // nothing left to draw: an animation that was counted has ended here (About > Screen's fps; the last
            // animated frame itself still said "active", so without this the count never closed)
            self.count_anim(false);
            return;
        }
        self.ctx_do(|a, c| a.before_frame(c));
        let (f, active) = self.ui.build_frame(done);
        if let Some(f) = f {
            self.gfx.send(Msg::Frame(self.hwnd.0 as isize, f));
            self.frames_sent += 1;
        }
        self.ticking = active || self.ui.needs_frame() || self.app_ticks;
        self.pacer.want(self.ticking);
        self.schedule_timer();
        self.update_a11y();
        self.count_anim(active);
    }

    /// The last animation's real frames a second: the frames this window drew from its start to its end, over the
    /// time it took (0.08-3 s stretches only: a playing video ticks for minutes and is no animation). For Settings >
    /// About > Screen. (Phase 5: Windows 10's DWM frame counter hardly moves, so the window's own frames are counted.)
    fn count_anim(&mut self, active: bool) {
        let sent = self.frames_sent as u64;
        if active && self.anim_from.0 == 0.0 {
            // (this frame is the animation's first one)
            self.anim_from = (anim::clock(), sent.saturating_sub(1).max(1));
        } else if !active && self.anim_from.0 > 0.0 {
            let dt = anim::clock() - self.anim_from.0;
            // (the frame that ends it, the resting one, isn't part of it)
            let df = sent.saturating_sub(self.anim_from.1).saturating_sub(1);
            if (0.08..3.0).contains(&dt) && df >= 3 {
                anim::LAST_ANIM_FPS.store((df as f64 / dt).to_bits(), std::sync::atomic::Ordering::Relaxed);
            }
            self.anim_from = (0.0, 0);
        }
    }

    fn update_a11y(&mut self) {
        if !self.ui.a11y_dirty {
            return;
        }
        self.ui.a11y_dirty = false;
        let title = self.app.title();
        if let Some(a) = self.a11y.as_mut() {
            let ui = &self.ui;
            if let Some(ev) = a.adapter.update_if_active(|| a11y::build(ui, &title)) {
                self.acts.push(Act::Raise(ev));
            }
        }
    }

    /// Draw now and wait until it is on screen (resizing: the picture always matches the window).
    fn frame_sync(&mut self) {
        self.frame_sync_ms(100);
    }
    fn frame_sync_ms(&mut self, ms: u64) -> bool {
        let d = Arc::new(Done::default());
        anim::set_now(anim::clock().max(anim::now()));
        self.frame(Some(d.clone()));
        d.wait(ms)
    }

    fn resized(&mut self, w: i32, h: i32) {
        if w <= 0 || h <= 0 {
            return;
        }
        let s = self.s();
        // (already drawn for this size: `Act::Reshape` draws first and resizes the window after. The same size at
        // another scale is another picture: a window moved between two screens)
        if self.drawn_px == (w, h) && (self.ui.scale - s).abs() < 0.001 {
            return;
        }
        self.drawn_px = (w, h);
        self.ui.win_px = (w, h);
        self.ui.apply_view(s);
        self.ctx_do(|a, c| a.resized(c));
        let m = unsafe { IsZoomed(self.hwnd).as_bool() };
        if m != self.maxed {
            self.maxed = m;
            self.ctx_do(|a, c| a.maximized_changed(c, m));
        }
        let t0 = std::time::Instant::now();
        self.frame_sync();
        // While the user drags an edge: wait until the screen has shown this size before Windows sends the next one.
        // A size is drawn in ~4 ms, so with a real mouse (1000 moves a second) FastViewer handed over ~250 sizes a
        // second, faster than the screen shows them: they queued and the screen trailed the mouse by 0.4 - 1.6 s, in
        // every look (5 Dec report: the window lagged about a second behind the mouse; tests\visible-glass.sh
        // batch3). `--resize-throttle 0`: off (tests).
        if self.in_sizemove && resize_throttle() {
            unsafe {
                let _ = windows::Win32::Graphics::Dwm::DwmFlush();
            }
        }
        let us = t0.elapsed().as_micros() as u64;
        RESIZE_N.fetch_add(1, Ordering::Relaxed);
        RESIZE_US.fetch_add(us, Ordering::Relaxed);
        RESIZE_MAX_US.fetch_max(us, Ordering::Relaxed);
    }

    fn client_pt(&self, lp: LPARAM, screen: bool) -> (f32, f32) {
        let mut p = POINT { x: lo(lp.0), y: hi(lp.0) };
        if screen {
            unsafe {
                let _ = ScreenToClient(self.hwnd, &mut p);
            }
        }
        let s = self.s();
        let (ox, oy) = self.ui.origin_px;
        ((p.x - ox) as f32 / s, (p.y - oy) as f32 / s)
    }

    fn input_now(&self) {
        anim::set_now(anim::clock().max(anim::now()));
    }

    fn ime_position(&mut self) {
        let s = self.s();
        let r = self.ui.focus.map(|f| self.ui.n(f).rect).unwrap_or_default();
        let th = self.ui.theme.clone();
        let mut cr = None;
        if let Some(f) = self.ui.focus {
            if let crate::ui::Kind::TextBox(tb) = &self.ui.nodes[f].kind {
                cr = Some(tb.caret_rect(&mut self.ui.text, &th, r));
            }
        }
        let Some(cr) = cr else { return };
        unsafe {
            let himc = ImmGetContext(self.hwnd);
            if himc.is_invalid() {
                return;
            }
            let pt = POINT { x: (cr.x * s) as i32, y: (cr.y * s) as i32 };
            let cf = COMPOSITIONFORM { dwStyle: CFS_POINT, ptCurrentPos: pt, rcArea: RECT::default() };
            let _ = ImmSetCompositionWindow(himc, &cf);
            let cand = CANDIDATEFORM {
                dwIndex: 0,
                dwStyle: CFS_EXCLUDE,
                ptCurrentPos: pt,
                rcArea: RECT { left: pt.x, top: pt.y, right: pt.x + 1, bottom: ((cr.y + cr.h) * s) as i32 },
            };
            let _ = ImmSetCandidateWindow(himc, &cand);
            let _ = ImmReleaseContext(self.hwnd, himc);
        }
    }

    fn ime_enable(&mut self) {
        let on = self.ui.focus.map(|f| matches!(self.ui.n(f).kind, crate::ui::Kind::TextBox(_))).unwrap_or(false);
        unsafe {
            if on {
                let _ = ImmAssociateContextEx(self.hwnd, HIMC::default(), IACE_DEFAULT);
            } else {
                ImmAssociateContext(self.hwnd, HIMC::default());
            }
        }
    }

    fn ime_string(&self, himc: HIMC, kind: IME_COMPOSITION_STRING) -> String {
        unsafe {
            let n = ImmGetCompositionStringW(himc, kind, None, 0);
            if n <= 0 {
                return String::new();
            }
            let mut buf = vec![0u16; n as usize / 2];
            ImmGetCompositionStringW(himc, kind, Some(buf.as_mut_ptr() as _), n as u32);
            String::from_utf16_lossy(&buf)
        }
    }

    /// Handles a message; None = let Windows do it.
    /// A shake of the desk moves the pointer a pixel or two: that doesn't bring the controls back (VLC leaves out moves
    /// up to 2 px too). Measured from where it last counted, so a slow move does. `--shake-old` = before.
    fn moved_enough(&mut self, x: f32, y: f32) -> bool {
        if really_moved(self.still_at, (x, y), self.s()) || self.app_drag || self.ui.captured.is_some() || util::flag("--shake-old") {
            self.still_at = (x, y);
            return true;
        }
        false
    }

    fn handle(&mut self, msg: u32, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
        let hwnd = self.hwnd;
        if msg == WM_DPICHANGED {
            self.dpi = (wp.0 & 0xffff) as u32;
        }
        let mut r = None;
        self.ctx_do(|a, c| r = a.msg(c, msg, wp, lp));
        if r.is_some() {
            self.kick();
            return r;
        }
        match msg {
            WM_SIZE => {
                if wp.0 as u32 != SIZE_MINIMIZED {
                    self.resized(lo(lp.0) & 0xffff, hi(lp.0) & 0xffff);
                    if ROUND.with(|c| c.get()) > 0 {
                        apply_round(hwnd);
                    }
                }
                Some(LRESULT(0))
            }
            WM_WINDOWPOSCHANGED => {
                self.pacer.set_window(hwnd);
                None
            }
            WM_DPICHANGED => {
                // (dragged by the user: the size Windows says, the same in DIPs. Put there by FastViewer itself, or full
                // screen: the window's box is right already, only its inside is drawn at the new scale)
                if !own_place() && !is_full() {
                    let r = unsafe { *(lp.0 as *const RECT) };
                    // (unseen while it changes, as full screen: the old picture stood in the new size for a frame)
                    self.acts.push(Act::Shape(Box::new(move |h| unsafe {
                        let _ = SetWindowPos(h, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
                    })));
                }
                self.acts.push(Act::Rescale);
                Some(LRESULT(0))
            }
            WM_GETMINMAXINFO => {
                let mi = lp.0 as *mut MINMAXINFO;
                let s = self.s();
                unsafe {
                    (*mi).ptMinTrackSize = POINT { x: (400.0 * s) as i32, y: (300.0 * s) as i32 };
                }
                Some(LRESULT(0))
            }
            WM_TIMER => {
                self.input_now();
                if wp.0 == 1 {
                    self.timer_at = f64::INFINITY;
                    unsafe {
                        let _ = KillTimer(Some(hwnd), 1);
                    }
                    self.ui.timers();
                    self.ctx_do(|a, c| a.timers(c));
                    self.kick();
                } else if wp.0 == 2 && self.ticking {
                    // inside Windows' move/size loop our own loop does not run
                    self.tick();
                }
                Some(LRESULT(0))
            }
            WM_ENTERSIZEMOVE => {
                self.in_sizemove = true;
                unsafe {
                    SetTimer(Some(hwnd), 2, 6, None);
                }
                None
            }
            WM_EXITSIZEMOVE => {
                self.in_sizemove = false;
                // (the picture was dragged and Windows' own move took the button's release: the press is over, so the
                // buttons under the pointer answer again)
                if self.app_drag && !util::flag("--win-drag-old") {
                    self.app_drag = false;
                    self.ctx_do(|a, c| a.drag_end(c, f32::NEG_INFINITY, 0.0));
                }
                unsafe {
                    let _ = KillTimer(Some(hwnd), 2);
                }
                None
            }
            WM_MOUSEMOVE => {
                self.ui.ensure_layout();
                self.input_now();
                // armed on every move: Windows drops leave tracking when the mouse is captured (every press), so
                // armed once, the leave after a click never came and a hover (Ink's red Close) stayed on
                {
                    let mut t = TRACKMOUSEEVENT { cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hwnd, dwHoverTime: 0 };
                    unsafe {
                        let _ = TrackMouseEvent(&mut t);
                    }
                    self.tracking = true;
                }
                let (x, y) = self.client_pt(lp, false);
                // let go where no window hears it (the lock screen, Windows' question for rights): what was held followed the
                // pointer until the next click (second code review, G9)
                if wp.0 & 1 == 0 && (self.app_drag || self.ui.captured.is_some()) {
                    unsafe {
                        let _ = ReleaseCapture();
                    }
                    if std::mem::take(&mut self.app_drag) {
                        self.ctx_do(|a, c| a.drag_end(c, x, y));
                    } else {
                        self.ui.mouse_lost(x, y);
                    }
                }
                if self.app_drag {
                    self.ctx_do(|a, c| a.drag_move(c, x, y));
                } else {
                    self.ui.mouse_move(x, y);
                }
                if self.moved_enough(x, y) {
                    self.ctx_do(|a, c| a.activity(c));
                }
                self.kick();
                Some(LRESULT(0))
            }
            WM_MOUSELEAVE => {
                self.tracking = false;
                self.still_at = (f32::NEG_INFINITY, 0.0);
                self.input_now();
                if !self.nc_tracking {
                    self.ui.mouse_leave();
                    self.ctx_do(|a, c| a.pointer_left(c));
                }
                self.kick();
                Some(LRESULT(0))
            }
            WM_NCMOUSEMOVE => {
                self.input_now();
                {
                    let mut t = TRACKMOUSEEVENT { cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE | TME_NONCLIENT, hwndTrack: hwnd, dwHoverTime: 0 };
                    unsafe {
                        let _ = TrackMouseEvent(&mut t);
                    }
                    self.nc_tracking = true;
                }
                let (x, y) = self.client_pt(lp, true);
                self.ui.mouse_move(x, y);
                self.ctx_do(|a, c| a.activity(c));
                self.kick();
                None
            }
            WM_NCMOUSELEAVE => {
                self.nc_tracking = false;
                self.input_now();
                if !self.tracking {
                    self.ui.mouse_leave();
                    self.ctx_do(|a, c| a.pointer_left(c));
                }
                self.kick();
                None
            }
            WM_NCLBUTTONDOWN | WM_NCLBUTTONUP if wp.0 as u32 == HTMAXBUTTON => {
                self.input_now();
                let (x, y) = self.client_pt(lp, true);
                if msg == WM_NCLBUTTONDOWN {
                    self.ui.mouse_down(x, y);
                } else {
                    self.ui.mouse_up(x, y);
                }
                self.kick();
                Some(LRESULT(0))
            }
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
                self.ui.ensure_layout();
                self.input_now();
                unsafe {
                    SetCapture(hwnd);
                }
                let (x, y) = self.client_pt(lp, false);
                let clicks = if msg == WM_LBUTTONDBLCLK { 2 } else { 1 };
                // the eyedropper takes every click on the window (buttons too)
                let free = self.app.captures_pointer() || self.ui.open_menu.is_none() && self.ui.modal.is_none() && (self.app.takes_press(&self.ui, x, y) || self.ui.hit(x, y).map(|h| !self.ui.interactive(h)).unwrap_or(true));
                // A double-click whose first press went to a control (a dialog's Delete, a grid tile, a menu item, a
                // button) changed what is under the pointer: its second press now meets the picture, which would take
                // it as the picture's double-click (full screen). Windows' own buttons do the same: that second press
                // does nothing. (Agent users round, 18 Dec 2026: double-clicking Delete in the question, or a tile in
                // the grid, went full screen. `--dbl-old` = before.)
                let was_free = std::mem::replace(&mut self.last_press_free, free);
                if msg == WM_LBUTTONDBLCLK && free && !was_free && !util::flag("--dbl-old") {
                    self.drop_up = true;
                    if util::flag("--click-debug") {
                        util::log("click-debug: a double-click's second press dropped (its first press went to a control)");
                    }
                    return Some(LRESULT(0));
                }
                let mut took = false;
                if free {
                    self.ctx_do(|a, c| took = a.drag_begin(c, x, y, clicks));
                }
                self.app_drag = took;
                if !took {
                    self.ui.mouse_down(x, y);
                }
                if util::flag("--click-debug") {
                    let h = self.ui.hit(x, y).map(|h| self.ui.n(h).name.clone());
                    util::log(&format!("click-debug: button down at {x:.0},{y:.0} hits {h:?}, free {free}, the app took it {took}, captured {:?}", self.ui.captured));
                    util::log(&format!("click-debug: parts there: {}", self.ui.hit_report(x, y)));
                }
                self.ime_enable();
                self.kick();
                Some(LRESULT(0))
            }
            WM_LBUTTONUP => {
                self.ui.ensure_layout();
                self.input_now();
                unsafe {
                    let _ = ReleaseCapture();
                }
                if std::mem::take(&mut self.drop_up) {
                    return Some(LRESULT(0));
                }
                let (x, y) = self.client_pt(lp, false);
                if std::mem::take(&mut self.app_drag) {
                    self.ctx_do(|a, c| a.drag_end(c, x, y));
                    self.ui.mouse_move(x, y);
                } else {
                    self.ui.mouse_up(x, y);
                }
                // let go outside the window: no move inside follows, so no leave would come: the hover ends now
                unsafe {
                    let mut p = POINT::default();
                    let _ = GetCursorPos(&mut p);
                    if GetAncestor(WindowFromPoint(p), GA_ROOT) != hwnd {
                        self.tracking = false;
                        self.nc_tracking = false;
                        self.ui.mouse_leave();
                        self.ctx_do(|a, c| a.pointer_left(c));
                    }
                }
                self.kick();
                Some(LRESULT(0))
            }
            WM_RBUTTONDOWN => {
                self.ui.ensure_layout();
                self.input_now();
                let (x, y) = self.client_pt(lp, false);
                if self.ui.open_menu.is_some() {
                    self.ui.mouse_down(x, y);
                }
                self.kick();
                Some(LRESULT(0))
            }
            WM_CONTEXTMENU => {
                self.ui.ensure_layout();
                // right-click (screen point) or Shift+F10 / the menu key (-1: at the focused control)
                self.input_now();
                let pt = if (lp.0 as u32) == 0xFFFF_FFFF { None } else { Some(self.client_pt(lp, true)) };
                self.ui.context(pt);
                self.kick();
                Some(LRESULT(0))
            }
            WM_MOUSEWHEEL => {
                self.ui.ensure_layout();
                let t0 = std::time::Instant::now();
                self.input_now();
                let (x, y) = self.client_pt(lp, true);
                let notches = ((wp.0 >> 16) & 0xffff) as i16 as f32 / 120.0;
                // what is under the pointer now: an inactive window (the mini player over another app) may not have
                // had a mouse move since the pointer came in, so its "hot" button could be stale or none
                if !self.app_drag && self.ui.captured.is_none() {
                    self.ui.mouse_move(x, y);
                }
                if !self.ui.wheel(x, y, notches) {
                    // (whole notches only: see Ui::wheel_whole)
                    let n = self.ui.wheel_whole(notches);
                    if n != 0.0 {
                        self.ctx_do(|a, c| a.wheel(c, n));
                    }
                }
                self.kick();
                if util::flag("--wheel-debug") {
                    util::log(&format!("wheel: handled in {:.2} ms", t0.elapsed().as_secs_f64() * 1000.0));
                }
                Some(LRESULT(0))
            }
            WM_KEYDOWN | WM_SYSKEYDOWN => {
                self.input_now();
                let vk = wp.0 as u16;
                let (shift, ctrl) = unsafe { (GetKeyState(VK_SHIFT.0 as i32) < 0, GetKeyState(VK_CONTROL.0 as i32) < 0) };
                let alt = msg == WM_SYSKEYDOWN;
                KEY_HELD.set(lp.0 as u32 & 0x4000_0000 != 0);
                let first = !alt && self.app.takes_key(&self.ui, vk);
                let used = if first { false } else if alt { self.ui.key_sys(vk, shift, ctrl) } else { self.ui.key_down(vk, shift, ctrl) };
                let used = used || {
                    let mut u = false;
                    self.ctx_do(|a, c| u = if alt { a.key_alt(c, vk, shift, ctrl) } else { a.key(c, vk, shift, ctrl) });
                    u
                };
                KEY_HELD.set(false);
                self.ime_enable();
                self.kick();
                if used { Some(LRESULT(0)) } else { None }
            }
            WM_CHAR => {
                self.input_now();
                let u = wp.0 as u16;
                if (0xD800..0xDC00).contains(&u) {
                    self.high_surrogate = Some(u);
                    return Some(LRESULT(0));
                }
                let s = match self.high_surrogate.take() {
                    Some(h) => String::from_utf16_lossy(&[h, u]),
                    None => String::from_utf16_lossy(&[u]),
                };
                for ch in s.chars() {
                    self.ui.char_in(ch);
                }
                self.kick();
                Some(LRESULT(0))
            }
            WM_IME_SETCONTEXT => {
                // we draw the composition ourselves, inline
                let l = LPARAM(lp.0 & !(ISC_SHOWUICOMPOSITIONWINDOW as isize));
                Some(unsafe { DefWindowProcW(hwnd, msg, wp, l) })
            }
            WM_IME_STARTCOMPOSITION => {
                self.ime_position();
                Some(LRESULT(0))
            }
            WM_IME_COMPOSITION => {
                let himc = unsafe { ImmGetContext(hwnd) };
                if himc.is_invalid() {
                    return None;
                }
                let flags = lp.0 as u32;
                let result = if flags & GCS_RESULTSTR.0 != 0 { Some(self.ime_string(himc, GCS_RESULTSTR)) } else { None };
                let comp = if flags & GCS_COMPSTR.0 != 0 { Some(self.ime_string(himc, GCS_COMPSTR)) } else { None };
                let cursor = if flags & GCS_CURSORPOS.0 != 0 { unsafe { ImmGetCompositionStringW(himc, GCS_CURSORPOS, None, 0) }.max(0) as usize } else { usize::MAX };
                unsafe {
                    let _ = ImmReleaseContext(hwnd, himc);
                }
                self.input_now();
                if let Some((id, tb)) = self.ui.focused_textbox() {
                    if let Some(r) = result {
                        tb.comp.clear();
                        tb.insert(&r);
                        self.ui.events.push(Ev::Text(id));
                    }
                    if let Some((_, tb)) = self.ui.focused_textbox() {
                        if let Some(c) = comp {
                            tb.comp_cursor = if cursor == usize::MAX { c.encode_utf16().count() } else { cursor };
                            tb.comp = c;
                        }
                    }
                    self.ui.scroll_textbox(id);
                    self.ui.a11y_dirty = true;
                }
                self.ime_position();
                self.kick();
                Some(LRESULT(0))
            }
            WM_IME_ENDCOMPOSITION => {
                if let Some((id, tb)) = self.ui.focused_textbox() {
                    tb.comp.clear();
                    self.ui.touch(id);
                }
                self.kick();
                None
            }
            WM_SETCURSOR => {
                if self.app.captures_pointer() {
                    let cur = match self.app.capture_cursor() {
                        1 => IDC_ARROW,
                        2 => IDC_SIZEALL,
                        _ => IDC_CROSS,
                    };
                    unsafe {
                        SetCursor(LoadCursorW(None, cur).ok());
                    }
                    return Some(LRESULT(1));
                }
                if (lp.0 & 0xffff) as u32 == HTCLIENT {
                    let own = unsafe {
                        let mut pt = POINT::default();
                        let _ = GetCursorPos(&mut pt);
                        let _ = ScreenToClient(self.hwnd, &mut pt);
                        let s = self.s();
                        self.app.cursor_at(&self.ui, pt.x as f32 / s, pt.y as f32 / s)
                    };
                    if own != 0 {
                        let cur = match own {
                            2 => IDC_SIZEALL,
                            3 => IDC_SIZENWSE,
                            4 => IDC_SIZENESW,
                            5 => IDC_SIZEWE,
                            6 => IDC_SIZENS,
                            8 => IDC_HAND,
                            _ => IDC_CROSS,
                        };
                        unsafe {
                            SetCursor(LoadCursorW(None, cur).ok());
                        }
                        return Some(LRESULT(1));
                    }
                    let c = match self.ui.cursor {
                        Cursor::IBeam => IDC_IBEAM,
                        Cursor::Hand => IDC_HAND,
                        Cursor::Arrow => IDC_ARROW,
                    };
                    unsafe {
                        if self.ui.hide_cursor && self.ui.cursor == Cursor::Arrow {
                            SetCursor(None);
                        } else {
                            SetCursor(LoadCursorW(None, c).ok());
                        }
                    }
                    return Some(LRESULT(1));
                }
                None
            }
            WM_SETFOCUS | WM_KILLFOCUS => {
                if let Some(a) = self.a11y.as_mut() {
                    if let Some(ev) = a.adapter.update_window_focus_state(msg == WM_SETFOCUS) {
                        self.acts.push(Act::Raise(ev));
                    }
                }
                if msg == WM_KILLFOCUS {
                    self.input_now();
                    self.ui.close_menu();
                    self.kick();
                }
                None
            }
            WM_GETOBJECT => {
                let title = self.app.title();
                let ui = &self.ui;
                let a = self.a11y.as_mut()?;
                let mut act = a11y::Activation(ui, &title);
                a.adapter.handle_wm_getobject(wp, lp, &mut act).map(|r| r.into())
            }
            WM_APP_A11Y => {
                self.input_now();
                let reqs: Vec<_> = self.a11y.as_ref().map(|a| std::mem::take(&mut *a.queue.lock().unwrap())).unwrap_or_default();
                for r in &reqs {
                    a11y::perform(&mut self.ui, r);
                }
                self.kick();
                Some(LRESULT(0))
            }
            WM_APP_IMAGE => {
                self.input_now();
                let id = wp.0 as u32;
                let (w, h) = ((lp.0 >> 32) as u32, (lp.0 & 0xffffffff) as u32);
                self.ctx_do(|a, c| a.image_ready(c, id, w, h));
                self.ui.base_dirty = true;
                self.kick();
                Some(LRESULT(0))
            }
            crate::gfx::WM_APP_DEVICE_RESET => {
                util::log("window: the graphics card's devices were made again: everything again");
                self.input_now();
                for n in self.ui.nodes.iter_mut() {
                    if let Some(l) = n.layer.as_mut() {
                        l.dirty = true;
                    }
                }
                self.ui.base_dirty = true;
                self.ctx_do(|a, c| a.device_reset(c));
                self.kick();
                Some(LRESULT(0))
            }
            // back from sleep, a screen added or changed: the card may have gone meanwhile (the renderer checks)
            WM_POWERBROADCAST if wp.0 as u32 == PBT_APMRESUMEAUTOMATIC || wp.0 as u32 == PBT_APMRESUMESUSPEND => {
                util::log("window: back from sleep: is the graphics card still there?");
                self.gfx.send(crate::gfx::Msg::Check);
                self.ui.base_dirty = true;
                self.kick();
                Some(LRESULT(1))
            }
            WM_DISPLAYCHANGE => {
                self.gfx.send(crate::gfx::Msg::Check);
                unsafe {
                    SetTimer(Some(hwnd), SCREENS_TIMER, 400, None);
                }
                None
            }
            crate::gfx::WM_APP_BLURRED => {
                // frosted-glass copies are ready: glass surfaces draw again
                for n in self.ui.nodes.iter_mut() {
                    if let Some(l) = n.layer.as_mut() {
                        l.dirty = true;
                    }
                }
                self.ui.base_dirty = true;
                self.kick();
                Some(LRESULT(0))
            }
            // closing destroys the window outside the UI borrow (WM_DESTROY must reach the top-level handler)
            WM_CLOSE => None,
            WM_ERASEBKGND => Some(LRESULT(1)),
            _ => None,
        }
    }
}

/// The resize zones at the window's own edges (WM_NCHITTEST), for a point in the client area (physical pixels): a
/// corner, a side or None. Round 8 (7 Dec 2026 report: the grab areas on the window's outer edges were off; the
/// corner grab areas were not in the corners, so grabbing a corner didn't resize diagonally. Every edge and all
/// four corners must grab exactly where they look, with the right arrow cursor, in every look, at every window size,
/// maximized and not). Until then the left and right sides were tested before the top: the top corners' few pixels
/// gave a SIDE (left / right) and the top band only took them past those pixels; the bottom corners reached only
/// 2 x the band (about 12 px) along each side. Now all four corners first, each reaching `c` along both of its sides,
/// then the four sides. `e`: the band inside the visible edge (as before: where it can be grabbed stays the same).
/// Maximized: none (Windows doesn't resize a maximized window). `--edges-old`: before.
pub fn edge_hit(x: i32, y: i32, w: i32, h: i32, e: i32, c: i32, all_sides: bool, zoomed: bool) -> Option<u32> {
    if zoomed {
        return None;
    }
    let (l, r, t, b) = (x < e, x >= w - e, y < e, y >= h - e);
    let (lc, rc, tc, bc) = (x < c, x >= w - c, y < c, y >= h - c);
    if !all_sides {
        // Windows' own borders take the left, right and bottom: only the top here
        return if !t { None } else if lc { Some(HTTOPLEFT) } else if rc { Some(HTTOPRIGHT) } else { Some(HTTOP) };
    }
    Some(if (t && lc) || (l && tc) {
        HTTOPLEFT
    } else if (t && rc) || (r && tc) {
        HTTOPRIGHT
    } else if (b && lc) || (l && bc) {
        HTBOTTOMLEFT
    } else if (b && rc) || (r && bc) {
        HTBOTTOMRIGHT
    } else if t {
        HTTOP
    } else if b {
        HTBOTTOM
    } else if l {
        HTLEFT
    } else if r {
        HTRIGHT
    } else {
        return None;
    })
}

/// The zones' sizes for this window now: (the band, the corners' reach along each side, all four sides are ours).
pub fn edge_sizes(hwnd: HWND) -> (i32, i32, bool) {
    unsafe {
        let round = ROUND.with(|c| c.get());
        let sizable = GetWindowLongPtrW(hwnd, GWL_STYLE) as u32 & WS_THICKFRAME.0 != 0;
        let all = (round > 0 || frame_fix()) && sizable;
        let e = (frame_y(hwnd) - 2).max(5);
        // a corner reaches 16 DIPs along each side (Windows' own corners about the same), more round a big rounding
        let dpi = GetDpiForWindow(hwnd).max(96) as i32;
        let c = (16 * dpi / 96).max(round + e / 2).max(e * 2);
        (e, c, all)
    }
}

/// edge_hit for a point of this window; `--edges-old`: round 7's zones.
fn edge_hit_of(hwnd: HWND, x: i32, y: i32, w: i32, h: i32) -> Option<u32> {
    let zoomed = unsafe { IsZoomed(hwnd).as_bool() };
    if edges_old() {
        return unsafe { edge_hit_old(hwnd, x, y, w, h, zoomed) };
    }
    let (e, c, all) = edge_sizes(hwnd);
    edge_hit(x, y, w, h, e, c, all, zoomed)
}

fn edges_old() -> bool {
    static F: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *F.get_or_init(|| util::flag("--edges-old"))
}

/// Round 7's zones (the control for the tests).
unsafe fn edge_hit_old(hwnd: HWND, x: i32, y: i32, w: i32, h: i32, zoomed: bool) -> Option<u32> {
    let round = ROUND.with(|c| c.get());
    let sizable = GetWindowLongPtrW(hwnd, GWL_STYLE) as u32 & WS_THICKFRAME.0 != 0;
    if (round > 0 || frame_fix()) && sizable && !zoomed {
        let e = (frame_y(hwnd) - 2).max(5);
        let (l, rt, b) = (x < e, x >= w - e, y >= h - e);
        let c = round.max(e * 2);
        let (lc, rc2, bc) = (x < c, x >= w - c, y >= h - c);
        if b && lc || l && bc {
            return Some(HTBOTTOMLEFT);
        }
        if b && rc2 || rt && bc {
            return Some(HTBOTTOMRIGHT);
        }
        if l {
            return Some(HTLEFT);
        }
        if rt {
            return Some(HTRIGHT);
        }
        if b {
            return Some(HTBOTTOM);
        }
    }
    if !zoomed && y < frame_y(hwnd) - 2 {
        let corner = frame_y(hwnd) * 2;
        return Some(if x < corner { HTTOPLEFT } else if x > w - corner { HTTOPRIGHT } else { HTTOP });
    }
    None
}

fn frame_y(hwnd: HWND) -> i32 {
    unsafe {
        let dpi = GetDpiForWindow(hwnd);
        GetSystemMetricsForDpi(SM_CYFRAME, dpi) + GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi)
    }
}

thread_local! { pub static MSG_COUNTS: RefCell<std::collections::HashMap<u32, u32>> = RefCell::new(std::collections::HashMap::new()); }

/// This process's window is a hidden test window: cloaked (never seen), but on the user's own desktop. It must
/// never take the keyboard either. Until 30 Nov 2026 it did: going into the mini player or full screen, or
/// restoring it from minimized, made it the active window, and whatever the user typed meanwhile went into the
/// test instead of their own app (an "I" opened File info in a test, Space paused its video).
static HIDDEN_WIN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
pub fn hidden_window() -> bool {
    HIDDEN_WIN.load(Ordering::Relaxed)
}
/// A hidden test window, or a visible one beside the user's own work (`--aside`: seen, on the second screen, but it
/// never takes the keyboard; the user's wish of 27 Dec 2026).
fn quiet_window() -> bool {
    static A: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    hidden_window() || *A.get_or_init(|| util::flag("--aside"))
}
/// SetWindowPos' "don't activate" for a hidden test window, nothing for a real one.
fn no_act() -> SET_WINDOW_POS_FLAGS {
    if quiet_window() { SWP_NOACTIVATE } else { SET_WINDOW_POS_FLAGS(0) }
}
/// A remembered window place put back; a hidden test window is shown without becoming the active one.
unsafe fn put_placement(hwnd: HWND, wp: &WINDOWPLACEMENT) {
    unsafe {
        let mut wp = *wp;
        if quiet_window() {
            wp.showCmd = SW_SHOWNOACTIVATE.0 as _;
        }
        let _ = SetWindowPlacement(hwnd, &wp);
    }
}
/// The safety net: a hidden test window that became the active window after all hands the keyboard to the window
/// right below it (the one that had it) at once, and says so in the log.
unsafe fn give_keyboard_back(hwnd: HWND) {
    unsafe {
        let mut w = GetWindow(hwnd, GW_HWNDNEXT).unwrap_or_default();
        let mut n = 0;
        while !w.is_invalid() && n < 200 {
            let mut cloaked = 0u32;
            let _ = DwmGetWindowAttribute(w, DWMWA_CLOAKED, &mut cloaked as *mut _ as _, 4);
            let ex = GetWindowLongPtrW(w, GWL_EXSTYLE) as u32;
            if IsWindowVisible(w).as_bool() && !IsIconic(w).as_bool() && cloaked == 0 && ex & WS_EX_NOACTIVATE.0 == 0 && ex & WS_EX_TOOLWINDOW.0 == 0 {
                let _ = SetForegroundWindow(w);
                break;
            }
            w = GetWindow(w, GW_HWNDNEXT).unwrap_or_default();
            n += 1;
        }
        util::log("test window: it had become the ACTIVE window (FAILED: a hidden test must never take the keyboard); the keyboard was handed back at once");
    }
}

/// A test's own key message (lParam bits 25-28): a hidden test window takes these, never the real keyboard.
pub const TEST_KEY: u32 = 0xA;

extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    MSG_COUNTS.with(|m| *m.borrow_mut().entry(msg).or_insert(0) += 1);
    unsafe {
        if quiet_window() {
            // (really the foreground window, not a test's made-up message)
            if msg == WM_ACTIVATE && (wp.0 & 0xffff) != 0 && GetForegroundWindow() == hwnd {
                give_keyboard_back(hwnd);
            }
            // the real keyboard is never a hidden test's (tests call the key handlers themselves, or post keys marked
            // TEST_KEY: lParam bits 25-28, reserved, never set by a keyboard; TranslateMessage keeps them on WM_CHAR)
            if matches!(msg, WM_KEYDOWN | WM_KEYUP | WM_CHAR | WM_SYSKEYDOWN | WM_SYSKEYUP | WM_SYSCHAR) && (lp.0 as u32 >> 25) & 0xF != TEST_KEY {
                return LRESULT(0);
            }
        }
        // Windows shutting down or signing out ends the process without main()'s end: still a clean end (B4)
        if msg == WM_ENDSESSION && wp.0 != 0 {
            crate::crashguard::clean_end();
        }
        if msg == WM_DESTROY {
            crate::util::eyedrop_release(hwnd);
            crate::droptarget::revoke(hwnd);
            PostQuitMessage(0);
            return LRESULT(0);
        }
        // Back from minimized: Windows 10 then draws a see-through window's blur over the whole window rectangle (a dark
        // frame round it, the resize borders included) and blurs a stale picture of the desktop, until the next move
        // (the bars at the corners reported 4 Dec, in Liquid Glass). Setting the glass again clears both
        // (tests\visible-corners-glass.sh, --restore-probe): once now and once after Windows' restore animation. Here,
        // not in `handle`: a WM_SIZE sent while the window is busy (a minimize from our own code) never gets there.
        if msg == WM_SIZE {
            if wp.0 as u32 == SIZE_MINIMIZED {
                let _ = SetPropW(hwnd, w!("FVWasMin"), Some(HANDLE(1 as _)));
            } else if !RemovePropW(hwnd, w!("FVWasMin")).unwrap_or_default().is_invalid() && corner_fix() & 4 != 0 {
                refresh_accent(hwnd);
                let _ = SetPropW(hwnd, w!("FVRefreshN"), Some(HANDLE(1 as _)));
                SetTimer(Some(hwnd), 3, 300, None);
            }
        }
        // "Transparency effects" switched while running: the glass picks its way again (acrylic when off, blur when on)
        if msg == WM_SETTINGCHANGE && lp.0 != 0 {
            let s = windows::core::PCWSTR(lp.0 as *const u16);
            if s.to_string().map(|s| s == "ImmersiveColorSet").unwrap_or(false) {
                let state = GetPropW(hwnd, w!("FVAccent")).0 as i32 - 1;
                if state == 3 || state == 4 {
                    set_see_through(hwnd, true, true);
                }
            }
        }
        // The top bar in full screen: a pull takes the window out of full screen, ONCE, and then Windows' own move carries it on
        // (`pull_out`). Windows' move was started right here before: it moved the full-screen window with every step of the
        // mouse and WM_APP_REFIT below put it back every time; it stuttered until the button was let go, and the taskbar
        // didn't know what was full screen for a while (the user, 28 Dec 2026. `--pull-old` = before)
        if msg == WM_ENTERSIZEMOVE || msg == WM_EXITSIZEMOVE {
            MOVING.with(|m| m.set(msg == WM_ENTERSIZEMOVE));
            MOVES.fetch_add((msg == WM_ENTERSIZEMOVE) as u32, std::sync::atomic::Ordering::Relaxed);
        }
        if is_full() && !util::flag("--pull-old") {
            match msg {
                WM_NCLBUTTONDOWN if wp.0 as u32 == HTCAPTION => {
                    PULL.with(|p| p.set(Some(POINT { x: lo(lp.0), y: hi(lp.0) })));
                    SetCapture(hwnd);
                    return LRESULT(0);
                }
                WM_NCLBUTTONDBLCLK if wp.0 as u32 == HTCAPTION => return LRESULT(0),
                WM_SYSCOMMAND if matches!(wp.0 as u32 & 0xFFF0, SC_MOVE | SC_SIZE) => return LRESULT(0),
                // (F while the window is being dragged: Windows' move ends, and moves full screen nowhere on its way out)
                WM_WINDOWPOSCHANGING if MOVING.with(|m| m.get()) && !own_place() => {
                    (*(lp.0 as *mut WINDOWPOS)).flags |= SWP_NOMOVE | SWP_NOSIZE;
                }
                _ => {}
            }
        }
        if let Some(at) = PULL.with(|p| p.get()) {
            match msg {
                WM_MOUSEMOVE => {
                    let mut p = POINT { x: lo(lp.0), y: hi(lp.0) };
                    let _ = ClientToScreen(hwnd, &mut p);
                    let far = 4 * GetDpiForWindow(hwnd).max(96) as i32 / 96;
                    if wp.0 & 1 == 0 {
                        PULL.with(|p| p.set(None));
                        let _ = ReleaseCapture();
                    } else if (p.x - at.x).abs().max((p.y - at.y).abs()) > far {
                        PULL.with(|p| p.set(None));
                        pull_out(hwnd, at);
                    }
                    return LRESULT(0);
                }
                WM_LBUTTONUP => {
                    PULL.with(|p| p.set(None));
                    let _ = ReleaseCapture();
                    return LRESULT(0);
                }
                WM_CAPTURECHANGED | WM_CANCELMODE => PULL.with(|p| p.set(None)),
                _ => {}
            }
        }
        // full screen is the whole screen the window is on, whatever moved it or changed that screen
        if msg == WM_WINDOWPOSCHANGED && is_full() && !own_place() && !refit_done(hwnd) {
            let _ = PostMessageW(Some(hwnd), WM_APP_REFIT, WPARAM(0), LPARAM(0));
        }
        if msg == WM_APP_REFIT {
            if is_full() && !IsIconic(hwnd).as_bool() && !refit_done(hwnd) {
                let r = crate::screens::of_window(hwnd).full;
                REFITS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                util::log(&format!("full screen: on another screen now, {}x{} at {},{}", r.right - r.left, r.bottom - r.top, r.left, r.top));
                placing(|| {
                    let _ = SetWindowPos(hwnd, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
                });
            }
            return LRESULT(0);
        }
        if msg == WM_TIMER && wp.0 == SCREENS_TIMER {
            let _ = KillTimer(Some(hwnd), SCREENS_TIMER);
            screens_changed(hwnd);
            return LRESULT(0);
        }
        // the mini player's region: the new picture is on the screen, the old picture's part goes (`mini_region`)
        if msg == WM_TIMER && wp.0 == MINI_RGN_TIMER {
            let _ = KillTimer(Some(hwnd), MINI_RGN_TIMER);
            mini_region_set(hwnd, MINI_PIC.with(|m| m.get()));
            return LRESULT(0);
        }
        // the glass nudge (glass_event): a few times after something changed behind the window
        if msg == WM_TIMER && wp.0 == 4 {
            let n = GetPropW(hwnd, w!("FVPokeN")).0 as usize;
            glass_poke(hwnd);
            let at = [30u32, 120, 350, 900];
            if n + 1 < at.len() {
                let _ = SetPropW(hwnd, w!("FVPokeN"), Some(HANDLE((n + 1) as _)));
                SetTimer(Some(hwnd), 4, at[n + 1] - at[n], None);
            } else {
                let _ = KillTimer(Some(hwnd), 4);
            }
            return LRESULT(0);
        }
        if msg == WM_TIMER && wp.0 == 5 {
            // (nudge 3: the tiny window shown by glass_poke goes again)
            let _ = KillTimer(Some(hwnd), 5);
            let f = HWND(GLASS_FLASH.load(Ordering::Relaxed) as _);
            if !f.is_invalid() {
                let _ = ShowWindow(f, SW_HIDE);
            }
            return LRESULT(0);
        }
        if msg == WM_TIMER && wp.0 == 6 {
            glass_poke(hwnd);
            return LRESULT(0);
        }
        if msg == WM_APP_GLASSPOKE {
            glass_poke(hwnd);
            return LRESULT(0);
        }
        // (tests, vtest_behind probe 9: the acrylic off and on, on the window's own thread)
        if msg == WM_APP + 49 {
            set_accent(hwnd, 0);
            set_accent(hwnd, 4);
            return LRESULT(0);
        }
        if msg == WM_APP_REACCENT {
            reaccent(hwnd);
            return LRESULT(0);
        }
        if msg == WM_TIMER && wp.0 == 3 {
            // again at 0.3, 0.6 and 0.9 s: until Windows' restore animation is over it keeps the stale picture
            let n = GetPropW(hwnd, w!("FVRefreshN")).0 as isize + 1;
            let _ = SetPropW(hwnd, w!("FVRefreshN"), Some(HANDLE(n as _)));
            if n > 5 {
                let _ = KillTimer(Some(hwnd), 3);
                let _ = RemovePropW(hwnd, w!("FVRefreshN"));
            }
            refresh_accent(hwnd);
            return LRESULT(0);
        }
        // Rounded corners (4 Dec 2026, the user's corner bars): on an activation change Windows repaints the frame
        // and DWM then draws the see-through blur over the WHOLE window rectangle, the invisible 8 px resize borders
        // included, ignoring the rounded region until the next move: light bars along the left, right and bottom
        // edges, seen at the corners. So the frame is not repainted (lParam -1: "don't redraw the non-client area"),
        // and the region is set again once the change has gone through (WM_APP_REROUND), as a move does.
        if ROUND.with(|c| c.get()) > 0 && !IsZoomed(hwnd).as_bool() {
            let fix = corner_fix();
            if msg == WM_NCACTIVATE && fix & 1 != 0 {
                return DefWindowProcW(hwnd, msg, wp, LPARAM(-1));
            }
            if msg == WM_NCPAINT && fix & 1 != 0 {
                return LRESULT(0);
            }
            if matches!(msg, WM_ACTIVATE | WM_NCACTIVATE) && fix & 2 != 0 {
                let _ = PostMessageW(Some(hwnd), WM_APP_REROUND, WPARAM(0), LPARAM(0));
            }
        }
        if msg == WM_APP_REROUND {
            apply_round(hwnd);
            return LRESULT(0);
        }
        // No frame at all: the window rectangle IS the visible window (5 Dec: the visible window edge must be
        // the real edge). Until then Windows kept its invisible 8 px resize borders on the left, right and bottom, and
        // DWM drew the see-through glass over them too: a thin dark / light strip just outside the visible window
        // (seen on a real screen), which also hid where the window really ends when resizing. The
        // window's own edges resize it now (WM_NCHITTEST). Maximized: Windows' frame hangs off the screen, as before.
        if msg == WM_NCCALCSIZE && wp.0 != 0 {
            if !IsZoomed(hwnd).as_bool() && frame_fix() {
                return LRESULT(0);
            }
            let p = lp.0 as *mut NCCALCSIZE_PARAMS;
            let top = (*p).rgrc[0].top;
            let r = DefWindowProcW(hwnd, msg, wp, lp);
            (*p).rgrc[0].top = top + if IsZoomed(hwnd).as_bool() { frame_y(hwnd) } else { 0 };
            return r;
        }
        // Resizing with acrylic: Windows 10 redraws an acrylic window's size late (5 Dec report: the window lagged
        // about a second behind the mouse; moving is fine). So Windows' blur while the size changes, acrylic again when
        // the mouse lets go. `--resize-fix 0`: off (tests).
        if msg == WM_SIZING && resize_fix() && GetPropW(hwnd, w!("FVAccent")).0 as i32 - 1 == 4 {
            set_accent(hwnd, 3);
            let _ = SetPropW(hwnd, w!("FVSizing"), Some(HANDLE(1 as _)));
            crate::util::log("resize: blur while the size changes");
        }
        if msg == WM_EXITSIZEMOVE && !RemovePropW(hwnd, w!("FVSizing")).unwrap_or_default().is_invalid() {
            set_accent(hwnd, 4);
            crate::util::log("resize: acrylic again");
        }
        if msg == WM_NCLBUTTONDOWN && crate::util::flag("--click-debug") {
            crate::util::log(&format!("click-debug: NON-CLIENT button down, hit code {}", wp.0));
        }
        if msg == WM_NCHITTEST {
            let r = DefWindowProcW(hwnd, msg, wp, lp);
            if r.0 as u32 != HTCLIENT {
                if crate::util::flag("--click-debug") && unsafe { windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState(1) } as u16 & 0x8000 != 0 {
                    crate::util::log(&format!("click-debug: Windows' own hit test: {}", r.0));
                }
                return r;
            }
            let mut p = POINT { x: lo(lp.0), y: hi(lp.0) };
            let _ = ScreenToClient(hwnd, &mut p);
            let mut rc = RECT::default();
            let _ = GetClientRect(hwnd, &mut rc);
            // the mini player's square window: only its picture is there (the rest lets the pointer through), its
            // edges resize from the picture's edges
            if let Some(v) = MINI_PIC.with(|m| m.get()) {
                if p.x < v.left || p.y < v.top || p.x >= v.right || p.y >= v.bottom {
                    return LRESULT(HTTRANSPARENT as isize);
                }
                p.x -= v.left;
                p.y -= v.top;
                rc = RECT { left: 0, top: 0, right: v.right - v.left, bottom: v.bottom - v.top };
            }
            if let Some(code) = edge_hit_of(hwnd, p.x, p.y, rc.right, rc.bottom) {
                return LRESULT(code as isize);
            }
            let k = WIN.with(|w| {
                w.try_borrow().ok().and_then(|g| {
                    g.as_ref().map(|w| {
                        let s = w.s();
                        w.ui.hit_kind(p.x as f32 / s, p.y as f32 / s)
                    })
                })
            });
            if crate::util::flag("--click-debug") {
                crate::util::log(&format!("click-debug: hit test at {},{}: {k:?}", p.x, p.y));
            }
            return LRESULT(match k {
                Some(HitKind::Caption) => HTCAPTION,
                Some(HitKind::MaxButton) => HTMAXBUTTON,
                _ => HTCLIENT,
            } as isize);
        }
        let mut acts = Vec::new();
        let r = WIN.with(|w| {
            let Ok(mut g) = w.try_borrow_mut() else { return None };
            let win = g.as_mut()?;
            let r = win.handle(msg, wp, lp);
            acts = std::mem::take(&mut win.acts);
            r
        });
        run_acts(hwnd, acts);
        match r {
            Some(r) => r,
            None => DefWindowProcW(hwnd, msg, wp, lp),
        }
    }
}

/// Window actions run after the UI is released (they send messages back to the window).
fn run_acts(hwnd: HWND, acts: Vec<Act>) {
    // (F in the mini player: back to the window and on to full screen, one change to the eye)
    let mut shapes = acts.iter().filter(|a| matches!(a, Act::FullScreen(_) | Act::Shape(_))).count();
    let mut unseen = None;
    for a in acts {
        unsafe {
            let shape = matches!(a, Act::FullScreen(_) | Act::Shape(_));
            if shape && unseen.is_none() {
                unseen = Some(Unseen::begin(hwnd));
            }
            match a {
                Act::Minimize => {
                    let _ = ShowWindow(hwnd, if quiet_window() { SW_SHOWMINNOACTIVE } else { SW_MINIMIZE });
                }
                Act::MaxRestore => {
                    let _ = ShowWindow(hwnd, if IsZoomed(hwnd).as_bool() { if quiet_window() { SW_SHOWNOACTIVATE } else { SW_RESTORE } } else { SW_MAXIMIZE });
                }
                Act::Close => {
                    let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
                }
                Act::SetPos(r) => {
                    let _ = SetWindowPos(hwnd, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
                }
                // On the screen: under a snapshot, so no frame can show the new shape with the old picture or the
                // other way round (`reshape_covered`). Hidden test windows and the test's own switches: the direct way.
                Act::Reshape(r) if !hidden_window() && !crate::util::flag("--no-cover") && !crate::util::flag("--mini-break") && crate::util::arg("--reshape").is_none() => {
                    reshape_covered(hwnd, r);
                }
                Act::Reshape(r) => {
                    let (bw, bh) = border_size(hwnd);
                    let (cw, ch) = (r.right - r.left - bw, r.bottom - r.top - bh);
                    // the picture for the new size: drawn in full, but not handed over yet
                    let mut held = None;
                    WIN.with(|w| {
                        if let Ok(mut g) = w.try_borrow_mut() {
                            if let Some(win) = g.as_mut() {
                                win.ui.hold_next = true;
                                win.resized(cw, ch);
                                // (nothing was drawn: no frame took the wish)
                                if !std::mem::take(&mut win.ui.hold_next) {
                                    held = Some(win.gfx.clone());
                                }
                            }
                        }
                    });
                    // right after a screen refresh: the new window size and the new picture are both handed over
                    // within the next few milliseconds, so the same refresh shows both
                    if held.is_some() {
                        let _ = windows::Win32::Graphics::Dwm::DwmFlush();
                    }
                    // (`--mini-break`: the test of the test: the window takes its new shape 50 ms before its picture
                    // comes; the real-screen recording must see that)
                    if crate::util::flag("--mini-break") {
                        let _ = SetWindowPos(hwnd, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
                        std::thread::sleep(std::time::Duration::from_millis(50));
                    }
                    // (`--reshape N`: the ways of handing both over, compared on the real screen by tests\visible-mini.sh.
                    // 1 = the window first, the picture with the next refresh; 2 = the window first, the picture at
                    // once; 3 = the picture at once, then the window; 4 = the picture with the next refresh, then
                    // the window)
                    let mode = crate::util::arg("--reshape").and_then(|s| s.parse::<u32>().ok()).unwrap_or(RESHAPE_MODE);
                    let (first, sync) = match mode { 1 => (false, 1), 2 => (false, 0), 3 => (true, 0), _ => (true, 1) };
                    if let (true, Some(g)) = (first, held.as_ref()) {
                        g.send(crate::gfx::Msg::Flush(hwnd.0 as isize, sync));
                    }
                    let _ = SetWindowPos(hwnd, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
                    if let (false, Some(g)) = (first, held.as_ref()) {
                        g.send(crate::gfx::Msg::Flush(hwnd.0 as isize, sync));
                    }
                }
                Act::Raise(ev) => ev.raise(),
                Act::SetDark(d) => set_dark_frame(hwnd, d),
                Act::SetTitle(t) => {
                    let _ = SetWindowTextW(hwnd, &HSTRING::from(t));
                }
                Act::Topmost(on) => {
                    let _ = SetWindowPos(hwnd, Some(if on { HWND_TOPMOST } else { HWND_NOTOPMOST }), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
                }
                Act::FullScreen(on) => full_screen(hwnd, on),
                Act::Call(f) => f(hwnd),
                Act::Shape(f) => f(hwnd),
                Act::Rescale => rescale(hwnd),
            }
            if shape {
                shapes -= 1;
                if shapes == 0 {
                    if let Some(u) = unseen.take() {
                        u.end();
                    }
                }
            }
        }
    }
}

thread_local! {
    /// Rounded window corners (E8, 1 Dec 2026): the radius in pixels, 0 = square. Only a see-through window in its
    /// normal place (1.x's rule). The window gets a rounded region (a hard cut: with see-through on, Windows draws
    /// its blur under the whole window rectangle, so the corners must really go) and the compositor a smooth rounded
    /// clip just inside it (gfx `Frame::round`); the invisible resize borders lie outside the region, so the window's
    /// own edges resize it (WM_NCHITTEST).
    pub static ROUND: std::cell::Cell<i32> = const { std::cell::Cell::new(0) };
}

/// Which corner-bar fixes are on (tests compare them on the real screen: `--corner-fix N`): 1 = the frame is not
/// repainted on activation, 2 = the region is set again after it, 4 = the blur is set again after a restore from
/// minimized (the one that clears the user's bars); 7 = all (the default), 0 = none (as before).
fn corner_fix() -> u32 {
    static F: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *F.get_or_init(|| crate::util::arg("--corner-fix").and_then(|v| v.parse().ok()).unwrap_or(7))
}

/// Sets a see-through window's glass again (the frame extended into the window and the blur): off, then what it was
/// (see WM_SIZE after a restore).
fn refresh_accent(hwnd: HWND) {
    let state = unsafe { GetPropW(hwnd, w!("FVAccent")).0 as i32 } - 1;
    crate::util::log(&format!("restore: glass set again (accent {state}) at {:.0} ms", crate::anim::clock() * 1000.0));
    // (Windows' blur, accent 3: set again; acrylic: switched off and on; the live glass and the clear accent: untouched)
    if state == 3 {
        set_see_through(hwnd, false, false);
        set_see_through(hwnd, true, true);
    } else if state == 4 && corner_way() == 1 {
        reaccent(hwnd);
    }
}

fn corner_way() -> u32 {
    static K: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *K.get_or_init(|| util::arg("--corner-way").and_then(|v| v.parse().ok()).unwrap_or(0))
}

/// `--corner-way 1`: acrylic off and straight on again (for the rounded corners; see apply_round).
fn reaccent(hwnd: HWND) {
    unsafe {
        if GetPropW(hwnd, w!("FVAccent")).0 as i32 - 1 == 4 && GetPropW(hwnd, w!("FVSizing")).is_invalid() {
            set_accent(hwnd, 0);
            set_accent(hwnd, 4);
        }
    }
}

/// Sets (r > 0) or removes (0) the rounded region of the window; called again by WM_SIZE while on.
pub fn set_round(hwnd: HWND, r: i32) {
    ROUND.with(|c| c.set(r.max(0)));
    apply_round(hwnd);
}

fn apply_round(hwnd: HWND) {
    use windows::Win32::Graphics::Gdi::{CreateRoundRectRgn, SetWindowRgn, HRGN};
    unsafe {
        let r = ROUND.with(|c| c.get());
        if MINI_PIC.with(|m| m.get()).is_some() {
            return;
        }
        if r <= 0 || IsZoomed(hwnd).as_bool() {
            let _ = SetWindowRgn(hwnd, Some(HRGN::default()), true);
            return;
        }
        let (mut wr, mut cr) = (RECT::default(), RECT::default());
        let _ = GetWindowRect(hwnd, &mut wr);
        let _ = GetClientRect(hwnd, &mut cr);
        let mut o = POINT::default();
        let _ = ClientToScreen(hwnd, &mut o);
        let (x, y) = (o.x - wr.left, o.y - wr.top);
        let rgn = CreateRoundRectRgn(x, y, x + cr.right + 1, y + cr.bottom + 1, 2 * r, 2 * r);
        // (the window owns the region from here on)
        let _ = SetWindowRgn(hwnd, Some(rgn), true);
        // Acrylic seems to take the window's shape only when it is switched on: set after a new region, Windows keeps
        // drawing it over the square corners outside the rounded ones (2 shaded pixels per corner, visible-glass.sh
        // edge, 5 Dec). `--corner-way 1` (being tested): acrylic off and on again once the region is in place. (The blur
        // and back, tried first, left the glass stale and the window dark: batch 2.)
        if corner_way() == 1 && GetPropW(hwnd, w!("FVAccent")).0 as i32 - 1 == 4 && GetPropW(hwnd, w!("FVSizing")).is_invalid() {
            let _ = PostMessageW(Some(hwnd), WM_APP_REACCENT, WPARAM(0), LPARAM(0));
        }
    }
}

thread_local! {
    /// The window's place before full screen, whether it was maximized, and the screen it was on.
    static FULL_SAVED: std::cell::Cell<Option<(WINDOWPLACEMENT, bool, crate::screens::Screen)>> = const { std::cell::Cell::new(None) };
    /// FastViewer itself is putting the window somewhere: a change of scale on the way doesn't change its size.
    static OWN_PLACE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

pub fn own_place() -> bool {
    OWN_PLACE.with(|o| o.get())
}
/// Runs something that puts the window at a place worked out already (see `OWN_PLACE`).
pub fn placing(f: impl FnOnce()) {
    let was = OWN_PLACE.with(|o| o.replace(true));
    f();
    OWN_PLACE.with(|o| o.set(was));
}
pub fn is_full() -> bool {
    FULL_SAVED.with(|s| s.get()).is_some()
}
fn refit_done(hwnd: HWND) -> bool {
    let mut r = RECT::default();
    unsafe {
        let _ = GetWindowRect(hwnd, &mut r);
        IsIconic(hwnd).as_bool() || r == crate::screens::of_window(hwnd).full
    }
}

/// The inside drawn again when the scale is another one than it was drawn for (the window's size may be the same).
fn rescale(hwnd: HWND) {
    let mut rc = RECT::default();
    unsafe {
        let _ = GetClientRect(hwnd, &mut rc);
    }
    let mut acts = Vec::new();
    WIN.with(|w| {
        if let Ok(mut g) = w.try_borrow_mut() {
            if let Some(win) = g.as_mut() {
                win.resized(rc.right, rc.bottom);
                win.kick();
                acts = std::mem::take(&mut win.acts);
            }
        }
    });
    run_acts(hwnd, acts);
}

/// A remembered normal place that can be used now: as it is while its screen is there, else carried to the screen the
/// window is on (`to`), or to the nearest one.
fn home_place(r: &RECT, from: &crate::screens::Screen, to: Option<crate::screens::Screen>) -> RECT {
    let all = crate::screens::all();
    let there = all.iter().any(|s| s.full == from.full && (s.scale - from.scale).abs() < 0.01);
    match to {
        Some(t) if !there || t.full != from.full => crate::screens::carry(r, from, &t),
        None if !there => crate::screens::carry(r, from, &crate::screens::pick(&all, r)),
        _ => *r,
    }
}

/// The screens changed: a window that is on none of them any more comes to the nearest one, at the size it had (in
/// DIPs); full screen fills the screen it is on. (Windows moves most windows itself; not every kind, and not always to
/// the right size.) The mini player sees to itself (WM_APP_SCREENS).
fn screens_changed(hwnd: HWND) {
    use crate::screens;
    unsafe {
        if IsIconic(hwnd).as_bool() {
            return;
        }
        let all = screens::all();
        util::log(&format!("screens: {}", all.iter().map(|s| format!("{}x{} at {},{} ({:.0}%)", s.full.right - s.full.left, s.full.bottom - s.full.top, s.full.left, s.full.top, s.scale * 100.0)).collect::<Vec<_>>().join(", ")));
        let _ = SendMessageW(hwnd, WM_APP_SCREENS, None, None);
        if is_full() {
            let _ = PostMessageW(Some(hwnd), WM_APP_REFIT, WPARAM(0), LPARAM(0));
            return;
        }
        if MINI_SAVED.with(|s| s.get()).is_some() {
            return;
        }
        let mut r = RECT::default();
        let _ = GetWindowRect(hwnd, &mut r);
        // (the scale it is drawn at now is that of the screen it was on)
        let s = GetDpiForWindow(hwnd).max(96) as f32 / 96.0;
        let zoomed = IsZoomed(hwnd).as_bool();
        let to = screens::pick(&all, &r);
        // (a maximized window: is its middle on a screen?)
        let lost = if zoomed {
            let (x, y) = ((r.left + r.right) / 2, (r.top + r.bottom) / 2);
            !all.iter().any(|q| x >= q.full.left && x < q.full.right && y >= q.full.top && y < q.full.bottom)
        } else {
            !screens::reachable(&all, &r)
        };
        if !lost {
            return;
        }
        let mut wp = WINDOWPLACEMENT { length: std::mem::size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
        let _ = GetWindowPlacement(hwnd, &mut wp);
        let n = if zoomed { wp.rcNormalPosition } else { r };
        // (where it was on a screen of about its own place)
        let from = screens::Screen { mon: 0, full: r, work: RECT { left: n.left.min(r.left), top: n.top.min(r.top), right: n.right.max(r.right), bottom: n.bottom.max(r.bottom) }, scale: s };
        let n = screens::carry(&n, &from, &to);
        util::log(&format!("screens: the window's screen is gone: {}x{} at {},{}{}", n.right - n.left, n.bottom - n.top, n.left, n.top, if zoomed { ", maximized" } else { "" }));
        placing(|| {
            if zoomed {
                // (to its normal place on the other screen first, so it is maximized there)
                let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
                let _ = SetWindowPos(hwnd, None, n.left, n.top, n.right - n.left, n.bottom - n.top, SWP_NOZORDER | SWP_NOACTIVATE);
                wp.rcNormalPosition = n;
                wp.showCmd = SW_SHOWMAXIMIZED.0 as _;
                let _ = SetWindowPlacement(hwnd, &wp);
            } else {
                let _ = SetWindowPos(hwnd, None, n.left, n.top, n.right - n.left, n.bottom - n.top, SWP_NOZORDER | SWP_NOACTIVATE);
            }
        });
    }
}

thread_local! {
    /// The top bar is pressed in full screen: where (on the screen).
    static PULL: std::cell::Cell<Option<POINT>> = const { std::cell::Cell::new(None) };
    /// Windows' own move or resize of the window is going on.
    static MOVING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}
/// Counted for the tests: Windows' own moves, full screen put back in its place, windows pulled out of full screen.
pub static MOVES: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
pub static REFITS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
pub static PULLS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
/// Hidden tests: where the pointer is and whether its button is down (the real one is the user's).
pub static TEST_POINTER: std::sync::Mutex<Option<(i32, i32, bool)>> = std::sync::Mutex::new(None);

/// The pointer on the screen, and whether the (primary) mouse button is down now.
fn pointer_now() -> (POINT, bool) {
    if let Some((x, y, down)) = *TEST_POINTER.lock().unwrap() {
        return (POINT { x, y }, down);
    }
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON, VK_RBUTTON};
    unsafe {
        let mut p = POINT::default();
        let _ = GetCursorPos(&mut p);
        let k = if GetSystemMetrics(SM_SWAPBUTTON) != 0 { VK_RBUTTON } else { VK_LBUTTON };
        (p, GetAsyncKeyState(k.0 as i32) as u16 & 0x8000 != 0)
    }
}

/// The window pulled out of full screen by its top bar (pressed at `at`): one change (`run_acts`), at the size it had
/// before, with the pointer at the same place along its width and as far from its top; then Windows' own move goes on with it
/// (its snapping to the edges included). Let go meanwhile: it stays where it was let go.
fn pull_out(hwnd: HWND, at: POINT) {
    let (mut acts, mut went) = (Vec::new(), false);
    WIN.with(|w| {
        if let Ok(mut g) = w.try_borrow_mut() {
            if let Some(win) = g.as_mut() {
                win.ctx_do(|a, c| went = a.pull_out(c));
                acts = std::mem::take(&mut win.acts);
            }
        }
    });
    if !went {
        unsafe {
            let _ = ReleaseCapture();
        }
        return run_acts(hwnd, acts);
    }
    let t0 = std::time::Instant::now();
    let on = crate::screens::of_window(hwnd);
    let full = on.full;
    let share = (at.x - full.left) as f64 / (full.right - full.left).max(1) as f64;
    let under = move |p: POINT, w: i32, h: i32| {
        let (x, y) = (p.x - (w as f64 * share) as i32, p.y - (at.y - full.top).clamp(0, h / 2));
        RECT { left: x, top: y, right: x + w, bottom: y + h }
    };
    let clear = POINT { x: 0, y: 0 };
    let mut size = (0, 0);
    if let Some((mut wp, _, from)) = FULL_SAVED.with(|s| s.get()) {
        let n = home_place(&wp.rcNormalPosition, &from, Some(on));
        size = ((n.right - n.left).min(full.right - full.left), (n.bottom - n.top).min(full.bottom - full.top));
        // (inside the screen for the change itself, so what comes is under what goes: `Unseen::end`)
        let mut r = under(pointer_now().0, size.0, size.1);
        let (dx, dy) = ((full.left - r.left).max(0) + (full.right - r.right).min(0), (full.top - r.top).max(0) + (full.bottom - r.bottom).min(0));
        r = RECT { left: r.left + dx, top: r.top + dy, right: r.right + dx, bottom: r.bottom + dy };
        wp.showCmd = SW_SHOWNORMAL.0 as _;
        wp.flags = WINDOWPLACEMENT_FLAGS(0);
        wp.ptMaxPosition = clear;
        wp.rcNormalPosition = r;
        FULL_SAVED.with(|s| s.set(Some((wp, false, on))));
    }
    PULLS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    run_acts(hwnd, acts);
    unsafe {
        // where the pointer is by now; let go already: where it was let go
        let (mut p, down) = pointer_now();
        let mut m = MSG::default();
        let mut up = false;
        while !down && PeekMessageW(&mut m, None, WM_LBUTTONUP, WM_LBUTTONUP, PM_REMOVE).as_bool() {
            p = m.pt;
            up = true;
        }
        // Windows' move counts from the newest mouse message, not from where the pointer is: the window goes under THAT point
        // (from the pointer it ran up to 185 pixels ahead of a fast hand). The moves that wait are taken first: it is the newest
        if down && TEST_POINTER.lock().unwrap().is_none() {
            while PeekMessageW(&mut m, None, WM_MOUSEMOVE, WM_MOUSEMOVE, PM_REMOVE).as_bool() {}
            let at = GetMessagePos() as isize;
            p = POINT { x: lo(at), y: hi(at) };
        }
        if size.0 > 0 && !is_full() {
            let r = under(p, size.0, size.1);
            let _ = SetWindowPos(hwnd, None, r.left, r.top, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
        }
        util::log(&format!("pulled out of full screen: {}x{} under {},{} after {:.0} ms, the button {}", size.0, size.1, p.x, p.y, t0.elapsed().as_secs_f64() * 1000.0, if down { "is down" } else if up { "came up" } else { "is up" }));
        if down && TEST_POINTER.lock().unwrap().is_none() {
            start_move(hwnd);
        } else {
            let _ = ReleaseCapture();
        }
    }
}

thread_local! {
    static BARE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}
/// Windows 11 only: none of Windows' own border and rounded corners (full screen, the mini player), or both again as
/// for the normal window (`create`). 2.0.0 left them on: a friend saw a border around the mini player's whole
/// square, and full screen asked for rounded corners too.
fn bare(hwnd: HWND, on: bool) {
    if !util::win11() {
        return;
    }
    BARE.with(|b| b.set(on));
    let corner = if on { DWMWCP_DONOTROUND } else { DWMWCP_ROUND };
    let border: u32 = if on { 0xFFFF_FFFE } else { 0xFFFF_FFFF }; // DWMWA_COLOR_NONE / DWMWA_COLOR_DEFAULT
    unsafe {
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, &corner as *const _ as _, 4);
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_BORDER_COLOR, &border as *const _ as _, 4);
    }
}
/// Tests: is Windows 11's border and rounding off, and has the window a region?
pub fn t_frame(hwnd: HWND) -> (bool, bool) {
    use windows::Win32::Graphics::Gdi::{CreateRectRgn, DeleteObject, GetWindowRgn, RGN_ERROR};
    unsafe {
        let r = CreateRectRgn(0, 0, 0, 0);
        let has = GetWindowRgn(hwnd, r) != RGN_ERROR;
        let _ = DeleteObject(r.into());
        (BARE.with(|b| b.get()), has)
    }
}

/// Full screen: the window covers its monitor (no frame); off: back to where it was (maximized or not), on the screen it
/// is on now. Seen as one step: `Unseen` around it (`run_acts`).
fn full_screen(hwnd: HWND, on: bool) {
    // (F while the window is dragged: the drag ends here)
    if on && MOVING.with(|m| m.get()) && !util::flag("--pull-old") {
        unsafe {
            SendMessageW(hwnd, WM_CANCELMODE, None, None);
        }
    }
    placing(|| unsafe {
        if on {
            let mut wp = WINDOWPLACEMENT { length: std::mem::size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
            let _ = GetWindowPlacement(hwnd, &mut wp);
            let scr = crate::screens::of_window(hwnd);
            FULL_SAVED.with(|s| s.set(Some((wp, IsZoomed(hwnd).as_bool(), scr))));
            let r = scr.full;
            bare(hwnd, true);
            SetWindowLongPtrW(hwnd, GWL_STYLE, (WS_POPUP | WS_VISIBLE).0 as isize);
            // (told at once: Windows' own look for a full-screen window comes a moment late, and the taskbar lay over
            // the picture until then)
            mark_full(hwnd, true);
            let _ = SetWindowPos(hwnd, Some(HWND_TOP), r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_FRAMECHANGED | SWP_NOOWNERZORDER | no_act());
        } else {
            let now = crate::screens::of_window(hwnd);
            let saved = FULL_SAVED.with(|s| s.take());
            mark_full(hwnd, false);
            bare(hwnd, false);
            SetWindowLongPtrW(hwnd, GWL_STYLE, (WS_OVERLAPPEDWINDOW | WS_VISIBLE).0 as isize);
            if let Some((mut wp, zoomed, from)) = saved {
                wp.rcNormalPosition = home_place(&wp.rcNormalPosition, &from, Some(now));
                // (a maximized window whose normal place is on another screen would be maximized there)
                if zoomed && crate::screens::of_rect(&wp.rcNormalPosition).mon != now.mon {
                    let on = crate::screens::of_rect(&wp.rcNormalPosition);
                    wp.rcNormalPosition = crate::screens::carry(&wp.rcNormalPosition, &on, &now);
                }
                put_placement(hwnd, &wp);
            }
            let _ = SetWindowPos(hwnd, None, 0, 0, 0, 0, SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOOWNERZORDER);
        }
    });
}

/// Tells the taskbar that this window is (no longer) full screen.
fn mark_full(hwnd: HWND, on: bool) {
    use windows::Win32::UI::Shell::{ITaskbarList2, TaskbarList};
    if hidden_window() || full_old() {
        return;
    }
    thread_local! { static T: RefCell<Option<ITaskbarList2>> = const { RefCell::new(None) }; }
    T.with(|t| unsafe {
        let mut t = t.borrow_mut();
        if t.is_none() {
            *t = windows::Win32::System::Com::CoCreateInstance::<_, ITaskbarList2>(&TaskbarList, None, windows::Win32::System::Com::CLSCTX_INPROC_SERVER).ok().filter(|x| x.HrInit().is_ok());
        }
        if let Some(t) = t.as_ref() {
            let _ = t.MarkFullscreenWindow(hwnd, on);
        }
    });
}
/// `--full-old`: the window changes in front of everybody (tests).
fn full_old() -> bool {
    static F: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *F.get_or_init(|| util::flag("--full-old"))
}

/// A change of the whole window (full screen, the mini player) that must not be seen half-way. A window of this kind can't
/// change its size and its picture in the same screen frame (`reshape_covered`): for a frame the old picture, controls
/// and all, stood in the corner of the full screen (27 Dec 2026: "one frame of the menu at the left side of the screen").
///   begin: what the screen shows of the window now lies over it as a picture, then the window is made unseen;
///   (the change; WM_SIZE draws for the new size and waits until that is handed over)
///   end: the window is there again in ONE step: shown over the picture when it covers it all (into full screen), or
///   shown under it and the picture taken away (out of full screen).
struct Unseen {
    hwnd: HWND,
    cover: HWND,
    at: RECT,
    have: bool,
    /// What was on the screen there.
    old: Vec<u32>,
    t0: std::time::Instant,
}

impl Unseen {
    /// The window's visible part on the screen.
    unsafe fn seen(hwnd: HWND) -> RECT {
        unsafe {
            let mut c = RECT::default();
            let _ = GetClientRect(hwnd, &mut c);
            let c = MINI_PIC.with(|m| m.get()).unwrap_or(c);
            let mut p = POINT::default();
            let _ = ClientToScreen(hwnd, &mut p);
            RECT { left: p.x + c.left, top: p.y + c.top, right: p.x + c.right, bottom: p.y + c.bottom }
        }
    }
    unsafe fn cloak(&self, on: bool) {
        unsafe {
            let v = BOOL(on as i32);
            let _ = DwmSetWindowAttribute(self.hwnd, DWMWA_CLOAK, &v as *const _ as _, 4);
        }
    }

    unsafe fn begin(hwnd: HWND) -> Unseen {
        unsafe {
            let t0 = std::time::Instant::now();
            let mut u = Unseen { hwnd, cover: HWND::default(), at: Self::seen(hwnd), have: false, old: Vec::new(), t0 };
            if hidden_window() || full_old() || !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
                return u;
            }
            u.cover = cover_window();
            COVER_FOR.with(|c| c.set(hwnd.0 as isize));
            COVER_BARE.with(|c| c.set(WIN.with(|w| w.try_borrow().ok().and_then(|g| g.as_ref().map(|w| w.ui.hide_cursor))).unwrap_or(false)));
            u.have = !u.cover.is_invalid() && cover_screen(u.cover, hwnd, &u.at, &mut u.old);
            if u.have {
                let _ = ShowWindow(u.cover, SW_SHOWNOACTIVATE);
                let _ = SetWindowPos(u.cover, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
                let _ = DwmFlush();
                let _ = DwmFlush();
                u.cloak(true);
            }
            u
        }
    }

    unsafe fn end(self) {
        unsafe {
            if !self.have {
                return;
            }
            let t1 = self.t0.elapsed();
            let _ = DwmFlush();
            let _ = DwmFlush();
            let n = Self::seen(self.hwnd);
            let inside = |a: &RECT, b: &RECT| a.left >= b.left && a.top >= b.top && a.right <= b.right && a.bottom <= b.bottom;
            let solid = is_full() || !LAST_SEE.with(|c| c.get()).0;
            let way = if inside(&self.at, &n) && solid {
                // the picture right under the (still unseen) window, then the window: it covers the picture at once
                let _ = SetWindowPos(self.cover, Some(self.hwnd), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
                self.cloak(false);
                "over it"
            } else if inside(&n, &self.at) {
                // (the mini player is always on top: it came over the picture, and stood on it for a frame)
                let _ = SetWindowPos(self.cover, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
                let _ = DwmFlush();
                self.cloak(false);
                "under it"
            } else if solid && self.elsewhere(&n) {
                self.cloak(false);
                "the picture went along"
            } else {
                self.cloak(false);
                let _ = ShowWindow(self.cover, SW_HIDE);
                "both at once"
            };
            // (told while the window was unseen, the taskbar doesn't take it for a full-screen one and lies over the picture
            // until another window becomes the active one: told anew, now that it is seen; 27 Dec 2026)
            if is_full() && !util::flag("--taskbar-old") {
                mark_full(self.hwnd, false);
                mark_full(self.hwnd, true);
            }
            let _ = DwmFlush();
            let _ = DwmFlush();
            let _ = ShowWindow(self.cover, SW_HIDE);
            if COVER.with(|c| c.get()[1]) != 0 {
                let _ = ShowWindow(cover_nth(1), SW_HIDE);
            }
            util::log(&format!("window change: {way}, changed after {:.0} ms, done after {:.0} ms", t1.as_secs_f64() * 1000.0, self.t0.elapsed().as_secs_f64() * 1000.0));
        }
    }
}

impl Unseen {
    /// The window is somewhere else now (into the mini player and back). One sheet over both places, clear but for the
    /// old picture, changes to the new picture at the new place: only its drawing changes, so it is one step. (The
    /// cover itself moved there with another size was now and then seen for a frame at its old place, empty.)
    unsafe fn elsewhere(&self, n: &RECT) -> bool {
        unsafe {
            let a = &self.at;
            let all = RECT { left: a.left.min(n.left), top: a.top.min(n.top), right: a.right.max(n.right), bottom: a.bottom.max(n.bottom) };
            let (w, h) = (all.right - all.left, all.bottom - all.top);
            let Some((new, nw, nh)) = util::grab_pixels(self.hwnd) else { return false };
            let sheet = cover_nth(1);
            if self.old.is_empty() || sheet.is_invalid() || (nw, nh) != (n.right - n.left, n.bottom - n.top) || w as i64 * h as i64 > 40_000_000 {
                return false;
            }
            let put = |at: &RECT, px: &dyn Fn(usize) -> u32| -> Vec<u32> {
                let mut v = vec![0u32; (w * h) as usize];
                let (pw, ph) = ((at.right - at.left) as usize, (at.bottom - at.top) as usize);
                let (x0, y0) = ((at.left - all.left) as usize, (at.top - all.top) as usize);
                for y in 0..ph {
                    for x in 0..pw {
                        v[(y0 + y) * w as usize + x0 + x] = px(y * pw + x) | 0xFF00_0000;
                    }
                }
                v
            };
            if !layered(sheet, &all, &put(a, &|i| self.old[i])) {
                return false;
            }
            let _ = ShowWindow(sheet, SW_SHOWNOACTIVATE);
            let _ = SetWindowPos(sheet, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
            let _ = DwmFlush();
            let _ = DwmFlush();
            let _ = ShowWindow(self.cover, SW_HIDE);
            let after = put(n, &|i| u32::from_le_bytes([new[i * 4], new[i * 4 + 1], new[i * 4 + 2], 255]));
            let _ = DwmFlush();
            let ok = layered(sheet, &all, &after);
            let _ = DwmFlush();
            ok
        }
    }
}

/// A sheet's picture (BGRA, `at`'s size), drawn at `at`.
unsafe fn layered(sheet: HWND, at: &RECT, px: &[u32]) -> bool {
    use windows::Win32::Graphics::Gdi::*;
    unsafe {
        let (w, h) = (at.right - at.left, at.bottom - at.top);
        let sdc = GetDC(None);
        let mdc = CreateCompatibleDC(Some(sdc));
        let bi = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, ..Default::default() }, ..Default::default() };
        let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
        let mut ok = false;
        if let Ok(dib) = CreateDIBSection(Some(mdc), &bi, DIB_RGB_COLORS, &mut bits, None, 0) {
            if !bits.is_null() && px.len() == (w * h) as usize {
                std::slice::from_raw_parts_mut(bits as *mut u32, px.len()).copy_from_slice(px);
                let old = SelectObject(mdc, dib.into());
                let blend = BLENDFUNCTION { BlendOp: 0, BlendFlags: 0, SourceConstantAlpha: 255, AlphaFormat: 1 };
                ok = UpdateLayeredWindow(sheet, Some(sdc), Some(&POINT { x: at.left, y: at.top }), Some(&SIZE { cx: w, cy: h }), Some(mdc), Some(&POINT::default()), COLORREF(0), Some(&blend), ULW_ALPHA).is_ok();
                SelectObject(mdc, old);
            }
            let _ = DeleteObject(dib.into());
        }
        let _ = DeleteDC(mdc);
        ReleaseDC(None, sdc);
        ok
    }
}

/// What the screen shows at `at` right now goes onto the cover, at the same place (so nothing changes to the eye, a
/// see-through window's glass included). The picture lives for the length of the change and is never kept.
unsafe fn cover_screen(cover: HWND, of: HWND, at: &RECT, keep: &mut Vec<u32>) -> bool {
    use windows::Win32::Graphics::Gdi::*;
    unsafe {
        // (the live glass keeps the window out of such a picture: Windows' own drawing of it then)
        if crate::backdrop::mode() == 5 {
            return cover_set(cover, of, MINI_PIC.with(|m| m.get()));
        }
        let (w, h) = (at.right - at.left, at.bottom - at.top);
        if w <= 0 || h <= 0 {
            return false;
        }
        let sdc = GetDC(None);
        let mdc = CreateCompatibleDC(Some(sdc));
        let bi = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, ..Default::default() }, ..Default::default() };
        let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
        let mut ok = false;
        if let Ok(dib) = CreateDIBSection(Some(mdc), &bi, DIB_RGB_COLORS, &mut bits, None, 0) {
            let old = SelectObject(mdc, dib.into());
            if BitBlt(mdc, 0, 0, w, h, Some(sdc), at.left, at.top, SRCCOPY).is_ok() && !bits.is_null() {
                let _ = GdiFlush();
                let px = std::slice::from_raw_parts_mut(bits as *mut u32, (w * h) as usize);
                for a in px.iter_mut() {
                    *a |= 0xFF00_0000;
                }
                *keep = px.to_vec();
                let blend = BLENDFUNCTION { BlendOp: 0, BlendFlags: 0, SourceConstantAlpha: 255, AlphaFormat: 1 };
                ok = UpdateLayeredWindow(cover, Some(sdc), Some(&POINT { x: at.left, y: at.top }), Some(&SIZE { cx: w, cy: h }), Some(mdc), Some(&POINT::default()), COLORREF(0), Some(&blend), ULW_ALPHA).is_ok();
            }
            SelectObject(mdc, old);
            let _ = DeleteObject(dib.into());
        }
        let _ = DeleteDC(mdc);
        ReleaseDC(None, sdc);
        ok
    }
}

pub fn set_dark_frame(hwnd: HWND, dark: bool) {
    unsafe {
        let v = BOOL::from(dark);
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, &v as *const _ as _, 4);
    }
}

/// A see-through window: Windows blurs what is behind it (Liquid Glass; a Custom look's "See-through window").
/// SetWindowCompositionAttribute with ACCENT_ENABLE_BLURBEHIND (3): smooth while dragging on Windows 10, unlike acrylic
/// (1.x Looks.SetBlurBehind does the same). Off: nothing behind the window is blurred (a see-through colour still
/// shows the desktop sharp).
pub fn set_see_through(hwnd: HWND, see: bool, blur: bool) {
    LAST_SEE.with(|c| c.set((see, blur)));
    if MINI_CLEAR.with(|c| c.get()) {
        return;
    }
    set_see_through_now(hwnd, see, blur);
}

fn set_see_through_now(hwnd: HWND, see: bool, blur: bool) {
    // `--backdrop N` (backdrop.rs, 5 Dec 2026): which way the see-through glass is made; 0 = as before
    let mode = crate::backdrop::mode();
    let live = see && blur && mode == 5;
    unsafe {
        // the live glass reads the screen behind the window: the window itself must not be in that picture
        let _ = SetWindowDisplayAffinity(hwnd, if live { WDA_EXCLUDEFROMCAPTURE } else { WDA_NONE });
    }
    crate::backdrop::set_wanted(hwnd.0 as isize, live);
    // the whole window becomes "sheet of glass" for DWM: our see-through pixels show what is behind the window
    unsafe {
        // glass from the BOTTOM edge up over the whole window, none at the top: a top margin makes DWM draw its own
        // caption buttons there (faint ghost "- [] x" behind Liquid Glass's top island, not scaled with the display)
        let ext = see && mode != 1;
        let m = windows::Win32::UI::Controls::MARGINS { cxLeftWidth: 0, cxRightWidth: 0, cyTopHeight: 0, cyBottomHeight: if ext { 16384 } else { 0 } };
        let _ = windows::Win32::Graphics::Dwm::DwmExtendFrameIntoClientArea(hwnd, &m);
        if mode == 4 {
            use windows::Win32::Graphics::Dwm::{DWM_BB_ENABLE, DWM_BLURBEHIND, DwmEnableBlurBehindWindow};
            let bb = DWM_BLURBEHIND { dwFlags: DWM_BB_ENABLE, fEnable: BOOL::from(see), ..Default::default() };
            let _ = DwmEnableBlurBehindWindow(hwnd, &bb);
        }
    }
    // Windows 10 blends a DirectComposition window with what is behind it only when DWM draws an accent under it:
    // blur (Liquid Glass) or a fully see-through "gradient" (a sharp see-through window: 1.x's Custom backgrounds).
    // The live glass (mode 5) draws its own blurred picture and needs only the clear one (the corners' soft edge).
    // Way 0 (the default, 5 Dec 2026, tests\visible-glass.sh): with Windows' "Transparency effects" OFF, Windows'
    // blur (accent 3) is a snapshot: a window that opens or comes forward behind FastViewer never shows in it until
    // the next move (the user's stale glass). Acrylic (accent 4) stays live with the setting off (13 of 13 changes
    // followed), so it is used then; with the setting on, the blur is live and stays.
    let acrylic = mode == 2 || (mode == 0 && !crate::theme::windows_transparency_on());
    let state = if !see {
        0
    } else if !blur || live || mode == 3 {
        2
    } else if acrylic {
        4
    } else if mode == 4 {
        0
    } else {
        3
    };
    set_accent(hwnd, state);
    if state == 4 {
        glass_watch(hwnd);
        if corner_way() == 1 {
            unsafe {
                let _ = PostMessageW(Some(hwnd), WM_APP_REACCENT, WPARAM(0), LPARAM(0));
            }
        }
    }
    crate::util::log(&format!("see-through: {see}, blur {blur}, way {mode}, accent {state}"));
}

// ------------------------------------------------------------------------------------------------ the glass nudge
// 5 Dec 2026 report (real screen, acrylic): with a page behind FastViewer going full screen white (whitescreen.im),
// the glass often kept the old page until the mouse cursor hid itself, or until a right-click menu opened;
// then it updated at once. Windows 10 redraws acrylic when something changes in the composition of the screen; a
// window behind that changes size or place, opens, closes or comes forward does not always count (a page drawn by the
// graphics card, as browsers do). So FastViewer watches for exactly those changes behind it (WinEvents: a window's
// place or size, shown, hidden, gone, brought forward, minimized / restored) and then nudges Windows into redrawing the
// glass, 4 times (30, 120, 350, 900 ms: full-screen changes take a moment). `--glass-poke N` picks the nudge (tests):
// 0 none, 1 the acrylic set again, 2 SWP_FRAMECHANGED, 3 a 1 px nearly clear window shown for 20 ms over the window
// (what a menu opening does), 4 the blur and back to acrylic, 5 the rounded region set again, 6 a 1 px move and back,
// 7 acrylic off and on. `--glass-poke-every MS`: also every MS ms.

static GLASS_HWND: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);
static GLASS_HOOKED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static GLASS_FLASH: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);

pub fn glass_poke_kind() -> u32 {
    static K: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    // (default 0, 5 Dec: no nudge reached Firefox's page in the glass, batch 4; nothing is hooked then)
    *K.get_or_init(|| util::arg("--glass-poke").and_then(|v| v.parse().ok()).unwrap_or(0))
}

fn glass_watch(hwnd: HWND) {
    GLASS_HWND.store(hwnd.0 as isize, Ordering::Relaxed);
    if glass_poke_kind() == 0 || GLASS_HOOKED.swap(true, Ordering::Relaxed) {
        return;
    }
    use windows::Win32::UI::Accessibility::SetWinEventHook;
    unsafe {
        for (a, b) in [(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND), (EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MINIMIZEEND), (EVENT_OBJECT_DESTROY, EVENT_OBJECT_REORDER), (EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_LOCATIONCHANGE)] {
            let _ = SetWinEventHook(a, b, None, Some(glass_event), 0, 0, WINEVENT_OUTOFCONTEXT);
        }
        let every = util::arg("--glass-poke-every").and_then(|v| v.parse::<u32>().ok()).unwrap_or(0);
        if every > 0 {
            SetTimer(Some(hwnd), 6, every, None);
        }
    }
    util::log(&format!("glass: watching for changes behind the window (nudge {})", glass_poke_kind()));
}

unsafe extern "system" fn glass_event(_h: windows::Win32::UI::Accessibility::HWINEVENTHOOK, ev: u32, hwnd: HWND, obj: i32, child: i32, _t: u32, _ms: u32) {
    unsafe {
        let our = HWND(GLASS_HWND.load(Ordering::Relaxed) as _);
        if obj != OBJID_WINDOW.0 || child != 0 || hwnd.is_invalid() || hwnd == our || our.is_invalid() {
            return;
        }
        if hwnd.0 as isize == GLASS_FLASH.load(Ordering::Relaxed) || GetAncestor(hwnd, GA_ROOT) != hwnd {
            return;
        }
        if GetPropW(our, w!("FVAccent")).0 as i32 - 1 != 4 || IsIconic(our).as_bool() {
            return;
        }
        // only windows under FastViewer's own rectangle (a window brought forward anywhere counts too)
        if ev != EVENT_SYSTEM_FOREGROUND {
            let (mut a, mut b) = (RECT::default(), RECT::default());
            let _ = GetWindowRect(our, &mut a);
            let _ = GetWindowRect(hwnd, &mut b);
            if b.right <= a.left || b.left >= a.right || b.bottom <= a.top || b.top >= a.bottom {
                return;
            }
        }
        // (a stream of changes, a window dragged: the nudges start once it rests 30 ms)
        let _ = SetPropW(our, w!("FVPokeN"), Some(HANDLE(std::ptr::null_mut())));
        SetTimer(Some(our), 4, 30, None);
    }
}

fn glass_poke(hwnd: HWND) {
    unsafe {
        if GetPropW(hwnd, w!("FVAccent")).0 as i32 - 1 != 4 {
            return;
        }
        match glass_poke_kind() {
            1 => set_accent(hwnd, 4),
            2 => {
                let _ = SetWindowPos(hwnd, None, 0, 0, 0, 0, SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOOWNERZORDER);
            }
            3 => {
                let mut f = HWND(GLASS_FLASH.load(Ordering::Relaxed) as _);
                if f.is_invalid() {
                    let inst = windows::Win32::System::LibraryLoader::GetModuleHandleW(None).unwrap_or_default();
                    f = CreateWindowExW(WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TOPMOST | WS_EX_LAYERED | WS_EX_TRANSPARENT, w!("STATIC"), w!(""), WS_POPUP, 0, 0, 1, 1, None, None, Some(inst.into()), None).unwrap_or_default();
                    let _ = SetLayeredWindowAttributes(f, COLORREF(0), 1, LWA_ALPHA);
                    GLASS_FLASH.store(f.0 as isize, Ordering::Relaxed);
                }
                let mut r = RECT::default();
                let _ = GetWindowRect(hwnd, &mut r);
                let _ = SetWindowPos(f, Some(HWND_TOPMOST), r.left + 2, r.top + 2, 1, 1, SWP_NOACTIVATE | SWP_SHOWWINDOW);
                SetTimer(Some(hwnd), 5, 20, None);
            }
            4 => {
                set_accent(hwnd, 3);
                set_accent(hwnd, 4);
            }
            5 => apply_round(hwnd),
            6 => {
                let mut r = RECT::default();
                let _ = GetWindowRect(hwnd, &mut r);
                let f = SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOOWNERZORDER;
                let _ = SetWindowPos(hwnd, None, r.left + 1, r.top, 0, 0, f);
                let _ = SetWindowPos(hwnd, None, r.left, r.top, 0, 0, f);
            }
            7 => {
                set_accent(hwnd, 0);
                set_accent(hwnd, 4);
            }
            _ => {}
        }
    }
}

pub fn set_blur_behind(hwnd: HWND, on: bool) {
    set_accent(hwnd, if on { 3 } else { 0 });
}

/// SetWindowCompositionAttribute(WCA_ACCENT_POLICY): 0 none, 2 transparent gradient (colour 0 = fully clear), 3 blur.
fn set_accent(hwnd: HWND, state: i32) {
    #[repr(C)]
    struct Accent {
        state: i32,
        flags: i32,
        color: u32,
        anim: i32,
    }
    #[repr(C)]
    struct Data {
        attr: i32,
        data: *mut Accent,
        size: usize,
    }
    type Swca = unsafe extern "system" fn(HWND, *mut Data) -> BOOL;
    unsafe {
        let Ok(user) = windows::Win32::System::LibraryLoader::GetModuleHandleW(w!("user32.dll")) else { return };
        let Some(f) = windows::Win32::System::LibraryLoader::GetProcAddress(user, windows::core::s!("SetWindowCompositionAttribute")) else { return };
        let f: Swca = std::mem::transmute(f);
        // (acrylic, 4, needs a colour that is not fully clear)
        let mut a = Accent { state, flags: if state == 2 || state == 4 { 2 } else { 0 }, color: if state == 4 { 0x0100_0000 } else { 0 }, anim: 0 };
        let mut d = Data { attr: 19, data: &mut a, size: std::mem::size_of::<Accent>() };
        let _ = f(hwnd, &mut d);
        // (kept for refresh_accent)
        let _ = SetPropW(hwnd, w!("FVAccent"), Some(HANDLE((state + 1) as isize as _)));
    }
}

pub struct Options {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    /// The scale of the screen the place was worked out for (None: of the screen its corner is on).
    pub scale: Option<f32>,
    pub hidden: bool,
    /// Windows' window-open fade (off: DWMWA_TRANSITIONS_FORCEDISABLED, the picture shows ~200 ms sooner).
    pub open_fade: bool,
}

/// Creates the window (not yet shown).
pub fn create(o: &Options, dark: bool) -> Result<HWND> {
    unsafe {
        let inst = GetModuleHandleW(None)?;
        let wc = WNDCLASSW {
            lpfnWndProc: Some(wndproc),
            hInstance: inst.into(),
            style: CS_DBLCLKS,
            lpszClassName: w!("FastViewer2"),
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            hIcon: LoadIconW(Some(inst.into()), PCWSTR(1 as _)).unwrap_or_default(),
            ..Default::default()
        };
        RegisterClassW(&wc);
        let mon = MonitorFromPoint(POINT { x: o.x, y: o.y }, MONITOR_DEFAULTTONEAREST);
        let (mut dx, mut dy) = (96u32, 96u32);
        let _ = GetDpiForMonitor(mon, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
        let s = forced_scale().or(o.scale).unwrap_or(dx as f32 / 96.0);
        let hwnd = CreateWindowExW(
            WS_EX_NOREDIRECTIONBITMAP,
            w!("FastViewer2"),
            w!("FastViewer"),
            WS_OVERLAPPEDWINDOW,
            o.x,
            o.y,
            (o.w as f32 * s) as i32,
            (o.h as f32 * s) as i32,
            None,
            None,
            Some(inst.into()),
            None,
        )?;
        crate::textbox::CLIP_HWND.set(hwnd.0 as isize);
        set_dark_frame(hwnd, dark);
        let round = DWMWCP_ROUND;
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, &round as *const _ as _, 4);
        if !o.open_fade {
            let v = BOOL(1);
            let _ = DwmSetWindowAttribute(hwnd, DWMWA_TRANSITIONS_FORCEDISABLED, &v as *const _ as _, 4);
        }
        if o.hidden {
            // drawn but never seen, never on top, never takes focus (test windows)
            let v = BOOL(1);
            let _ = DwmSetWindowAttribute(hwnd, DWMWA_CLOAK, &v as *const _ as _, 4);
            HIDDEN_WIN.store(true, Ordering::Relaxed);
            let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex | WS_EX_NOACTIVATE.0 as isize);
        } else if quiet_window() {
            let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex | WS_EX_NOACTIVATE.0 as isize);
        }
        let _ = SetWindowPos(hwnd, None, 0, 0, 0, 0, SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
        Ok(hwnd)
    }
}

/// Installs the window state and runs the loop until the window closes.
pub fn run(mut win: Win, hidden: bool) {
    let hwnd = win.hwnd;
    win.dpi = unsafe { GetDpiForWindow(hwnd) };
    win.a11y = Some(A11y::new(hwnd));
    win.pacer.set_window(hwnd);
    let mut rc = RECT::default();
    unsafe {
        let _ = GetClientRect(hwnd, &mut rc);
    }
    let s = win.s();
    win.ui.win_px = (rc.right, rc.bottom);
    win.ui.apply_view(s);
    let ev = win.pacer.event;
    WIN.with(|w| *w.borrow_mut() = Some(win));
    // first picture: wait (briefly) for the photo, draw, and show the window once it is on screen
    let t0 = std::time::Instant::now();
    let mut msg = MSG::default();
    loop {
        let ready = WIN.with(|w| w.borrow().as_ref().map(|w| w.ui.glass.is_some() || w.app.ready()).unwrap_or(true));
        if ready || t0.elapsed().as_millis() > 400 {
            break;
        }
        unsafe {
            MsgWaitForMultipleObjectsEx(None, 5, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                if msg.message == WM_QUIT {
                    // (closed before it was ever shown, by an update: this message was dropped and the process stayed for
                    // ever: second code review, G7)
                    WIN.with(|w| {
                        if let Some(win) = w.borrow_mut().take() {
                            win.pacer.want(false);
                            crate::images::forget_window(win.hwnd.0 as isize, &win.gfx.tx);
                            win.gfx.close_window(win.hwnd.0 as isize);
                        }
                    });
                    return;
                }
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }
    WIN.with(|w| {
        if let Some(w) = w.borrow_mut().as_mut() {
            anim::set_now(anim::clock());
            // the graphics device may still be starting: wait for the first picture to be on screen
            if !w.frame_sync_ms(3000) {
                util::log("first frame: not on screen after 3 s");
            }
        }
    });
    util::mark("first_frame_ready");
    unsafe {
        let _ = ShowWindow(hwnd, if hidden || quiet_window() { SW_SHOWNOACTIVATE } else { SW_SHOW });
        // handed over by another FastViewer (it gave us the right to): to the front
        if !hidden && crate::app::FRONT.with(|f| f.get()) == hwnd.0 as isize {
            let _ = SetForegroundWindow(hwnd);
            crate::util::log(&format!("front: the handed-over window is the active one: {}", GetForegroundWindow() == hwnd));
        }
    }
    util::mark("shown");
    util::log(&format!("window shown at {:.1} ms (process clock)", util::since_start_ms()));
    // the first window of the process: the updater's "I am up", leftovers, the update check
    crate::system::first_window_shown(hwnd.0 as isize);
    util::log(&format!("startup marks: {}", util::marks()));
    loop {
        unsafe {
            let r = MsgWaitForMultipleObjectsEx(Some(&[ev]), INFINITE, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
            MSG_COUNTS.with(|m| *m.borrow_mut().entry(if r == WAIT_OBJECT_0 { 0xFFFF_0001 } else { 0xFFFF_0002 }).or_insert(0) += 1);
            if r == WAIT_OBJECT_0 {
                let mut acts = Vec::new();
                WIN.with(|w| {
                    if let Ok(mut g) = w.try_borrow_mut() {
                        if let Some(win) = g.as_mut() {
                            if win.ticking || win.app_ticks {
                                win.tick();
                            }
                            acts = std::mem::take(&mut win.acts);
                        }
                    }
                });
                run_acts(hwnd, acts);
            }
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                if msg.message == WM_QUIT {
                    WIN.with(|w| {
                        if let Some(win) = w.borrow_mut().take() {
                            win.pacer.want(false);
                            crate::images::forget_window(win.hwnd.0 as isize, &win.gfx.tx);
                            win.gfx.close_window(win.hwnd.0 as isize);
                        }
                    });
                    return;
                }
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }
}

pub fn new_win(hwnd: HWND, ui: Ui, gfx: Gfx, pacer: Pacer, app: Box<dyn App>) -> Win {
    Win {
        hwnd,
        ui,
        gfx,
        pacer,
        app,
        a11y: None,
        acts: Vec::new(),
        ticking: false,
        timer_at: f64::INFINITY,
        tracking: false,
        nc_tracking: false,
        in_sizemove: false,
        maxed: false,
        dpi: 96,
        high_surrogate: None,
        frames_sent: 0,
        anim_from: (0.0, 0),
        app_ticks: false,
        app_drag: false,
        still_at: (f32::NEG_INFINITY, 0.0),
        last_press_free: false,
        drop_up: false,
        drawn_px: (0, 0),
    }
}

pub fn rect_px(r: Rect, s: f32) -> RECT {
    RECT { left: (r.x * s) as i32, top: (r.y * s) as i32, right: (r.r() * s) as i32, bottom: (r.b() * s) as i32 }
}

thread_local! {
    static MINI_SAVED: std::cell::Cell<Option<WINDOWPLACEMENT>> = const { std::cell::Cell::new(None) };
    static MINI_FROM: std::cell::Cell<Option<crate::screens::Screen>> = const { std::cell::Cell::new(None) };
}

/// Mini player: a small always-on-top window at `r` (no frame, resizable edges); off: back where it was.
pub fn mini_mode(hwnd: HWND, on: bool, r: Option<RECT>, topmost_after: bool) {
    placing(|| unsafe {
        if on {
            if MINI_SAVED.with(|s| s.get()).is_none() {
                let mut wp = WINDOWPLACEMENT { length: std::mem::size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
                let _ = GetWindowPlacement(hwnd, &mut wp);
                MINI_SAVED.with(|s| s.set(Some(wp)));
                MINI_FROM.with(|s| s.set(Some(crate::screens::of_window(hwnd))));
            }
            bare(hwnd, true);
            SetWindowLongPtrW(hwnd, GWL_STYLE, (WS_POPUP | WS_THICKFRAME | WS_VISIBLE).0 as isize);
            if let Some(r) = r {
                let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_FRAMECHANGED | SWP_NOOWNERZORDER | no_act());
                // `r` is the picture's area: the resize borders come on top of it (else the inside has another shape
                // than the video and shows a black bar)
                let (bw, bh) = border_size(hwnd);
                if bw > 0 || bh > 0 {
                    let _ = SetWindowPos(hwnd, None, r.left - bw / 2, r.top, r.right - r.left + bw, r.bottom - r.top + bh, SWP_NOZORDER | SWP_NOOWNERZORDER | SWP_NOACTIVATE);
                }
            }
        } else {
            bare(hwnd, false);
            SetWindowLongPtrW(hwnd, GWL_STYLE, (WS_OVERLAPPEDWINDOW | WS_VISIBLE).0 as isize);
            let _ = SetWindowPos(hwnd, Some(if topmost_after { HWND_TOPMOST } else { HWND_NOTOPMOST }), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOOWNERZORDER | no_act());
            if let Some(mut wp) = MINI_SAVED.with(|s| s.take()) {
                // (its screen may be gone since)
                if let Some(from) = MINI_FROM.with(|s| s.take()) {
                    wp.rcNormalPosition = home_place(&wp.rcNormalPosition, &from, None);
                }
                put_placement(hwnd, &wp);
            }
            let _ = SetWindowPos(hwnd, None, 0, 0, 0, 0, SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOOWNERZORDER);
            // (the picture's shape is taken off without a word to Windows, `mini_region`: it went on without the window's
            // shadow, and a see-through window's glass was a shade lighter; 27 Dec 2026, seen in the recording)
            if !util::flag("--shadow-old") {
                apply_round(hwnd);
            }
        }
    })
}

thread_local! {
    static COVER: std::cell::Cell<[isize; 2]> = const { std::cell::Cell::new([0; 2]) };
    /// The window the cover lies over: the wheel turned over the cover goes to it.
    static COVER_FOR: std::cell::Cell<isize> = const { std::cell::Cell::new(0) };
    static COVER_BARE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// The sheet that lies over the mini player while it takes a new shape: no frame of its own, never active, always on
/// top. It is NOT click-through: the real window under it is cloaked meanwhile, so a click-through cover let the wheel
/// fall to the app behind (30 Nov 2026: the user's chat scrolled while they went through videos in the mini player).
/// The wheel over it goes on to the mini player; a press on it in those ~50 ms is dropped.
unsafe fn cover_window() -> HWND {
    unsafe { cover_nth(0) }
}
unsafe fn cover_nth(k: usize) -> HWND {
    unsafe {
        let h = COVER.with(|c| c.get()[k]);
        if h != 0 {
            return HWND(h as _);
        }
        unsafe extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
            unsafe {
                match m {
                    WM_MOUSEWHEEL | WM_MOUSEHWHEEL => {
                        let to = COVER_FOR.with(|c| c.get());
                        if to != 0 {
                            let _ = PostMessageW(Some(HWND(to as _)), m, w, l);
                        }
                        LRESULT(0)
                    }
                    WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
                    WM_SETCURSOR => {
                        // (hidden over the video: it stays hidden)
                        let _ = SetCursor(if COVER_BARE.with(|c| c.get()) { None } else { LoadCursorW(None, IDC_ARROW).ok() });
                        LRESULT(1)
                    }
                    _ => DefWindowProcW(h, m, w, l),
                }
            }
        }
        let inst = GetModuleHandleW(None).unwrap_or_default();
        let wc = WNDCLASSW { lpfnWndProc: Some(proc), hInstance: inst.into(), lpszClassName: w!("FastViewer2Cover"), ..Default::default() };
        RegisterClassW(&wc);
        let w = CreateWindowExW(WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TOPMOST, w!("FastViewer2Cover"), w!(""), WS_POPUP, 0, 0, 1, 1, None, None, Some(inst.into()), None).unwrap_or_default();
        COVER.with(|c| { let mut v = c.get(); v[k] = w.0 as isize; c.set(v) });
        w
    }
}

/// Puts a picture of `of`'s inside, as Windows composes it right now, onto the cover at `of`'s place. Place, size
/// and picture of a layered window change in ONE step: this is the only way here to change a shape and its picture
/// in the same frame for sure. `part`: only this box of the inside (the mini player's picture in its square window).
unsafe fn cover_set(cover: HWND, of: HWND, part: Option<RECT>) -> bool {
    use windows::Win32::Graphics::Gdi::*;
    unsafe {
        let mut cr = RECT::default();
        let _ = GetClientRect(of, &mut cr);
        let (cw, ch) = (cr.right - cr.left, cr.bottom - cr.top);
        if cw <= 0 || ch <= 0 {
            return false;
        }
        let part = part.unwrap_or(RECT { left: 0, top: 0, right: cw, bottom: ch });
        let (w, h) = (part.right - part.left, part.bottom - part.top);
        if w <= 0 || h <= 0 {
            return false;
        }
        let mut p = POINT::default();
        let _ = ClientToScreen(of, &mut p);
        let sdc = GetDC(None);
        let mdc = CreateCompatibleDC(Some(sdc));
        let bi = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32, biWidth: cw, biHeight: -ch, biPlanes: 1, biBitCount: 32, ..Default::default() }, ..Default::default() };
        let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
        let mut ok = false;
        if let Ok(dib) = CreateDIBSection(Some(mdc), &bi, DIB_RGB_COLORS, &mut bits, None, 0) {
            let old = SelectObject(mdc, dib.into());
            let printed = windows::Win32::Storage::Xps::PrintWindow(of, mdc, windows::Win32::Storage::Xps::PRINT_WINDOW_FLAGS(3)).as_bool();
            if printed && !bits.is_null() {
                // (a solid picture: every pixel fully there)
                let px = std::slice::from_raw_parts_mut(bits as *mut u8, (cw * ch * 4) as usize);
                for a in px.iter_mut().skip(3).step_by(4) {
                    *a = 255;
                }
                let size = SIZE { cx: w, cy: h };
                let src = POINT { x: part.left, y: part.top };
                let p = POINT { x: p.x + part.left, y: p.y + part.top };
                let blend = BLENDFUNCTION { BlendOp: 0, BlendFlags: 0, SourceConstantAlpha: 255, AlphaFormat: 1 };
                ok = UpdateLayeredWindow(cover, Some(sdc), Some(&p), Some(&size), Some(mdc), Some(&src), COLORREF(0), Some(&blend), ULW_ALPHA).is_ok();
            }
            SelectObject(mdc, old);
            let _ = DeleteObject(dib.into());
        }
        let _ = DeleteDC(mdc);
        ReleaseDC(None, sdc);
        ok
    }
}

/// The mini player takes a new shape (another file, a turn). A window of this kind (no redirection bitmap, its
/// picture from DirectComposition) can't change its size and its picture in the same screen frame: whichever goes
/// first is a frame ahead (30 Nov 2026, recorded on the real screen in all four orders: one frame with the new shape
/// around the old picture, or the new picture cut by the old shape). So the change happens under a cover:
///   1. a snapshot of the window as it is goes on top of it (the same pixels: nothing to see),
///   2. the window is made unseen (cloaked) and takes its new size and picture, in whatever order,
///   3. the cover takes the window's new place and a snapshot of its new picture in ONE step: the only thing seen,
///   4. the window is shown again under it (the same pixels) and the cover goes.
/// Every step waits for the screen refresh that shows it. About 7 refreshes in all (50 ms at 144 Hz), the new picture
/// is seen after 4.
unsafe fn reshape_covered(hwnd: HWND, r: RECT) {
    use windows::Win32::Graphics::Dwm::DwmFlush;
    unsafe {
        let cloak = |on: bool| {
            let v = BOOL(on as i32);
            let _ = DwmSetWindowAttribute(hwnd, DWMWA_CLOAK, &v as *const _ as _, 4);
        };
        let cover = cover_window();
        COVER_FOR.with(|c| c.set(hwnd.0 as isize));
        let have = !cover.is_invalid() && cover_set(cover, hwnd, None);
        if have {
            let _ = ShowWindow(cover, SW_SHOWNOACTIVATE);
            let _ = SetWindowPos(cover, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
            let _ = DwmFlush();
            let _ = DwmFlush();
            cloak(true);
        }
        // (WM_SIZE draws the picture for the new size and waits until it is drawn)
        let _ = SetWindowPos(hwnd, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
        if have {
            let _ = DwmFlush();
            let _ = DwmFlush();
            cover_set(cover, hwnd, None);
            let _ = DwmFlush();
            cloak(false);
            let _ = DwmFlush();
            let _ = DwmFlush();
            let _ = ShowWindow(cover, SW_HIDE);
        }
    }
}

thread_local! {
    /// The mini player's picture inside its square window (client pixels; None = not the square window).
    static MINI_PIC: std::cell::Cell<Option<RECT>> = const { std::cell::Cell::new(None) };
    /// The square window's see-through glass is clear (no blur: the square's empty part must not show); the look's
    /// own glass waits in `LAST_SEE`.
    static MINI_CLEAR: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static LAST_SEE: std::cell::Cell<(bool, bool)> = const { std::cell::Cell::new((false, false)) };
}
const MINI_RGN_TIMER: usize = 9;
/// How long the old picture's part stays in the region after a new shape (it is drawn see-through by then).
const MINI_RGN_MS: u32 = 80;

/// The mini player's square window (13 Dec 2026 report: the new video showed at the old size for about half a second
/// before the mini player changed shape): the window stays a square; the picture is a box in it (`Ui::view_px`),
/// and the rest of the square is see-through and lets the pointer through (this region). A new shape is then only a
/// new drawing, in the same frame as the new picture. The region first covers the old and the new box, so neither
/// picture is cut while the new frame is on its way; the old box's part goes `MINI_RGN_MS` later. `at_once`: no
/// old box to keep (entering; the window is hidden by a cover). None: the whole window again.
pub fn mini_region(hwnd: HWND, pic: Option<RECT>, at_once: bool) {
    unsafe {
        let old = pic_set(hwnd, pic);
        let _ = KillTimer(Some(hwnd), MINI_RGN_TIMER);
        match (pic, old) {
            (Some(n), Some(o)) if !at_once && n != o => {
                mini_region_union(hwnd, o, n);
                SetTimer(Some(hwnd), MINI_RGN_TIMER, MINI_RGN_MS, None);
            }
            _ => mini_region_set(hwnd, pic),
        }
    }
}

fn mini_region_set(hwnd: HWND, pic: Option<RECT>) {
    use windows::Win32::Graphics::Gdi::{CreateRectRgn, HRGN, SetWindowRgn};
    unsafe {
        match pic {
            Some(r) => {
                let _ = SetWindowRgn(hwnd, Some(CreateRectRgn(r.left, r.top, r.right, r.bottom)), false);
            }
            None => {
                let _ = SetWindowRgn(hwnd, Some(HRGN::default()), false);
            }
        }
    }
}

fn mini_region_union(hwnd: HWND, a: RECT, b: RECT) {
    use windows::Win32::Graphics::Gdi::{CombineRgn, CreateRectRgn, DeleteObject, RGN_OR, SetWindowRgn};
    unsafe {
        let ra = CreateRectRgn(a.left, a.top, a.right, a.bottom);
        let rb = CreateRectRgn(b.left, b.top, b.right, b.bottom);
        let _ = CombineRgn(Some(ra), Some(ra), Some(rb), RGN_OR);
        let _ = DeleteObject(rb.into());
        let _ = SetWindowRgn(hwnd, Some(ra), false);
    }
}

/// The picture's box in the mini player's square window (client pixels), if it is one.
pub fn mini_pic() -> Option<RECT> {
    MINI_PIC.with(|m| m.get())
}

/// The same for any window, from any thread (the tests' grabs: only the picture).
static MINI_BOXES: std::sync::Mutex<Vec<(isize, RECT)>> = std::sync::Mutex::new(Vec::new());
pub fn mini_box_of(hwnd: HWND) -> Option<RECT> {
    MINI_BOXES.lock().ok()?.iter().find(|(h, _)| *h == hwnd.0 as isize).map(|(_, r)| *r)
}
/// The renderer: the UI's box as it was just handed to the compositor (None: the whole window).
pub fn publish_box(hwnd: isize, b: Option<RECT>) {
    if let Ok(mut l) = MINI_BOXES.lock() {
        l.retain(|(h, _)| *h != hwnd);
        if let Some(p) = b {
            l.push((hwnd, p));
        }
    }
}
fn pic_set(_hwnd: HWND, pic: Option<RECT>) -> Option<RECT> {
    MINI_PIC.with(|m| m.replace(pic))
}

/// The square window's glass: clear while it is the mini player (Windows' blur would show over its empty part), the
/// look's own again after.
pub fn mini_glass(hwnd: HWND, on: bool) {
    MINI_CLEAR.with(|c| c.set(on));
    if on {
        set_see_through_now(hwnd, true, false);
    } else {
        let (see, blur) = LAST_SEE.with(|c| c.get());
        set_see_through_now(hwnd, see, blur);
    }
}

/// The mini player's square window takes another place or size (a picture that doesn't fit the square, the edges
/// dragged, moved to another corner): `r` the window, `old` / `new` the picture's box before and after (client
/// pixels; None = the whole window). On the screen it happens under the cover (`reshape_covered`), which shows only
/// the picture, so the see-through part of the square never turns black and the picture is never seen out of place.
pub fn reshape_mini(hwnd: HWND, r: RECT, old: Option<RECT>, new: Option<RECT>) {
    use windows::Win32::Graphics::Dwm::DwmFlush;
    unsafe {
        let direct = hidden_window() || crate::util::flag("--no-cover");
        let cloak = |on: bool| {
            let v = BOOL(on as i32);
            let _ = DwmSetWindowAttribute(hwnd, DWMWA_CLOAK, &v as *const _ as _, 4);
        };
        let cover = if direct { HWND::default() } else { cover_window() };
        COVER_FOR.with(|c| c.set(hwnd.0 as isize));
        let have = !direct && !cover.is_invalid() && cover_set(cover, hwnd, old);
        if have {
            let _ = ShowWindow(cover, SW_SHOWNOACTIVATE);
            let _ = SetWindowPos(cover, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
            let _ = DwmFlush();
            let _ = DwmFlush();
            cloak(true);
        }
        pic_set(hwnd, new);
        let _ = KillTimer(Some(hwnd), MINI_RGN_TIMER);
        // (the old region would cut the picture at its new place while the window moves: none meanwhile; the square's
        // empty part is see-through anyway)
        mini_region_set(hwnd, None);
        // (WM_SIZE draws the picture for the new size and waits until it is drawn)
        placing(|| {
            let _ = SetWindowPos(hwnd, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
        });
        mini_region_set(hwnd, new);
        if have {
            let _ = DwmFlush();
            let _ = DwmFlush();
            cover_set(cover, hwnd, new);
            let _ = DwmFlush();
            cloak(false);
            let _ = DwmFlush();
            let _ = DwmFlush();
            let _ = ShowWindow(cover, SW_HIDE);
        }
    }
}

/// How a window that reshapes itself hands over its new size and its new picture (see `Act::Reshape`).
const RESHAPE_MODE: u32 = 1;

/// The window's place as a normal window, for the next start: (its box, maximized, the screen that box is on). In the
/// mini player: the window it came from. In full screen or maximized on another screen than that box: carried there,
/// so it opens where it was closed.
pub fn normal_place(hwnd: HWND) -> (RECT, bool, crate::screens::Screen) {
    unsafe {
        let mut wp = WINDOWPLACEMENT { length: std::mem::size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
        let _ = GetWindowPlacement(hwnd, &mut wp);
        let mini = MINI_SAVED.with(|s| s.get());
        let (r, zoomed, now) = if let Some(m) = mini {
            (m.rcNormalPosition, m.showCmd as u32 == SW_SHOWMAXIMIZED.0 as u32, None)
        } else if let Some((w, z, began)) = FULL_SAVED.with(|s| s.get()) {
            // (minimized it is parked off every screen: the one full screen began on then: second code review, G8)
            (w.rcNormalPosition, z, Some(if IsIconic(hwnd).as_bool() { began } else { crate::screens::of_window(hwnd) }))
        } else {
            let z = IsZoomed(hwnd).as_bool() || IsIconic(hwnd).as_bool() && wp.flags.0 & WPF_RESTORETOMAXIMIZED.0 != 0;
            (wp.rcNormalPosition, z, if IsZoomed(hwnd).as_bool() { Some(crate::screens::of_window(hwnd)) } else { None })
        };
        // Windows gives this box from the corner of the work area, not of the screen: with the taskbar at the top or the left
        // the window crept that way with every start (second code review, G5). Only for this result: what goes back
        // to SetWindowPlacement stays as Windows gave it.
        let on = crate::screens::of_rect(&r);
        let (dx, dy) = (on.work.left - on.full.left, on.work.top - on.full.top);
        let r = RECT { left: r.left + dx, top: r.top + dy, right: r.right + dx, bottom: r.bottom + dy };
        match now {
            Some(n) if n.mon != on.mon => (crate::screens::carry(&r, &on, &n), zoomed, n),
            _ => (r, zoomed, on),
        }
    }
}

/// A box (x, y, w, h in pixels) moved so that it is wholly inside `area`, as far as it fits.
pub fn keep_inside(b: (i32, i32, i32, i32), area: RECT) -> (i32, i32) {
    (b.0.clamp(area.left, (area.right - b.2).max(area.left)), b.1.clamp(area.top, (area.bottom - b.3).max(area.top)))
}

/// Where a remembered window goes. `b` = the settings' `bounds=` (x, y, w, h in DIPs, like 1.x wrote them), `s` =
/// the scale of the screen it lands on, `area` = that screen's work area. Returns x, y in screen pixels and w, h in
/// DIPs (what `create` takes). The window is never bigger than the screen, and enough of its top stays on it to
/// take hold of. (Until 30 Nov 2026 x and y were read as pixels: above 100 % the window crept to the top left with
/// every start, and a place on a screen that is gone was used as it was.)
pub fn fit_place(b: (f64, f64, f64, f64), s: f64, area: RECT) -> (i32, i32, i32, i32) {
    let (aw, ah) = ((area.right - area.left) as f64, (area.bottom - area.top) as f64);
    // (2.0.0 final check: 400 x 300, the smallest a drag allows; it was 360 x 240 here)
    let (w, h) = ((b.2 * s).clamp((400.0 * s).min(aw), aw + 16.0), (b.3 * s).clamp((300.0 * s).min(ah), ah + 16.0));
    let (x, y) = ((b.0 * s).round(), (b.1 * s).round());
    let x = x.clamp_ok(area.left as f64 - w + 160.0, area.right as f64 - 160.0);
    let y = y.clamp_ok(area.top as f64 - 8.0, area.bottom as f64 - 80.0);
    (x as i32, y as i32, (w / s).round() as i32, (h / s).round() as i32)
}

/// `fit_place` for the screens that are there now: x, y in pixels, w, h in DIPs, and the scale of that screen.
/// `exact`: the pixels it was closed at (`screens::exact_text`), better than the DIPs while they are about the same.
pub fn place_from_bounds(b: (f64, f64, f64, f64), exact: Option<(RECT, crate::screens::Screen)>) -> (i32, i32, i32, i32, f32) {
    let all = crate::screens::all();
    let (r, on) = exact.unwrap_or_else(|| crate::screens::from_dips(&all, b));
    let s = forced_scale().unwrap_or(on.scale) as f64;
    let b = if exact.is_some() { (r.left as f64 / s, r.top as f64 / s, (r.right - r.left) as f64 / s, (r.bottom - r.top) as f64 / s) } else { b };
    let (x, y, w, h) = fit_place(b, s, on.work);
    (x, y, w, h, s as f32)
}

/// Starts Windows' own window move (the mini player dragged by its picture).
pub fn start_move(hwnd: HWND) {
    unsafe {
        let _ = ReleaseCapture();
        let _ = SendMessageW(hwnd, WM_NCLBUTTONDOWN, Some(WPARAM(HTCAPTION as usize)), Some(LPARAM(0)));
    }
}

/// How much bigger the window is than its inside (the invisible resize borders): (width, height).
/// No frame (the window rectangle is the visible window); `--frame-fix 0`: Windows' resize borders as before (tests).
pub fn frame_fix() -> bool {
    static F: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *F.get_or_init(|| util::arg("--frame-fix").map(|v| v != "0").unwrap_or(true))
}

/// Windows' blur while the window's size changes, acrylic after: `--resize-fix 1` (tests only since the real cause of the
/// lag was found, resize_throttle: the switch back changed the glass's colour a little, which the user must not see).
fn resize_fix() -> bool {
    static F: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *F.get_or_init(|| util::arg("--resize-fix").map(|v| v == "1").unwrap_or(false))
}

/// One size per screen refresh while the user resizes (`resized`); `--resize-throttle 0`: off (tests).
fn resize_throttle() -> bool {
    static F: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *F.get_or_init(|| util::arg("--resize-throttle").map(|v| v != "0").unwrap_or(true))
}

pub fn border_size(hwnd: HWND) -> (i32, i32) {
    unsafe {
        let (mut wr, mut cr) = (RECT::default(), RECT::default());
        let _ = GetWindowRect(hwnd, &mut wr);
        let _ = GetClientRect(hwnd, &mut cr);
        (((wr.right - wr.left) - (cr.right - cr.left)).max(0), ((wr.bottom - wr.top) - (cr.bottom - cr.top)).max(0))
    }
}

/// Tests: draw as if the screen were scaled this much (`--scale 1.5`: icons and text at 150% on any screen).
pub fn forced_scale() -> Option<f32> {
    util::arg("--scale").and_then(|v| v.parse::<f32>().ok()).filter(|v| *v >= 0.5 && *v <= 4.0)
}

#[cfg(test)]
mod final_check_tests {
    use super::*;
    /// 2.0.0 final check: a remembered size under the smallest a drag allows opens at that smallest size.
    #[test]
    fn smallest_start_size() {
        let area = RECT { left: 0, top: 0, right: 1920, bottom: 1040 };
        let (_, _, w, h) = fit_place((100.0, 100.0, 210.0, 160.0), 1.0, area);
        assert_eq!((w, h), (400, 300));
        let (_, _, w, h) = fit_place((100.0, 100.0, 900.0, 600.0), 1.0, area);
        assert_eq!((w, h), (900, 600));
    }
}

// ======================== Tests from the second code review (27 Dec 2026) ========================
// PASTE AT THE END OF app\src\window.rs.
#[cfg(test)]
mod s5_window {
    use super::*;

    fn plain(style: WINDOW_STYLE, r: &RECT) -> HWND {
        unsafe { CreateWindowExW(WINDOW_EX_STYLE(0), w!("STATIC"), w!("s5"), style, r.left, r.top, r.right - r.left, r.bottom - r.top, None, None, None, None).unwrap() }
    }

    /// Only says something with a taskbar at the TOP or LEFT of a screen (else it stops with "NOTHING TO SEE").
    #[test]
    #[ignore = "left: needs a taskbar at the top or left, which this PC has not"]
    fn s5_g5_the_saved_place_is_where_the_window_is() {
        let mut tried = 0;
        for s in crate::screens::all() {
            if s.work.left == s.full.left && s.work.top == s.full.top {
                continue;
            }
            tried += 1;
            let want = RECT { left: s.work.left + 200, top: s.work.top + 150, right: s.work.left + 1000, bottom: s.work.top + 700 };
            let h = plain(WS_OVERLAPPEDWINDOW, &want);
            let mut is = RECT::default();
            unsafe { GetWindowRect(h, &mut is) }.unwrap();
            let got = normal_place(h).0;
            let _ = unsafe { DestroyWindow(h) };
            assert_eq!(got, is, "the place saved for the next start must be the window's real place");
        }
        assert!(tried > 0, "NOTHING TO SEE: no screen has its taskbar at the top or left");
    }

    /// Needs two screens. The window is made minimized and never shown.
    #[test]
    fn s5_g8_full_screen_minimized_and_closed_keeps_its_screen() {
        let all = crate::screens::all();
        assert!(all.len() > 1, "NOTHING TO SEE: needs two screens");
        // the screen Windows' "minimized" place (-32000, -32000) is NOT nearest to
        let near = crate::screens::pick(&all, &RECT { left: -32000, top: -32000, right: -31840, bottom: -31972 });
        let s = *all.iter().find(|s| s.mon != near.mon).unwrap();
        let n = RECT { left: s.work.left + 100, top: s.work.top + 100, right: s.work.left + 1000, bottom: s.work.top + 700 };
        let h = plain(WS_OVERLAPPEDWINDOW | WS_MINIMIZE, &n);
        let mut is = RECT::default();
        unsafe {
            assert!(IsIconic(h).as_bool(), "PRECONDITION: minimized");
            GetWindowRect(h, &mut is).unwrap();
        }
        assert!(is.left < -20000, "PRECONDITION: Windows parks it off the screens ({is:?})");
        let wp = WINDOWPLACEMENT { length: std::mem::size_of::<WINDOWPLACEMENT>() as u32, rcNormalPosition: n, ..Default::default() };
        FULL_SAVED.with(|f| f.set(Some((wp, false, s))));
        let (r, _, on) = normal_place(h);
        FULL_SAVED.with(|f| f.set(None));
        let _ = unsafe { DestroyWindow(h) };
        assert_eq!((on.mon, r), (s.mon, n), "it was full screen on the other screen: the next start belongs there");
    }
}
