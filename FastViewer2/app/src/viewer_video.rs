// The viewer's player part (phase 2): the video bar of each look, play/pause, the time bar (scrubbing), volume and
// mute, skips, speeds, Repeat, A-B loop, frame steps, hold for 2x, the mouse buttons, resume places, the end of a
// video. The player itself is player.rs (pictures) + sound.rs (sound and the clock).
use super::*;
use crate::util::ClampOk;
use crate::player::{Player, WM_APP_VIDEO};
use crate::sound::Wish;

pub const I_PAUSE: char = '\u{E769}';
pub const I_VOLUME: char = '\u{E767}';
pub const I_MUTE: char = '\u{E74F}';
pub const I_REPEAT: char = '\u{E8EE}';
pub const I_SKIPB: char = '\u{E892}';
pub const I_SKIPF: char = '\u{E893}';

pub const SPEEDS: [f64; 12] = [0.25, 0.5, 0.75, 1.0, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0, 4.0, 5.0];
/// Menu ids for the speeds (1000 + index) and the video menu's own items.
pub const M_SPEED: u32 = 1000;
pub const M_REPEAT: u32 = 1100;
pub const M_PITCH: u32 = 1101;
pub const M_STARTOVER: u32 = 1102;
pub const M_LOOPA: u32 = 1103;
pub const M_LOOPB: u32 = 1104;
pub const M_LOOPCLEAR: u32 = 1105;
pub const M_FRAMEPREV: u32 = 1106;
pub const M_FRAMENEXT: u32 = 1107;
pub const M_COPYFRAME: u32 = 1108;
pub const M_ENDNEXT: u32 = 1109;
pub const M_TRACK: u32 = 1200;

/// m:ss or h:mm:ss.
pub fn clock_text(s: f64) -> String {
    let s = s.max(0.0).floor() as u64;
    if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{}:{:02}", s / 60, s % 60) }
}

/// The player's state the window keeps between files.
#[derive(Default)]
pub struct Vid {
    pub player: Option<Player>,
    /// The health log's stopwatch for the player (FastViewer2-health): seconds on the clock while playing, seconds of
    /// the media that went by, and the last tick's clock and position (0 / NaN = not playing at the last tick).
    pub h_wall: f64,
    pub h_media: f64,
    pub h_last: (f64, f64),
    /// The file the player plays.
    pub file: Option<PathBuf>,
    /// Scrubbing the time bar: whether it played before.
    pub scrub: Option<bool>,
    /// The left button is down on the picture: (when, x, y, it played at the press, the hold is on).
    pub press: Option<(f64, f32, f32, bool, bool)>,
    /// The speed before a hold (2x while held).
    pub hold_from: Option<f64>,
    /// A speed change that shows no toast (the hold's 2x and back).
    pub quiet_speed: bool,
    /// Tests: the (simulated) left button counts as down.
    pub test_down: bool,
    pub speed: f64,
    pub ab: (Option<f64>, Option<f64>),
    /// Last time texts shown (redrawn only when they change).
    pub shown_text: (String, String),
    /// A player waits to be made (fast switching: only once the file stayed on screen a moment).
    pub due: Option<f64>,
    pub last_made: f64,
    /// The file to remember the place of when it goes.
    pub resume_file: Option<PathBuf>,
    /// A song's card (cover or note, title, artist).
    pub card: Option<Id>,
    /// The taskbar thumbnail buttons (made when Windows says the taskbar button exists).
    pub tb: Option<crate::taskbar::Buttons>,
    /// The mini player is on (its shape: width / height).
    pub mini: bool,
    pub mini_aspect: f32,
    /// The file's sound could not be opened and the user has been told.
    pub sound_told: bool,
    /// The jam watchdog (phase 5): since when the playing player's decoder has owed a picture, and the decoded
    /// count then; the repairs of this file (at most 2).
    pub jam: Option<(f64, u64)>,
    pub jam_fixes: u32,
    pub jam_last: Option<String>,
    /// The window went to sleep (minimized, hidden) with this file paused at this second: `wake` reopens it there.
    pub asleep_at: Option<(PathBuf, f64)>,
    /// The mini player's longest side as the user has it (pixels): the next file is shaped from this, also after a
    /// very wide or very tall file made the window bigger for a moment.
    pub mini_long: f32,
    /// The mini player takes the new file's shape at this time: switching shows each picture at once in the shape
    /// the window has, and the window reshapes only once the user stops (`MINI_SETTLE` after the last switch).
    pub mini_due: Option<f64>,
    /// The mini player's home corner (screen pixels of the picture's corner nearest the screen's edge): (right?,
    /// bottom?, x, y). Every new shape grows from it, so a shift that kept the pointer on the window is undone once the
    /// pointer is elsewhere (1 Dec 2026, the real screen: the shifts added up, the window wandered off its corner).
    /// Set on entering and when the user moves or resizes the window.
    pub mini_home: Option<(bool, bool, i32, i32)>,
    /// The window that is exactly the picture (Windows 11): an edge was really dragged, not only the window moved.
    pub mini_sized: bool,
    /// The neighbours' sound tracks (and loudness, with Even out volume) are learnt then (0.6 s after the last switch).
    pub ahead_due: Option<f64>,
    /// The place is written down then (every half minute while it plays, and after a jump on a paused one: a power cut or a
    /// restart lost it: second code review, G1).
    pub place_due: Option<f64>,
    /// Pressed on the mini player's picture: a drag of 4 px moves the window.
    pub mini_drag: Option<(f32, f32)>,
    /// Even out volume: the level now (glides) and where it goes (1 = as the file is).
    pub level: f32,
    pub level_to: f32,
    pub level_at: f64,
    /// Live glass: next snapshot due, one on its way, the frame used now and the one waiting for its blur.
    pub glass_at: f64,
    pub glass_busy: bool,
    pub glass_id: Option<u32>,
    pub glass_next: Option<u32>,
    /// Keep ticking until then (a jump or pause shows its time once the new picture is there).
    pub tick_until: f64,
    /// The file's sources a listener can choose (stream, name): found in the background after it opens.
    pub sources: std::sync::Arc<Mutex<Vec<(u32, String)>>>,
    /// Playback stats (Ctrl+Shift+P): (panel, label, last reading time, presented, skipped, late, refreshes).
    pub stats: Option<(Id, Id, f64, u64, u64, u64, u64)>,
    /// Playing at the stats box's last second (a second with play / pause in it says "counting...").
    pub stats_was: Option<bool>,
    /// Small glass popups over the bar: the volume number, the speed slider.
    pub vol_pop: Option<Pop>,
    /// The speed as a number over the speed chip while the wheel changes it (like the volume's).
    pub spd_pop: Option<Pop>,
    /// "Resumed at 1:19" with a Start over button (label = the button).
    pub resume_pop: Option<Pop>,
    pub speed_pop: Option<Pop>,
}

/// A small glass popup: panel, its label (or 1x button), its slider, open until (anim clock).
pub struct Pop {
    pub id: Id,
    pub label: Id,
    pub slider: Option<Id>,
    pub until: f64,
}

impl Viewer {
    /// A video plays without sound: what its index says (READINESS S1: read on a worker). An AAC track without its
    /// short description gets "Make a playable copy"; any other cause: the plain notice.
    pub(super) fn sound_told_why(&mut self, c: &mut Ctx, trouble: Option<crate::soundfix::Trouble>) {
        match trouble.filter(|t| t.fixable) {
            Some(_) => {
                // (the "Can't play" card's reasons say Windows refuses the file: here it plays, without sound;
                // only a missing description is fixable: soundfix.rs)
                let text = fvlang::t("fix.noSoundMissing").to_string();
                self.card_show(c.ui, &text, None, &[(fvlang::t("fix.make"), super::editor::CardAct::MakePlayable), (fvlang::t("addon.notNow"), super::editor::CardAct::Close)], anim::now() + 15.0);
            }
            None => c.ui.toast(fvlang::t("video.noSound"), I_INFO),
        }
    }

    /// The probe workers' answers (from the editor's 0.1 s tick). Used only while their file is still the one shown.
    pub(super) fn probes_done(&mut self, c: &mut Ctx) {
        if let Some(r) = self.failed_probe.as_ref().and_then(|q| q.2.lock().unwrap().take()) {
            let (p, why, _) = self.failed_probe.take().unwrap();
            util::log(&format!("probe: {} read (hevc {}, sound trouble {})", files::name(&p), r.0, r.1.is_some()));
            self.probed = Some((p.clone(), r.0, r.1));
            if self.cur.as_ref() == Some(&p) && self.failed_card.is_some() {
                self.show_failed(c, &p, &why);
            }
        }
        if let Some(r) = self.sound_probe.as_ref().and_then(|q| q.1.lock().unwrap().take()) {
            let (f, _) = self.sound_probe.take().unwrap();
            if self.vid.file.as_ref() == Some(&f) {
                self.sound_told_why(c, r);
            }
        }
    }

    /// A small glass popup (w x h DIPs) above `anchor`, over the bar; fades and rises in like the menus.
    fn pop_make(&mut self, ui: &mut Ui, anchor: Id, w: f32, h: f32, row: bool) -> Id {
        // a chip a narrow window put away (opened from "..."): over the middle of the video bar instead (its hidden
        // rect sent the popup to the window's top-left corner, over the bar)
        let bar = self.ch.vbar.filter(|&b| ui.alive(b) && ui.shown_all(b)).map(|b| ui.n(b).rect);
        let r = if ui.shown_all(anchor) && ui.n(anchor).rect.w > 0.0 { ui.n(anchor).rect } else { bar.unwrap_or(crate::util::Rect::new(ui.w / 2.0 - 1.0, ui.h - 110.0, 2.0, 2.0)) };
        let top = bar.map(|b| b.y).unwrap_or(r.y).min(r.y);
        let x = (r.cx() - w / 2.0).clamp(8.0, (ui.w - w - 8.0).max(8.0));
        let mut y = (top - h - 10.0).max(8.0);
        let mut x = x;
        if top - h - 10.0 < 8.0 {
            // no room above (the mini player's pill at the top): beside its pill, to the left, like 1.x
            let pr = ui.n(anchor).parent.map(|p| ui.n(p).rect).unwrap_or(r);
            x = (pr.x - w - 8.0).max(8.0);
            y = (pr.cy() - h / 2.0).max(4.0);
        }
        let st = if row { Style::row() } else { Style::stack() };
        let p = ui.add(ui.root, Kind::Panel { fill: Fill::Pop, radius: h / 2.0, edge: true, shadow: true }, st.w(Size::Px(w)).h(Size::Px(h)).pad(12.0, 0.0, 6.0, 0.0).gap(6.0).align(Align::Center).abs(Align::Start, Align::Start, x, y));
        ui.make_layer(p, 24.0);
        let mo = ui.theme.motion.clone();
        let l = ui.layer(p);
        l.opacity.set(0.0);
        l.opacity.to_comp(1.0, mo.ms(mo.fast), Curve::Out3);
        if mo.moves() {
            l.dy.set(6.0);
            l.dy.to_comp(0.0, mo.ms(mo.normal), Curve::Out3);
        }
        p
    }

    pub(super) fn pop_close(ui: &mut Ui, p: Option<Pop>) {
        let Some(p) = p else { return };
        if !ui.alive(p.id) {
            return;
        }
        let mo = ui.theme.motion.clone();
        let l = ui.layer(p.id);
        l.closing = true;
        l.opacity.to_comp(0.0, mo.ms(mo.normal), Curve::Out3);
    }

    /// The volume as a number ("120%") in a small glass pill over the speaker while it changes; it fades out a
    /// second after the last change.
    pub(super) fn volume_pop(&mut self, ui: &mut Ui) {
        let text = if self.s.muted { fvlang::t("video.muted").to_string() } else { fvlang::fmt::percent((self.s.volume as f64 * 100.0).round()) };
        let until = anim::clock() + 1.1;
        if let Some(p) = self.vid.vol_pop.as_mut().filter(|p| ui.alive(p.id) && !ui.n(p.id).layer.as_ref().map(|l| l.closing).unwrap_or(true)) {
            ui.set_text(p.label, &text);
            p.until = until;
            return;
        }
        let Some(anchor) = self.ch.vvol.filter(|&a| ui.alive(a) && ui.n(a).shown) else { return };
        let id = self.pop_make(ui, anchor, 76.0, 34.0, false);
        let label = ui.add(id, Kind::Label { text, role: TextRole::Strong, wrap: false }, Style::leaf().abs(Align::Center, Align::Center, 0.0, 0.0));
        let old = self.vid.vol_pop.replace(Pop { id, label, slider: None, until });
        Self::pop_close(ui, old);
    }

    /// The wheel over the speed chip: one speed step per notch (the slider's stops), the number over the chip.
    pub(super) fn speed_wheel(&mut self, c: &mut Ctx, notches: f32) {
        self.speed_step(c, if notches > 0.0 { 1 } else { -1 });
        let text = speed_label(self.vid.speed);
        // the speed popup open: its slider follows
        if let Some(sl) = self.vid.speed_pop.as_ref().and_then(|p| p.slider).filter(|&s| c.ui.alive(s)) {
            let i = SPEEDS.iter().position(|s| (*s - self.vid.speed).abs() < 0.01).unwrap_or(3) as f32;
            c.ui.set_value(sl, i, true);
            return;
        }
        let ui = &mut *c.ui;
        let until = anim::clock() + 1.1;
        if let Some(p) = self.vid.spd_pop.as_mut().filter(|p| ui.alive(p.id) && !ui.n(p.id).layer.as_ref().map(|l| l.closing).unwrap_or(true)) {
            ui.set_text(p.label, &text);
            p.until = until;
            return;
        }
        let Some(anchor) = self.ch.vspeed.filter(|&a| ui.alive(a) && ui.n(a).shown) else { return };
        let w = speed_w(ui) + 8.0;
        let id = self.pop_make(ui, anchor, w, 34.0, false);
        let label = ui.add(id, Kind::Label { text, role: TextRole::Strong, wrap: false }, Style::leaf().abs(Align::Center, Align::Center, 0.0, 0.0));
        let old = self.vid.spd_pop.replace(Pop { id, label, slider: None, until });
        Self::pop_close(ui, old);
    }

    /// The speed: a slider with a stop per speed (like 1.31.1's menu row) and the speed as a button back to 1x.
    pub(super) fn speed_pop(&mut self, c: &mut Ctx) {
        if self.vid.speed_pop.is_some() {
            let p = self.vid.speed_pop.take();
            Self::pop_close(c.ui, p);
            return;
        }
        let Some(anchor) = self.ch.vspeed.filter(|&a| c.ui.alive(a)) else { return };
        let bw = speed_w(c.ui);
        let id = self.pop_make(c.ui, anchor, 210.0 + bw, 46.0, true);
        let i = SPEEDS.iter().position(|s| (*s - self.vid.speed).abs() < 0.01).unwrap_or(3) as f32;
        let sl = c.ui.add(id, Kind::Slider { value: i, min: 0.0, max: (SPEEDS.len() - 1) as f32, step: 1.0, shown: Anim::new(i), drag: false, thumb: Anim::new(0.0) }, Style::leaf().w(Size::Fill(1.0)));
        c.ui.set_name(sl, fvlang::t("video.speedName"), "");
        let b = c.ui.add(id, Kind::Button { label: speed_label(self.vid.speed), icon: None, look: BtnLook::Subtle, toggle: None, on: Anim::new(0.0) }, Style::leaf().w(Size::Px(bw)).h(Size::Px(32.0)));
        c.ui.set_name(b, fvlang::t("video.normalSpeed"), fvlang::t("video.normalSpeedTip"));
        self.vid.speed_pop = Some(Pop { id, label: b, slider: Some(sl), until: anim::clock() + 4.0 });
    }

    /// Popup events (the speed slider and its 1x button). True if used.
    /// A video continues where it was left: a small card in the bars' glass, "Resumed at 1:19" and a Start over
    /// button. It stays while pointed at and fades 6 s after it came (or with the file).
    pub(super) fn resume_card(&mut self, ui: &mut Ui, at: f64) {
        let old = self.vid.resume_pop.take();
        Self::pop_close(ui, old);
        let p = ui.add(ui.root, Kind::Panel { fill: Fill::Pop, radius: 22.0, edge: true, shadow: true }, Style::row().h(Size::Px(44.0)).pad(18.0, 0.0, 6.0, 0.0).gap(12.0).align(Align::Center).abs(Align::Center, Align::End, 0.0, 128.0));
        ui.set_name(p, fvlang::t("video.resumed"), "");
        ui.make_layer(p, 24.0);
        let mo = ui.theme.motion.clone();
        let l = ui.layer(p);
        l.opacity.set(0.0);
        l.opacity.to_comp(1.0, mo.ms(mo.normal), Curve::Out3);
        if mo.moves() {
            l.dy.set(8.0);
            l.dy.to_comp(0.0, mo.ms(mo.slow), Curve::Out3);
        }
        ui.add(p, Kind::Label { text: fvlang::tf("video.resumedAt", &[("time", &(clock_text(at)).to_string())]), role: TextRole::Body, wrap: false }, Style::leaf());
        // (as wide as its words need: 108 fits "Start over", Russian's "Начать сначала" ended in "...")
        let st = ui.theme.body;
        let bw = (ui.text.layout(fvlang::t("menu.startOver"), st, f32::INFINITY).w.ceil() + 28.0).max(108.0);
        let b = ui.add(p, Kind::Button { label: fvlang::t("menu.startOver").into(), icon: None, look: BtnLook::Standard, toggle: None, on: Anim::new(0.0) }, Style::leaf().w(Size::Px(bw)).h(Size::Px(32.0)));
        ui.set_name(b, fvlang::t("menu.startOver"), fvlang::t("video.startOverTip"));
        self.vid.resume_pop = Some(Pop { id: p, label: b, slider: None, until: anim::clock() + 6.0 });
        self.fit_info(ui);
    }

    pub(super) fn pop_event(&mut self, c: &mut Ctx, ev: &Ev) -> bool {
        if let (Ev::Click(id), Some(b)) = (ev, self.vid.resume_pop.as_ref().map(|p| p.label)) {
            if *id == b {
                self.video_menu_item(c, M_STARTOVER);
                let p = self.vid.resume_pop.take();
                Self::pop_close(c.ui, p);
                return true;
            }
        }
        let Some((sl, b)) = self.vid.speed_pop.as_ref().map(|p| (p.slider, p.label)) else { return false };
        match ev {
            Ev::Value(id, v) if Some(*id) == sl => {
                let s = SPEEDS[(v.round().max(0.0) as usize).min(SPEEDS.len() - 1)];
                self.set_speed(c, s);
                c.ui.set_text(b, &speed_label(s));
                if let Some(p) = self.vid.speed_pop.as_mut() {
                    p.until = anim::clock() + 4.0;
                }
                true
            }
            Ev::Click(id) if *id == b => {
                self.set_speed(c, 1.0);
                c.ui.set_text(b, &speed_label(1.0));
                if let Some(sl) = sl {
                    c.ui.set_value(sl, 3.0, true);
                }
                if let Some(p) = self.vid.speed_pop.as_mut() {
                    p.until = anim::clock() + 4.0;
                }
                true
            }
            _ => false,
        }
    }

    /// Popups close on their own (the volume a second after the last change; the speed 4 s after its last use, or
    /// when the bars fade). True while one is open.
    pub(super) fn pop_tick(&mut self, ui: &mut Ui) -> bool {
        let now = anim::clock();
        if self.vid.vol_pop.as_ref().map(|p| now >= p.until).unwrap_or(false) {
            let p = self.vid.vol_pop.take();
            Self::pop_close(ui, p);
        }
        if self.vid.spd_pop.as_ref().map(|p| now >= p.until).unwrap_or(false) {
            let p = self.vid.spd_pop.take();
            Self::pop_close(ui, p);
        }
        if let Some(p) = self.vid.resume_pop.as_mut() {
            if ui.hot.map(|h| super::inside(ui, h, p.id)).unwrap_or(false) {
                p.until = p.until.max(now + 1.5);
            }
        }
        if self.vid.resume_pop.as_ref().map(|p| now >= p.until || !ui.alive(p.id)).unwrap_or(false) {
            let p = self.vid.resume_pop.take();
            Self::pop_close(ui, p);
            // the Info pane may take its room again
            self.fit_info(ui);
        }
        let dragging = self.vid.speed_pop.as_ref().and_then(|p| p.slider).map(|s| ui.alive(s) && matches!(ui.n(s).kind, Kind::Slider { drag: true, .. })).unwrap_or(false);
        let over = self.vid.speed_pop.as_ref().map(|p| ui.hot.map(|h| super::inside(ui, h, p.id)).unwrap_or(false)).unwrap_or(false);
        if dragging || over {
            if let Some(p) = self.vid.speed_pop.as_mut() {
                p.until = now + 4.0;
            }
        }
        if self.vid.speed_pop.as_ref().map(|p| now >= p.until || !self.bars_shown).unwrap_or(false) {
            let p = self.vid.speed_pop.take();
            Self::pop_close(ui, p);
        }
        self.vid.vol_pop.is_some() || self.vid.speed_pop.is_some() || self.vid.spd_pop.is_some() || self.vid.resume_pop.is_some()
    }

    pub(super) fn pops_close(&mut self, ui: &mut Ui) {
        let (a, b, s) = (self.vid.vol_pop.take(), self.vid.speed_pop.take(), self.vid.spd_pop.take());
        Self::pop_close(ui, a);
        Self::pop_close(ui, b);
        Self::pop_close(ui, s);
    }
}

impl Viewer {
    pub(super) fn is_av(&self) -> bool {
        self.cur.as_ref().and_then(|p| files::media_of(p)).map(|m| m != Media::Photo).unwrap_or(false)
    }

    fn sound_wish(&self) -> Wish {
        Wish { playing: false, speed: self.vid.speed.max(0.25), keep_pitch: self.s.keep_pitch, gain: self.gain(), looping: None, tracks: self.chosen_tracks() }
    }

    /// What the sound is turned to: the volume (0..2), 0 when muted.
    pub(super) fn gain(&self) -> f32 {
        if self.s.muted {
            0.0
        } else if self.s.even_volume {
            self.s.volume * self.vid.level.max(0.01)
        } else {
            self.s.volume
        }
    }

    /// Even out volume: the file's level (known, or measured now in the background; it glides in when it comes).
    fn level_start(&mut self, p: &Path) {
        self.vid.level_at = anim::clock();
        match crate::loudness::known(p) {
            Some(m) => {
                self.vid.level = crate::loudness::gain_of(&m);
                self.vid.level_to = self.vid.level;
            }
            None => {
                self.vid.level = 1.0;
                self.vid.level_to = 1.0;
                if self.s.even_volume {
                    let h = self.hwnd;
                    crate::loudness::want(p, move || unsafe {
                        let _ = PostMessageW(Some(HWND(h as _)), WM_APP_VIDEO, WPARAM(5), LPARAM(0));
                    });
                }
            }
        }
    }

    // ------------------------------------------------------------------ bars

    pub(super) fn vbtn(&mut self, ui: &mut Ui, parent: Id, icon: char, name: &str, tip: &str, a: A, d: f32) -> Id {
        self.sized(ui, parent, icon, name, tip, a, d)
    }

    pub(super) fn skip_btn(&mut self, ui: &mut Ui, parent: Id, back: bool, d: f32) -> Id {
        let secs = if back { self.s.skip_back } else { self.s.skip_forward };
        let b = ui.add(parent, Kind::Button { label: format!("\u{1}{secs}"), icon: Some(if back { I_SKIPB } else { I_SKIPF }), look: BtnLook::Subtle, toggle: None, on: Anim::new(0.0) }, Style::leaf().w(Size::Px(d)).h(Size::Px(d)));
        let name = if back { fvlang::tn("menu.backSecs", (secs) as i64, &[]) } else { fvlang::tn("menu.forwardSecs", (secs) as i64, &[]) };
        ui.set_name(b, &name, &if util::flag("--tip-keys-old") { format!("{} ({})", name, (if back { "J" } else { "L" })) } else { self.tipk(&name, if back { "skipBack" } else { "skipForward" }) });
        if back {
            self.ch.vskipb = Some(b);
        } else {
            self.ch.vskipf = Some(b);
        }
        self.reg(b, if back { A::SkipBack } else { A::SkipFwd })
    }

    /// The wheel over a skip button: up = more seconds, down = fewer, through Settings' choices (5 10 15 30 60); the
    /// number in the button changes at once and is kept (the same setting as Settings > Videos). A touchpad's small
    /// steps add up to whole notches.
    pub(super) fn skip_wheel(&mut self, c: &mut Ctx, back: bool, notches: f32) {
        const STEPS: [u32; 5] = [5, 10, 15, 30, 60];
        let now = anim::now();
        let (mut acc, t) = self.skip_acc;
        if now - t > 0.6 || acc.signum() != notches.signum() {
            acc = 0.0;
        }
        acc += notches;
        let whole = acc.trunc();
        self.skip_acc = (acc - whole, now);
        if whole == 0.0 {
            return;
        }
        let cur = if back { self.s.skip_back } else { self.s.skip_forward };
        let mut v = cur;
        for _ in 0..(whole.abs() as i32) {
            v = if whole > 0.0 { STEPS.iter().copied().find(|&s| s > v).unwrap_or(v) } else { STEPS.iter().rev().copied().find(|&s| s < v).unwrap_or(v) };
        }
        if v == cur {
            return;
        }
        if back {
            self.s.skip_back = v;
        } else {
            self.s.skip_forward = v;
        }
        self.save();
        let b = if back { self.ch.vskipb } else { self.ch.vskipf };
        if let Some(b) = b.filter(|&b| c.ui.alive(b)) {
            c.ui.set_text_soft(b, &format!("\u{1}{v}"));
            let name = if back { fvlang::tn("menu.backSecs", (v) as i64, &[]) } else { fvlang::tn("menu.forwardSecs", (v) as i64, &[]) };
            let tip = if util::flag("--tip-keys-old") { format!("{} ({})", name, (if back { "J" } else { "L" })) } else { self.tipk(&name, if back { "skipBack" } else { "skipForward" }) };
            c.ui.set_name(b, &name, &tip);
        }
        util::log(&format!("skip {} now {v} s (wheel)", if back { "back" } else { "forward" }));
    }

    pub(super) fn time_label(ui: &mut Ui, parent: Id, role: TextRole) -> Id {
        ui.add(parent, Kind::Label { text: "0:00".into(), role, wrap: false }, Style::leaf())
    }

    pub(super) fn seek_slider(&mut self, ui: &mut Ui, parent: Id) -> Id {
        let sl = ui.add(parent, Kind::Slider { value: 0.0, min: 0.0, max: 1000.0, step: 0.0, shown: Anim::new(0.0), drag: false, thumb: Anim::new(0.0) }, Style::leaf().w(Size::Fill(1.0)));
        ui.set_name(sl, fvlang::t("item.time"), "");
        self.ch.vseek = Some(sl);
        sl
    }

    pub(super) fn repeat_btn(&mut self, ui: &mut Ui, parent: Id, d: f32) -> Id {
        let on = self.s.repeat;
        let b = ui.add(parent, Kind::Button { label: String::new(), icon: Some(I_REPEAT), look: BtnLook::Subtle, toggle: Some(on), on: Anim::new(if on { 1.0 } else { 0.0 }) }, Style::leaf().w(Size::Px(d)).h(Size::Px(d)));
        ui.set_name(b, fvlang::t("video.repeat"), &self.tipk(fvlang::t("video.repeat"), "repeat"));
        self.ch.vrepeat = Some(b);
        self.reg(b, A::Repeat)
    }

    pub(super) fn speed_chip(&mut self, ui: &mut Ui, parent: Id, h: f32) -> Id {
        let sw = speed_w(ui);
        let b = ui.add(parent, Kind::Button { label: speed_label(self.vid.speed), icon: None, look: BtnLook::Subtle, toggle: None, on: Anim::new(0.0) }, Style::leaf().h(Size::Px(h)).w(Size::Px(sw)));
        ui.set_name(b, fvlang::t("video.speedName"), fvlang::t("video.speedName"));
        self.ch.vspeed = Some(b);
        self.reg(b, A::SpeedMenu)
    }

    pub(super) fn main_play(&mut self, ui: &mut Ui, parent: Id, look: BtnLook, d: f32) -> Id {
        let playing = self.vid.player.as_ref().map(|p| p.playing()).unwrap_or(self.s.autoplay);
        let b = ui.add(parent, Kind::Button { label: String::new(), icon: Some(if playing { I_PAUSE } else { I_PLAY }), look, toggle: None, on: Anim::new(0.0) }, Style::leaf().w(Size::Px(d)).h(Size::Px(d)));
        ui.set_name(b, if playing { fvlang::t("menu.pause") } else { fvlang::t("menu.play") }, &self.tipk(fvlang::t("bar.playPauseTip"), "play"));
        self.ch.play = Some(b);
        self.reg(b, A::Play)
    }

    /// The video bar's width follows the window (resizing).
    pub(super) fn video_bar_width(&mut self, ui: &mut Ui) {
        let Some(bar) = self.ch.vbar.filter(|&b| ui.alive(b)) else { return };
        // GAPS A7 (1.x): in a small viewing area the bar stays clear of the side arrows (the width less 80; 1.x took
        // 112 off in big windows too, where 2.0's bars already sit below the arrows: the looks' own widths stay)
        let small = |g: f32| if self.ch.small { 80.0 } else { g };
        let base = if ui.theme.layout == crate::theme::Layout::Islands {
            (ui.w - small(28.0)).min(640.0).max(300.0)
        } else if ui.theme.photo_bar_full {
            (ui.w - small(48.0)).min(760.0).max(320.0)
        } else {
            (ui.w - small(48.0)).min(900.0).max(320.0)
        };
        // 23 Dec 2026: compact in a usual window, on purpose; in a big one (from 1300 wide, and in full screen) it
        // grows with the window up to 1120, so a film's time bar is long enough to aim at (`--bar-grow-old` = never)
        let more = if util::flag("--bar-grow-old") || self.vid.mini { 0.0 } else { ((ui.w - 1300.0) * 0.75).clamp(0.0, 480.0) };
        let w = if more > 0.0 { base.max(640.0 + more) } else { base };
        // (the volume with it, a little)
        if let Some(sl) = self.ch.vvol_slider.filter(|&s| ui.alive(s)) {
            let vw = ((if ui.theme.layout == crate::theme::Layout::Islands { 64.0 } else { 80.0 }) * (1.0 + 0.5 * more / 480.0f32)).round();
            if ui.n(sl).style.w != Size::Px(vw) {
                ui.nm(sl).style.w = Size::Px(vw);
                ui.layout_dirty = true;
            }
        }
        if ui.n(bar).style.w != Size::Px(w) {
            ui.nm(bar).style.w = Size::Px(w);
            ui.layout_dirty = true;
        }
    }

    // ------------------------------------------------------------------ the player's life

    /// The file on screen changed (or its poster is up): its player is made (videos and songs), others go.
    pub(super) fn video_follow(&mut self, c: &mut Ctx) {
        let want = if self.is_av() { self.cur.clone() } else { None };
        if self.vid.file != want {
            self.video_let_go(c);
            if let Some(p) = want {
                // fast switching: a player only for a file that stays a moment (its poster shows meanwhile)
                let now = anim::clock();
                if now - self.vid.last_made < 0.15 {
                    self.vid.due = Some(now + 0.15);
                    self.vid.file = Some(p);
                } else {
                    self.vid.file = Some(p.clone());
                    self.video_make(c, &p);
                }
            }
        }
    }

    pub(super) fn video_make(&mut self, c: &mut Ctx, p: &Path) {
        self.vid.due = None;
        self.trim_at = Some(anim::clock() + 6.0);
        self.vid.last_made = anim::clock();
        self.vid.ab = (None, None);
        self.ab_band(c.ui);
        // the speed carries on to the next file (the user's wish, 28 Nov; a hold's 2x does not)
        if let Some(s) = self.vid.hold_from.take() {
            self.vid.speed = s;
        }
        self.level_start(p);
        // back from sleep: the same file where it was, paused (no "continue?" card, no autoplay)
        let woke = self.vid.asleep_at.take().filter(|(f, _)| f == p).map(|(_, t)| t);
        // (a word of My words was clicked: its moment, playing)
        let jump = self.words_jump(p);
        let resume = if self.s.resume && woke.is_none() && jump.is_none() { crate::positions::get(p) } else { None };
        let at = jump.or(woke).or(resume).unwrap_or(0.0);
        self.vid.sound_told = false;
        self.vid.jam = None;
        self.vid.jam_fixes = 0;
        // (a slideshow plays every video by itself, once)
        let show = self.slide.is_some();
        // (before the sound's wish is made: the chosen track was looked up in the previous file's streams. 20 Dec; a list of its own
        // per file: a late answer for the file before landed here: second code review, K4)
        self.vid.sources = Default::default();
        let pl = Player::open(p, self.hwnd, at, (self.s.autoplay || show) && woke.is_none() && !self.practice_open() || jump.is_some(), self.vid.speed.max(0.25), self.s.repeat && !show, Some(self.sound_wish()));
        if let Some(r) = resume {
            self.resume_card(c.ui, r);
        }
        self.vid.resume_file = Some(p.to_path_buf());
        self.vid.place_due = Some(anim::now() + 30.0);
        // songs have no picture of their own (their cover is a card)
        if files::media_of(p) == Some(Media::Video) {
            c.ui.video_live = Some(pl.sh.clone());
        }
        self.settings_blur(c.ui);
        self.vid.player = Some(pl);
        self.vid.shown_text = (String::new(), String::new());
        self.vid.sources.lock().unwrap().clear();
        if let Some(k) = crate::tracks::sources_known(p).filter(|s| s.len() >= 2) {
            // (remembered or learnt ahead: the chosen track was heard from the start)
            *self.vid.sources.lock().unwrap() = k;
        } else if files::media_of(p) == Some(Media::Video) {
            let (out, f, h) = (self.vid.sources.clone(), p.to_path_buf(), self.hwnd);
            let _ = std::thread::Builder::new().name("sources".into()).spawn(move || {
                unsafe {
                    let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
                }
                crate::mf::startup();
                let streams = crate::mf::sound_stream_indexes(&f);
                let s = crate::tracks::sources(&f, &streams);
                if s.len() >= 2 {
                    *out.lock().unwrap() = s;
                    unsafe {
                        let _ = PostMessageW(Some(HWND(h as _)), WM_APP_VIDEO, WPARAM(7), LPARAM(0));
                    }
                }
            });
        }
        self.subs_find(c.ui, p);
        self.sync_video_ui(c.ui);
        c.ui.base_dirty = true;
    }

    /// The player goes (another file, the window closes): its place is remembered first.
    pub(super) fn video_let_go(&mut self, c: &mut Ctx) {
        self.remember_place();
        // (a click that waits for a second one was meant for this file: K7)
        self.feel.click_due = None;
        self.vid.place_due = None;
        self.vid.due = None;
        self.vid.scrub = None;
        self.vid.press = None;
        if let Some(s) = self.vid.hold_from.take() {
            self.vid.speed = s; // a hold's 2x ends with its file
        }
        self.glass_clear(c);
        let rp = self.vid.resume_pop.take();
        Self::pop_close(c.ui, rp);
        self.vid.ab = (None, None);
        self.ab_band(c.ui);
        if let Some(p) = self.vid.player.take() {
            self.health_played(&p);
            c.ui.video_live = None;
            p.retire();
            c.ui.base_dirty = true;
        }
        self.vid.file = None;
        self.words_new_file(c.ui);
        self.inside_clear(c.ui);
        crate::strip::forget_quick(&c.gfx.tx);
        self.cap.file = None;
        self.cap.track = None;
        self.cap.source = None;
        self.subs_draw(c.ui);
    }

    /// Continue where you left off: videos over a minute, songs over ten.
    pub(super) fn remember_place(&mut self) {
        let (Some(p), Some(f)) = (self.vid.player.as_ref(), self.vid.resume_file.clone()) else { return };
        if !self.s.resume || self.test.is_some() && util::arg("--positions").is_none() {
            return;
        }
        let d = p.duration();
        let min = if p.audio_only() { crate::positions::MIN_SONG } else { crate::positions::MIN_VIDEO };
        if d < min {
            return;
        }
        let t = p.position();
        if t > 1.0 && t < d - 5.0 {
            crate::positions::set(&f, Some(t));
        } else {
            crate::positions::set(&f, None);
        }
    }

    // ------------------------------------------------------------------ actions

    pub(super) fn toggle_play(&mut self, c: &mut Ctx) {
        self.words_toggled();
        self.vid.tick_until = anim::clock() + 0.8;
        // trimming: every way of playing (a click on the video, the Play key, the menu) plays the selection, as Space
        // and the strip's play button do (the user, 6 Dec 2026: the whole video looped)
        if self.trimming() && self.vid.player.is_some() && !util::flag("--no-loop-fix") {
            self.trim_play(c, false);
            return;
        }
        let Some(p) = self.vid.player.as_ref() else {
            if self.is_av() {
                if let Some(f) = self.cur.clone() {
                    self.vid.file = Some(f.clone());
                    self.video_make(c, &f);
                    if let Some(p) = &self.vid.player {
                        p.set_playing(true);
                    }
                }
            }
            return;
        };
        let on = !p.playing();
        if on && p.ended() {
            p.seek(self.vid.ab.0.unwrap_or(0.0));
        }
        p.set_playing(on);
        if on {
            self.vid.place_due = Some(anim::now() + 30.0);
            self.feel.t_starts += 1;
        } else {
            self.remember_place();
        }
        self.sync_video_ui(c.ui);
    }

    pub(super) fn skip(&mut self, c: &mut Ctx, secs: f64) {
        self.vid.tick_until = anim::clock() + 0.8;
        let Some(p) = self.vid.player.as_ref() else { return };
        let d = p.duration();
        let Some(t) = skip_target(p.position(), secs, d, self.s.repeat) else { return };
        self.ab_leave_outside(c.ui, t);
        let Some(p) = self.vid.player.as_ref() else { return };
        p.seek(t);
        if !p.playing() {
            self.vid.place_due = Some(anim::now() + 1.5);
        }
        // (presses close together add up in one message: "+10", "+20", "+30")
        let (sum, on) = self.skip_total(secs);
        if (self.test.is_none() || !util::flag("--skip-sum-old")) && !self.bars_shown {
            let msg = format!("{}{} s  {} / {}", if secs > 0.0 { "+" } else { "" }, sum.round(), clock_text(t), clock_text(d));
            let icon = if secs > 0.0 { I_SKIPF } else { I_SKIPB };
            if on { c.ui.toast_go_on(&msg, icon) } else { c.ui.toast(&msg, icon) }
        }
        self.video_update(c.ui, true);
    }

    pub(super) fn set_volume(&mut self, c: &mut Ctx, v: f32, from_slider: bool) {

        let before = self.s.volume;
        self.s.volume = (v.clamp(0.0, 2.0) * 100.0).round() / 100.0;
        // a DRAG of the slider catches on 100% (1.x); its wheel never does (4 Dec 2026: a volume kept
        // one above a round number on purpose (91, 101, 111...) can step down to 1%: 91 -> 101 -> 111, back to 1)
        let dragging = from_slider && self.ch.vvol_slider.is_some() && c.ui.captured == self.ch.vvol_slider;
        if dragging && catches_full(self.s.volume) {
            self.s.volume = 1.0;
            if let Some(sl) = self.ch.vvol_slider {
                c.ui.set_value(sl, 100.0, false);
            }
        }
        // turning it up un-mutes (1.x); turning it DOWN while muted stays muted (it un-muted at 45%: audit item 18)
        // 2.0.0 (final check, `--vol-edges-old` = before): "up" at 200% un-mutes too (the value can't rise there, so
        // it stayed muted); the slider's WHEEL and arrow keys going down stay muted like the speaker's wheel (only a
        // drag or click on the slider un-mutes whatever the direction)
        let unmute = if util::flag("--vol-edges-old") { self.s.volume > before || from_slider } else { self.s.volume > before || (v > before && self.s.volume >= 2.0) || dragging };
        if self.s.volume > 0.0 && unmute {
            self.s.muted = false;
        }
        self.apply_sound();
        if !from_slider {
            if let Some(sl) = self.ch.vvol_slider {
                c.ui.set_value(sl, self.s.volume * 100.0, true);
            }
            if !self.bars_shown {
                c.ui.toast(&fvlang::tf("video.volumeToast", &[("pct", &format!("{:.0}", self.s.volume * 100.0))]), I_VOLUME);
            }
        }
        if self.bars_shown {
            self.volume_pop(c.ui);
        }
        self.sync_video_ui(c.ui);
        self.save();
    }

    pub(super) fn toggle_mute(&mut self, c: &mut Ctx) {
        // 2.0.0 (final check): at 0% the speaker already shows "muted": the click turns the sound on (50%) at once.
        // (It first set "muted", which changed nothing to see or hear, and only a second click brought the sound.)
        if !self.s.muted && self.s.volume <= 0.0 && !util::flag("--vol-edges-old") {
            self.s.muted = true;
        }
        self.s.muted = !self.s.muted;
        // sound on at 0% would still be silent ("Sound on" while nothing is heard: audit item 18): back to 50%
        if !self.s.muted && self.s.volume <= 0.0 {
            self.s.volume = 0.5;
            if let Some(sl) = self.ch.vvol_slider {
                c.ui.set_value(sl, 50.0, true);
            }
        }
        self.apply_sound();
        self.sync_video_ui(c.ui);
        if self.bars_shown {
            self.volume_pop(c.ui);
        }
        if !self.bars_shown {
            c.ui.toast(if self.s.muted { fvlang::t("video.muted") } else { fvlang::t("video.soundOn") }, if self.s.muted { I_MUTE } else { I_VOLUME });
        }
        self.save();
    }

    pub(super) fn apply_sound(&self) {
        if let Some(p) = &self.vid.player {
            p.set_sound(self.s.keep_pitch, self.gain());
        }
    }

    pub(super) fn toggle_repeat(&mut self, c: &mut Ctx) {
        self.s.repeat = !self.s.repeat;
        self.apply_loop();
        if let Some(b) = self.ch.vrepeat {
            let mo = c.ui.theme.motion.clone();
            if let Kind::Button { toggle, on, .. } = &mut c.ui.nm(b).kind {
                *toggle = Some(self.s.repeat);
                on.to(if self.s.repeat { 1.0 } else { 0.0 }, mo.ms(mo.fast), Curve::Out3);
            }
            c.ui.changed(b);
        }
        self.note(c.ui, if self.s.repeat { fvlang::t("video.repeatOn") } else { fvlang::t("video.repeatOff") }, I_REPEAT);
        self.save();
    }

    /// Repeat / A-B loop to the player.
    pub(super) fn apply_loop(&self) {
        let Some(p) = &self.vid.player else { return };
        // trimming: the selection, always (Repeat, A-B, a player opened anew: none may loop the whole video)
        if let Some(t) = self.ed.trim.as_ref().filter(|_| !util::flag("--no-loop-fix")) {
            p.set_loop(Some((t.a, t.b)));
            return;
        }
        let d = p.duration();
        let part = match self.vid.ab {
            (Some(a), Some(b)) if b > a + 0.05 => Some((a, b)),
            // (a slideshow: every video once, to its end)
            _ if self.s.repeat && self.slide.is_none() => Some((0.0, if d > 0.0 { d } else { f64::INFINITY })),
            _ => None,
        };
        p.set_loop(part);
    }

    pub(super) fn set_speed(&mut self, c: &mut Ctx, s: f64) {
        self.vid.speed = s.clamp(0.25, 5.0);
        if let Some(p) = &self.vid.player {
            p.set_speed(self.vid.speed);
        }
        if let Some(b) = self.ch.vspeed {
            c.ui.set_text_soft(b, &speed_label(self.vid.speed));
        }
        if !self.bars_shown && !self.vid.quiet_speed {
            c.ui.toast(&fvlang::tf("video.speed", &[("speed", &(speed_label(self.vid.speed)).to_string())]), I_PLAY);
        }
    }

    /// Hold for 2x is over (the button came up, or Windows says it is up): back to the speed it had, quietly (like
    /// 1.31.1: no popup, only the speed chip fades softly to the new number).
    pub(super) fn hold_end(&mut self, c: &mut Ctx) {
        if let Some(s) = self.vid.hold_from.take() {
            if (self.vid.speed - 2.0).abs() < 0.01 && (s - 2.0).abs() > 0.01 {
                self.vid.quiet_speed = true;
                self.set_speed(c, s);
                self.vid.quiet_speed = false;
            }
        }
    }

    /// Is the (logical) left button down right now? Asked of Windows directly: a release outside the window, a lost
    /// capture or Windows' own window move may never reach us as a button-up.
    fn left_down() -> bool {
        unsafe {
            let swapped = windows::Win32::UI::WindowsAndMessaging::GetSystemMetrics(windows::Win32::UI::WindowsAndMessaging::SM_SWAPBUTTON) != 0;
            let vk = if swapped { VK_RBUTTON } else { VK_LBUTTON };
            (GetAsyncKeyState(vk.0 as i32) as u16 & 0x8000) != 0
        }
    }

    pub(super) fn speed_step(&mut self, c: &mut Ctx, d: i32) {
        let i = SPEEDS.iter().position(|s| (*s - self.vid.speed).abs() < 0.01).unwrap_or(3) as i32;
        let j = (i + d).clamp(0, SPEEDS.len() as i32 - 1) as usize;
        self.set_speed(c, SPEEDS[j]);
    }

    pub(super) fn speed_menu(&mut self, c: &mut Ctx) {
        let owner = self.ch.vspeed.unwrap_or(c.ui.root);
        let items = SPEEDS.iter().enumerate().map(|(i, s)| MenuItem::check(M_SPEED + i as u32, &speed_label(*s), (s - self.vid.speed).abs() < 0.01)).collect();
        c.ui.open_menu(owner, items, c.ui.focus_visible);
    }

    /// Video menu choices (ids not in `A`). True if it was one.
    pub(super) fn video_menu_item(&mut self, c: &mut Ctx, item: u32) -> bool {
        match item {
            i if (M_SPEED..M_SPEED + SPEEDS.len() as u32).contains(&i) => self.set_speed(c, SPEEDS[(i - M_SPEED) as usize]),
            M_REPEAT => self.toggle_repeat(c),
            M_PITCH => {
                self.s.keep_pitch = !self.s.keep_pitch;
                self.apply_sound();
                self.save();
            }
            M_ENDNEXT => {
                self.s.play_next = !self.s.play_next;
                self.save();
            }
            M_STARTOVER => {
                if let Some(p) = &self.vid.player {
                    p.seek(0.0);
                    p.set_playing(true);
                }
                if let Some(f) = self.vid.resume_file.clone() {
                    crate::positions::set(&f, None);
                }
            }
            M_FRAMEPREV | M_FRAMENEXT => self.frame_step(c, item == M_FRAMENEXT),
            M_LOOPA | M_LOOPB | M_LOOPCLEAR => self.ab_point(c, item),
            M_COPYFRAME => self.copy_frame(c),
            i if self.discord_pick(c, i) => {}
            i if i == super::smooth::M_SMOOTH + 2 || i == super::smooth::M_SMOOTH + 4 => self.smooth_make(c, i - super::smooth::M_SMOOTH),
            i if (M_TRACK..M_TRACK + 17).contains(&i) => {
                self.s.sound_choice = i - M_TRACK;
                self.save();
                let t = self.chosen_tracks();
                if let Some(p) = &self.vid.player {
                    p.set_tracks(t);
                }
            }
            _ => return false,
        }
        self.sync_video_ui(c.ui);
        true
    }

    pub(super) fn frame_step(&mut self, c: &mut Ctx, fwd: bool) {
        self.vid.tick_until = anim::clock() + 0.8;
        // 2.0.0 (final check): a step past the A-B loop's end ends the loop, like a skip or a scrub out of it
        // (the player folded the step back to A: "next frame" at the loop's last picture jumped to its first.
        // `--frame-ab-old` = before)
        if fwd && !util::flag("--frame-ab-old") {
            if let (Some(p), (Some(_), Some(b))) = (&self.vid.player, self.vid.ab) {
                let fl = 1.0 / p.fps().max(1.0);
                if !p.audio_only() && p.position() + fl >= b - fl * 0.25 {
                    self.ab_leave_outside(c.ui, b);
                }
            }
        }
        if let Some(p) = &self.vid.player {
            if !p.audio_only() {
                p.step_frame(fwd);
            }
        }
        self.sync_video_ui(c.ui);
    }

    pub(super) fn ab_point(&mut self, c: &mut Ctx, which: u32) {
        let Some(p) = &self.vid.player else { return };
        let t = p.position();
        match which {
            M_LOOPA => {
                self.vid.ab.0 = Some(t);
                if self.vid.ab.1.map(|b| b <= t + 0.05).unwrap_or(false) {
                    self.vid.ab.1 = None;
                }
                self.note(c.ui, &fvlang::tf("video.loopFrom", &[("a", &(clock_text(t)).to_string())]), I_REPEAT);
            }
            M_LOOPB => {
                let a = self.vid.ab.0.unwrap_or(0.0);
                // B before A: the two swap (the part between them loops); B on A: said, nothing changes (audit
                // item 8: both did nothing and said nothing)
                let (a, b) = if t < a - 0.05 { (t, a) } else { (a, t) };
                if b > a + 0.05 {
                    self.vid.ab = (Some(a), Some(b));
                    self.note(c.ui, &fvlang::tf("video.loopAB", &[("a", &(clock_text(a)).to_string()), ("b", &(clock_text(b)).to_string())]), I_REPEAT);
                    if let Some(p) = &self.vid.player {
                        p.seek(a);
                    }
                } else {
                    self.note(c.ui, fvlang::t("video.loopEndLater"), I_REPEAT);
                }
            }
            _ => {
                self.vid.ab = (None, None);
                self.note(c.ui, fvlang::t("video.loopOff"), I_REPEAT);
            }
        }
        self.apply_loop();
        self.ab_band(c.ui);
    }

    /// A jump to `t` outside the A-B loop's part ends the loop (with a note). Until 12 Dec 2026 the jump went to the
    /// place but the player folded it back into the loop: the time showed 11.09, then 1.09, and picture and sound
    /// went out of step (audit item 8).
    pub(super) fn ab_leave_outside(&mut self, ui: &mut Ui, t: f64) {
        if let (Some(a), Some(b)) = self.vid.ab {
            if t < a - 0.01 || t >= b {
                self.vid.ab = (None, None);
                self.apply_loop();
                self.ab_band(ui);
                self.note(ui, fvlang::t("video.loopOff"), I_REPEAT);
            }
        }
    }

    /// The A-B loop's band on the time bar and the edge line (none without A).
    pub(super) fn ab_band(&self, ui: &mut Ui) {
        let d = self.vid.player.as_ref().map(|p| p.duration()).unwrap_or(0.0);
        let ids: Vec<Id> = [self.ch.vseek, self.ch.progress].into_iter().flatten().filter(|&i| ui.alive(i)).collect();
        let band = match self.vid.ab {
            (Some(a), b) if d > 0.0 => Some((ids.clone(), (a / d) as f32, b.map(|b| (b / d) as f32))),
            _ => None,
        };
        let old = std::mem::replace(&mut ui.ab_band, band);
        if old != ui.ab_band || old.is_some() {
            for i in ids.into_iter().chain(old.map(|o| o.0).unwrap_or_default()) {
                if ui.alive(i) {
                    ui.changed(i);
                }
            }
        }
    }

    /// A short note about what a key or the wheel changed: only while the controls are hidden (1.x; with the controls
    /// up, the Repeat button, the A-B band and the menu show it). Until 1 Dec 2026 these came every time.
    pub(super) fn note(&self, ui: &mut Ui, text: &str, icon: char) {
        if !self.bars_shown || crate::util::flag("--notes-always") {
            ui.toast(text, icon);
        } else {
            crate::util::log(&format!("note not shown (the controls are up): {text}"));
        }
    }

    /// Copy frame (1.x: "the frame on screen (up to 4K wide, turned as shown)"): the file's own rotation and the
    /// user's turn (Ctrl+R) both applied, a tall frame up to 3840 high. (Until 1 Dec 2026: only the file's own
    /// rotation, and a portrait frame capped at 2160 high.)
    pub(super) fn copy_frame(&mut self, c: &mut Ctx) {
        let Some(p) = &self.vid.player else { return };
        let turn = self.vid.file.as_ref().and_then(|f| self.rotations.get(f).copied()).unwrap_or(0);
        match crate::player::snapshot(&p.sh, (3840, 3840)).and_then(|b| crate::shell::turned_bitmap(b, turn)) {
            Some(bmp) => {
                if crate::shell::copy_bitmap(&bmp, HWND(self.hwnd as _)) {
                    // (nothing else shows that it worked, so it is said also while the controls are up)
                    if util::flag("--frame-say-old") {
                        self.note(c.ui, fvlang::t("video.frameCopied"), I_DONE);
                    } else {
                        c.ui.toast(fvlang::t("video.frameCopied"), I_DONE);
                    }
                } else {
                    c.ui.toast(fvlang::t("video.frameCopyFailed"), I_INFO);
                }
            }
            None => c.ui.toast(fvlang::t("video.noFrameYet"), I_INFO),
        }
    }

    // ------------------------------------------------------------------ keys and mouse

    /// The player's keys; true if used.
    /// (tests) A key on a video: through the key table like every key.
    pub(super) fn video_key(&mut self, c: &mut Ctx, vk: u16, shift: bool, ctrl: bool) -> bool {
        self.key_action(c, vk, shift, ctrl, false)
    }

    /// A mouse button's action (Settings > Mouse: back, forward, middle, double): any of the actions, by its id.
    pub(super) fn mouse_action(&mut self, c: &mut Ctx, button: &str) {
        let a = self.s.mouse.iter().find(|(b, _)| b == button).map(|(_, a)| a.clone()).unwrap_or_default();
        if !a.is_empty() && a != "none" {
            self.do_action(c, &a);
        }
    }

    /// Left button on a video: it plays / pauses when the button comes up where it went down (a hold means 2x, a drag
    /// moves the window or the picture: neither may start a paused video for a moment; `--press-play-old`: a paused
    /// one started at the press). Double-click: the double-click action, and the first click never happened.
    pub(super) fn video_press(&mut self, c: &mut Ctx, x: f32, y: f32, clicks: u32) -> bool {
        if self.vid.player.is_none() || self.cur.as_ref() != self.vid.file.as_ref() {
            return false;
        }
        let click_plays = self.s.mouse.iter().any(|(b, a)| b == "click" && a == "play");
        if clicks == 2 {
            let dbl = self.s.mouse.iter().find(|(b, _)| b == "double").map(|(_, a)| a.clone()).unwrap_or_default();
            if dbl != "none" && !dbl.is_empty() {
                if !util::flag("--press-play-old") {
                    self.click_undo(c);
                } else if click_plays {
                    self.toggle_play(c); // undo the first click
                }
                self.mouse_action(c, "double");
                self.vid.press = None;
                return true;
            }
        }
        let playing = self.vid.player.as_ref().map(|p| p.playing()).unwrap_or(false);
        if click_plays && !playing && util::flag("--press-play-old") {
            self.toggle_play(c);
        }
        self.vid.press = Some((anim::clock(), x, y, playing, false));
        true
    }

    pub(super) fn video_drag(&mut self, c: &mut Ctx, x: f32, y: f32) {
        if let Some((_, x0, y0, _, held)) = self.vid.press {
            if !held && ((x - x0).powi(2) + (y - y0).powi(2)).sqrt() > 6.0 {
                self.video_press_cancel(c); // a drag is not a click or a hold
            }
        }
    }

    /// The press turned out to be a drag: a paused video that the press started is paused again (1.x: dragging the
    /// mini player moves it, it never starts the video), a hold's 2x ends.
    pub(super) fn video_press_cancel(&mut self, c: &mut Ctx) {
        let Some((_, _, _, was_playing, held)) = self.vid.press.take() else { return };
        if held {
            self.hold_end(c);
            return;
        }
        let click_plays = self.s.mouse.iter().any(|(b, a)| b == "click" && a == "play");
        if click_plays && !was_playing && self.vid.player.as_ref().map(|p| p.playing()).unwrap_or(false) {
            self.toggle_play(c);
        }
    }

    /// The mini player's place and size, as the settings keep them.
    pub(super) fn mini_remember(&mut self) {
        let r = mini_box(self.hwnd, crate::window::mini_pic().map(|p| (p.left, p.top, p.right - p.left, p.bottom - p.top)));
        self.mini_keep(r);
    }
    /// The picture's box `r` (screen pixels) as the settings keep it: in DIPs of the screen it is on.
    fn mini_keep(&mut self, r: RECT) {
        if r.right <= r.left {
            return;
        }
        let on = crate::screens::of_rect(&r);
        let s = crate::screens::drawn(&on) as f64;
        let (iw, ih) = (r.right - r.left, r.bottom - r.top);
        self.s.mini_left = Some(r.left as f64 / s);
        self.s.mini_top = Some(r.top as f64 / s);
        // (the size the user gave it, not a window that grew for a very wide file)
        let long = if self.vid.mini_long > 1.0 { self.vid.mini_long as f64 } else { iw.max(ih) as f64 };
        self.s.mini_long = (long / s).clamp(120.0, 4000.0);
        let at = crate::screens::exact_text(&r, &on, &self.mini_key());
        self.s.set_line("miniAt", &at);
    }
    fn mini_key(&self) -> String {
        super::place_key((self.s.mini_left.unwrap_or(0.0), self.s.mini_top.unwrap_or(0.0), self.s.mini_long, 0.0))
    }
    /// The screen the mini player opens on: the one it was left on; never been: the window's.
    fn mini_screen(&self) -> crate::screens::Screen {
        let all = crate::screens::all();
        let (Some(l), Some(t)) = (self.s.mini_left, self.s.mini_top) else { return crate::screens::of_window(HWND(self.hwnd as _)) };
        if let Some((_, s)) = self.s.line("miniAt").and_then(|x| crate::screens::exact(&all, x, &self.mini_key())) {
            return s;
        }
        crate::screens::from_dips(&all, (l, t, self.s.mini_long * 0.6, self.s.mini_long * 0.6)).1
    }

    pub(super) fn video_release(&mut self, c: &mut Ctx) {
        let Some((_, _, _, was_playing, held)) = self.vid.press.take() else { return };
        if held {
            self.hold_end(c);
            return;
        }
        if !util::flag("--press-play-old") {
            return self.click_now(c);
        }
        let click = self.s.mouse.iter().find(|(b, _)| b == "click").map(|(_, a)| a.clone()).unwrap_or_default();
        if click == "play" {
            if was_playing {
                self.toggle_play(c);
            }
        } else {
            self.mouse_action(c, "click");
        }
    }

    // ------------------------------------------------------------------ every frame / timers

    /// Time texts, the time bar and the play button from the player. `force`: also while the bars are hidden.
    pub(super) fn video_update(&mut self, ui: &mut Ui, force: bool) {
        self.subs_draw(ui);
        let Some(p) = self.vid.player.as_ref() else { return };
        let d = p.duration();
        let t = p.position();
        let scrubbing = self.ch.vseek.map(|s| matches!(ui.n(s).kind, Kind::Slider { drag: true, .. })).unwrap_or(false);
        // the time bar and its labels follow the video whenever they can be seen: bars that fade with the mouse only
        // while shown, bars that stay (the mini player's, Ink's) all the time; the edge line always
        let bar_seen = force || self.bars_shown || self.ch.vseek.map(|s| !self.fades_with_bars(ui, s)).unwrap_or(false);
        if bar_seen {
            if let Some(sl) = self.ch.vseek.filter(|_| !scrubbing && d > 0.0) {
                ui.set_value(sl, (t / d * 1000.0) as f32, false);
            }
            self.time_labels(ui, t, d);
        }
        if let Some(pr) = self.ch.progress {
            if d > 0.0 {
                let f = (t / d) as f32;
                let px = ui.w * ui.scale;
                if let Kind::Progress { value, shown, segments } = &mut ui.nm(pr).kind {
                    *segments = 0;
                    *value = Some(f);
                    // drawn again once it has moved half a pixel since it was last drawn (not since the last tick:
                    // ticks move it less than that, so it never moved)
                    if ((shown.peek() - f) * px).abs() >= 0.5 || force {
                        shown.set(f);
                        ui.changed(pr);
                    }
                }
            }
        }
    }

    /// True if `id` sits on a bar that fades out when the mouse rests or leaves.
    pub(super) fn fades_with_bars(&self, ui: &Ui, id: Id) -> bool {
        let mut cur = Some(id);
        while let Some(c) = cur.filter(|&c| ui.alive(c)) {
            if self.ch.fade.contains(&c) {
                return true;
            }
            cur = ui.n(c).parent;
        }
        false
    }

    fn time_labels(&mut self, ui: &mut Ui, t: f64, d: f64) {
        let (tt, dt) = (clock_text(t), self.end_text(t, d));
        if self.vid.shown_text.0 != tt {
            if let Some(l) = self.ch.vtime {
                ui.set_text(l, &tt);
            }
            if let Some((num, _)) = self.ch.counter {
                ui.set_text(num, &tt);
            }
            self.vid.shown_text.0 = tt;
        }
        if self.vid.shown_text.1 != dt {
            if let Some(l) = self.ch.vdur {
                ui.set_text(l, &dt);
            }
            if let Some((_, rest)) = self.ch.counter {
                ui.set_text(rest, &fvlang::tf("video.timeCounter", &[("length", &dt.to_string())]));
            }
            self.vid.shown_text.1 = dt;
        }
        // the edge time bar's time (drawn only while it is pointed at)
        let both = format!("{} / {}", self.vid.shown_text.0, self.vid.shown_text.1);
        if let Some((id, _, l)) = ui.edge.as_mut().filter(|e| e.2 != both) {
            *l = both;
            let id = *id;
            if ui.alive(id) && (ui.n(id).hover.peek() > 0.0 || matches!(ui.n(id).kind, Kind::Slider { drag: true, .. })) {
                ui.changed(id);
            }
        }
    }

    /// Play button icon, mute icon (state changes).
    pub(super) fn sync_video_ui(&mut self, ui: &mut Ui) {
        // (a step by frames, Start over, a loop's jump: the lines follow too)
        self.subs_draw(ui);
        let playing = self.vid.player.as_ref().map(|p| p.playing()).unwrap_or(false);
        let (av, several, hwnd) = (self.is_av(), self.files.len() > 1, HWND(self.hwnd as _));
        if let Some(tb) = self.vid.tb.as_mut() {
            tb.update(hwnd, av, playing, several, false);
        }
        self.time_clicks(ui);
        if let Some(b) = self.ch.play.filter(|&b| ui.alive(b)) {
            if self.ch.acts.get(&b) == Some(&A::Play) {
                ui.set_icon(b, if playing { I_PAUSE } else { I_PLAY });
                ui.set_name(b, if playing { fvlang::t("menu.pause") } else { fvlang::t("menu.play") }, &self.tipk(fvlang::t("bar.playPauseTip"), "play"));
            }
        }
        if let Some(b) = self.ch.vvol.filter(|&b| ui.alive(b)) {
            ui.set_icon(b, if self.s.muted || self.s.volume <= 0.0 { I_MUTE } else { I_VOLUME });
        }
        // the subtitles button: only while the file has subtitles, lit while they show (1.x SubBtn)
        // (they come and go with the file: the bar is fitted again)
        if self.ch.low_sig != self.low_now() {
            self.apply_width(ui);
        }
        if let Some(b) = self.ch.vsubs.filter(|&b| ui.alive(b)) {
            let has = self.has_subs() && !self.ch.low_put.contains(&b);
            if ui.n(b).shown != has {
                ui.show(b, has);
                ui.layout_dirty = true;
            }
            let lit = self.subs_on();
            if let Kind::Button { toggle, on, .. } = &mut ui.nm(b).kind {
                if *toggle != Some(lit) {
                    *toggle = Some(lit);
                    on.set(if lit { 1.0 } else { 0.0 });
                }
            }
            ui.changed(b);
        }
        // the track button beside the speaker: only for 2+ sources, lit when not everything is heard (1.x TracksBtn)
        if let Some(b) = self.ch.vtracks.filter(|&b| ui.alive(b)) {
            let n = self.vid.sources.lock().unwrap().len();
            let has = n >= 2 && !self.ch.low_put.contains(&b);
            if ui.n(b).shown != has {
                ui.show(b, has);
                ui.layout_dirty = true;
            }
            let lit = self.s.sound_choice != 0 && (self.s.sound_choice as usize) <= n;
            if let Kind::Button { toggle, on, .. } = &mut ui.nm(b).kind {
                if *toggle != Some(lit) {
                    *toggle = Some(lit);
                    on.set(if lit { 1.0 } else { 0.0 });
                }
            }
            ui.changed(b);
        }
        // the button in the middle: its sign; "Only when paused": there only while paused
        if let Some(b) = self.ch.mid_play.filter(|&b| ui.alive(b)) {
            ui.set_icon(b, if playing { I_PAUSE } else { I_PLAY });
            ui.set_name(b, if playing { fvlang::t("menu.pause") } else { fvlang::t("menu.play") }, &self.tipk(fvlang::t("bar.playPauseTip"), "play"));
            if self.s.center_play == 1 && ui.n(b).shown == playing && self.failed_card.is_none() && !self.mid_squeezed(ui) {
                ui.show(b, !playing);
                ui.layout_dirty = true;
            }
        }
    }

    /// Every screen frame while a video plays (time bar, hold for 2x, the end of scrubbing). True = keep ticking.
    /// The "2x" pill: shown while a hold plays at 2x and all through the edit mode (to be moved there), else gone (a
    /// hidden pill takes no clicks: a click at the top of a video still plays / pauses).
    pub(super) fn sync_hold_pill(&mut self, ui: &mut Ui) {
        let Some(p) = self.ch.hold_pill.filter(|&p| ui.alive(p)) else { return };
        let want = self.vid.hold_from.is_some() || self.edit.is_some();
        if ui.n(p).shown == want {
            return;
        }
        ui.show(p, want);
        if want {
            let mo = ui.theme.motion.clone();
            let l = ui.layer(p);
            l.opacity.set(0.0);
            l.opacity.to_comp(1.0, mo.ms(mo.fast), Curve::Out3);
        }
        ui.layout_dirty = true;
        ui.base_dirty = true;
    }

    /// Each tick while a player is there: the health log's stopwatch (a pause, a scrub or a long gap doesn't count).
    fn health_watch(&mut self) {
        let Some(p) = self.vid.player.as_ref() else { return };
        let now = anim::clock();
        if p.playing() && self.vid.scrub.is_none() {
            let pos = p.position();
            let (t0, p0) = self.vid.h_last;
            if t0 > 0.0 && !p0.is_nan() {
                let dt = (now - t0).clamp(0.0, 0.25);
                self.vid.h_wall += dt;
                // (a jump isn't watched time: at most what 4x speed moves in the tick)
                self.vid.h_media += (pos - p0).clamp(0.0, dt * 4.0 + 0.02);
            }
            self.vid.h_last = (now, pos);
        } else {
            self.vid.h_last = (0.0, f64::NAN);
        }
    }

    /// The jam watchdog (1.x Jam.cs; phase 5): a playing video whose decoder has owed a picture for 3 s with not one
    /// decoded (a Media Foundation call that never came back) gets a new player at the same place, playing on. At
    /// most twice a file; each repair is logged and written to the error log.
    fn jam_watch(&mut self, c: &mut Ctx) {
        const JAM_SECS: f64 = 3.0;
        let Some(p) = self.vid.player.as_ref() else {
            self.vid.jam = None;
            return;
        };
        if !p.playing() || !p.ready() || p.ended() || self.vid.scrub.is_some() || self.asleep || !p.starved() {
            self.vid.jam = None;
            return;
        }
        let decoded = p.stats().3;
        let now = anim::clock();
        match self.vid.jam {
            Some((t, d)) if d == decoded => {
                if now - t < JAM_SECS || self.vid.jam_fixes >= 2 {
                    return;
                }
                let Some(f) = self.vid.file.clone() else { return };
                let pos = p.position();
                self.vid.jam = None;
                self.vid.jam_fixes += 1;
                let fixes = self.vid.jam_fixes;
                let what = |name: &str| format!("video jammed: {name} at {pos:.2} s (no picture for {JAM_SECS:.0} s): a new player, repair {fixes}");
                util::log(&what(&files::name(&f)));
                // (errors.txt goes into the error report, which promises no file names: only its kind)
                crate::system::kept_running(&what(&format!("<file .{}>", f.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default())));
                self.vid.jam_last = Some(format!("repaired {fixes} at {pos:.2}"));
                // a new player at the same second (the way back from sleep opens one), playing on; the stuck one is
                // let go first, without waiting for its hung decoder thread (Player::let_go; review: a plain drop
                // waited up to 0.5 s here)
                if let Some(old) = self.vid.player.take() {
                    old.let_go();
                }
                self.vid.asleep_at = Some((f.clone(), pos));
                self.video_make(c, &f);
                self.vid.jam_fixes = fixes;
                if let Some(np) = self.vid.player.as_ref() {
                    np.set_playing(true);
                }
            }
            _ => self.vid.jam = Some((now, decoded)),
        }
    }
    pub fn t_jam(&self) -> Option<String> {
        self.vid.jam_last.clone()
    }

    /// A video or song leaves the screen: what it played goes into the health log (nothing if it never played).
    fn health_played(&mut self, p: &Player) {
        let (wall, media) = (std::mem::take(&mut self.vid.h_wall), std::mem::take(&mut self.vid.h_media));
        self.vid.h_last = (0.0, f64::NAN);
        if wall <= 0.0 {
            return;
        }
        let (shown, skipped, late, ..) = p.stats();
        let Some(path) = self.vid.file.as_deref() else { return };
        fvhealth::played(&fvhealth::Played {
            path,
            song: p.audio_only(),
            wall_secs: wall,
            media_secs: media,
            frames_shown: shown,
            frames_dropped: skipped + late,
            longest_stall_ms: 0.0,
            fps: p.fps(),
        });
    }

    /// The player is open on `f` and knows what it is (a picture shown, or only sound, or it failed).
    pub(super) fn player_knows(&self, f: &Path) -> bool {
        self.vid.file.as_deref() == Some(f)
            && self.vid.player.as_ref().map(|pl| pl.ready() || pl.audio_only() || pl.error().is_some()).unwrap_or(false)
    }

    /// C / Ctrl+T on `f` before its player knows it (right after a switch): remembered, run by `video_tick` once it
    /// does (true = wait). The same key again while waiting drops the wish (a toggle).
    pub(super) fn player_wait(&mut self, f: &Path, trim: bool) -> bool {
        if util::flag("--crop-key-old") || self.player_knows(f) {
            return false;
        }
        if self.ed.wish.as_ref().is_some_and(|(g, t, _)| g == f && *t == trim) {
            self.ed.wish = None;
        } else {
            util::log(&format!("editor: {} waits for the player", if trim { "trim" } else { "crop" }));
            self.ed.wish = Some((f.to_path_buf(), trim, anim::clock() + 4.0));
            self.vid.tick_until = self.vid.tick_until.max(anim::clock() + 4.0);
        }
        true
    }

    pub(super) fn video_tick(&mut self, c: &mut Ctx) -> bool {
        self.sync_hold_pill(c.ui);
        if let Some(t) = self.vid.due {
            if anim::clock() >= t {
                if let Some(f) = self.vid.file.clone() {
                    self.video_make(c, &f);
                }
            }
        }
        if self.vid.player.is_none() {
            return self.vid.due.is_some();
        }
        if let Some((f, trim, until)) = self.ed.wish.clone() {
            if self.cur.as_ref() != Some(&f) || anim::clock() > until {
                util::log("editor: the key's wish dropped");
                self.ed.wish = None;
            } else if self.player_knows(&f) && (trim || self.shown.as_ref() == Some(&f)) {
                self.ed.wish = None;
                util::log(&format!("editor: player ready, {} starts", if trim { "trim" } else { "crop" }));
                if trim { self.trim_start(c) } else { self.crop_start(c) }
            }
        }
        self.health_watch();
        self.jam_watch(c);
        // Sound that can't be opened is told, once (1.x). A song then is a file that can't be played; a video plays
        // on without sound, and ends (until 30 Nov 2026 nothing was said and such a video never ended: its end
        // waited for the sound's).
        if !self.vid.sound_told {
            if let Some(e) = self.vid.player.as_ref().and_then(|p| p.sound_error()) {
                self.vid.sound_told = true;
                util::log(&format!("sound failed: {e}"));
                if self.vid.file.as_ref().and_then(|f| files::media_of(f)) == Some(Media::Music) {
                    self.video_msg(c, 2);
                    return false;
                }
                // 1.x SoundFix: an AAC track that lost its short description (VK-style downloads) plays after a
                // same-size fix in a copy: the card says why and offers it; any other cause: the plain notice
                // (the index is read on a worker: READINESS S1; the answer comes to sound_told_why)
                let f = self.vid.file.clone().filter(|f| {
                    let e = f.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
                    ["mp4", "m4v", "mov", "3gp", "3g2"].contains(&e.as_str())
                });
                match f {
                    Some(f) if util::flag("--probe-sync-old") => {
                        let t = crate::soundfix::problem(&f);
                        self.sound_told_why(c, t);
                    }
                    Some(f) => {
                        let ans = std::sync::Arc::new(std::sync::Mutex::new(None));
                        let (a2, f2) = (ans.clone(), f.clone());
                        let a3 = ans.clone();
                        if std::thread::Builder::new().name("probe".into()).spawn(move || {
                            let r = crate::soundfix::problem(&f2);
                            *a2.lock().unwrap() = Some(r);
                        }).is_err() {
                            *a3.lock().unwrap() = Some(None); // (no thread: the plain notice)
                        }
                        self.sound_probe = Some((f, ans));
                    }
                    None => c.ui.toast(fvlang::t("video.noSound"), I_INFO),
                }
            }
        }
        // scrubbing ends when the time bar lets go
        if let Some(was) = self.vid.scrub {
            let dragging = self.ch.vseek.map(|s| matches!(c.ui.n(s).kind, Kind::Slider { drag: true, .. })).unwrap_or(false);
            if !dragging {
                self.vid.scrub = None;
                self.scrub_done();
                if was {
                    if let Some(p) = &self.vid.player {
                        p.set_playing(true);
                    }
                }
                self.sync_video_ui(c.ui);
            }
        }
        // the button is up but no release came (let go outside the window, capture lost, Windows moving the mini
        // player): the press is over; a hold ends (1.x asks Windows the same way, Hold.cs)
        if (self.vid.press.is_some() || self.vid.hold_from.is_some()) && !self.test_pressed() && !Self::left_down() {
            let held = self.vid.press.map(|p| p.4).unwrap_or(false);
            self.vid.press = None;
            self.vid.mini_drag = None;
            self.win_drag_end();
            if held || self.vid.hold_from.is_some() {
                self.hold_end(c);
            }
        }
        // hold for 2x: 0.3 s still on a playing video
        if let Some((t0, _, _, _, held)) = self.vid.press {
            if !held && anim::clock() - t0 >= 0.3 {
                let mut playing = self.vid.player.as_ref().map(|p| p.playing()).unwrap_or(false);
                // (held on a paused video: it starts, at 2x while held, and plays on after)
                if !playing && !util::flag("--press-play-old") && self.s.mouse.iter().any(|(b, a)| b == "click" && a == "play") {
                    self.toggle_play(c);
                    playing = self.vid.player.as_ref().map(|p| p.playing()).unwrap_or(false);
                    self.feel.win_drag_off();
                }
                if playing {
                    self.vid.hold_from = Some(self.vid.speed);
                    fvhealth::count(fvhealth::Fun::Hold2x);
                    if let Some(x) = self.vid.press.as_mut() {
                        x.4 = true;
                    }
                    // just "2x", like 1.32.1 and YouTube (round 3, 6 Dec 2026: "2x while you hold" was too long), in
                    // its own pill the edit mode moves (`sync_hold_pill`); the mini player has none: a toast there
                    if self.ch.hold_pill.is_none() && self.vid.mini {
                        c.ui.toast("2x", '\u{F1A4}');
                    }
                    if (self.vid.speed - 2.0).abs() > 0.01 {
                        self.vid.quiet_speed = true;
                        self.set_speed(c, 2.0);
                        self.vid.quiet_speed = false;
                    }
                }
            }
        }
        if (self.vid.level - self.vid.level_to).abs() > 1e-4 {
            let now = anim::clock();
            let dt = (now - self.vid.level_at).clamp(0.0, 0.1) as f32;
            self.vid.level_at = now;
            let (a, b) = (20.0 * self.vid.level.max(1e-4).log10(), 20.0 * self.vid.level_to.max(1e-4).log10());
            let step = 3.0 * dt;
            let db = if (b - a).abs() <= step { b } else { a + step * (b - a).signum() };
            self.vid.level = 10f32.powf(db / 20.0);
            if (db - b).abs() < 1e-3 {
                self.vid.level = self.vid.level_to;
            }
            self.apply_sound();
        }
        self.glass_tick(c);
        let pops = self.pop_tick(c.ui);
        self.stats_tick(c.ui);
        let playing = self.vid.player.as_ref().map(|p| p.playing()).unwrap_or(false);
        self.video_update(c.ui, false);
        // (also while a key waits for the player, and while the hold's "2x" pill shows: it hides on a tick after the
        // hold ends, also when the video paused or ended meanwhile; review, 19 Dec)
        let pill = self.ch.hold_pill.is_some_and(|p| c.ui.alive(p) && c.ui.n(p).shown);
        self.feel_ticks() || self.ed.wish.is_some() || pill || pops || playing || self.vid.stats.is_some() || self.vid.scrub.is_some() || self.vid.press.is_some() || anim::clock() < self.vid.tick_until || (self.vid.level - self.vid.level_to).abs() > 1e-4
    }

    /// The time bar was moved by the user: scrub (the picture follows, the sound waits until it is let go).
    pub(super) fn video_seek_value(&mut self, c: &mut Ctx, v: f32) {
        self.vid.tick_until = anim::clock() + 0.8;
        let d = self.vid.player.as_ref().map(|p| p.duration()).unwrap_or(0.0);
        // (by the mouse: a chapter's start takes the pointer within 4 px of its mark)
        let v = match self.ch.vseek.filter(|&s| c.ui.captured == Some(s)).and_then(|s| self.seek_time(c.ui, s, c.ui.mouse.0)) {
            Some(t) if d > 0.0 => (t / d * 1000.0) as f32,
            _ => v,
        };
        if d > 0.0 {
            self.ab_leave_outside(c.ui, v as f64 / 1000.0 * d);
        }
        let Some(p) = self.vid.player.as_ref() else { return };
        if self.vid.scrub.is_none() {
            let was = p.playing();
            self.feel.scrub_from = Some(p.position());
            self.vid.scrub = Some(was);
            if was {
                p.set_playing(false);
            }
        }
        let d = p.duration();
        if d > 0.0 {
            p.seek(v as f64 / 1000.0 * d);
        }
        if self.vid.scrub != Some(true) {
            self.vid.place_due = Some(anim::now() + 1.5);
        }
    }

    /// WM_APP_VIDEO: 1 = the first picture is ready, 2 = it failed, 3 = the end.
    pub(super) fn video_msg(&mut self, c: &mut Ctx, what: usize) {
        match what {
            1 => {
                c.ui.base_dirty = true;
                self.apply_loop();
                self.chapter_marks(c.ui);
                self.video_update(c.ui, true);
                self.sync_video_ui(c.ui);
            }
            2 => {
                let why = self.vid.player.as_ref().and_then(|p| p.error()).unwrap_or_default();
                util::log(&format!("player failed: {why}"));
                // (a film that breaks off half-way, a stick pulled out: it goes on there next time: second code review, H1. Never
                // forgets a place: one that can't be opened is at 0)
                if self.vid.player.as_ref().is_some_and(|p| p.position() > 1.0 && p.position() < p.duration() - 5.0) {
                    self.remember_place();
                }
                // 1.x: a card with the reason and "Open with another app" (until 30 Nov 2026: a 3 s toast with
                // Windows' own words, and a play button that went on showing Pause). The player goes; the file
                // stays "the video's file", so nothing makes a new player for it over and over.
                if let Some(p) = self.vid.player.take() {
                    // (what it played still counts; the stopwatch must not run on into the next file: review 12 Dec)
                    self.health_played(&p);
                    c.ui.video_live = None;
                    p.retire();
                    c.ui.base_dirty = true;
                }
                if let Some(f) = self.vid.file.clone() {
                    // (the poster may have failed first with a plain card: the player's reason is the better one)
                    let better = why.contains(crate::mf::NEEDS_MPEG2) && !self.t_failed_mpeg2();
                    if (self.failed_card.is_none() || better) && self.cur.as_ref() == Some(&f) {
                        self.show_failed(c, &f, &why);
                    }
                }
                self.sync_video_ui(c.ui);
            }
            7 => {
                // the sources are known: a chosen one (only game / only mic) is heard now
                let t = self.chosen_tracks();
                if t.is_some() {
                    if let Some(p) = &self.vid.player {
                        p.set_tracks(t);
                    }
                }
                self.sync_video_ui(c.ui);
            }
            5 => {
                if let Some(m) = self.vid.file.as_ref().and_then(|f| crate::loudness::known(f)) {
                    self.vid.level_to = crate::loudness::gain_of(&m);
                    self.vid.level_at = anim::clock();
                }
            }
            3 => {
                self.sync_video_ui(c.ui);
                if let Some(f) = self.vid.resume_file.clone() {
                    crate::positions::set(&f, None);
                }
                if self.slide_rests() {
                    // (minimized: the show goes on when the window is back)
                } else if self.s.play_next || self.slide.is_some() {
                    if c.ui.open_menu.is_some() { self.step_due = Some(anim::now() + 0.3) } else { self.step(c, 1) }
                } else {
                    self.show_bars(c.ui, true);
                }
            }
            super::captions::MSG_SUBS_FOUND => {
                self.subs_found(c.ui);
                self.english_inside_done(c);
            }
            super::captions::MSG_CAP_EVENT => self.cap_events(c),
            super::words_ui::MSG_WORDS => self.words_msg(c),
            _ => {}
        }
    }
}

/// Width of a speed button: room for the widest speed ("0.25×", "1.75×") in the button's font, never cut with "...".
/// (Button labels get 24 DIPs of padding, paint.rs.)
pub fn speed_w(ui: &mut Ui) -> f32 {
    let st = ui.theme.body;
    let w = SPEEDS.iter().map(|s| ui.text.layout(&speed_label(*s), st, f32::INFINITY).w).fold(0.0f32, f32::max);
    (w + 24.0 + 4.0).ceil()
}

pub fn speed_label(s: f64) -> String {
    fvlang::fmt::speed(s)
}

#[allow(dead_code)]
pub const MSG: u32 = WM_APP_VIDEO;

// ------------------------------------------------------------------ tests
impl Viewer {
    pub fn t_player(&self) -> Option<&Player> {
        self.vid.player.as_ref()
    }
    pub fn t_skip_wheel(&mut self, c: &mut Ctx, back: bool, notches: f32) {
        self.skip_acc = (0.0, 0.0);
        self.skip_wheel(c, back, notches)
    }
    pub fn t_toggle_mini(&mut self, c: &mut Ctx) {
        self.toggle_mini(c)
    }
    pub fn t_mini_now(&self) -> bool {
        self.vid.mini
    }
    pub fn t_toggle_play(&mut self, c: &mut Ctx) {
        self.toggle_play(c)
    }
    pub fn t_seek(&mut self, t: f64) {
        self.vid.tick_until = anim::clock() + 0.8;
        if let Some(p) = &self.vid.player {
            p.seek(t);
        }
    }
    pub fn t_speed(&mut self, c: &mut Ctx, s: f64) {
        self.set_speed(c, s)
    }
    /// The play button in the middle: its box and whether it is shown.
    pub fn t_mid_play(&self, ui: &Ui) -> Option<(crate::util::Rect, bool)> {
        self.ch.mid_play.filter(|&b| ui.alive(b)).map(|b| (ui.n(b).rect, ui.n(b).shown))
    }
    pub fn t_bars_shown(&self) -> bool {
        self.bars_shown
    }
    pub fn t_copy_frame(&mut self, c: &mut Ctx) {
        self.copy_frame(c);
    }
    pub fn t_title(&self) -> Id {
        self.ch.title
    }
    pub fn t_gain(&self) -> f32 {
        self.gain()
    }
    pub fn t_hwnd(&self) -> isize {
        self.hwnd
    }
    /// The Repeat setting (loop=).
    pub fn t_repeat_on(&self) -> bool {
        self.s.repeat
    }
    /// The time bar (the video bar's slider, or the edge line's): its box in the window (DIPs).
    pub fn t_seek_rect(&self, ui: &Ui) -> Option<crate::util::Rect> {
        self.ch.vseek.filter(|&i| ui.alive(i) && ui.n(i).shown).map(|i| ui.n(i).rect)
    }
    pub fn t_seek_id(&self) -> Option<Id> {
        self.ch.vseek
    }
    pub fn t_seek_dragging(&self, ui: &Ui) -> bool {
        self.ch.vseek.filter(|&i| ui.alive(i)).map(|i| matches!(ui.n(i).kind, Kind::Slider { drag: true, .. })).unwrap_or(false)
    }
    pub fn t_video_key(&mut self, c: &mut Ctx, vk: u16, shift: bool) -> bool {
        self.video_key(c, vk, shift, false)
    }
}
impl Viewer {
    pub fn t_repeat(&mut self, c: &mut Ctx, on: bool) {
        if self.s.repeat != on {
            self.toggle_repeat(c);
        }
    }
}

impl Viewer {
    /// A song on screen: its cover (or a music note), title and artist in a card in the middle; the stage stays empty.
    pub(super) fn music_card(&mut self, ui: &mut Ui, p: Option<(&Path, u32, bool)>) {
        if let Some(c) = self.vid.card.take() {
            if ui.alive(c) {
                ui.remove(c);
            }
        }
        let Some((p, id, cover)) = p else { return };
        // (a small window, the mini player: the card is made to fit and sits in the middle; it started above the
        // window's top edge there)
        let small = self.vid.mini || ui.h < 430.0;
        let card = ui.add(ui.root, Kind::Panel { fill: Fill::None, radius: 0.0, edge: false, shadow: false }, Style::col().gap(if small { 6.0 } else { 10.0 }).align(Align::Center).abs(Align::Center, Align::Center, 0.0, if small { 0.0 } else { -50.0 }));
        ui.set_name(card, fvlang::t("video.song"), "");
        // under the bars (it comes before them in the tree)
        {
            let kids = &mut ui.nm(ui.root).children;
            if let Some(pos) = kids.iter().position(|&k| k == card) {
                kids.remove(pos);
                kids.insert(1.min(kids.len()), card);
            }
        }
        ui.make_layer(card, 40.0);
        let side = if small { (ui.h - 104.0).min(ui.w - 40.0).clamp(40.0, 320.0) } else { ((ui.h - 300.0).min(ui.w - 80.0)).clamp(120.0, 320.0) };
        if cover {
            let s = self.slots.get(p).map(|s| (s.w as f32, s.full)).unwrap_or((1.0, (1, 1)));
            let img = ui.add(card, Kind::Image { id, w: s.1 .0.max(1) as f32, h: s.1 .1.max(1) as f32, opacity: Anim::new(1.0), zoom: Anim::new(1.0), px: Anim::new(0.0), py: Anim::new(0.0), rot: Anim::new(0.0), max_fit: f32::INFINITY }, Style::leaf().w(Size::Px(side)).h(Size::Px(side)));
            ui.set_name(img, fvlang::t("video.cover"), "");
            ui.cover_img = Some(img);
        } else {
            let holder = ui.add(card, Kind::Panel { fill: Fill::Placeholder, radius: 28.0, edge: false, shadow: true }, Style::stack().w(Size::Px(side)).h(Size::Px(side)).align(Align::Center));
            let note = ui.add(holder, Kind::Button { label: "\u{1}".into(), icon: Some('\u{EC4F}'), look: BtnLook::Subtle, toggle: None, on: Anim::new(0.0) }, Style::leaf().w(Size::Px(side * 0.5)).h(Size::Px(side * 0.5)).abs(Align::Center, Align::Center, 0.0, 0.0));
            ui.nm(note).enabled = false;
            ui.set_name(note, fvlang::t("video.noCover"), "");
        }
        let (title, artist) = crate::shell::music_tags(p);
        let title = if title.is_empty() { files::name(p) } else { title };
        let t = ui.add(card, Kind::Label { text: title, role: TextRole::Subtitle, wrap: false }, Style::leaf().max_w(ui.w - 80.0));
        let _ = t;
        if !artist.is_empty() {
            ui.add(card, Kind::Label { text: artist, role: TextRole::Secondary, wrap: false }, Style::leaf().max_w(ui.w - 80.0));
        }
        self.vid.card = Some(card);
        self.music_card_fit(ui);
    }

    /// The song card fits the window's room between the top bar and the floating control bar, cover, title and
    /// artist all readable, and again after every resize (it kept the size it was made at: in a 400 x 300 window
    /// the cover ran under the bar and the title was hidden; agent round pass 2, 19 Dec 2026). `--song-fit-old` =
    /// before. The big window's look (cover up to 320, a little above the middle) is kept wherever it fits.
    pub(super) fn music_card_fit(&mut self, ui: &mut Ui) {
        if util::flag("--song-fit-old") || self.vid.mini {
            return;
        }
        let Some(card) = self.vid.card.filter(|&c| ui.alive(c)) else { return };
        let kids = ui.n(card).children.clone();
        if kids.len() < 2 {
            return;
        }
        let small = ui.h < 430.0;
        let gap = if small { 6.0 } else { 10.0 };
        // the title (and artist) under the cover
        let words = gap + 24.0 + if kids.len() > 2 { gap + 20.0 } else { 0.0 };
        // the room: under the top bar, over the floating control bar (it sits 102 above the bottom)
        let (top, bottom) = (56.0, ui.h - 112.0);
        let (side, dy) = if small {
            ((bottom - top - words).min(ui.w - 80.0).clamp(40.0, 320.0), (top + bottom) / 2.0 - ui.h / 2.0)
        } else {
            (((ui.h - 300.0).min(ui.w - 80.0)).clamp(120.0, 320.0), -50.0)
        };
        let cover = kids[0];
        ui.nm(cover).style.w = Size::Px(side);
        ui.nm(cover).style.h = Size::Px(side);
        if let Some(&note) = ui.n(cover).children.first() {
            ui.nm(note).style.w = Size::Px(side * 0.5);
            ui.nm(note).style.h = Size::Px(side * 0.5);
        }
        for &k in &kids[1..] {
            ui.nm(k).style.max_w = ui.w - 80.0;
        }
        ui.nm(card).style.gap = gap;
        if let Some(a) = ui.nm(card).style.abs.as_mut() {
            a.y = dy;
        }
        ui.layout_dirty = true;
    }

    /// Tests: does the song card fit (cover under the top bar, the title over the control bar and inside the
    /// window, the cover at least 40 big)? None: no song card.
    pub fn t_song_fits(&self, ui: &Ui) -> Option<bool> {
        let card = self.vid.card.filter(|&c| ui.alive(c))?;
        let kids = &ui.n(card).children;
        let (cover, title) = (ui.n(*kids.first()?).rect, ui.n(*kids.last()?).rect);
        let bar_top = self.ch.vbar.filter(|&b| ui.alive(b)).map(|b| ui.n(b).rect.y).unwrap_or(ui.h);
        Some(cover.y >= 47.0 && title.b() <= bar_top + 0.5 && cover.w >= 40.0 && title.x >= 0.0 && title.r() <= ui.w)
    }
}

impl Viewer {
    pub(super) fn set_mouse(&mut self, button: &str, action: &str) {
        match self.s.mouse.iter_mut().find(|(b, _)| b == button) {
            Some(m) => m.1 = action.to_string(),
            None => self.s.mouse.push((button.to_string(), action.to_string())),
        }
    }
}

impl Viewer {
    /// Taskbar messages: the button exists (add ours), one of ours was clicked. Some = handled.
    pub(super) fn taskbar_msg(&mut self, c: &mut Ctx, msg: u32, wp: WPARAM) -> Option<LRESULT> {
        if msg == crate::taskbar::created_msg() && msg != 0 {
            if self.vid.tb.is_none() {
                self.vid.tb = crate::taskbar::Buttons::new();
            }
            let playing = self.vid.player.as_ref().map(|p| p.playing()).unwrap_or(false);
            let (av, several, hwnd) = (self.is_av(), self.files.len() > 1, HWND(self.hwnd as _));
            if let Some(tb) = self.vid.tb.as_mut() {
                tb.update(hwnd, av, playing, several, true);
            }
            return Some(LRESULT(0));
        }
        if msg == WM_COMMAND && ((wp.0 >> 16) & 0xffff) as u32 == windows::Win32::UI::Shell::THBN_CLICKED {
            match (wp.0 & 0xffff) as u32 {
                crate::taskbar::ID_PREV => self.media_key(c, 4),
                crate::taskbar::ID_NEXT => self.media_key(c, 3),
                crate::taskbar::ID_PLAY if self.practice_open() => self.prac_play(c),
                crate::taskbar::ID_PLAY => self.toggle_play(c),
                _ => {}
            }
            self.sync_video_ui(c.ui);
            return Some(LRESULT(0));
        }
        None
    }
}

/// The mini player's shorter side is never under this (pixels).
const MINI_MIN_SHORT: f32 = 90.0;
/// Seconds after the last switch before the mini player takes the new file's shape (wheel notches of a fast scroll
/// come 30-150 ms apart).
const MINI_SETTLE: f64 = 0.22;

impl Viewer {
    /// The picture's shape as shown (width / height), 16:9 when there is none.
    fn shown_aspect(&self, ui: &Ui) -> f32 {
        if let Kind::Image { w, h, rot, .. } = &ui.n(self.stage).kind {
            if *w > 0.0 && *h > 0.0 {
                let odd = ((rot.target() / 90.0).round() as i32).rem_euclid(2) == 1;
                return if odd { h / w } else { w / h };
            }
        }
        16.0 / 9.0
    }

    /// The shape of the picture on screen (width / height, turned as shown); None = nothing with a shape (a song,
    /// a file that failed, no file).
    pub(super) fn shown_shape(&self, ui: &Ui) -> Option<f32> {
        if let Kind::Image { w, h, rot, .. } = &ui.n(self.stage).kind {
            if *w > 0.0 && *h > 0.0 {
                let odd = ((rot.target() / 90.0).round() as i32).rem_euclid(2) == 1;
                return Some(if odd { h / w } else { w / h });
            }
        }
        None
    }

    /// The mini player takes the shape of the file on screen (1.x: FitMiniWindow; "reshapes on the next file or
    /// rotation"): its longest side stays what it was (the size the user gave it), the corner nearest the screen's
    /// edge stays where it is and the window grows away from it, and it stays inside the screen's work area.
    /// Nothing happens for a file without a shape (a song, a broken file): the window stays as it is.
    /// Until 30 Nov 2026 the shape was only set on entering: every other file sat between bars.
    pub(super) fn mini_fit(&mut self, c: &mut Ctx) {
        self.vid.mini_due = None;
        if !self.vid.mini {
            return;
        }
        let Some(a) = self.shown_shape(c.ui) else { return };
        // (any shape: a panorama is 8 to 1; a limit of 5 gave it bars)
        let a = a.clamp(0.04, 25.0);
        if (a - self.vid.mini_aspect).abs() < 0.0015 * a.max(1.0) {
            return;
        }
        let hwnd = HWND(self.hwnd as _);
        let mut r = RECT::default();
        unsafe {
            let _ = GetWindowRect(hwnd, &mut r);
        }
        if r.right <= r.left || r.bottom <= r.top {
            return;
        }
        let (bw, bh) = crate::window::border_size(hwnd);
        // the picture: the window's inside (the invisible resize borders are around it, see `mini_mode`), or its box
        // in the square window
        let b = mini_box(self.hwnd, c.ui.view_px);
        let (il, it, iw, ih) = (b.left, b.top, b.right - b.left, b.bottom - b.top);
        let wa = work_area(&b);
        let long = if self.vid.mini_long > 1.0 { self.vid.mini_long } else { iw.max(ih) as f32 };
        let (mut nw, mut nh) = if a >= 1.0 { (long, long / a) } else { (long * a, long) };
        // never smaller than the window may be (a very wide picture in a small mini player would get bars again),
        // never bigger than the screen
        let k = (MINI_MIN_SHORT / nw.min(nh)).max(1.0);
        nw *= k;
        nh *= k;
        let fit = (((wa.right - wa.left) as f32) / nw).min(((wa.bottom - wa.top) as f32) / nh).min(1.0);
        let (nw, nh) = ((nw * fit).round() as i32, (nh * fit).round() as i32);
        // the corner nearest the screen's edge stays (its home), the window grows away from it
        let home = *self.vid.mini_home.get_or_insert_with(|| {
            let right = il + iw / 2 > (wa.left + wa.right) / 2;
            let bottom = it + ih / 2 > (wa.top + wa.bottom) / 2;
            (right, bottom, if right { il + iw } else { il }, if bottom { it + ih } else { it })
        });
        let (right, bottom, hx, hy) = home;
        let x = if right { hx - nw } else { hx };
        let y = if bottom { hy - nh } else { hy };
        // the window never slides out from under the pointer: a wheel turned right after the reshape would go to the
        // app behind it (30 Nov 2026: the user's chat scrolled while they went through videos in the mini player)
        let (mut x, mut y) = (x, y);
        unsafe {
            let mut pt = POINT::default();
            if GetCursorPos(&mut pt).is_ok() && pt.x >= il && pt.x < il + iw && pt.y >= it && pt.y < it + ih {
                let under = WindowFromPoint(pt);
                if under == hwnd || GetAncestor(under, GA_ROOT) == hwnd {
                    let m = (24.0 * c.ui.scale).min(nw as f32 / 3.0).min(nh as f32 / 3.0) as i32;
                    x = x.clamp_ok(pt.x - nw + m, pt.x - m);
                    y = y.clamp_ok(pt.y - nh + m, pt.y - m);
                }
            }
        }
        let x = x.clamp(wa.left, (wa.right - nw).max(wa.left));
        let y = y.clamp(wa.top, (wa.bottom - nh).max(wa.top));
        self.vid.mini_aspect = nw as f32 / nh.max(1) as f32;
        if c.ui.view_px.is_some() {
            // the square window: the new box is drawn in the same frame as the new picture (nothing waits); a box the
            // square can't hold (a panorama made taller than the square, a screen edge) moves the square under the cover
            let p = RECT { left: x, top: y, right: x + nw, bottom: y + nh };
            let old = c.ui.view_px;
            if p.left >= r.left && p.top >= r.top && p.right <= r.right && p.bottom <= r.bottom {
                self.mini_view(c, (p.left - r.left, p.top - r.top, nw, nh));
                let n = view_rect(c.ui.view_px);
                c.acts.push(Act::Call(Box::new(move |h| crate::window::mini_region(h, n, false))));
            } else {
                let sq = mini_square_for(p, long.round() as i32, home, wa);
                self.mini_view(c, (p.left - sq.left, p.top - sq.top, nw, nh));
                let (o, n) = (view_rect(old), view_rect(c.ui.view_px));
                util::log(&format!("mini player: the square moves for this shape ({}x{})", sq.right - sq.left, sq.bottom - sq.top));
                c.acts.push(Act::Call(Box::new(move |h| crate::window::reshape_mini(h, sq, o, n))));
            }
            return;
        }
        c.acts.push(Act::Reshape(RECT { left: x - bw / 2, top: y, right: x - bw / 2 + nw + bw, bottom: y + nh + bh }));
    }

    /// The mini player's picture becomes this box in its square window (client pixels), at once: the next frame
    /// draws it there.
    fn mini_view(&mut self, c: &mut Ctx, v: (i32, i32, i32, i32)) {
        if c.ui.view_px == Some(v) {
            return;
        }
        c.ui.view_px = Some(v);
        let s = c.ui.scale;
        c.ui.apply_view(s);
        crate::window::App::resized(self, c);
    }

    /// The square window again around the picture's box `p` (screen pixels) after the user moved or sized it: its
    /// corner is where the picture is now. Nothing happens if the square is already right.
    fn mini_square_again(&mut self, c: &mut Ctx, p: RECT) {
        let hwnd = HWND(self.hwnd as _);
        let mut wr = RECT::default();
        unsafe {
            let _ = GetWindowRect(hwnd, &mut wr);
        }
        // (let go on a screen with another scale while the window still counted for the first one, or the other way
        // round: the size it has there)
        let on = crate::screens::of_rect(&p);
        let k = crate::screens::drawn(&on) / c.ui.scale;
        let p = if (k - 1.0).abs() > 0.01 {
            self.vid.mini_long *= k;
            let (w, h) = (((p.right - p.left) as f32 * k).round() as i32, ((p.bottom - p.top) as f32 * k).round() as i32);
            let (x, y) = crate::window::keep_inside(((p.left + p.right - w) / 2, (p.top + p.bottom - h) / 2, w, h), on.work);
            RECT { left: x, top: y, right: x + w, bottom: y + h }
        } else {
            p
        };
        let wa = on.work;
        let home = home_of(&p, &wa);
        self.vid.mini_home = Some(home);
        let long = if self.vid.mini_long > 1.0 { self.vid.mini_long.round() as i32 } else { (p.right - p.left).max(p.bottom - p.top) };
        let sq = mini_square_for(p, long, home, wa);
        let v = (p.left - sq.left, p.top - sq.top, p.right - p.left, p.bottom - p.top);
        if sq == wr && c.ui.view_px == Some(v) {
            return;
        }
        let old = view_rect(c.ui.view_px);
        c.ui.view_px = Some(v);
        c.ui.apply_view(crate::screens::drawn(&on));
        crate::window::App::resized(self, c);
        let n = view_rect(c.ui.view_px);
        c.acts.push(Act::Call(Box::new(move |h| crate::window::reshape_mini(h, sq, old, n))));
    }

    /// The window that is exactly the picture (Windows 11), let go or put at `p` (screen pixels): on a screen with
    /// another scale than it is drawn for it gets that one's size.
    fn mini_put(&mut self, c: &mut Ctx, p: RECT) {
        let on = crate::screens::of_rect(&p);
        let k = crate::screens::drawn(&on) / c.ui.scale;
        let same = (k - 1.0).abs() <= 0.01;
        if same && p == mini_box(self.hwnd, None) {
            return;
        }
        let p = if same {
            p
        } else {
            self.vid.mini_long *= k;
            let (w, h) = (((p.right - p.left) as f32 * k).round() as i32, ((p.bottom - p.top) as f32 * k).round() as i32);
            let (x, y) = crate::window::keep_inside(((p.left + p.right - w) / 2, (p.top + p.bottom - h) / 2, w, h), on.work);
            RECT { left: x, top: y, right: x + w, bottom: y + h }
        };
        c.acts.push(Act::Shape(Box::new(move |h| {
            crate::window::placing(|| unsafe {
                let _ = SetWindowPos(h, None, p.left, p.top, p.right - p.left, p.bottom - p.top, SWP_NOZORDER | SWP_NOACTIVATE);
            })
        })));
        c.acts.push(Act::Rescale);
    }

    /// A new file came on screen in the mini player: its picture shows at once in the shape the window has, and the
    /// window takes the file's shape once switching stops (`MINI_SETTLE` after the last switch). A reshape takes ~7
    /// screen refreshes (`reshape_covered`); done on every switch it made fast switching late (30 Nov 2026, the
    /// user). The same shape: nothing to do at all.
    pub(super) fn mini_fit_soon(&mut self, c: &mut Ctx) {
        if !self.vid.mini {
            return;
        }
        let same = self.shown_shape(c.ui).map(|a| (a.clamp(0.04, 25.0) - self.vid.mini_aspect).abs() < 0.0015 * a.max(1.0)).unwrap_or(true);
        if same {
            self.vid.mini_due = None;
        } else if c.ui.view_px.is_some() {
            // the square window: drawn in the same frame as the new picture (13 Dec 2026), no wait
            self.mini_fit(c);
        } else if self.test.is_some() && !crate::util::flag("--mini-settle") {
            // (the tests check the shape after every switch; `--mini-settle` tests the wait)
            self.mini_fit(c);
        } else {
            self.vid.mini_due = Some(anim::now() + MINI_SETTLE);
        }
    }

    /// Mini player (Ctrl+M, the mini button): the same window, small, always on top, shaped like the picture.
    pub(super) fn toggle_mini(&mut self, c: &mut Ctx) {
        // never while trimming or cropping (the user, 5 Dec 2026: the mini player took the trim bar along, and back in
        // the window the controls lay over it)
        if self.trimming() || self.ed.crop.is_some() {
            util::log("mini player: not while trimming / cropping");
            return;
        }
        if !self.vid.mini {
            // (the screen it opens on, which needn't be the window's: its size goes with that one's scale)
            let on = self.mini_screen();
            let s = crate::screens::drawn(&on);
            // (1.x: not for a song, a file that failed, or nothing)
            if self.shown_shape(c.ui).is_none() {
                if self.shown.is_some() {
                    c.ui.toast(fvlang::t("video.miniOnly"), I_INFO);
                }
                return;
            }
            if self.fullscreen {
                self.fullscreen = false;
                c.ui.full = false;
                c.acts.push(Act::FullScreen(false));
            }
            let a = self.shown_aspect(c.ui).clamp(0.04, 25.0);
            let long = self.s.mini_long as f32 * s;
            self.vid.mini_long = long;
            let (w, h) = if a >= 1.0 { (long, long / a) } else { (long * a, long) };
            // (a very wide or very tall picture: its shorter side is not left too thin to see)
            let k = (MINI_MIN_SHORT / w.min(h)).max(1.0);
            let (mut w, mut h) = (w * k, h * k);
            // 2.0.0 (final check): never bigger than the screen it is on (a size remembered from a bigger screen, or
            // typed into settings.ini, gave a mini player larger than the screen. `--mini-fit-old` = before)
            if !util::flag("--mini-fit-old") {
                let wa = on.work;
                let (aw, ah) = ((wa.right - wa.left) as f32, (wa.bottom - wa.top) as f32);
                if aw > 100.0 && ah > 100.0 {
                    let f = (aw / w).min(ah / h).min(1.0);
                    w *= f;
                    h *= f;
                    self.vid.mini_long *= f;
                }
            }
            let (w, h) = (w.round() as i32, h.round() as i32);
            self.vid.mini_aspect = w as f32 / h.max(1) as f32;
            let (x, y) = match (self.s.mini_left, self.s.mini_top) {
                (Some(l), Some(t)) => ((l as f32 * s) as i32, (t as f32 * s) as i32),
                _ => (on.work.right - w - (24.0 * s) as i32, on.work.bottom - h - (24.0 * s) as i32),
            };
            // (a remembered place on a screen that is gone, or half outside one: onto the nearest screen)
            let (x, y) = crate::window::keep_inside((x, y, w, h), on.work);
            self.vid.mini = true;
            fvhealth::count(fvhealth::Fun::MiniPlayer);
            self.fade_through(c);
            self.vid.mini_home = None;
            self.toggle_info(c.ui, false);
            self.build_chrome(c.ui);
            let r = RECT { left: x, top: y, right: x + w, bottom: y + h };
            if mini_square() {
                // the square window around the picture, anchored at the picture's corner nearest the screen's edge
                let wa = on.work;
                let home = home_of(&r, &wa);
                self.vid.mini_home = Some(home);
                let sq = mini_square_for(r, (long.round() as i32).max(w).max(h), home, wa);
                c.ui.view_px = Some((x - sq.left, y - sq.top, w, h));
                c.ui.apply_view(s);
                let n = view_rect(c.ui.view_px);
                util::log(&format!("mini player: square window {}x{}, picture {w}x{h} at {},{}", sq.right - sq.left, sq.bottom - sq.top, x - sq.left, y - sq.top));
                c.acts.push(Act::Shape(Box::new(move |h| {
                    crate::window::mini_glass(h, true);
                    crate::window::mini_region(h, n, true);
                    crate::window::mini_mode(h, true, Some(sq), true);
                })));
            } else {
                c.acts.push(Act::Shape(Box::new(move |h| crate::window::mini_mode(h, true, Some(r), true))));
            }
        } else {
            // remember where and how big it was: the picture (the inside, or its box in the square window), not the
            // window (saving the window grew the mini player by the borders every time)
            let r = mini_box(self.hwnd, c.ui.view_px);
            let square = c.ui.view_px.take().is_some();
            if r.right > r.left {
                self.mini_keep(r);
                self.save();
            }
            self.vid.mini = false;
            self.fade_through(c);
            self.vid.mini_home = None;
            self.build_chrome(c.ui);
            let pinned = self.s.pinned;
            if square {
                let s = c.ui.scale;
                c.ui.apply_view(s);
                c.acts.push(Act::Shape(Box::new(move |h| {
                    // (the square's empty part is clear glass until the window is the normal window again: Windows'
                    // blur there would show for a frame)
                    crate::window::mini_region(h, None, true);
                    crate::window::mini_mode(h, false, None, pinned);
                    crate::window::mini_glass(h, false);
                })));
            } else {
                c.acts.push(Act::Shape(Box::new(move |h| crate::window::mini_mode(h, false, None, pinned))));
            }
        }
    }

    /// Tests: what of the window is seen (screen pixels; the mini player: its picture), and the shown file's shape.
    pub fn t_mini_box(&self, ui: &Ui) -> RECT {
        if self.vid.mini {
            return mini_box(self.hwnd, ui.view_px);
        }
        let h = HWND(self.hwnd as _);
        let (mut r, mut o) = (RECT::default(), POINT::default());
        unsafe {
            let _ = GetClientRect(h, &mut r);
            let _ = windows::Win32::Graphics::Gdi::ClientToScreen(h, &mut o);
        }
        RECT { left: o.x, top: o.y, right: o.x + r.right, bottom: o.y + r.bottom }
    }
    pub fn t_shape(&self, ui: &Ui) -> f32 {
        self.shown_aspect(ui)
    }
    /// Tests: how far the mini player's picture is from the work area's edges (left, top, right, bottom).
    pub fn t_mini_at(&self, ui: &Ui) -> String {
        let b = mini_box(self.hwnd, ui.view_px);
        let wa = work_area(&b);
        format!("edges={},{},{},{}", b.left - wa.left, b.top - wa.top, wa.right - b.right, wa.bottom - b.bottom)
    }
    /// Tests: Windows' own move of the window as its messages come, `n` steps of 8 ms by (dx, dy), and let go.
    pub fn t_move_window(&self, dx: i32, dy: i32, n: i32) {
        let hwnd = self.hwnd as isize;
        std::thread::spawn(move || unsafe {
            let h = HWND(hwnd as _);
            let mut r = RECT::default();
            SendMessageW(h, WM_ENTERSIZEMOVE, None, None);
            for _ in 0..n {
                std::thread::sleep(std::time::Duration::from_millis(8));
                let _ = GetWindowRect(h, &mut r);
                r = RECT { left: r.left + dx, top: r.top + dy, right: r.right + dx, bottom: r.bottom + dy };
                SendMessageW(h, WM_MOVING, None, Some(LPARAM(&r as *const _ as isize)));
                let _ = SetWindowPos(h, None, r.left, r.top, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
            }
            SendMessageW(h, WM_EXITSIZEMOVE, None, None);
        });
    }

    /// Tests: an edge (its hit code) dragged by (dx, dy) in ten steps, with the messages of Windows' own sizing loop.
    pub fn t_size_window(&self, edge: u32, dx: i32, dy: i32) {
        let hwnd = self.hwnd as isize;
        std::thread::spawn(move || unsafe {
            let h = HWND(hwnd as _);
            // (the press itself would start the real loop, which waits for a real mouse: the square window needs it, so
            // these steps are for the window that is the picture)
            SendMessageW(h, WM_ENTERSIZEMOVE, None, None);
            let mut from = RECT::default();
            let _ = GetWindowRect(h, &mut from);
            let (l, r) = (matches!(edge, HTLEFT | HTTOPLEFT | HTBOTTOMLEFT), matches!(edge, HTRIGHT | HTTOPRIGHT | HTBOTTOMRIGHT));
            let (t, b) = (matches!(edge, HTTOP | HTTOPLEFT | HTTOPRIGHT), matches!(edge, HTBOTTOM | HTBOTTOMLEFT | HTBOTTOMRIGHT));
            for i in 1..=10 {
                std::thread::sleep(std::time::Duration::from_millis(16));
                let (x, y) = (dx * i / 10, dy * i / 10);
                let mut q = from;
                if l { q.left += x }
                if r { q.right += x }
                if t { q.top += y }
                if b { q.bottom += y }
                SendMessageW(h, WM_SIZING, Some(WPARAM((edge - HTLEFT + 1) as usize)), Some(LPARAM(&mut q as *mut _ as isize)));
                let _ = SetWindowPos(h, None, q.left, q.top, q.right - q.left, q.bottom - q.top, SWP_NOZORDER | SWP_NOACTIVATE);
            }
            SendMessageW(h, WM_EXITSIZEMOVE, None, None);
        });
    }

    /// Mini player: edges resize keeping the shape; it may be small.
    pub(super) fn mini_msg(&mut self, c: &mut Ctx, msg: u32, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
        if !self.vid.mini {
            return None;
        }
        match msg {
            // dragged onto a screen with another scale: the square, the picture's box in it and the size it was given
            // go along (the window's box is the one Windows gives, so the picture stays under the pointer)
            WM_DPICHANGED => {
                let new = crate::window::forced_scale().unwrap_or((wp.0 & 0xffff) as f32 / 96.0);
                let k = new / c.ui.scale;
                if crate::window::own_place() || (k - 1.0).abs() < 0.01 {
                    return None;
                }
                self.vid.mini_long *= k;
                self.vid.mini_home = None;
                if let Some((x, y, w, h)) = c.ui.view_px {
                    let r = unsafe { *(lp.0 as *const RECT) };
                    let f = |v: i32| (v as f32 * k).round() as i32;
                    let old = view_rect(c.ui.view_px);
                    c.ui.view_px = Some((f(x), f(y), f(w), f(h)));
                    c.ui.apply_view(new);
                    crate::window::App::resized(self, c);
                    let n = view_rect(c.ui.view_px);
                    c.acts.push(Act::Call(Box::new(move |h| crate::window::reshape_mini(h, r, old, n))));
                    return Some(LRESULT(0));
                }
                None
            }
            // its screen is gone, or another size: onto the nearest one, whole
            crate::window::WM_APP_SCREENS => {
                let b = mini_box(self.hwnd, c.ui.view_px);
                if c.ui.view_px.is_some() {
                    let on = crate::screens::of_rect(&b);
                    let (w, h) = (b.right - b.left, b.bottom - b.top);
                    let (x, y) = crate::window::keep_inside((b.left, b.top, w, h), on.work);
                    self.vid.mini_home = None;
                    self.mini_square_again(c, RECT { left: x, top: y, right: x + w, bottom: y + h });
                } else if util::win11() {
                    let on = crate::screens::of_rect(&b);
                    let (w, h) = (b.right - b.left, b.bottom - b.top);
                    let (x, y) = crate::window::keep_inside((b.left, b.top, w, h), on.work);
                    self.vid.mini_home = None;
                    self.mini_put(c, RECT { left: x, top: y, right: x + w, bottom: y + h });
                }
                Some(LRESULT(0))
            }
            // an edge of the square window's picture is taken: for the drag, the window is the picture again (under
            // the cover: nothing changes on the screen); Windows then sizes it as before
            WM_NCLBUTTONDOWN if c.ui.view_px.is_some() && (HTLEFT..=HTBOTTOMRIGHT).contains(&(wp.0 as u32)) => {
                let b = mini_box(self.hwnd, c.ui.view_px);
                let old = view_rect(c.ui.view_px.take());
                let s = c.ui.scale;
                c.ui.apply_view(s);
                c.acts.push(Act::Call(Box::new(move |h| crate::window::reshape_mini(h, b, old, None))));
                None
            }
            // moved by the user: the square goes around the picture again, from the corner it is nearest now
            WM_EXITSIZEMOVE if c.ui.view_px.is_some() => {
                self.vid.mini_home = None;
                let b = mini_box(self.hwnd, c.ui.view_px);
                self.mini_square_again(c, b);
                None
            }
            // the user let go of an edge: this is the size they want
            WM_EXITSIZEMOVE => {
                let hwnd = HWND(self.hwnd as _);
                let mut r = RECT::default();
                unsafe {
                    let _ = GetWindowRect(hwnd, &mut r);
                }
                // the user put it here: its home corner is where it is now
                self.vid.mini_home = None;
                let (bw, bh) = crate::window::border_size(hwnd);
                let long = (r.right - r.left - bw).max(r.bottom - r.top - bh) as f32;
                // (Windows 11, only moved: a panorama's window is longer than the size the user gave it, and the next
                // file would have come that much bigger)
                let sized = std::mem::take(&mut self.vid.mini_sized) || !util::win11();
                if long > 1.0 && sized {
                    self.vid.mini_long = long;
                }
                // (sized as the picture alone: the square window around it again)
                if mini_square() {
                    let b = mini_box(self.hwnd, None);
                    self.mini_square_again(c, b);
                } else if util::win11() {
                    let b = mini_box(self.hwnd, None);
                    self.mini_put(c, b);
                }
                None
            }
            // (the square window: its size is the square's, not the picture's)
            WM_SIZING | WM_GETMINMAXINFO if c.ui.view_px.is_some() => None,
            WM_SIZING => {
                self.vid.mini_sized = true;
                let r = unsafe { &mut *(lp.0 as *mut RECT) };
                let a = self.vid.mini_aspect.max(0.1);
                // the inside keeps the picture's shape (the invisible resize borders come on top)
                let (bw, bh) = crate::window::border_size(HWND(self.hwnd as _));
                let (w, h) = (r.right - r.left - bw, r.bottom - r.top - bh);
                match wp.0 as u32 {
                    WMSZ_LEFT | WMSZ_RIGHT => r.bottom = r.top + (w as f32 / a).round() as i32 + bh,
                    WMSZ_TOP | WMSZ_BOTTOM => r.right = r.left + (h as f32 * a).round() as i32 + bw,
                    WMSZ_TOPLEFT | WMSZ_TOPRIGHT => r.top = r.bottom - (w as f32 / a).round() as i32 - bh,
                    _ => r.bottom = r.top + (w as f32 / a).round() as i32 + bh,
                }
                Some(LRESULT(1))
            }
            WM_GETMINMAXINFO => {
                // (as small as its shorter side may be, whatever its shape: 160 x 90 for every shape gave a tall or a
                // very wide picture bars again)
                let mi = lp.0 as *mut MINMAXINFO;
                let a = self.vid.mini_aspect.max(0.1);
                let (bw, bh) = crate::window::border_size(HWND(self.hwnd as _));
                // (by hand it may get smaller than it is made by itself)
                let m = MINI_MIN_SHORT * 0.45;
                let (w, h) = if a >= 1.0 { (m * a, m) } else { (m, m / a) };
                unsafe {
                    (*mi).ptMinTrackSize = POINT { x: w.round() as i32 + bw, y: h.round() as i32 + bh };
                }
                Some(LRESULT(0))
            }
            _ => None,
        }
    }
}

impl Viewer {
    /// Frosted glass over a playing video (Halo, Neutral): while the bars show, a small copy of the frame on screen is
    /// taken about 4 times a second (off the window's thread) and blurred, so the bars show the video under them, not
    /// its first picture.
    fn glass_tick(&mut self, c: &mut Ctx) {
        let now = anim::clock();
        let Some(sh) = c.ui.video_live.clone() else { return };
        // the compositor blurs the playing video live under the glass (gfx `VIDEO_GLASS`): no snapshots needed
        if crate::gfx::LIVE_GLASS.load(std::sync::atomic::Ordering::Relaxed) {
            return;
        }
        if c.ui.theme.glass == crate::theme::Glass::Solid || c.ui.theme.frost <= 0.002 || !self.bars_shown || self.vid.glass_busy || now < self.vid.glass_at {
            return;
        }
        let playing = self.vid.player.as_ref().map(|p| p.playing()).unwrap_or(false);
        if !playing && self.vid.glass_id.is_some() {
            return;
        }
        self.vid.glass_busy = true;
        self.vid.glass_at = now + 0.25;
        let tx = c.gfx.tx.clone();
        let hwnd = self.hwnd;
        let _ = std::thread::Builder::new().name("glass".into()).spawn(move || {
            unsafe {
                let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
            }
            let id = match crate::player::snapshot(&sh, (480, 480)) {
                Some(bmp) => {
                    let id = crate::gfx::new_image_id();
                    let src: Option<windows::Win32::Graphics::Imaging::IWICBitmapSource> = windows::core::Interface::cast(&bmp).ok();
                    match src {
                        Some(s) => {
                            let _ = tx.send(crate::gfx::Msg::Image { id, bmp: crate::util::SendPtr(s), blur: true });
                            id
                        }
                        None => 0,
                    }
                }
                None => 0,
            };
            unsafe {
                let _ = PostMessageW(Some(HWND(hwnd as _)), WM_APP_VIDEO, WPARAM(6), LPARAM(id as isize));
            }
        });
    }

    /// A glass snapshot arrived (6) or blurred copies are ready: the bars switch to it once it is blurred.
    pub(super) fn glass_msg(&mut self, c: &mut Ctx, msg: u32, wp: WPARAM, lp: LPARAM) {
        if msg == WM_APP_VIDEO && wp.0 == 6 {
            self.vid.glass_busy = false;
            let id = lp.0 as u32;
            if id == 0 {
                return;
            }
            if c.ui.video_live.is_none() {
                let _ = c.gfx.tx.send(crate::gfx::Msg::DropImage(id));
                return;
            }
            if let Some(old) = self.vid.glass_next.replace(id) {
                let _ = c.gfx.tx.send(crate::gfx::Msg::DropImage(old));
            }
        } else if msg == crate::gfx::WM_APP_BLURRED {
            if let Some(id) = self.vid.glass_next.take() {
                if let Some(old) = self.vid.glass_id.replace(id) {
                    let _ = c.gfx.tx.send(crate::gfx::Msg::DropImage(old));
                }
                c.ui.glass_override = Some(id);
            }
        }
    }

    /// The video went: the glass shows the stage's picture again.
    pub(super) fn glass_clear(&mut self, c: &mut Ctx) {
        c.ui.glass_override = None;
        for id in [self.vid.glass_id.take(), self.vid.glass_next.take()].into_iter().flatten() {
            let _ = c.gfx.tx.send(crate::gfx::Msg::DropImage(id));
        }
        self.vid.glass_at = 0.0;
    }
}

impl Viewer {
    pub fn t_sound_told(&self) -> bool {
        self.vid.sound_told
    }
    pub fn t_press(&mut self, c: &mut Ctx, down: bool) {
        self.vid.test_down = down;
        if down {
            let (x, y) = (c.ui.w / 2.0, c.ui.h / 2.0);
            self.video_press(c, x, y, 1);
        } else {
            self.video_release(c);
        }
    }
    pub fn t_speed_now(&self) -> f64 {
        self.vid.speed
    }
    /// Scrubbing as the time bar does it: `Some(v)` = dragged to v (0..1000), `None` = let go.
    pub fn t_scrub(&mut self, c: &mut Ctx, v: Option<f32>) {
        let Some(sl) = self.ch.vseek else { return };
        match v {
            Some(v) => {
                if let Kind::Slider { drag, .. } = &mut c.ui.nm(sl).kind {
                    *drag = true;
                }
                c.ui.set_value(sl, v, false);
                self.video_seek_value(c, v);
            }
            None => {
                if let Kind::Slider { drag, .. } = &mut c.ui.nm(sl).kind {
                    *drag = false;
                }
            }
        }
    }
}

impl Viewer {
    pub fn t_volume(&mut self, c: &mut Ctx, v: f32, even: bool) {
        self.s.even_volume = even;
        self.set_volume(c, v, false);
    }
}

impl Viewer {
    /// The sound choices of a file with 2+ sources: "Game and mic" / "Only game" / "Only mic" (1.x), as menu rows.
    pub(super) fn track_rows(&self) -> Vec<MenuItem> {
        let src = self.vid.sources.lock().unwrap().clone();
        let mut rows = Vec::new();
        if src.len() >= 2 {
            let ch = self.s.sound_choice as usize;
            let low = |n: &str| if n.starts_with("Track") { n.to_string() } else { n.to_lowercase() };
            let all = src.iter().enumerate().map(|(i, (_, n))| if i == 0 { n.clone() } else { low(n) }).collect::<Vec<_>>();
            // ("Game, mic and track 3", in the language in use)
            let last = all.len() - 1;
            let all = all.iter().enumerate().skip(1).fold(all[0].clone(), |s, (i, n)| fvlang::tf(if i == last { "list.and" } else { "list.comma" }, &[("a", &s), ("b", n)]));
            rows.push(MenuItem::heading(fvlang::t("trim.soundHeading")));
            rows.push(MenuItem::check(M_TRACK, &all, ch == 0 || ch > src.len()));
            for (j, (_, n)) in src.iter().enumerate() {
                rows.push(MenuItem::check(M_TRACK + 1 + j as u32, &fvlang::tf("trim.onlyTrack", &[("track", &(low(n)).to_string())]), ch == j + 1));
            }
        }
        rows
    }

    /// The track button: its menu.
    pub(super) fn tracks_menu(&mut self, c: &mut Ctx) {
        let Some(b) = self.ch.vtracks.filter(|&b| c.ui.alive(b)) else { return };
        let rows = self.track_rows();
        if !rows.is_empty() {
            c.ui.open_menu(b, rows, false);
        }
    }

    /// 0.6 s after the last switch: the neighbours' sound tracks are learnt, and their loudness with Even out volume
    /// (1.x: "neighbours measured ahead"; until 1 Dec 2026 only the file on screen, every first visit unlevelled).
    pub(super) fn learn_ahead(&mut self) {
        let Some(i) = self.cur_index() else { return };
        let n = self.files.len();
        let r = self.s.preload.max(1) as usize;
        let mut near = Vec::new();
        for d in 1..=r {
            // (fewer files than the count to load ahead: no wrap below 0)
            for j in [i + d, i + n - d.min(n)] {
                if let Some(e) = self.files.get(j % n.max(1)) {
                    if !near.contains(&e.path) && Some(&e.path) != self.cur.as_ref() {
                        near.push(e.path.clone());
                    }
                }
            }
        }
        let videos: Vec<PathBuf> = near.iter().filter(|p| files::media_of(p) == Some(Media::Video)).cloned().collect();
        crate::tracks::learn_ahead(videos);
        if self.s.even_volume {
            for p in near.iter().filter(|p| files::media_of(p).map(|m| m != Media::Photo).unwrap_or(false)) {
                crate::loudness::want_later(p);
            }
        }
    }

    /// Even out volume turned on or off: the file's level again (measured if needed).
    pub(super) fn level_restart(&mut self, p: &Path) {
        self.level_start(p);
    }
}

impl Viewer {
    /// The sound streams to hear by the listener's choice (None = the usual).
    pub(super) fn chosen_tracks(&self) -> Option<Vec<u32>> {
        let k = self.s.sound_choice as usize;
        if k == 0 {
            return None;
        }
        let src = self.vid.sources.lock().unwrap();
        if src.is_empty() {
            // not opened yet: remembered or learnt ahead (until 1 Dec 2026 every clip started on the full mix, then
            // jumped to the chosen track once it had been listened to)
            return self.vid.file.as_ref().and_then(|f| crate::tracks::sources_known(f)).and_then(|s| s.get(k - 1).map(|(s, _)| vec![*s]));
        }
        src.get(k - 1).map(|(s, _)| vec![*s])
    }
}

impl Viewer {
    pub fn t_chosen_tracks(&self) -> Option<Vec<u32>> {
        self.chosen_tracks()
    }
    /// The track button: (shown, lit).
    pub fn t_tracks_btn(&self, ui: &Ui) -> Option<(bool, bool)> {
        self.ch.vtracks.filter(|&b| ui.alive(b)).map(|b| (ui.n(b).shown, matches!(ui.n(b).kind, Kind::Button { toggle: Some(true), .. })))
    }
    pub fn t_track_rows(&self) -> Vec<String> {
        self.track_rows().iter().map(|r| r.label.clone()).collect()
    }
    pub fn t_sources(&self) -> Vec<(u32, String)> {
        self.vid.sources.lock().unwrap().clone()
    }
    pub fn t_menu_item(&mut self, c: &mut Ctx, item: u32) -> bool {
        self.video_menu_item(c, item)
    }
}

impl Viewer {
    /// Playback stats (Ctrl+Shift+P), once a second, top left: who draws, pictures shown of the screen's refreshes,
    /// skipped and late pictures, the sound's queue. For checking smoothness on a real screen.
    pub(super) fn toggle_stats(&mut self, ui: &mut Ui) {
        if let Some((panel, ..)) = self.vid.stats.take() {
            if ui.alive(panel) {
                ui.remove(panel);
            }
            return;
        }
        let panel = ui.add(ui.root, Kind::Panel { fill: Fill::Flyout, radius: 12.0, edge: true, shadow: false }, Style::col().pad(12.0, 8.0, 12.0, 8.0).abs(Align::Start, Align::Start, 14.0, 66.0));
        ui.set_name(panel, fvlang::t("video.stats"), "");
        let l = ui.add(panel, Kind::Label { text: "Playback stats: counting...".into(), role: TextRole::Caption, wrap: true }, Style::leaf().max_w(420.0));
        ui.make_layer(panel, 8.0);
        let (pres, skip, late, vbl) = self.vid.player.as_ref().map(|p| {
            let s = p.stats();
            (s.0, s.1, s.2, s.6)
        }).unwrap_or_default();
        self.vid.stats = Some((panel, l, anim::clock(), pres, skip, late, vbl));
    }

    pub(super) fn stats_tick(&mut self, ui: &mut Ui) {
        let Some((panel, l, t0, p0, s0, l0, v0)) = self.vid.stats else { return };
        let now = anim::clock();
        if now - t0 < 1.0 || !ui.alive(panel) {
            return;
        }
        let Some(p) = self.vid.player.as_ref() else {
            ui.set_text(l, "Playback stats: no video");
            self.vid.stats = Some((panel, l, now, 0, 0, 0, 0));
            return;
        };
        let (pres, skip, late, _, _, _, vbl) = p.stats();
        let dt = (now - t0).max(0.001);
        let f = p.format();
        let rate = f.as_ref().map(|f| f.fps).unwrap_or(0.0);
        let snd = p.sound_state(|s| format!("sound: {} track(s), {:.0} ms queued, starved {} times", s.tracks, s.queued * 1000.0, s.starves)).unwrap_or("no sound".into());
        let what = match &f {
            Some(f) => format!("{:?} {}x{}, {:.2} fps", f.sub, f.crop.right - f.crop.left, f.crop.bottom - f.crop.top, rate),
            None => "song".into(),
        };
        // GAPS C15 (1.x Stats.cs): "paused", "song: no pictures to show" or "counting..." instead of rates
        let playing = p.playing();
        let toggled = self.vid.stats_was.map(|w| w != playing).unwrap_or(false);
        self.vid.stats_was = Some(playing);
        let rates = if f.is_none() {
            "song: no pictures to show".to_string()
        } else if toggled {
            "counting...".to_string()
        } else if !playing {
            "paused".to_string()
        } else {
            format!("pictures {:.1}/s of {:.0} screen refreshes/s · skipped {} · late {}", (pres.saturating_sub(p0)) as f64 / dt, (vbl.saturating_sub(v0)) as f64 / dt, skip.saturating_sub(s0), late.saturating_sub(l0))
        };
        let text = format!("FastViewer's player · {what}\n{rates}\n{snd} · speed {}", speed_label(self.vid.speed));
        ui.set_text(l, &text);
        // each second also goes to %LOCALAPPDATA%\FastViewer2\playback.txt (1 MB, then anew): file, place, what was shown
        let file = self.cur.as_ref().map(|c| c.display().to_string()).unwrap_or_default();
        let line = format!("{} | {file} | {:.2} s | {}\n", util::stamp(), p.position(), text.replace('\n', " | "));
        let path = util::arg("--playback-log").map(std::path::PathBuf::from).or_else(|| if self.test.is_some() { None } else { std::env::var_os("LOCALAPPDATA").map(|d| std::path::PathBuf::from(d).join("FastViewer2").join("playback.txt")) });
        if let Some(path) = path {
            let _ = std::thread::Builder::new().name("playback.txt".into()).spawn(move || {
                use std::io::Write;
                let big = std::fs::metadata(&path).map(|m| m.len() > 1_000_000).unwrap_or(false);
                if let Some(d) = path.parent() {
                    let _ = std::fs::create_dir_all(d);
                }
                if let Ok(mut f) = std::fs::OpenOptions::new().create(true).write(true).append(!big).truncate(big).open(&path) {
                    let _ = f.write_all(line.as_bytes());
                }
            });
        }
        self.vid.stats = Some((panel, l, now, pres, skip, late, vbl));
    }
}

impl Viewer {
    pub fn t_video_key_ctrl(&mut self, c: &mut Ctx, vk: u16) -> bool {
        self.video_key(c, vk, true, true)
    }
}

impl Viewer {
    /// Tests: the speed chip and the speed popup's button: width, room the label needs, cut or not, inside the window.
    pub fn t_speed_fit(&mut self, ui: &mut Ui) -> String {
        let mut out = String::new();
        for (what, id) in [("chip", self.ch.vspeed), ("pop", self.vid.speed_pop.as_ref().map(|p| p.label))] {
            let Some(id) = id.filter(|&i| ui.alive(i)) else {
                out += &format!("{what} none; ");
                continue;
            };
            let (r, shown) = (ui.n(id).rect, ui.n(id).shown);
            let Kind::Button { label, .. } = &ui.n(id).kind else { continue };
            let label = label.clone();
            let st = ui.theme.body;
            let l = ui.text.layout(&label, st, (r.w - 24.0).max(0.0));
            let inside = r.x >= 0.0 && r.r() <= ui.w + 0.5 && r.w > 0.0;
            out += &format!("{what} {label} w {:.0} need {:.0} {}{}{}; ", r.w, l.w + 24.0, if l.trimmed { "CUT" } else { "ok" }, if inside { "" } else { " OUTSIDE" }, if shown { "" } else { " hidden" });
        }
        out
    }
}

impl Viewer {
    /// Tests: what the time bar and the edge line show (value, drawn value, faded with the bars).
    pub fn t_tbar(&self, ui: &Ui) -> String {
        let pos = self.vid.player.as_ref().map(|p| p.position() / p.duration().max(1e-6)).unwrap_or(0.0);
        let mut s = format!("pos {:.3} bars {} playing {:?} ready {:?} due {:?} ", pos, self.bars_shown, self.vid.player.as_ref().map(|p| p.playing()), self.vid.player.as_ref().map(|p| p.ready()), self.vid.due.map(|d| d - anim::clock()));
        if let Some(sl) = self.ch.vseek.filter(|&i| ui.alive(i)) {
            if let Kind::Slider { value, shown, .. } = &ui.n(sl).kind {
                s += &format!("seek {:.3}/{:.3} faded {} ", value / 1000.0, shown.peek() / 1000.0, self.fades_with_bars(ui, sl));
            }
        }
        if let Some(pr) = self.ch.progress.filter(|&i| ui.alive(i)) {
            if let Kind::Progress { value, shown, .. } = &ui.n(pr).kind {
                s += &format!("edge {:.3}/{:.3}", value.unwrap_or(-1.0), shown.peek());
            }
        }
        s
    }
}

impl Viewer {
    pub fn t_muted(&self) -> bool {
        self.s.muted
    }
}

impl Viewer {
    fn test_pressed(&self) -> bool {
        self.vid.test_down || self.test.is_some() && crate::vtest_ops::held_down()
    }
}

impl Viewer {
    /// Tests (real pointer): the state the probe's mouse changes.
    pub fn t_watch(&self, ui: &Ui) -> String {
        let close = self.t_close_id();
        let ch = close.map(|c| ui.n(c).hover.get()).unwrap_or(-1.0);
        let dy = if ui.alive(self.ch.bottom) { ui.n(self.ch.bottom).layer.as_ref().map(|l| l.dy.peek()).unwrap_or(0.0) } else { 0.0 };
        format!("bars {} speed {} hold {} volume {:.2} muted {} playing {} hot {:?} close {:?} closehover {:.2} slide {:.1}", self.bars_shown, self.vid.speed, self.vid.hold_from.is_some(), self.s.volume, self.s.muted, self.vid.player.as_ref().map(|p| p.playing()).unwrap_or(false), ui.hot, close, ch, dy)
    }
    /// Tests: the mini player's speaker, centre in screen pixels.
    pub fn t_speaker_screen(&self, ui: &Ui) -> Option<(i32, i32)> {
        let id = self.ch.vvol.filter(|&i| ui.alive(i))?;
        let r = ui.n(id).rect;
        let mut p = windows::Win32::Foundation::POINT { x: (r.cx() * ui.scale) as i32, y: (r.cy() * ui.scale) as i32 };
        unsafe {
            let _ = windows::Win32::Graphics::Gdi::ClientToScreen(HWND(self.hwnd as _), &mut p);
        }
        Some((p.x, p.y))
    }
}

impl Viewer {
    /// Tests: the simulated button goes up without a release message (let go outside, capture lost).
    pub fn t_lose_release(&mut self) {
        self.vid.test_down = false;
    }
}

impl Viewer {
    pub fn t_speed_wheel(&mut self, c: &mut Ctx, n: f32) {
        self.speed_wheel(c, n);
    }
    pub fn t_resume_card(&mut self, ui: &mut Ui, at: f64) {
        self.resume_card(ui, at);
    }
}

/// Where a skip of `secs` from `pos` lands in a video `d` long (0 = not known), or None = no skip. 1.x: with Repeat a
/// skip past the end goes on into the next round, without it stops min(0.25 s, a quarter) before the end; a forward
/// skip on a player whose length isn't known does nothing (GAPS C16: 2.0 seeked anyway, past the end).
pub fn skip_target(pos: f64, secs: f64, d: f64, repeat: bool) -> Option<f64> {
    let mut t = pos + secs;
    if d <= 0.0 && secs > 0.0 {
        return None;
    }
    if d > 0.0 {
        if repeat && t >= d {
            t %= d;
        } else {
            t = t.clamp(0.0, (d - 0.25f64.min(d / 4.0)).max(0.0));
            // a forward skip never goes back (already past that stop, e.g. paused on the last picture: it went back
            // to "end - 0.25 s", audit item 9)
            if secs > 0.0 && t < pos {
                return None;
            }
        }
    }
    Some(t.max(0.0))
}

impl Viewer {
    /// Tests (gaps2): the playback stats box on / off, and its text now.
    pub fn t_toggle_stats(&mut self, ui: &mut Ui) {
        self.toggle_stats(ui);
    }
    pub fn t_stats_text(&self, ui: &Ui) -> String {
        match self.vid.stats.and_then(|(_, l, ..)| if ui.alive(l) { Some(&ui.n(l).kind) } else { None }) {
            Some(Kind::Label { text, .. }) => text.clone(),
            _ => String::new(),
        }
    }
    /// Tests: let the stats box count again at once (its second is up).
    pub fn t_stats_due(&mut self) {
        if let Some(s) = self.vid.stats.as_mut() {
            s.2 -= 1.0;
        }
    }
}

impl Viewer {
    /// Tests: the speaker button and the volume slider (centres, window DIPs), when shown.
    pub fn t_vol_spots(&self, ui: &Ui) -> (Option<(f32, f32)>, Option<(f32, f32)>) {
        let at = |id: Option<Id>| id.filter(|&i| ui.alive(i) && ui.shown_all(i) && ui.n(i).rect.w > 0.0).map(|i| (ui.n(i).rect.cx(), ui.n(i).rect.cy()));
        (at(self.ch.vvol), at(self.ch.vvol_slider))
    }
    pub fn t_vol_slider_rect(&self, ui: &Ui) -> Option<crate::util::Rect> {
        self.ch.vvol_slider.filter(|&i| ui.alive(i)).map(|i| ui.n(i).rect)
    }
    pub fn t_vol(&self) -> f32 {
        self.s.volume
    }
    /// The volume number over the speaker ("65%"), while it shows (not fading out).
    pub fn t_vol_pop_rect(&self, ui: &Ui) -> Option<crate::util::Rect> {
        self.vid.vol_pop.as_ref().filter(|p| ui.alive(p.id) && !ui.n(p.id).layer.as_ref().map(|l| l.closing).unwrap_or(true)).map(|p| ui.n(p.id).rect)
    }
}

impl Viewer {
    /// Tests: hands the UI's waiting events to the viewer now (as the window does after each message).
    pub fn t_events(&mut self, c: &mut Ctx) {
        for _ in 0..8 {
            let evs = std::mem::take(&mut c.ui.events);
            if evs.is_empty() {
                break;
            }
            for e in evs {
                crate::window::App::event(self, c, e);
            }
        }
    }
}

// ------------------------------------------------------------------ the mini player's square window (13 Dec 2026)

/// The mini player as a square window with the picture drawn in it (window.rs `mini_region`); `--mini-old`: the
/// window takes each picture's shape as before (Windows' own frame, `--frame-fix 0`, too).
/// Never on Windows 11: it draws its border, corners and shadow around the whole square, and the empty part took the
/// clicks (30 Dec 2026, a friend's report on 2.0.0). There the window is exactly the picture, always.
pub(super) fn mini_square() -> bool {
    crate::window::frame_fix() && !util::flag("--mini-old") && !util::win11()
}

/// The picture's box on the screen (screen pixels): `view` in the window (the square window), or the window's inside.
pub(super) fn mini_box(hwnd: isize, view: Option<(i32, i32, i32, i32)>) -> RECT {
    let h = HWND(hwnd as _);
    let mut r = RECT::default();
    unsafe {
        let _ = GetWindowRect(h, &mut r);
    }
    let (bw, bh) = crate::window::border_size(h);
    let mut o = windows::Win32::Foundation::POINT::default();
    unsafe {
        let _ = windows::Win32::Graphics::Gdi::ClientToScreen(h, &mut o);
    }
    match view {
        Some((x, y, w, hh)) => RECT { left: o.x + x, top: o.y + y, right: o.x + x + w, bottom: o.y + y + hh },
        None => RECT { left: r.left + bw / 2, top: r.top, right: r.right - bw + bw / 2, bottom: r.bottom - bh },
    }
}

fn view_rect(v: Option<(i32, i32, i32, i32)>) -> Option<RECT> {
    v.map(|(x, y, w, h)| RECT { left: x, top: y, right: x + w, bottom: y + h })
}

fn work_area(near: &RECT) -> RECT {
    crate::screens::of_rect(near).work
}

/// The picture's corner nearest the screen's edge (the mini player's home, as in `mini_fit`).
fn home_of(p: &RECT, wa: &RECT) -> (bool, bool, i32, i32) {
    let right = (p.left + p.right) / 2 > (wa.left + wa.right) / 2;
    let bottom = (p.top + p.bottom) / 2 > (wa.top + wa.bottom) / 2;
    (right, bottom, if right { p.right } else { p.left }, if bottom { p.bottom } else { p.top })
}

/// The square window for a picture box `p` (screen pixels): `long` x `long` from the home corner away from the
/// screen's edge, so every shape with that longest side fits in it at the same corner; inside the work area as far
/// as it goes, and always around the picture.
pub(super) fn mini_square_for(p: RECT, long: i32, home: (bool, bool, i32, i32), wa: RECT) -> RECT {
    let (right, bottom, hx, hy) = home;
    let l = long.max(p.right - p.left).max(p.bottom - p.top);
    let mut s = RECT { left: if right { hx - l } else { hx }, top: if bottom { hy - l } else { hy }, right: 0, bottom: 0 };
    s.right = s.left + l;
    s.bottom = s.top + l;
    s.left = s.left.max(wa.left).min(p.left);
    s.top = s.top.max(wa.top).min(p.top);
    s.right = s.right.min(wa.right).max(p.right);
    s.bottom = s.bottom.min(wa.bottom).max(p.bottom);
    s
}

/// A drag of the volume slider catches on 100% from 97 to 103% (2.0.0 final check: whole percents; "< 0.04" on
/// floats took 104 but not 96. `--vol-catch-old` = before).
fn catches_full(v: f32) -> bool {
    let pc = (v * 100.0).round() as i32;
    if crate::util::flag("--vol-catch-old") { (v - 1.0).abs() < 0.04 } else { (pc - 100).abs() <= 3 }
}

#[cfg(test)]
mod final_check_tests {
    /// The catch at 100% is the same width on both sides.
    #[test]
    fn volume_catch_is_even() {
        let on: Vec<i32> = (90..=110).filter(|p| super::catches_full(*p as f32 / 100.0)).collect();
        assert_eq!(on, vec![97, 98, 99, 100, 101, 102, 103]);
    }
}
