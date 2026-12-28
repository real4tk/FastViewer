// Subtitles while watching (beta.7): the line before and after by key, their timing earlier or later by a tenth of a
// second, and dragging them up or down. `--subplay-old` = before.
// The timing is kept for each subtitle file (or track inside a video) in subtitle-timing.txt next to the settings, in
// positions.txt's format ("0.3|<file>"). The height is one for all videos: `subPlace`, a part of the window's height.
use super::*;
use fvcaptions::{Cue, CueTrack, Source};

pub(super) const M_SUBS_EARLIER: u32 = 1490;
pub(super) const M_SUBS_LATER: u32 = 1491;
const STEP: f64 = 0.1;

#[derive(Default)]
pub struct SubPlay {
    /// The timing the lines on screen have been given already (seconds; more = later).
    pub by: f64,
    grab: Option<Grab>,
}
struct Grab {
    y: f32,
    lift: f32,
    moved: bool,
    /// The press was for a word, not for the picture.
    word: bool,
}

fn old() -> bool {
    util::flag("--subplay-old")
}
fn file() -> PathBuf {
    crate::settings::path().with_file_name("subtitle-timing.txt")
}
fn name_of(video: &Path, src: &Source) -> Option<String> {
    match src {
        Source::File(f) => Some(f.to_string_lossy().into_owned()),
        Source::Inside(i) => Some(format!("{}|{i}", video.display())),
        Source::Auto => Some(format!("{}|auto", video.display())),
        Source::New => None,
    }
}
fn moved(cues: &[Cue], by: f64) -> Vec<Cue> {
    cues.iter().map(|q| Cue { from: q.from + by, to: q.to + by, ..q.clone() }).collect()
}

impl Viewer {
    // ------------------------------------------------------------------ the timing

    /// Lines just read get the timing they were given before.
    pub(super) fn subs_timed(&mut self) {
        self.subplay.by = 0.0;
        let (Some(v), Some(src)) = (self.cap.file.as_ref(), self.cap.source.as_ref()) else { return };
        if old() || self.cap.track.is_none() {
            return;
        }
        let Some(by) = name_of(v, src).and_then(|n| fvmigrate::lists::positions::get(&file(), &n)).filter(|b| b.is_finite() && b.abs() >= 0.05) else { return };
        self.subs_move(by);
        util::log(&format!("subtitles: {by:+.1} s, as before"));
    }

    fn subs_move(&mut self, by: f64) {
        let Some(t) = self.cap.track.as_ref() else { return };
        self.cap.track = Some(CueTrack::new(moved(t.cues(), by)));
        self.subplay.by = ((self.subplay.by + by) * 10.0).round() / 10.0;
    }

    /// The lines as their file has them (what is kept beside them goes by those times).
    pub(super) fn subs_untimed(&self) -> Vec<Cue> {
        self.cap.track.as_ref().map(|t| if self.subplay.by == 0.0 { t.cues().to_vec() } else { moved(t.cues(), -self.subplay.by) }).unwrap_or_default()
    }

    /// The lines on screen were saved with this timing: from here on it is the file's own.
    pub(super) fn subs_timing_saved(&mut self, video: &Path, src: &Source) {
        if let Some(n) = name_of(video, src).filter(|_| !old()) {
            let _ = fvmigrate::lists::positions::set(&file(), &n, None);
        }
        if self.cap.file.as_deref() == Some(video) {
            self.subplay.by = 0.0;
        }
    }

    /// "Subtitles earlier" / "Subtitles later".
    pub(super) fn subs_shift(&mut self, c: &mut Ctx, later: bool) -> bool {
        if old() || !self.has_subs() {
            return false;
        }
        let by = if later { STEP } else { -STEP };
        self.words_leave(c, true);
        if !self.subed_shift(c, by) {
            self.subs_move(by);
            let (Some(v), Some(src)) = (self.cap.file.clone(), self.cap.source.clone()) else { return true };
            if let Some(e) = self.edited_at(&v, &src) {
                *e = moved(e, by); // (changes not saved yet: this is one of them)
            } else if let Some(n) = name_of(&v, &src) {
                let b = self.subplay.by;
                if let Err(e) = fvmigrate::lists::positions::set(&file(), &n, Some(b).filter(|b| b.abs() >= 0.05)) {
                    util::log(&format!("subtitle timing not kept: {e}"));
                }
            }
        }
        let b = self.subplay.by;
        let s = fvlang::fmt::dec(b.abs(), 1);
        let text = if b.abs() < 0.05 { fvlang::t("sub.onTime").to_string() } else { fvlang::tf(if b > 0.0 { "sub.later" } else { "sub.earlier" }, &[("s", &s)]) };
        c.ui.toast_go_on(&text, '\u{E7F0}');
        self.cap.drawn = Default::default();
        self.subs_draw(c.ui);
        true
    }

    /// The two rows of the Subtitles menu; it stays open, so a few clicks in a row do it.
    pub(super) fn subs_timing_rows(&self) -> Vec<MenuItem> {
        if old() || !self.has_subs() {
            return Vec::new();
        }
        let row = |id, action: &str, text: &str| {
            let mut m = MenuItem::item(id, None, fvlang::t(text), &self.keyt(action));
            m.stay = true;
            m
        };
        vec![MenuItem::sep(), row(M_SUBS_EARLIER, "subsEarlier", "action.subsEarlier"), row(M_SUBS_LATER, "subsLater", "action.subsLater"), MenuItem::sep()]
    }

    // ------------------------------------------------------------------ from line to line

    /// The start of the next line; back: of the line on screen, or of the one before when that has only just begun.
    pub(super) fn subs_step(&mut self, c: &mut Ctx, next: bool) -> bool {
        if old() || !self.has_subs() {
            return false;
        }
        let (Some(p), Some(t)) = (self.vid.player.as_ref(), self.cap.track.as_ref()) else { return false };
        let (now, d) = (p.position(), p.duration());
        let starts = || t.cues().iter().filter(|q| !(q.text.trim().is_empty() && q.en.as_deref().unwrap_or("").trim().is_empty())).map(|q| q.from);
        let to = if next {
            starts().filter(|&f| f > now + 0.05).min_by(f64::total_cmp)
        } else {
            let here = starts().filter(|&f| f <= now + 0.05).max_by(f64::total_cmp);
            match here {
                Some(h) if now - h > 1.0 => Some(h),
                Some(h) => starts().filter(|&f| f < h - 0.05).max_by(f64::total_cmp).or(Some(h)),
                None => None,
            }
        };
        let Some(to) = to.map(|f| (f + 0.02).max(0.0)).filter(|&f| d <= 0.0 || f < d) else { return true };
        self.words_leave(c, true);
        self.vid.tick_until = anim::clock() + 0.8;
        self.ab_leave_outside(c.ui, to);
        if let Some(p) = self.vid.player.as_ref() {
            p.seek(to);
        }
        self.video_update(c.ui, true);
        self.subs_draw(c.ui);
        // (the line itself is the answer; hidden, the time is)
        if !self.subs_on() && !self.bars_shown {
            c.ui.toast_go_on(&format!("{} / {}", super::video::clock_text(to), super::video::clock_text(d)), '\u{E7F0}');
        }
        true
    }

    // ------------------------------------------------------------------ up and down

    /// Where the user put them, above the window's bottom (DIPs).
    pub(super) fn subs_place(&self, ui: &Ui) -> Option<f32> {
        if old() || self.vid.mini {
            return None;
        }
        self.s.line("subPlace").and_then(|v| v.parse::<f32>().ok()).filter(|v| (0.0..=1.0).contains(v)).map(|v| v * ui.h)
    }
    /// The user put them where the round play button in the middle is: it steps aside (also between two lines, or it
    /// would come and go with them).
    pub(super) fn subs_over_mid(&self, ui: &Ui) -> bool {
        if self.subs_place(ui).is_none() || !self.subs_on() || !self.has_subs() {
            return false;
        }
        let size = [0.027f32, 0.035, 0.046][self.sub_size()] * ui.h;
        let (bottom, half) = (ui.h - if self.cap.drawn.0.is_empty() { self.subs_at(ui) } else { self.cap.lift }, if self.ch.small { 25.0 } else { 36.0 } + 6.0);
        bottom > ui.h / 2.0 - half && bottom - size * 3.0 < ui.h / 2.0 + half
    }
    /// The highest they go: clear of the top bar while it shows.
    pub(super) fn subs_highest(&self, ui: &Ui, size: f32) -> f32 {
        let mut top = (ui.h * 0.035).max(10.0);
        if self.bars_shown {
            top = top.max(ui.menu_top + 4.0);
        }
        let lines = (self.cap.drawn.1.lines().count() + self.cap.drawn.2.lines().count()).max(1) as f32;
        let h = self.cap.node.filter(|&n| ui.alive(n) && ui.n(n).shown).map(|n| ui.n(n).rect.h).filter(|h| *h > 0.0).unwrap_or(lines * size * 1.5);
        (ui.h - top - h).max(0.0)
    }

    /// A press on the subtitles: they may be dragged. `word` = the words can be clicked, the press is theirs.
    pub(super) fn subs_grab(&mut self, ui: &Ui, x: f32, y: f32, clicks: u32, word: bool) {
        self.subplay.grab = None;
        if old() || clicks != 1 || self.vid.mini || !self.over_subs(ui, x, y) {
            return;
        }
        self.subplay.grab = Some(Grab { y, lift: self.cap.lift, moved: false, word });
    }
    /// True: the move was for the subtitles.
    pub(super) fn subs_drag(&mut self, c: &mut Ctx, y: f32) -> bool {
        let Some(g) = self.subplay.grab.as_ref() else { return false };
        if self.vid.press.is_some_and(|p| p.4) {
            return false; // (held at 2x)
        }
        if !g.moved {
            if (y - g.y).abs() <= 4.0 {
                return g.word;
            }
            self.video_press_cancel(c);
            self.win_drag_end();
            self.pan_from = None;
            self.words_put_away(c);
            self.subplay.grab.as_mut().unwrap().moved = true;
        }
        let g = self.subplay.grab.as_ref().unwrap();
        let (low, high) = (self.subs_low(c.ui), self.subs_highest(c.ui, self.cap.drawn.3));
        let want = g.lift + g.y - y;
        // (they stop at the ends: no give, nothing slides back. 27 Dec 2026, the user)
        let lift = want.clamp(low, high.max(low));
        self.cap.lift = lift.round();
        if let Some(n) = self.cap.node.filter(|&n| c.ui.alive(n)) {
            if let Some(a) = c.ui.nm(n).style.abs.as_mut() {
                a.y = lift.round();
                a.y2 = lift.round();
            }
            c.ui.layout_dirty = true;
            c.ui.changed(n);
        }
        true
    }
    /// True: the release was for the subtitles.
    pub(super) fn subs_drop(&mut self, c: &mut Ctx, x: f32, y: f32) -> bool {
        let Some(g) = self.subplay.grab.take() else { return false };
        if !g.moved {
            if g.word {
                self.words_release(c, x, y);
            }
            return g.word;
        }
        let (low, high) = (self.subs_low(c.ui), self.subs_highest(c.ui, self.cap.drawn.3).max(self.subs_low(c.ui)));
        let at = self.cap.lift.clamp(low, high);
        // (at the very end, on the bar or the bottom, is their own place: they go down with the bar as before.
        // Anywhere else they stay exactly where they were let go)
        if at - low < 1.0 {
            self.s.remove_line("subPlace");
        } else {
            self.s.set_line("subPlace", &format!("{:.4}", at / c.ui.h.max(1.0)));
        }
        self.save();
        self.subs_draw(c.ui);
        self.place_mid_play(c.ui);
        true
    }
    pub(super) fn subs_dragging(&self) -> bool {
        self.subplay.grab.as_ref().is_some_and(|g| g.moved)
    }

    pub fn t_subplay(&self) -> String {
        format!("subby={:.1} sublift={:.0} subplace={}", self.subplay.by, self.cap.lift, self.s.line("subPlace").unwrap_or("-"))
    }
}
