// The small things of 2.0.0-beta.6 (FastViewer2-players\PLAYERS.md): what the hand does and what answers it. The time
// under the pointer on the time bar, Esc during a drag there and the way back from a jump, dragging the window by the
// picture, a click that counts when the button comes up, skips that add up, subtitles dropped on the window, the
// screen kept awake, the pointer over photos in full screen, and the Info pane that can
// be taken hold of (part two). Every one has a `--<name>-old` flag: how it was, for its test.
use super::*;
use crate::util::Rect;
use windows::Win32::System::Power::{ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED, EXECUTION_STATE, SetThreadExecutionState};
use windows::Win32::UI::Shell::{DragFinish, DragQueryFileW, HDROP};

/// A second click within this is a double-click's, where a double-click does something (a click waits for it).
const DOUBLE_WAIT: f64 = 0.2;
/// Skips closer together than this add up.
const SKIP_SUM: f64 = 1.0;
/// A jump with the mouse at least this far can be taken back (seconds).
const JUMP_FAR: f64 = 5.0;

#[derive(Default)]
pub struct Feel {
    /// The pointer over the time bar, not holding it: (the bar, the time there).
    pub seek_hover: Option<(Id, f64)>,
    /// The tip over the time bar: (node, its text, its width).
    pub tip: Option<(Id, String, f32)>,
    /// Where the video was when the time bar was taken hold of.
    pub scrub_from: Option<f64>,
    /// The place before the last jump with the mouse.
    back: Option<(PathBuf, f64)>,
    /// Pressed on the picture where nothing pans: a drag moves the window.
    win_drag: Option<(f32, f32)>,
    /// A click waits for a possible double-click's second press / it has run at this time.
    pub click_due: Option<f64>,
    click_ran: Option<f64>,
    /// The skips so far: (when, seconds together, the file).
    skip: Option<(f64, f64, PathBuf)>,
    awake: u32,
    /// The pointer over a slideshow hides then.
    cursor_due: Option<f64>,
    pub info: InfoHold,
    /// Tests: window drags begun, videos started by hand.
    pub t_drags: u32,
    pub t_starts: u32,
}

/// The Info pane in the hand.
#[derive(Default)]
pub struct InfoHold {
    drag: Option<InfoDrag>,
    /// The name in this row says "Copied" until then.
    copied: Option<(usize, f64)>,
}
struct InfoDrag {
    /// The pointer at the press, and how far the pane stood out of its place then.
    x: f32,
    y: f32,
    dx: f32,
    moved: bool,
    /// The value that was pressed.
    row: Option<usize>,
}

impl Feel {
    pub fn win_drag_off(&mut self) {
        self.win_drag = None;
    }
}

fn is_subs(p: &Path) -> bool {
    p.extension().is_some_and(|e| e.eq_ignore_ascii_case("srt") || e.eq_ignore_ascii_case("vtt"))
}
impl Viewer {
    // ------------------------------------------------------------------ after each round of input, and every tick

    pub(super) fn feel_sync(&mut self, c: &mut Ctx) {
        self.awake_sync();
        self.media_sync();
        self.time_tip(c.ui);
        self.time_peek(c);
        // one glow at a time: the bar's play button is quiet while the big one shows
        let mid = !util::flag("--glow-twice-old") && self.ch.mid_play.is_some_and(|b| c.ui.alive(b) && c.ui.n(b).shown);
        let quiet = self.ch.play.filter(|_| mid);
        if c.ui.no_glow != quiet {
            for b in [c.ui.no_glow, quiet].into_iter().flatten() {
                if c.ui.alive(b) {
                    c.ui.changed(b);
                }
            }
            c.ui.no_glow = quiet;
        }
    }

    /// Windows' media popup and the media keys follow what is open here (media_popup.rs).
    fn media_sync(&mut self) {
        if util::flag("--media-keys-old") || self.test.is_some() && !util::flag("--media-test") {
            return;
        }
        let now = match (&self.vid.file, &self.vid.player) {
            (Some(f), Some(p)) if self.is_av() => Some(crate::media_popup::Now { file: f.clone(), song: p.audio_only(), playing: if self.practice_open() { self.prac_playing() } else { p.playing() && !p.ended() }, several: self.files.len() > 1 }),
            // (between two videos it is still a video that is open)
            (_, None) if self.is_av() => return,
            _ => None,
        };
        self.media.sync(self.hwnd as isize, now);
    }
    /// A media key: 1 play, 2 pause, 3 next, 4 previous.
    pub(super) fn media_key(&mut self, c: &mut Ctx, what: isize) {
        // (while practising they are the scene's: the film behind the page started over it: second code review, G4)
        if self.practice_open() {
            if what == 1 && !self.prac_playing() || what == 2 && self.prac_playing() {
                self.prac_play(c);
            }
            return;
        }
        // (the next file only where the Next button would act too)
        if what >= 3 && (self.settings_page.is_some() || self.grid_open() || self.editing()) {
            return;
        }
        let playing = self.vid.player.as_ref().is_some_and(|p| p.playing() && !p.ended());
        match what {
            1 if !playing => self.toggle_play(c),
            2 if playing => self.toggle_play(c),
            3 => self.step(c, 1),
            4 => self.step(c, -1),
            _ => return,
        }
        self.sync_video_ui(c.ui);
    }

    pub(super) fn feel_due(&self) -> f64 {
        let i = |o: Option<f64>| o.unwrap_or(f64::INFINITY);
        i(self.peek.due).min(i(self.feel.cursor_due)).min(i(self.feel.info.copied.map(|c| c.1)))
    }

    pub(super) fn feel_timers(&mut self, c: &mut Ctx) {
        let now = anim::now();
        if self.peek.due.is_some_and(|t| now >= t - 0.01) {
            self.time_peek(c);
        }
        if self.feel.cursor_due.is_some_and(|t| now >= t - 0.01) {
            self.feel.cursor_due = None;
            if self.slide.is_some() && c.ui.open_menu.is_none() && c.ui.modal.is_none() {
                self.pointer_hidden(c.ui, true);
            }
        }
        if let Some((row, _)) = self.feel.info.copied.filter(|&(_, t)| now >= t - 0.01) {
            self.feel.info.copied = None;
            self.info_name(c.ui, row, None);
        }
    }

    pub(super) fn feel_ticks(&self) -> bool {
        self.feel.click_due.is_some()
    }

    pub(super) fn feel_tick(&mut self, c: &mut Ctx) {
        let now = anim::clock();
        if self.feel.click_due.is_some_and(|t| now >= t) {
            self.feel.click_due = None;
            self.feel.click_ran = Some(now);
            self.click_does(c);
        }
        let scene = self.prac.as_ref().is_some_and(|p| p.unplugged());
        if self.vid.player.as_ref().is_some_and(|p| p.sound_gone() && p.playing()) {
            self.toggle_play(c);
            self.vid.press = None;
            c.ui.toast(fvlang::t("video.soundGone"), I_INFO);
        } else if scene {
            c.ui.toast(fvlang::t("video.soundGone"), I_INFO);
        }
    }

    // ------------------------------------------------------------------ the screen stays on

    /// A playing video or a slideshow keeps the screen on and the PC awake, a song only the PC (its screen may go
    /// off); paused, nothing is held. Asked of Windows from the window's own thread, which must also take it back.
    fn awake_sync(&mut self) {
        if util::flag("--awake-old") {
            return;
        }
        let playing = |p: &crate::player::Player| p.playing() && !p.ended();
        let scene = self.prac.as_ref().is_some_and(|p| p.plays());
        let show = self.slide.is_some() && !self.asleep && !self.slide_rests();
        let mut want = EXECUTION_STATE(0);
        if scene || show {
            want = ES_SYSTEM_REQUIRED | ES_DISPLAY_REQUIRED;
        } else if let Some(p) = self.vid.player.as_ref().filter(|p| playing(p)) {
            want = if p.audio_only() || self.asleep { ES_SYSTEM_REQUIRED } else { ES_SYSTEM_REQUIRED | ES_DISPLAY_REQUIRED };
        }
        if want.0 != self.feel.awake {
            let ok = unsafe { SetThreadExecutionState(ES_CONTINUOUS | want) };
            util::log(&format!("awake: {} ({})", if want.0 == 0 { "let go" } else if want.0 & ES_DISPLAY_REQUIRED.0 != 0 { "the screen and the PC" } else { "the PC" }, if ok.0 == 0 { "refused" } else { "ok" }));
            self.feel.awake = want.0;
        }
    }
    /// Tests: what Windows holds for this thread now (asked by setting the same again: it answers what was set).
    pub fn t_awake(&self) -> &'static str {
        let was = unsafe { SetThreadExecutionState(ES_CONTINUOUS | EXECUTION_STATE(self.feel.awake)) };
        match (was.0 & ES_SYSTEM_REQUIRED.0 != 0, was.0 & ES_DISPLAY_REQUIRED.0 != 0) {
            (_, true) => "screen",
            (true, _) => "pc",
            _ => "no",
        }
    }

    // ------------------------------------------------------------------ the time bar

    /// The time under the pointer, right above the time bar, at once and all the time it is over it.
    fn time_tip(&mut self, ui: &mut Ui) {
        self.feel.seek_hover = None;
        ui.seek = self.ch.vseek.filter(|_| !util::flag("--time-tip-old"));
        let at = ui.seek.filter(|&s| ui.alive(s) && ui.shown_all(s)).and_then(|s| {
            let held = ui.captured == Some(s);
            if !(held || ui.hot == Some(s) && ui.mouse_in) || ui.open_menu.is_some() || ui.modal.is_some() || self.practice_open() || self.editing() {
                return None;
            }
            let t = self.seek_time(ui, s, ui.mouse.0)?;
            if !held {
                self.feel.seek_hover = Some((s, t));
            }
            let name = self.chapter_name(t);
            // (a very long name ends in "...", the tip stays a line)
            let name = if name.chars().count() > 44 { name.chars().take(42).collect::<String>().trim_end().to_string() + "\u{2026}" } else { name.into() };
            Some((s, if name.is_empty() { clock_text(t) } else { format!("{}   {name}", clock_text(t)) }))
        });
        // the line along the window's edge draws it itself (it already draws the video's own time there)
        let edge = at.as_ref().filter(|(s, _)| ui.edge.as_ref().is_some_and(|e| e.0 == *s)).map(|(_, t)| (ui.mouse.0, t.clone()));
        if ui.seek_at != edge {
            ui.seek_at = edge;
            if let Some(s) = ui.seek.filter(|&s| ui.alive(s)) {
                ui.changed(s);
            }
        }
        let at = at.filter(|_| ui.seek_at.is_none());
        let Some((s, text)) = at else {
            if let Some((t, ..)) = self.feel.tip.take().filter(|t| ui.alive(t.0)) {
                let ms = ui.theme.motion.ms(ui.theme.motion.fast * 0.6);
                let l = ui.layer(t);
                l.closing = true;
                l.opacity.to_comp(0.0, ms, Curve::Out3);
            }
            return;
        };
        let node = match self.feel.tip.as_ref().filter(|t| ui.alive(t.0)).map(|t| (t.0, t.1 == text)) {
            Some((t, same)) => {
                if !same {
                    if let Kind::Tooltip { text: x } = &mut ui.nm(t).kind {
                        x.clone_from(&text);
                    }
                    ui.changed(t);
                }
                t
            }
            None => {
                let ov = ui.overlay;
                let t = ui.add(ov, Kind::Tooltip { text: text.clone() }, Style::leaf().abs(Align::Start, Align::Start, 0.0, 0.0));
                ui.make_layer(t, 16.0);
                let ms = ui.theme.motion.ms(ui.theme.motion.fast * 0.6);
                let l = ui.layer(t);
                l.opacity.set(0.0);
                l.opacity.to_comp(1.0, ms, Curve::Out3);
                t
            }
        };
        let (w, h) = ui.measure(node, ui.w, ui.h);
        if self.feel.tip.as_ref().is_none_or(|t| t.0 != node || t.2 != w) {
            ui.layout_dirty = true;
        }
        let r = ui.n(s).rect;
        let (ody, _) = ui.layer_offset(s);
        // clear of the bar's own top edge when the time bar lies near it (nothing else of the bar gets covered)
        let mut top = r.cy() - 12.0;
        if let Some(b) = self.ch.vbar.filter(|&b| ui.alive(b)) {
            let y = ui.n(b).rect.y;
            if top - y < 40.0 {
                top = top.min(y);
            }
        }
        let x = (ui.mouse.0.clamp(r.x + 10.0, (r.r() - 10.0).max(r.x + 10.0)) - w / 2.0).clamp(4.0, (ui.w - w - 4.0).max(4.0));
        let y = (top + ody - 6.0 - h).max(4.0).round();
        if let Some(a) = ui.nm(node).style.abs.as_mut() {
            if a.y != y {
                a.y = y;
                ui.layout_dirty = true;
            }
        }
        // (moved by its layer: nothing is laid out or drawn again while the pointer runs along the bar)
        if ui.layer(node).dx.peek() != x {
            ui.layer(node).dx.set(x);
        }
        self.feel.tip = Some((node, text, w));
    }
    pub fn t_time_tip(&self, ui: &Ui) -> String {
        if let Some((_, t)) = &ui.seek_at {
            return t.clone();
        }
        self.feel.tip.as_ref().map(|t| t.1.clone()).unwrap_or_else(|| "-".into())
    }
    /// Tests: the tip's box in the window.
    pub fn t_time_tip_rect(&self, ui: &Ui) -> Option<Rect> {
        let t = self.feel.tip.as_ref().filter(|t| ui.alive(t.0))?.0;
        Some(ui.n(t).rect.offset(ui.n(t).layer.as_ref()?.dx.peek(), 0.0))
    }

    /// Esc while the time bar is held: back to where the video was, and on as it was.
    pub(super) fn scrub_held(&self, ui: &Ui) -> bool {
        !util::flag("--esc-seek-old") && self.vid.scrub.is_some() && self.feel.scrub_from.is_some() && self.ch.vseek.is_some_and(|s| ui.captured == Some(s))
    }
    pub(super) fn scrub_undo(&mut self, c: &mut Ctx) {
        let (Some(was), Some(t)) = (self.vid.scrub.take(), self.feel.scrub_from.take()) else { return };
        c.ui.let_go();
        if let Some(p) = &self.vid.player {
            p.seek(t);
            if was {
                p.set_playing(true);
            }
        }
        self.vid.tick_until = anim::clock() + 0.8;
        self.video_update(c.ui, true);
        self.sync_video_ui(c.ui);
    }
    /// The time bar was let go: a jump far enough can be taken back.
    pub(super) fn scrub_done(&mut self) {
        let (Some(from), Some(p), Some(f)) = (self.feel.scrub_from.take(), self.vid.player.as_ref(), self.vid.file.as_ref()) else { return };
        if (p.position() - from).abs() >= JUMP_FAR {
            self.feel.back = Some((f.clone(), from));
        }
    }
    /// Backspace: back to where the video was before the last jump on the time bar; again = there again.
    pub(super) fn jump_back(&mut self, c: &mut Ctx) {
        let (Some(p), Some(f)) = (self.vid.player.as_ref(), self.vid.file.clone()) else { return };
        let Some((_, t)) = self.feel.back.clone().filter(|(b, _)| *b == f) else { return };
        let (now, d) = (p.position(), p.duration());
        self.feel.back = Some((f, now));
        self.ab_leave_outside(c.ui, t);
        let Some(p) = self.vid.player.as_ref() else { return };
        p.seek(t);
        self.vid.tick_until = anim::clock() + 0.8;
        if !self.bars_shown {
            c.ui.toast(&format!("{} / {}", clock_text(t), clock_text(d)), '\u{E72C}');
        }
        self.video_update(c.ui, true);
    }

    /// The text at the time bar's right end: the length, or what is left ("-1:23") after a click on it.
    pub(super) fn time_left(&self) -> bool {
        self.s.line("timeLeft").as_deref() == Some("1") && !util::flag("--time-left-old")
    }
    pub(super) fn end_text(&self, t: f64, d: f64) -> String {
        if self.time_left() && d > 0.0 {
            // (the two texts change in the same second: what is left is the length's whole seconds less the shown time)
            format!("-{}", clock_text((d.floor() - t.max(0.0).floor()).max(0.0)))
        } else {
            clock_text(d)
        }
    }
    pub(super) fn time_label_click(&mut self, c: &mut Ctx, ev: &Ev) -> bool {
        let Ev::Click(id) = ev else { return false };
        if util::flag("--time-left-old") || !(Some(*id) == self.ch.vdur || self.ch.counter.is_some_and(|k| k.1 == *id)) || !self.is_av() {
            return false;
        }
        let on = !self.time_left();
        self.s.set_line("timeLeft", if on { "1" } else { "0" });
        self.save();
        self.video_update(c.ui, true);
        c.ui.layout_dirty = true;
        self.time_clicks(c.ui);
        true
    }
    /// The labels that take a click, with the tip that says what it shows then (after the bars are built).
    pub(super) fn time_clicks(&mut self, ui: &mut Ui) {
        let mut ids: Vec<Id> = if self.info_pane != 0 { self.info_rows.clone() } else { Vec::new() };
        if self.is_av() && !util::flag("--time-left-old") {
            let tip = if self.time_left() { fvlang::t("time.showLength") } else { fvlang::t("time.showLeft") };
            for id in [self.ch.vdur, self.ch.counter.map(|k| k.1)].into_iter().flatten().filter(|&i| ui.alive(i)).collect::<Vec<_>>() {
                ui.set_name(id, tip, tip);
                ids.push(id);
            }
        }
        ui.click_labels = ids;
    }

    // ------------------------------------------------------------------ the picture: click, hold, drag

    fn double_does(&self) -> bool {
        self.vid.mini || self.s.mouse.iter().any(|(b, a)| b == "double" && !a.is_empty() && a != "none")
    }
    fn click_does(&mut self, c: &mut Ctx) {
        let click = self.s.mouse.iter().find(|(b, _)| b == "click").map(|(_, a)| a.clone()).unwrap_or_default();
        if click == "play" { self.toggle_play(c) } else { self.mouse_action(c, "click") }
    }
    /// The button came up where it went down: the click counts now, or once no second one follows where a
    /// double-click does something else.
    pub(super) fn click_now(&mut self, c: &mut Ctx) {
        self.feel.click_ran = None;
        if self.double_does() {
            self.feel.click_due = Some(anim::clock() + DOUBLE_WAIT);
        } else {
            self.click_does(c);
        }
    }
    /// A double-click's second press: the first click never happened (or is taken back when it was a slow one).
    pub(super) fn click_undo(&mut self, c: &mut Ctx) {
        self.feel.click_due = None;
        if self.feel.click_ran.take().is_some_and(|t| anim::clock() - t < 0.6) && self.s.mouse.iter().any(|(b, a)| b == "click" && a == "play") {
            self.toggle_play(c);
        }
    }

    /// A press on a picture that has nothing to pan: a drag from here moves the window.
    pub(super) fn win_drag_begin(&mut self, c: &mut Ctx, x: f32, y: f32, clicks: u32) -> bool {
        if util::flag("--win-drag-old") || clicks != 1 || self.fullscreen || self.vid.mini || self.trimming() || self.shown.is_none() || self.zoom(c.ui) > 1.001 {
            return false;
        }
        self.feel.win_drag = Some((x, y));
        c.ui.set_focus(None);
        c.ui.focus_visible = false;
        true
    }
    pub(super) fn win_drag_move(&mut self, c: &mut Ctx, x: f32, y: f32) {
        let Some((x0, y0)) = self.feel.win_drag else { return };
        if self.vid.press.is_some_and(|p| p.4) {
            return; // (held at 2x: the window stays put)
        }
        // (a maximized window comes loose with a real pull, not with a click that slipped)
        let far = if unsafe { windows::Win32::UI::WindowsAndMessaging::IsZoomed(c.hwnd) }.as_bool() { 16.0 } else { 4.0 };
        if ((x - x0).powi(2) + (y - y0).powi(2)).sqrt() <= far {
            return;
        }
        self.feel.win_drag = None;
        self.video_press_cancel(c);
        self.feel.t_drags += 1;
        if self.test.is_none() || util::flag("--real-pointer") {
            c.acts.push(Act::Call(Box::new(|h| crate::window::start_move(h))));
        }
    }
    pub(super) fn win_drag_end(&mut self) {
        self.feel.win_drag = None;
    }

    // ------------------------------------------------------------------ skips that add up

    /// The seconds to say: this skip and the ones right before it, the same way.
    pub(super) fn skip_total(&mut self, secs: f64) -> (f64, bool) {
        let (now, f) = (anim::now(), self.vid.file.clone().unwrap_or_default());
        let going = self.feel.skip.as_ref().filter(|(t, s, g)| now - t < SKIP_SUM && s.signum() == secs.signum() && *g == f && !util::flag("--skip-sum-old")).map(|s| s.1);
        let sum = going.unwrap_or(0.0) + secs;
        self.feel.skip = Some((now, sum, f));
        (sum, going.is_some())
    }

    // ------------------------------------------------------------------ the pointer

    pub(super) fn pointer_hidden(&self, ui: &mut Ui, hide: bool) {
        if ui.hide_cursor == hide {
            return;
        }
        ui.hide_cursor = hide;
        if ui.mouse_in {
            unsafe {
                if hide {
                    SetCursor(None);
                } else {
                    SetCursor(LoadCursorW(None, IDC_ARROW).ok());
                }
            }
        }
    }
    /// The controls went: does the pointer go with them? Over a playing video always, in full screen over anything.
    pub(super) fn pointer_goes(&self) -> bool {
        self.vid.player.as_ref().is_some_and(|p| p.playing() && !p.audio_only()) || !util::flag("--photo-cursor-old") && self.shown.is_some() && (self.fullscreen || self.slide.is_some())
    }
    /// The mouse moved during a slideshow: the controls stay away, the pointer shows for a while.
    pub(super) fn slide_pointer(&mut self, ui: &mut Ui) {
        if self.slide.is_none() || util::flag("--photo-cursor-old") {
            return;
        }
        self.pointer_hidden(ui, false);
        self.feel.cursor_due = Some(anim::now() + if self.s.hide_delay > 0.0 { self.s.hide_delay as f64 } else { 3.0 });
    }

    // ------------------------------------------------------------------ files dropped on the window

    pub(super) fn dropped(&mut self, c: &mut Ctx, hd: HDROP) {
        let mut all = Vec::new();
        unsafe {
            let n = DragQueryFileW(hd, u32::MAX, None);
            for i in 0..n.min(500) {
                // (as long as the name is: a fixed buffer cut long paths)
                let len = DragQueryFileW(hd, i, None) as usize;
                let mut b = vec![0u16; len + 1];
                let k = DragQueryFileW(hd, i, Some(&mut b)) as usize;
                if k > 0 {
                    all.push(PathBuf::from(String::from_utf16_lossy(&b[..k])));
                }
            }
            DragFinish(hd);
        }
        self.dropped_files(c, all);
    }

    /// A film opens; subtitles go with the film dropped beside them, or with the one on screen.
    pub(super) fn dropped_files(&mut self, c: &mut Ctx, all: Vec<PathBuf>) {
        if util::flag("--sub-drop-old") {
            if let Some(p) = all.first() {
                self.open(c, p);
            }
            return;
        }
        let subs = all.iter().find(|p| is_subs(p)).cloned();
        // (of several files the first FastViewer can show, not simply the first)
        let open = all.iter().find(|p| p.is_dir() || files::media_of(p).is_some()).or(all.iter().find(|p| !is_subs(p))).cloned();
        if let Some(p) = &open {
            self.open(c, p);
        }
        let Some(s) = subs else { return };
        let film = match &open {
            Some(p) => files::media_of(p).filter(|m| *m != Media::Photo).map(|_| p.clone()),
            None => self.cur.clone().filter(|_| self.is_av()),
        };
        match film {
            Some(f) if self.cur.as_ref() == Some(&f) || open.is_some() => self.subs_use_file(c, &f, &s),
            _ if open.is_none() => c.ui.toast(fvlang::t("drop.needsVideo"), '\u{E7F0}'),
            _ => {}
        }
    }

    /// The outline while files are over the window; for subtitles over a film it says what a drop does, where they will
    /// stand (the middle is the big play button's).
    pub(super) fn drop_says(&mut self, ui: &mut Ui, what: usize) {
        self.drop_ring(ui, what != 0);
        let says = what == 2 && self.is_av() && !util::flag("--sub-drop-old");
        let Some(r) = self.drop_ring.filter(|&r| ui.alive(r) && says && ui.n(r).children.is_empty()) else { return };
        let p = ui.add(r, Kind::Panel { fill: Fill::Pop, radius: 22.0, edge: true, shadow: false }, Style::row().h(Size::Px(44.0)).pad(18.0, 0.0, 18.0, 0.0).align(Align::Center).abs(Align::Center, Align::End, 0.0, 132.0));
        ui.add(p, Kind::Label { text: fvlang::t("drop.asSubtitles").into(), role: TextRole::Body, wrap: false }, Style::leaf());
        ui.layout_dirty = true;
    }

    // ------------------------------------------------------------------ the speed popup

    fn pop_hot(&self, ui: &Ui, x: f32, y: f32) -> bool {
        self.vid.speed_pop.as_ref().is_some_and(|p| ui.alive(p.id) && ui.hit(x, y).is_some_and(|h| ui.inside(h, p.id) || h == p.id))
    }
    /// A press beside the open speed popup closes it and does nothing else (a menu does the same).
    pub(super) fn pop_takes(&self, ui: &Ui, x: f32, y: f32) -> bool {
        self.vid.speed_pop.is_some() && !util::flag("--pop-close-old") && !self.pop_hot(ui, x, y) && ui.hit(x, y).is_none_or(|h| !ui.interactive(h))
    }
    pub(super) fn speed_pop_shut(&mut self, ui: &mut Ui) -> bool {
        let p = self.vid.speed_pop.take();
        let was = p.is_some();
        Self::pop_close(ui, p);
        was
    }
    /// Any other button was used: the popup is done.
    pub(super) fn pop_left(&mut self, ui: &mut Ui, ev: &Ev) {
        let Some(p) = self.vid.speed_pop.as_ref().filter(|_| !util::flag("--pop-close-old")) else { return };
        let (Ev::Click(id) | Ev::Toggle(id, _) | Ev::Value(id, _)) = ev else { return };
        if Some(*id) != self.ch.vspeed && ui.alive(*id) && !ui.inside(*id, p.id) {
            self.speed_pop_shut(ui);
        }
    }

    pub fn t_dropped(&mut self, c: &mut Ctx, all: Vec<PathBuf>) {
        self.dropped_files(c, all);
    }
    pub fn t_bar_point(&self, ui: &Ui, f: f32) -> Option<(f32, f32)> {
        let r = ui.n(self.ch.vseek.filter(|&s| ui.alive(s))?).rect;
        Some((r.x + 10.0 + (r.w - 20.0) * f, r.cy()))
    }
    pub fn t_info_point(&self, ui: &Ui, fx: f32, fy: f32) -> Option<(f32, f32)> {
        let n = ui.n(Some(self.info_pane).filter(|&i| i != 0 && ui.alive(i))?);
        let l = n.layer.as_ref()?;
        Some((n.rect.x + l.dx.peek() + n.rect.w * fx, n.rect.y + l.dy.peek() + n.rect.h * fy))
    }
    pub fn t_info_value(&self, ui: &Ui, name: &str) -> Option<(f32, f32)> {
        let v = *self.info_rows.iter().find(|&&r| ui.alive(r) && ui.n(r).name.eq_ignore_ascii_case(name))?;
        let r = ui.n(v).rect;
        Some((r.x + 12.0, r.cy()))
    }
    pub fn t_feel(&self, ui: &Ui) -> String {
        let info = if self.info_pane != 0 && ui.alive(self.info_pane) {
            let r = ui.n(self.info_pane).rect;
            let (dx, dy) = ui.n(self.info_pane).layer.as_ref().map(|l| (l.dx.get(), l.dy.get())).unwrap_or_default();
            format!("{:.0},{:.0}", r.x + dx, r.y + dy)
        } else {
            "-".into()
        };
        // Settings: the cards and the grey lines on the page
        let kids = |id: Id| ui.n(id).children.clone();
        let list = self.settings_scroll.filter(|&s| ui.alive(s)).map(kids).unwrap_or_default();
        let cards = list.iter().filter(|&&k| matches!(ui.n(k).kind, Kind::Panel { fill: crate::ui::Fill::Card, .. })).count();
        let (mut grey, mut todo) = (0, list);
        while let Some(k) = todo.pop() {
            grey += matches!(ui.n(k).kind, Kind::Label { role: TextRole::Secondary, .. } | Kind::Button { look: crate::ui::BtnLook::Link, .. }) as usize;
            todo.extend(kids(k));
        }
        format!(
            "awake={} timetip={} windrags={} starts={} cursorhidden={} infoat={info} speedpop={} barw={:.0} quiet={} left={} throwratio={:.3} setcards={} setgrey={}",
            self.t_awake(),
            self.t_time_tip(ui).replace(" ", "_"),
            self.feel.t_drags,
            self.feel.t_starts,
            ui.hide_cursor,
            self.vid.speed_pop.is_some(),
            self.ch.vbar.filter(|&b| ui.alive(b)).map(|b| ui.n(b).rect.w).unwrap_or(0.0),
            ui.no_glow.is_some(),
            self.vid.shown_text.1,
            self.t_throw,
            cards,
            grey,
        )
    }
}

// ---------------------------------------------------------------------- part two: the Info pane in the hand
//
// Anywhere on it takes hold: it follows the hand out to its own side (the right), never further in and never up or down.
// Let go half-way out or further: it closes; before that it slides back. Only where it is let go counts, not how fast.
// A click on a value copies it, on the folder shows the file there. (beta.6 let it float anywhere and kept the place in
// a line `infoPlace`: that line is not read any more; the user's choice, 25 Dec 2026.)

const PANE_W: f32 = 300.0;
const EDGE: f32 = 14.0;
/// This far out it is half-way: the pane and its distance from the edge.
const HALF_OUT: f32 = (PANE_W + EDGE) / 2.0;

impl Viewer {
    fn info_at(&self, ui: &Ui, x: f32, y: f32) -> bool {
        self.info_open && !util::flag("--info-move-old") && self.info_pane != 0 && ui.alive(self.info_pane) && ui.open_menu.is_none() && ui.modal.is_none() && ui.hit(x, y).is_some_and(|h| ui.inside(h, self.info_pane) || h == self.info_pane)
    }
    /// A press here is the pane's (its scroll bar keeps its own).
    pub(super) fn info_takes(&self, ui: &Ui, x: f32, y: f32) -> bool {
        if !self.info_at(ui, x, y) || self.editing() {
            return false;
        }
        let r = ui.n(self.info_scroll).rect;
        let scrolls = matches!(&ui.n(self.info_scroll).kind, Kind::Scroll(s) if s.max > 0.5);
        !(scrolls && x > r.r() - 12.0 && y >= r.y && y <= r.b())
    }
    fn info_row_at(&self, ui: &Ui, x: f32, y: f32) -> Option<usize> {
        let h = ui.hit(x, y)?;
        self.info_rows.iter().position(|&r| r == h)
    }
    pub(super) fn info_cursor(&self, ui: &Ui, x: f32, y: f32) -> u8 {
        if self.feel.info.drag.is_none() && self.info_at(ui, x, y) && self.info_row_at(ui, x, y).is_some() { 8 } else { 0 }
    }

    pub(super) fn info_press(&mut self, c: &mut Ctx, x: f32, y: f32) -> bool {
        if !self.info_takes(c.ui, x, y) {
            return false;
        }
        let row = self.info_row_at(c.ui, x, y);
        c.ui.set_focus(None);
        c.ui.focus_visible = false;
        // (caught where it is, also on its way back)
        let l = c.ui.layer(self.info_pane);
        let dx = l.dx.get();
        l.dx.set(dx);
        l.opacity.set(1.0);
        self.feel.info.drag = Some(InfoDrag { x, y, dx, moved: false, row });
        true
    }

    pub(super) fn info_drag(&mut self, c: &mut Ctx, x: f32, y: f32) -> bool {
        let Some(d) = self.feel.info.drag.as_mut() else { return false };
        let (mx, my) = (x - d.x, y - d.y);
        // (closed meanwhile, with the key: it stays closed. A value takes a click: a press on it is a drag only after 4 px)
        if !self.info_open || !d.moved && d.row.is_some() && (mx * mx + my * my).sqrt() <= 4.0 {
            return true;
        }
        d.moved = d.moved || mx != 0.0 || my != 0.0;
        let dx = (d.dx + mx).max(0.0);
        c.ui.layer(self.info_pane).dx.set(dx);
        true
    }

    pub(super) fn info_release(&mut self, c: &mut Ctx) -> bool {
        let Some(d) = self.feel.info.drag.take() else { return false };
        if !self.info_open {
            return true;
        }
        if let (false, Some(row)) = (d.moved, d.row) {
            self.info_click(c, row);
        }
        let mo = c.ui.theme.motion.clone();
        let l = c.ui.layer(self.info_pane);
        if d.moved && l.dx.get() >= HALF_OUT {
            util::log("info pane: slid out, closed");
            self.toggle_info(c.ui, false);
        } else {
            l.dx.to_comp(0.0, if mo.moves() { mo.normal } else { 0.0 }, Curve::Out3);
        }
        true
    }

    /// The first thing at the bottom that the pane would run into.
    pub(super) fn info_bottom(&self, ui: &Ui) -> f32 {
        let x = ui.w - EDGE - PANE_W;
        let old = util::flag("--info-move-old");
        let mut bottom = ui.h;
        // (and the trim / crop bar: nothing may lie over them)
        let ed_bar = self.ed.trim.as_ref().map(|t| t.bar).or(self.ed.crop.as_ref().map(|k| k.bar));
        for id in [Some(self.ch.bottom), self.ch.vbar, ed_bar].into_iter().flatten() {
            if ui.alive(id) && ui.n(id).shown && ui.n(id).rect.h > 0.0 {
                // Ink's bottom is a tall scrim: its capsule (and the big counter) is what is there
                let r = ui.n(id).rect;
                let scrim = matches!(ui.n(id).kind, Kind::Panel { fill: Fill::ScrimBottom, .. });
                // (a bar beside the pane is not in its way)
                if !old && !scrim && (r.r() + 8.0 < x || r.x - 8.0 > x + PANE_W) {
                    continue;
                }
                bottom = bottom.min(if scrim { ui.h - 110.0 } else { r.y });
            }
        }
        if let Some(p) = self.vid.resume_pop.as_ref().filter(|p| ui.alive(p.id)) {
            let r = ui.n(p.id).rect;
            if old || r.w <= 0.0 || !(r.r() + 8.0 < x || r.x - 8.0 > x + PANE_W) {
                bottom = bottom.min(ui.h - 128.0 - 44.0);
            }
        }
        bottom
    }

    /// The name of a row says something else for a moment (`None` = its name again).
    fn info_name(&mut self, ui: &mut Ui, row: usize, says: Option<&str>) {
        let (Some(&bx), Some(&v)) = (self.info_boxes.get(row), self.info_rows.get(row)) else { return };
        if !ui.alive(bx) || !ui.alive(v) {
            return;
        }
        let name = ui.n(v).name.clone();
        if let Some(&l) = ui.n(bx).children.first() {
            ui.set_text(l, says.unwrap_or(&name));
        }
    }
    /// A click on a value: copied; the folder: shown in Explorer with the file marked.
    fn info_click(&mut self, c: &mut Ctx, row: usize) {
        let Some(p) = self.shown.clone().or(self.cur.clone()) else { return };
        if row == self.info_folder_row {
            if self.test.is_some() {
                util::log(&format!("info pane: would show {}", files::name(&p)));
            } else {
                shell::show_in_folder(&p);
            }
            return;
        }
        let Some(&v) = self.info_rows.get(row) else { return };
        let Kind::Label { text, .. } = &c.ui.n(v).kind else { return };
        let text = text.replace('\u{200B}', "").replace('\u{A0}', " ");
        if text.is_empty() || text == "-" || !crate::textbox::clipboard_set(&text) {
            return;
        }
        if let Some((old, _)) = self.feel.info.copied.take() {
            self.info_name(c.ui, old, None);
        }
        self.feel.info.copied = Some((row, anim::now() + 1.2));
        self.info_name(c.ui, row, Some(fvlang::t("info.copied")));
    }
}
