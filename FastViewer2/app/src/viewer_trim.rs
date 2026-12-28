// The trim bar (phase 4b, 4 Dec 2026): 1.32.1's Trim.cs + TrimZoom.cs + Replace.cs on 2.0's toolkit.
//
// Ctrl+T or "..." > Trim: a bar takes the video bar's place. A filmstrip of the video (strip.rs: pictures made in the
// background, turned like the video, kept so the same video trimmed again shows them at once), a handle at each end
// of the part to keep, the rest dimmed, the start and end under the handles (tenths; hundredths when zoomed in), the
// clip's length at the top. Dragging a handle shows that picture in the viewer; clicking the strip shows that
// moment. "Play selection" plays the part over and over. Keys: Left / Right move the chosen handle a picture (Shift:
// a second), Tab picks the other one, [ and ] put a handle at the current moment, Space plays, Enter saves, Esc or
// Ctrl+T leaves; next / previous file are off while trimming. Handles never cross; the shortest clip is 0.2 s.
//
// Trim zoom, ONE level (5 Dec 2026: not 1.x's zoom that keeps zooming in further the longer a handle is held, but
// ONE zoom level only: holding a handle zooms in once, enough to pick an exact frame, and no further):
// holding a handle still (the pointer within STILL_PX for STILL_S; round 3, 6 Dec 2026: zoom in only while the
// handle is held still, never while it moves, even slowly: was under 90 px/s for 0.3 s, so a slow move zoomed) glides the
// bar in once, to FRAME_PX DIPs per picture (not for a
// video already that long on the whole bar); moving fast (over 900 px/s) glides back to the whole video, and holding
// still again zooms in again. The handle stays under the pointer; within 24 px of the bar's ends a zoomed bar scrolls
// on. Zoomed in, the handles sit on the pictures: the start keeps the picture it is on, the end keeps the one it is on.
// Let go: back to the whole video.
//
// The picture fits ABOVE the trim bar while trimming (1.32.1 did the same: the whole frame stays in sight), gliding
// there and back like cropping.
//
// Saving (the engine, FastViewer2-engine): Save clip (the pictures copied untouched where possible), "Smaller file",
// Replace original (every sound track kept, the original to the Recycle Bin: replace.rs), Make GIF (320 / 480 / 640),
// Send to Discord (10 / 20 / 50 / 500 MB), a compatible copy of the part; at another speed "Keep speed". The Sound
// panel: a volume per source (0-200 % in steps of 5, the number = back to 100 %) and "Keep the tracks separate".
use super::editor::*;
use crate::util::ClampOk;
use super::*;
use std::sync::Arc;

const BAR_MAX: f32 = 1100.0;
const STRIP_H: f32 = 52.0;
/// Zoomed in: one picture is this many DIPs of the bar (enough to pick an exact one with the mouse).
const FRAME_PX: f64 = 12.0;
const HANDLE: f32 = 14.0;
/// Trim zoom: "still" = the pointer stays within this many DIPs of where it stopped ...
const STILL_PX: f32 = 2.0;
/// ... for this long (any move further starts the wait again).
const STILL_S: f64 = 0.4;
const MIN_CLIP: f64 = 0.2;

const M_SAVE: u32 = 1;
const M_SMALLER: u32 = 2;
const M_COMPAT: u32 = 3;
const M_KEEPSPEED: u32 = 4;
/// "Save without sound" / "Replace original without sound" (the user, 6 Dec 2026: the sound gone for good, the
/// picture copied as it is: instant, no quality lost)
const M_NOSOUND: u32 = 5;
const M_REPLACE_NOSOUND: u32 = 6;
/// Send to Discord: "Burn in captions" (1.x Share.cs: shown for a video with subtitles; remembered)
const M_DISCORD_BURN: u32 = 7;
/// (the trim bar's longest hint: the narrow-bar layout measures it)
const TRIM_HINT_LONGEST: &str = "Single frames. Let go or move fast to see it all";

/// The trim bar's top row at each width, widest first (round 3, 6 Dec 2026: keep the words, shorten them
/// instead ("Replace", "GIF", "Discord"), and only drop words at a really narrow width; Replace original always
/// keeps a word, because it changes the file): (what the log says, Replace's word, Save's word, the small buttons keep
/// their words, the title, GIF). The hint goes first of all (only when it fits whole). A GIF button that doesn't fit is
/// in the More menu. (Round 5, 6 Dec 2026: Discord is no button any more, it is "Send to Discord" in the More menu,
/// not a big button in the trim bar.)
const TRIM_LEVELS: [(&str, &str, &str, bool, bool, bool); 6] = [
    ("every word", "Replace original", "Save clip", true, true, true),
    ("Replace", "Replace", "Save clip", true, true, true),
    ("Replace, Save", "Replace", "Save", true, true, true),
    ("small buttons as icons", "Replace", "Save", false, true, true),
    ("no title", "Replace", "Save", false, false, true),
    ("GIF in the menu", "Replace", "Save", false, false, false),
];

/// Picks the first level (TRIM_LEVELS) whose top row fits `w`, sets the buttons' words for it and shows the hint only
/// when it fits whole. `b` = Sound, GIF, Cancel, Replace, Save, More. (Replace's own shown state is set first: it shows
/// only once something is changed.)
fn trim_fit_words(ui: &mut Ui, w: f32, b: [Id; 6], title: Id, hint: Id) -> usize {
    let room = w - 28.0; // (the bar's padding, 14 each side)
    let set = |ui: &mut Ui, id: Id, s: &str| {
        if let Kind::Button { label, .. } = &mut ui.nm(id).kind {
            if label != s {
                *label = s.to_string();
            }
        }
        ui.touch(id);
    };
    let mut pick = TRIM_LEVELS.len() - 1;
    let mut need = 0.0;
    for (i, &(_, rep, save, words, t, g)) in TRIM_LEVELS.iter().enumerate() {
        for (id, word) in [(b[0], fvlang::t("trim.sound")), (b[1], "GIF"), (b[2], fvlang::t("trim.cancel"))] {
            set(ui, id, if words { word } else { "" });
        }
        // GIF: the word or the icon, never both (round 5)
        if let Kind::Button { icon, .. } = &mut ui.nm(b[1]).kind {
            *icon = if words && !util::flag("--gif-both") { None } else { Some(I_GIF) };
        }
        set(ui, b[3], fvlang::tr_from(&["trim.replace"], rep));
        set(ui, b[4], fvlang::tr_from(&["trim.save"], save));
        ui.show(title, t);
        ui.show(b[1], g);
        let parts: Vec<Id> = [title].into_iter().chain(b).filter(|&id| ui.n(id).shown).collect();
        need = parts.iter().map(|&id| ui.measure(id, 1e4, 34.0).0).sum::<f32>() + 4.0 * parts.len().saturating_sub(1) as f32;
        if need <= room {
            pick = i;
            break;
        }
    }
    // the hint: only whole (a cut-off hint reads as a fault), with a gap of its own
    // (measured with its longest text: it changes while a handle is dragged)
    ui.show(hint, true);
    let was = match &ui.n(hint).kind { Kind::Label { text, .. } => text.clone(), _ => String::new() };
    ui.set_text(hint, fvlang::tr(TRIM_HINT_LONGEST));
    let hw = ui.measure(hint, 1e4, 34.0).0;
    ui.set_text(hint, &was);
    ui.show(hint, pick == 0 && need + 4.0 + hw <= room);
    pick
}
const M_GIF: u32 = 10; // + 320 / 480 / 640
const M_DISCORD: u32 = 20; // + 20 / 50 / 500
/// The GIF sizes (1.32.1's words) and Discord's (round 5: "Fits in 10 MB" dropped; 20 MB, 50 MB and 500 MB kept):
/// actions, not settings, so no checkmarks (picking a size just does it; nothing looks selected).
const GIF_SIZES: [(u32, &str); 3] = [(320, "Small GIF (320 pixels)"), (480, "Medium GIF (480 pixels)"), (640, "Large GIF (640 pixels)")];
const DISCORD_SIZES: [(u32, &str); 3] = [(20, "20 MB (without Nitro)"), (50, "50 MB (Nitro Basic)"), (500, "500 MB (Nitro)")];
fn gif_items() -> Vec<MenuItem> {
    GIF_SIZES.iter().map(|&(px, l)| MenuItem::item(M_GIF + px, None, fvlang::tr(l), "")).collect()
}
/// The video menu's "Send to Discord" (the whole video): + 1 the subtitles switch, + 20 / 50 / 500 the sizes.
pub(super) const M_SEND: u32 = 2700;
/// `burn`: Some(on) when the video has subtitles ("Burn in captions" first, as in 1.x).
fn discord_items(burn: Option<bool>) -> Vec<MenuItem> {
    let mut v = Vec::new();
    if let Some(on) = burn {
        v.push(MenuItem::check(M_DISCORD_BURN, fvlang::t("trim.burn"), on));
        v.push(MenuItem::sep());
    }
    v.extend(DISCORD_SIZES.iter().map(|&(mb, l)| MenuItem::item(M_DISCORD + mb, None, fvlang::tr(l), "")));
    v
}

/// Pictures already made for a file are kept by strip.rs; this list only says which files were trimmed this run.
static TRIMMED: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

pub(super) fn strip_cache_forget(p: &Path) {
    TRIMMED.lock().unwrap().retain(|x| x != p);
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Drag {
    Handle(u8),
    Head,
}

pub(super) struct Tile {
    node: Id,
    num: i64,
    img: u32,
}

pub(super) struct SoundPop {
    pub id: Id,
    pub rows: Vec<(Id, Id)>,
    pub separate: Id,
}

pub(super) struct Trim {
    pub path: PathBuf,
    pub dur: f64,
    pub fl: f64,
    pub turn: u32,
    /// Upright aspect (w / h) as shown.
    pub aspect: f32,
    pub a: f64,
    pub b: f64,
    pub sel: u8,
    pub(super) bar: Id,
    title: Id,
    hint: Id,
    b_play: Id,
    b_sound: Id,
    b_gif: Id,
    b_cancel: Id,
    b_replace: Id,
    b_save: Id,
    b_more: Id,
    strip: Id,
    tiles: Vec<Tile>,
    dim_l: Id,
    dim_r: Id,
    frame: Id,
    h_a: Id,
    h_b: Id,
    head: Id,
    t_a: Id,
    t_b: Id,
    map: Id,
    map_part: Id,
    times: Id,
    /// The bars hidden while trimming (shown again after).
    pub(super) hidden: Vec<Id>,
    /// When trim_tick last ran (edge scrolling goes by time, not by ticks).
    last_tick: f64,
    pub drag: Option<Drag>,
    grab: f32,
    /// Trim zoom: the shown part (start, span) and the step's glide (from span, to span, start time, ms).
    vs: f64,
    span: f64,
    level: u32,
    pub(super) glide: Option<(f64, f64, f64, f64)>,
    still_since: Option<f64>,
    /// Where the pointer stopped (trim zoom's stillness is measured from here).
    still_x: f32,
    last_step: f64,
    speed_px: f64,
    last_mouse: (f32, f64),
    mouse_x: f32,
    last_seek: f64,
    pub looping: bool,
    pub sound: Option<SoundPop>,
    pub menu: Option<(Id, u8)>,
    pub replace_dialog: Option<Id>,
    /// the open question is "Replace original without sound"
    pub replace_mute: bool,
    sound_known: bool,
    /// Whole-video tiles: (picture number, image) for the stand-in while a zoomed picture is being made.
    whole: Vec<(i64, u32)>,
    built_w: f32,
}

impl Trim {
    pub(super) fn due(&self) -> f64 {
        if self.glide.is_some() || self.drag.is_some() || crate::strip::waiting() > 0 || !self.sound_known {
            anim::now() + 0.05
        } else {
            f64::INFINITY
        }
    }
    pub(super) fn forget(&mut self, p: &Path) {
        if self.path == p {
            self.whole.clear();
        }
    }
    /// The part's length as saved: from the start's picture to the end of the end's picture.
    fn length(&self) -> f64 {
        (self.b - self.a).max(0.0)
    }
}

fn clock_fine(t: f64, fine: bool) -> String {
    let t = t.max(0.0);
    if fine {
        let cs = (t * 100.0).round() as u64;
        format!("{}:{:02}.{:02}", cs / 6000, cs / 100 % 60, cs % 100)
    } else {
        let ds = (t * 10.0).round() as u64;
        format!("{}:{:02}.{}", ds / 600, ds / 10 % 60, ds % 10)
    }
}

impl Viewer {
    pub(super) fn trimming(&self) -> bool {
        self.ed.trim.is_some()
    }

    /// Ctrl+T: the trim bar (again: leaves it).
    pub(super) fn trim_toggle(&mut self, c: &mut Ctx) {
        if self.trimming() {
            self.trim_end(c);
        } else {
            self.trim_start(c);
        }
    }

    pub(super) fn trim_start(&mut self, c: &mut Ctx) {
        if self.trimming() || self.ed.crop.is_some() {
            return;
        }
        if let Some(f) = self.cur.clone().filter(|f| files::media_of(f) == Some(Media::Video)) {
            if self.player_wait(&f, true) {
                return;
            }
        }
        let Some(p) = self.vid.file.clone().filter(|f| self.cur.as_ref() == Some(f)) else { return };
        let Some(pl) = self.vid.player.as_ref() else { return };
        if pl.audio_only() {
            c.ui.toast(fvlang::t("trim.notVideo"), I_INFO);
            return;
        }
        let dur = pl.duration();
        let fmt = pl.format();
        if dur <= MIN_CLIP {
            c.ui.toast(fvlang::t("trim.tooShort"), I_INFO);
            return;
        }
        if self.vid.mini {
            self.act(c, A::Mini);
        }
        let fps = fmt.as_ref().map(|f| f.fps).filter(|f| *f > 1.0).unwrap_or(30.0);
        if !self.turn_settled(c, &p) {
            return;
        }
        let turn = self.rotations.get(&p).copied().unwrap_or(0).rem_euclid(360) as u32;
        let (uw, uh) = fmt.as_ref().map(|f| f.upright()).unwrap_or((16, 9));
        let (uw, uh) = if turn % 180 == 90 { (uh, uw) } else { (uw, uh) };
        let _ = self.probe_of(&p);
        // the A-B loop, when set, is where the handles start (1.x)
        let (a, b) = match self.vid.ab {
            (Some(a), Some(b)) if b > a + MIN_CLIP => (a, b),
            _ => (0.0, dur),
        };
        let mut hidden = Vec::new();
        for id in self.ch.file_only.iter().copied().chain(self.ch.vbar) {
            if c.ui.alive(id) && c.ui.n(id).shown {
                c.ui.show(id, false);
                hidden.push(id);
            }
        }
        let ids = self.trim_build(c.ui);
        let mut t = Trim {
            path: p.clone(),
            dur,
            fl: 1.0 / fps,
            turn,
            aspect: (uw as f32 / uh.max(1) as f32).clamp(0.3, 4.0),
            a,
            b,
            sel: 0,
            bar: ids[0],
            title: ids[1],
            hint: ids[2],
            b_play: ids[3],
            b_sound: ids[4],
            b_gif: ids[5],
            b_cancel: ids[6],
            b_replace: ids[7],
            b_save: ids[8],
            b_more: ids[9],
            strip: ids[10],
            tiles: Vec::new(),
            dim_l: ids[11],
            dim_r: ids[12],
            frame: ids[13],
            h_a: ids[14],
            h_b: ids[15],
            head: ids[16],
            t_a: ids[17],
            t_b: ids[18],
            map: ids[19],
            map_part: ids[20],
            times: ids[21],
            hidden,
            last_tick: 0.0,
            drag: None,
            grab: 0.0,
            vs: 0.0,
            span: dur,
            level: 0,
            glide: None,
            still_since: None,
            still_x: 0.0,
            last_step: 0.0,
            speed_px: 0.0,
            last_mouse: (0.0, 0.0),
            mouse_x: 0.0,
            last_seek: 0.0,
            // (the player loops the selection the whole time trimming lasts: apply_loop)
            looping: !util::flag("--no-loop-fix"),
            sound: None,
            menu: None,
            replace_dialog: None,
            replace_mute: false,
            sound_known: false,
            whole: Vec::new(),
            built_w: 0.0,
        };
        t.sel = 0;
        self.slide_ends(c);
        self.ed.trim = Some(t);
        self.apply_loop();
        TRIMMED.lock().unwrap().push(p.clone());
        c.ui.layout();
        self.trim_layout(c);
        util::log(&format!("trim: started on {} ({dur:.3} s, {fps:.3} fps)", files::name(&p)));
    }

    pub(super) fn trim_end(&mut self, c: &mut Ctx) {
        let Some(t) = self.ed.trim.take() else { return };
        crate::strip::cancel();
        if let Some(s) = &t.sound {
            if c.ui.alive(s.id) {
                c.ui.remove(s.id);
            }
        }
        if c.ui.alive(t.bar) {
            c.ui.remove(t.bar);
        }
        // (only ids that are still the file's bars: a rebuilt bar's old id may belong to something else by now,
        // ids are reused; sync_hidden then hides what the settings / the window size hide)
        let cur: Vec<Id> = self.ch.file_only.iter().copied().chain(self.ch.vbar).collect();
        for id in t.hidden {
            if c.ui.alive(id) && cur.contains(&id) {
                c.ui.show(id, true);
            }
        }
        self.sync_hidden(c.ui);
        // the loop as it was: Repeat (the whole video), A-B, or none (until 6 Dec 2026 none, so Repeat stopped)
        let _ = t.looping;
        self.apply_loop();
        self.sync_video_ui(c.ui);
        self.fit_info(c.ui);
        self.trim_fit(c, false);
        util::log("trim: ended");
    }

    /// The bar's nodes (in the order `trim_start` takes them).
    fn trim_build(&mut self, ui: &mut Ui) -> Vec<Id> {
        let w = (ui.w - 32.0).min(BAR_MAX).max(280.0);
        let rf = ui.theme.r_float.min(24.0);
        let bar = ui.add(ui.root, Kind::Panel { fill: Fill::GlassBar(false), radius: rf, edge: true, shadow: true }, Style::col().w(Size::Px(w)).pad(14.0, 8.0, 14.0, 6.0).gap(6.0).abs(Align::Center, Align::End, 0.0, 16.0));
        ui.set_name(bar, fvlang::t("trim.barName"), "");
        ui.make_layer(bar, 40.0);
        let r1 = ui.add(bar, Kind::Spacer, Style::row().w(Size::Fill(1.0)).h(Size::Px(34.0)).gap(4.0).align(Align::Center));
        let title = ui.add(r1, Kind::Label { text: fvlang::t("action.trim").into(), role: TextRole::Strong, wrap: false }, Style::leaf());
        let hint = ui.add(r1, Kind::Label { text: String::new(), role: TextRole::Caption2, wrap: false }, Style::leaf().w(Size::Fill(1.0)).pad(10.0, 0.0, 6.0, 0.0));
        let btn = |ui: &mut Ui, label: &str, icon: char, look: BtnLook, tip: &str| {
            let b = ui.add(r1, Kind::Button { label: label.into(), icon: Some(icon), look, toggle: None, on: Anim::new(0.0) }, Style::leaf().h(Size::Px(32.0)));
            ui.set_name(b, if label.is_empty() { tip } else { label }, tip);
            b
        };
        let b_sound = btn(ui, fvlang::t("trim.sound"), I_SOUND, BtnLook::Subtle, fvlang::t("trim.soundTip"));
        let b_gif = btn(ui, "GIF", I_GIF, BtnLook::Subtle, fvlang::t("trim.gifTip"));
        let b_cancel = btn(ui, fvlang::t("trim.cancel"), I_CANCEL, BtnLook::Subtle, fvlang::t("crop.cancelTip"));
        let b_replace = btn(ui, fvlang::t("trim.replace"), I_REPLACE, BtnLook::Standard, fvlang::t("trim.replaceTip"));
        let b_save = btn(ui, fvlang::t("trim.save"), I_SAVE, BtnLook::Accent, fvlang::t("trim.saveTip"));
        let b_more = btn(ui, "", '\u{E70D}', BtnLook::Subtle, fvlang::t("trim.moreTip"));
        // (Replace original shows once something is changed: trim_words)
        ui.show(b_replace, false);
        let r2 = ui.add(bar, Kind::Spacer, Style::row().w(Size::Fill(1.0)).h(Size::Px(STRIP_H)).gap(8.0).align(Align::Center));
        let b_play = ui.add(r2, Kind::Button { label: String::new(), icon: Some(I_PLAY), look: BtnLook::Standard, toggle: None, on: Anim::new(0.0) }, Style::leaf().w(Size::Px(40.0)).h(Size::Px(40.0)));
        ui.set_name(b_play, fvlang::t("trim.playSel"), fvlang::t("trim.playSelTip"));
        let strip = ui.add(r2, Kind::Panel { fill: Fill::None, radius: 0.0, edge: false, shadow: false }, Style::stack().w(Size::Fill(1.0)).h(Size::Px(STRIP_H)));
        ui.set_name(strip, fvlang::t("trim.filmstrip"), "");
        let part = |ui: &mut Ui, k: u8| ui.add(strip, Kind::Panel { fill: Fill::Trim(k), radius: 0.0, edge: false, shadow: false }, Style::leaf().w(Size::Px(1.0)).h(Size::Px(STRIP_H)).abs(Align::Start, Align::Start, 0.0, 0.0));
        let dim_l = part(ui, 0);
        let dim_r = part(ui, 0);
        let frame = part(ui, 1);
        let h_a = part(ui, 2);
        let h_b = part(ui, 2);
        let head = part(ui, 3);
        let map = part(ui, 4);
        let map_part = part(ui, 5);
        let times = ui.add(bar, Kind::Spacer, Style::stack().w(Size::Fill(1.0)).h(Size::Px(16.0)));
        let lab = |ui: &mut Ui| ui.add(times, Kind::Label { text: String::new(), role: TextRole::Caption2, wrap: false }, Style::leaf().abs(Align::Start, Align::Start, 0.0, 0.0));
        let t_a = lab(ui);
        let t_b = lab(ui);
        let mo = ui.theme.motion.clone();
        let l = ui.layer(bar);
        l.opacity.set(0.0);
        l.opacity.to_comp(1.0, mo.ms(mo.fast), Curve::Out3);
        if mo.moves() {
            l.dy.set(10.0);
            l.dy.to_comp(0.0, mo.ms(mo.normal), Curve::Out3);
        }
        vec![bar, title, hint, b_play, b_sound, b_gif, b_cancel, b_replace, b_save, b_more, strip, dim_l, dim_r, frame, h_a, h_b, head, t_a, t_b, map, map_part, times]
    }

    /// The strip's track: left and right x (DIPs) where times go.
    fn trim_track(&self, ui: &Ui) -> (f32, f32) {
        let Some(t) = &self.ed.trim else { return (0.0, 1.0) };
        let r = ui.n(t.strip).rect;
        (r.x + HANDLE, (r.r() - HANDLE).max(r.x + HANDLE + 1.0))
    }

    fn trim_x(&self, ui: &Ui, time: f64) -> f32 {
        let Some(t) = &self.ed.trim else { return 0.0 };
        let (x0, x1) = self.trim_track(ui);
        x0 + ((time - t.vs) / t.span.max(1e-6)) as f32 * (x1 - x0)
    }

    fn trim_time(&self, ui: &Ui, x: f32) -> f64 {
        let Some(t) = &self.ed.trim else { return 0.0 };
        let (x0, x1) = self.trim_track(ui);
        t.vs + ((x - x0) / (x1 - x0)) as f64 * t.span
    }

    /// Sizes the bar to the window (1.32.1's SizeTrimBar) and places everything on the strip.
    pub(super) fn trim_layout(&mut self, c: &mut Ctx) {
        let Some(t) = self.ed.trim.as_ref() else { return };
        let ui = &mut *c.ui;
        let w = (ui.w - 32.0).min(BAR_MAX).max(280.0);
        let (b_sound, b_replace, path) = (t.b_sound, t.b_replace, t.path.clone());
        // the Sound button: only for a video with 2+ sources (once the probe knows)
        let probe = self.ed.probes.lock().unwrap().get(&path).cloned();
        let sound_on = probe.as_ref().map(|pr| pr.as_ref().map(|i| i.sound.names.len()).unwrap_or(0) >= 2).unwrap_or(false);
        let rebuild = (t.built_w - w).abs() > 0.5 || ui.n(b_sound).shown != sound_on || ui.n(b_replace).shown != self.trim_changed();
        if rebuild {
            self.trim_words(c, w, sound_on);
        }
        let t = self.ed.trim.as_mut().unwrap();
        t.built_w = w;
        if probe.is_some() {
            t.sound_known = true;
        }
        self.trim_place(c);
        self.trim_tiles(c);
        // the picture fits above it (a new window height too; nothing happens when it already does)
        self.trim_fit(c, true);
    }

    /// Something the clip would change: a part cut off, a turn, or a speed kept. Replace original shows only then
    /// (round 5: Replace original shows only once something has actually been changed; with nothing
    /// changed it makes no sense). The Sound panel's volumes don't count: Replace keeps every track as it is.
    /// `--replace-always`: shown the whole time (before round 5).
    fn trim_changed(&self) -> bool {
        let Some(t) = &self.ed.trim else { return false };
        let cut = t.a > t.fl * 0.31 || t.b < t.dur - 1e-6;
        let speed = (self.vid.speed - 1.0).abs() > 0.001 && self.s.keep_speed;
        cut || t.turn != 0 || speed || util::flag("--replace-always")
    }

    /// The top row for this width: Sound and Replace shown or not, then each button's words (trim_fit_words).
    fn trim_words(&mut self, c: &mut Ctx, w: f32, sound_on: bool) {
        let changed = self.trim_changed();
        let Some(t) = self.ed.trim.as_ref() else { return };
        let (b_sound, b_gif, b_cancel, b_replace, b_save, b_more, bar, hint, title) = (t.b_sound, t.b_gif, t.b_cancel, t.b_replace, t.b_save, t.b_more, t.bar, t.hint, t.title);
        // 2.0.0 (final check): the row is fitted with the title at its longest ("Trim  10.0 s": the whole video),
        // not with the bare word it holds while the bar is built: in a narrow window the title was cut to "Tri..."
        // (`--trim-title-old` = before)
        let longest = fvlang::tf("trim.title", &[("length", &(secs_text(t.dur)).to_string())]);
        let ui = &mut *c.ui;
        let was = match &ui.n(title).kind { Kind::Label { text, .. } => text.clone(), _ => String::new() };
        let fit_title = !util::flag("--trim-title-old") && longest.chars().count() > was.chars().count();
        if fit_title {
            ui.set_text(title, &longest);
        }
        ui.nm(bar).style.w = Size::Px(w);
        ui.show(b_sound, sound_on);
        ui.show(b_replace, changed);
        let lv = trim_fit_words(ui, w, [b_sound, b_gif, b_cancel, b_replace, b_save, b_more], title, hint);
        if fit_title {
            ui.set_text(title, &was);
        }
        util::log(&format!("trim bar: {w:.0} DIPs wide: {}{}", TRIM_LEVELS[lv].0, if changed { "" } else { " (nothing changed: no Replace)" }));
        ui.structure_changed();
        ui.layout();
        // the Info pane stops above the trim bar
        self.fit_info(c.ui);
    }

    /// The picture above the trim bar (on) or back to filling the window (off), gliding like cropping.
    pub(super) fn trim_fit(&mut self, c: &mut Ctx, on: bool) {
        let r = c.ui.n(self.stage).rect;
        let bar_top = self.ed.trim.as_ref().filter(|t| c.ui.alive(t.bar)).map(|t| c.ui.n(t.bar).rect.y);
        let ms = if c.ui.theme.motion.moves() { c.ui.theme.motion.ms(c.ui.theme.motion.normal) } else { 0.0 };
        let (z, dy) = match (on, bar_top) {
            (true, Some(top)) if top > r.y + 60.0 => {
                // the room: from the stage's top to 10 DIPs above the bar
                let room_b = (r.b() - (top - 10.0)).max(0.0);
                let s = match &c.ui.n(self.stage).kind {
                    Kind::Image { w, h, rot, max_fit, .. } => {
                        let band = crate::util::Rect::new(r.x, r.y, r.w, (r.h - room_b).max(10.0));
                        let full = crate::paint::image_scale(r, *w, *h, rot.target(), *max_fit).0;
                        let fit = crate::paint::image_scale(band, *w, *h, rot.target(), *max_fit).0;
                        if full > 0.0 { (fit / full).min(1.0) } else { 1.0 }
                    }
                    _ => 1.0,
                };
                (s, -room_b / 2.0)
            }
            _ => (1.0, 0.0),
        };
        let mut changed = false;
        if let Kind::Image { zoom, px, py, .. } = &mut c.ui.nm(self.stage).kind {
            if (zoom.target() - z).abs() > 0.0005 || (py.target() - dy).abs() > 0.25 || px.target().abs() > 0.25 {
                zoom.to(z, ms, Curve::Out3);
                px.to(0.0, ms, Curve::Out3);
                py.to(dy, ms, Curve::Out3);
                changed = true;
            }
        }
        if changed {
            c.ui.base_dirty = true;
            self.update_zoom_label(c.ui);
        }
    }

    /// Handles, dimmed parts, frame, playhead, times and the zoom map from the current values.
    fn trim_place(&mut self, c: &mut Ctx) {
        // Replace original comes as soon as something is changed (and goes when it's all back)
        if let Some(t) = self.ed.trim.as_ref().filter(|t| t.built_w > 0.0) {
            if c.ui.n(t.b_replace).shown != self.trim_changed() {
                let (w, s) = (t.built_w, c.ui.n(t.b_sound).shown);
                self.trim_words(c, w, s);
            }
        }
        let pos = self.vid.player.as_ref().map(|p| p.position()).unwrap_or(0.0);
        let ui_r = c.ui.n(self.ed.trim.as_ref().unwrap().strip).rect;
        let (x0, x1) = self.trim_track(c.ui);
        let (xa, xb, xp) = {
            let t = self.ed.trim.as_ref().unwrap();
            (self.trim_x(c.ui, t.a), self.trim_x(c.ui, t.b), self.trim_x(c.ui, pos))
        };
        let t = self.ed.trim.as_ref().unwrap();
        let ui = &mut *c.ui;
        let (sx, sw) = (ui_r.x, ui_r.w);
        let clampx = |x: f32| x.clamp_ok(x0, x1);
        let (ca, cb) = (clampx(xa), clampx(xb));
        let set = |ui: &mut Ui, id: Id, x: f32, w: f32, y: f32, h: f32, on: bool| {
            let n = ui.nm(id);
            n.style.abs = Some(crate::ui::Abs { h: Align::Start, v: Align::Start, x: x - sx, y, x2: 0.0, y2: 0.0 });
            n.style.w = Size::Px(w.max(0.0));
            n.style.h = Size::Px(h);
            ui.show(id, on);
            ui.touch(id);
        };
        let zoomed = t.span < t.dur * 0.999;
        set(ui, t.dim_l, x0, (ca - x0).max(0.0), 0.0, STRIP_H, ca > x0 + 0.5);
        set(ui, t.dim_r, cb, (x1 - cb).max(0.0), 0.0, STRIP_H, cb < x1 - 0.5);
        set(ui, t.frame, ca, cb - ca, 0.0, STRIP_H, cb > ca);
        let on_a = xa >= x0 - 0.5 && xa <= x1 + 0.5;
        let on_b = xb >= x0 - 0.5 && xb <= x1 + 0.5;
        set(ui, t.h_a, xa - HANDLE, HANDLE, 0.0, STRIP_H, on_a);
        set(ui, t.h_b, xb, HANDLE, 0.0, STRIP_H, on_b);
        // the handle the arrow keys move has the longer grip (1.32.1)
        let (ka, kb) = if t.sel == 0 { (7u8, 6u8) } else { (2u8, 8u8) };
        for (id, k) in [(t.h_a, ka), (t.h_b, kb)] {
            if let Kind::Panel { fill, .. } = &mut ui.nm(id).kind {
                *fill = Fill::Trim(k);
            }
        }
        set(ui, t.head, xp - 1.0, 2.0, -3.0, STRIP_H + 6.0, xp >= x0 && xp <= x1 && t.drag != Some(Drag::Handle(0)) && t.drag != Some(Drag::Handle(1)));
        // the zoom map: the whole video as a thin line, the shown part in the accent colour
        let mw = sw - 2.0 * HANDLE;
        set(ui, t.map, sx + HANDLE, mw, -6.0, 3.0, zoomed);
        let (m0, m1) = ((t.vs / t.dur) as f32, ((t.vs + t.span) / t.dur) as f32);
        set(ui, t.map_part, sx + HANDLE + m0 * mw, ((m1 - m0) * mw).max(3.0), -6.0, 3.0, zoomed);
        // times under the handles (kept apart and inside the bar)
        let fine = t.span <= t.dur / 4.9;
        let (ta, tb) = (clock_fine(t.a, fine), clock_fine(t.b, fine));
        let tw = if fine { 58.0 } else { 46.0 };
        let mut la = (xa - tw / 2.0).clamp_ok(sx, sx + sw - tw);
        let mut lb = (xb - tw / 2.0).clamp_ok(sx, sx + sw - tw);
        if lb < la + tw + 4.0 {
            let mid = (la + lb) / 2.0;
            la = (mid - tw - 2.0).max(sx);
            lb = (la + tw + 4.0).min(sx + sw - tw);
        }
        let times_x = ui.n(t.times).rect.x;
        for (id, x, s, on) in [(t.t_a, la, ta, on_a), (t.t_b, lb, tb, on_b)] {
            ui.set_text(id, &s);
            ui.nm(id).style.abs = Some(crate::ui::Abs { h: Align::Start, v: Align::Start, x: x - times_x, y: 0.0, x2: 0.0, y2: 0.0 });
            ui.show(id, on);
        }
        let len = t.length();
        let title = fvlang::tf("trim.title", &[("length", &(secs_text(len)).to_string())]);
        ui.set_text(t.title, &title);
        let can_zoom = self.trim_finest() < t.dur * 0.67;
        let hint = match (t.drag, zoomed) {
            (Some(Drag::Handle(_)), true) => fvlang::tr(TRIM_HINT_LONGEST),
            (Some(Drag::Handle(_)), false) if can_zoom => fvlang::t("trim.hintHold"),
            _ => fvlang::t("trim.hintDrag"),
        };
        ui.set_text(t.hint, hint);
        // only the trim bar is drawn again (its own layer), never the whole window: this runs every frame while the
        // video plays (the playhead) and every move of a handle (5 Dec 2026: was a full redraw each time)
        let bar = t.bar;
        ui.layout_dirty = true;
        ui.a11y_dirty = true;
        ui.layout();
        ui.touch(bar);
        let play_icon = if self.vid.player.as_ref().map(|p| p.playing()).unwrap_or(false) && t.looping { I_PAUSE } else { I_PLAY };
        let bp = t.b_play;
        c.ui.set_icon(bp, play_icon);
    }

    /// The one zoomed-in span: FRAME_PX DIPs per picture over the track.
    fn trim_finest(&self) -> f64 {
        let Some(t) = &self.ed.trim else { return 1.0 };
        let w = (t.built_w as f64 - 28.0 - 48.0 - 2.0 * HANDLE as f64).max(100.0);
        t.fl * w / FRAME_PX
    }

    /// The filmstrip's pictures for the shown part: evenly over the track, each the picture at its middle.
    fn trim_tiles(&mut self, c: &mut Ctx) {
        let (x0, x1) = self.trim_track(c.ui);
        let scale = c.ui.scale;
        let hwnd = self.hwnd;
        let Some(t) = self.ed.trim.as_mut() else { return };
        let ui = &mut *c.ui;
        let tile_w = (STRIP_H * t.aspect).clamp(24.0, 120.0);
        let n = (((x1 - x0) / tile_w).ceil() as usize).clamp(1, 80);
        let tw = (x1 - x0) / n as f32;
        let sx = ui.n(t.strip).rect.x;
        let h_px = ((STRIP_H * scale).round() as u32).max(16);
        let whole = t.span >= t.dur * 0.999;
        // at the finest step each tile is one picture on the picture grid (they stretch while a step glides)
        let nums: Vec<i64> = (0..n)
            .map(|i| {
                let tm = t.vs + (i as f64 + 0.5) * t.span / n as f64;
                ((tm / t.fl).floor() as i64).clamp(0, ((t.dur / t.fl).ceil() as i64 - 1).max(0))
            })
            .collect();
        while t.tiles.len() < n {
            let node = ui.add(t.strip, Kind::Image { id: 0, w: 16.0, h: 9.0, opacity: Anim::new(1.0), zoom: Anim::new(1.0), px: Anim::new(0.0), py: Anim::new(0.0), rot: Anim::new(0.0), max_fit: f32::INFINITY }, Style::leaf().abs(Align::Start, Align::Start, 0.0, 0.0));
            // tiles go under the dims / handles (the strip's first children)
            if let Some(par) = ui.nm(node).parent {
                let ch = &mut ui.nm(par).children;
                if let Some(at) = ch.iter().position(|&k| k == node) {
                    let k = ch.remove(at);
                    ch.insert(0, k);
                }
            }
            t.tiles.push(Tile { node, num: -1, img: 0 });
        }
        while t.tiles.len() > n {
            let tl = t.tiles.pop().unwrap();
            ui.remove(tl.node);
        }
        let mut want = Vec::new();
        for (i, tl) in t.tiles.iter_mut().enumerate() {
            let num = nums[i];
            let img = crate::strip::cached(&t.path, num, h_px, t.turn).filter(|&x| x != 0);
            if img.is_none() {
                want.push(num);
            }
            // stand-in: the nearest whole-video picture
            let shown = img.or_else(|| t.whole.iter().min_by_key(|(k, _)| (k - num).abs()).map(|(_, im)| *im)).unwrap_or(0);
            tl.num = num;
            tl.img = shown;
            let node = ui.nm(tl.node);
            node.style.abs = Some(crate::ui::Abs { h: Align::Start, v: Align::Start, x: x0 + i as f32 * tw - sx, y: 0.0, x2: 0.0, y2: 0.0 });
            node.style.w = Size::Px(tw + 0.5);
            node.style.h = Size::Px(STRIP_H);
            if let Kind::Image { id, w, h, .. } = &mut node.kind {
                *id = shown;
                *w = t.aspect * 100.0;
                *h = 100.0;
            }
            ui.touch(tl.node);
            if whole && img.is_some() && !t.whole.iter().any(|(k, _)| *k == num) {
                t.whole.push((num, img.unwrap()));
            }
        }
        let strip = t.strip;
        ui.layout_dirty = true;
        ui.layout();
        ui.touch(strip);
        if !want.is_empty() {
            crate::strip::request(&t.path, &want, t.fl, h_px, t.turn, hwnd, &c.gfx.tx);
        }
    }

    /// A filmstrip picture arrived (strip.rs WM_APP_STRIP).
    pub(super) fn trim_picture(&mut self, c: &mut Ctx) {
        if self.trimming() {
            self.trim_tiles(c);
        }
    }

    // ------------------------------------------------------------------ mouse

    /// A press on the strip: a handle (the nearer one within reach) or the moment under the pointer.
    /// The filmstrip and its handles take presses (window.rs asks before the bar's panel would take them).
    pub(super) fn trim_takes(&self, ui: &Ui, x: f32, y: f32) -> bool {
        let Some(t) = self.ed.trim.as_ref() else { return false };
        if !ui.alive(t.strip) {
            return false;
        }
        let r = ui.n(t.strip).rect;
        x >= r.x - 4.0 && x <= r.r() + 4.0 && y >= r.y - 8.0 && y <= r.b() + 8.0
    }

    pub(super) fn trim_press(&mut self, c: &mut Ctx, x: f32, y: f32) -> bool {
        if !self.trim_takes(c.ui, x, y) {
            return false;
        }
        let Some(t) = self.ed.trim.as_ref() else { return false };
        let (xa, xb) = (self.trim_x(c.ui, t.a), self.trim_x(c.ui, t.b));
        let (da, db) = ((x - (xa - HANDLE / 2.0)).abs(), (x - (xb + HANDLE / 2.0)).abs());
        let reach = HANDLE + 6.0;
        let which = if da <= reach && (da <= db || db > reach) {
            Some(0u8)
        } else if db <= reach {
            Some(1u8)
        } else {
            None
        };
        let now = anim::now();
        let t = self.ed.trim.as_mut().unwrap();
        t.last_mouse = (x, now);
        t.mouse_x = x;
        t.speed_px = 0.0;
        t.still_since = Some(now);
        t.still_x = x;
        match which {
            Some(h) => {
                t.drag = Some(Drag::Handle(h));
                t.sel = h;
                t.grab = x - if h == 0 { xa } else { xb };
                if let Some(pl) = &self.vid.player {
                    pl.set_playing(false);
                }
                self.trim_show_handle(c, h, true);
            }
            None => {
                t.drag = Some(Drag::Head);
                let tm = self.trim_time(c.ui, x).clamp(0.0, self.ed.trim.as_ref().unwrap().dur);
                if let Some(pl) = &self.vid.player {
                    pl.seek(tm);
                }
            }
        }
        self.trim_place(c);
        true
    }

    pub(super) fn trim_drag(&mut self, c: &mut Ctx, x: f32) {
        let now = anim::now();
        let Some(t) = self.ed.trim.as_mut() else { return };
        let (lx, lt) = t.last_mouse;
        let dt = (now - lt).max(1e-3);
        let inst = ((x - lx).abs() as f64) / dt;
        // smoothed over ~60 ms
        let k = (dt / 0.06).min(1.0);
        t.speed_px = t.speed_px * (1.0 - k) + inst * k;
        t.last_mouse = (x, now);
        t.mouse_x = x;
        // still: within STILL_PX of where it stopped; a move further starts the wait again (a slow move never zooms)
        if util::flag("--no-still-fix") {
            // (test control: the old rule, under 90 px/s = still)
            if t.speed_px >= 90.0 {
                t.still_since = None;
            } else if t.still_since.is_none() {
                t.still_since = Some(now);
            }
        } else if (x - t.still_x).abs() > STILL_PX {
            t.still_x = x;
            t.still_since = Some(now);
        }
        match t.drag {
            Some(Drag::Handle(h)) => self.trim_handle_to(c, h, x),
            Some(Drag::Head) => {
                // (at most ~25 jumps a second, like the handles; where it is let go always)
                let t = self.ed.trim.as_mut().unwrap();
                if now - t.last_seek >= 0.04 {
                    t.last_seek = now;
                    self.trim_head_to(c, x);
                }
                self.trim_place(c);
            }
            None => {}
        }
    }

    fn trim_head_to(&mut self, c: &mut Ctx, x: f32) {
        let tm = self.trim_time(c.ui, x).clamp(0.0, self.ed.trim.as_ref().unwrap().dur);
        if let Some(pl) = &self.vid.player {
            pl.seek(tm);
        }
    }

    pub(super) fn trim_release(&mut self, c: &mut Ctx) {
        let Some(t) = self.ed.trim.as_mut() else { return };
        let was = t.drag.take();
        t.still_since = None;
        let zoomed = t.span < t.dur * 0.999;
        if matches!(was, Some(Drag::Head)) {
            let x = self.ed.trim.as_ref().unwrap().mouse_x;
            self.trim_head_to(c, x);
        }
        let Some(t) = self.ed.trim.as_mut() else { return };
        if let Some(Drag::Handle(h)) = was {
            if zoomed {
                t.level = 0;
                let from = t.span;
                let dur = t.dur;
                t.glide = Some((from, dur, anim::now(), 0.0));
                t.vs = 0.0;
                t.span = dur;
            }
            self.trim_show_handle(c, h, true);
            if self.ed.trim.as_ref().map(|t| t.looping).unwrap_or(false) {
                self.trim_loop_update();
            }
        }
        self.trim_layout(c);
    }

    /// Moves handle `h` so it sits under the pointer (its grab kept), within the shown part and the other handle.
    fn trim_handle_to(&mut self, c: &mut Ctx, h: u8, x: f32) {
        let (x0, x1) = self.trim_track(c.ui);
        let finest = self.trim_finest();
        let Some(t) = self.ed.trim.as_ref() else { return };
        let hx = (x - t.grab).clamp_ok(x0, x1);
        let mut tm = self.trim_time(c.ui, hx);
        let t = self.ed.trim.as_mut().unwrap();
        // zoomed in: on the picture grid (the start keeps the picture it is on, the end keeps its own)
        let _ = finest;
        if t.span < t.dur * 0.999 {
            let k = (tm / t.fl).round();
            tm = if h == 0 { k * t.fl - t.fl * 0.3 } else { k * t.fl + t.fl * 0.3 };
        }
        if h == 0 {
            t.a = tm.clamp(0.0, (t.b - MIN_CLIP).max(0.0));
        } else {
            t.b = tm.clamp((t.a + MIN_CLIP).min(t.dur), t.dur);
        }
        self.trim_show_handle(c, h, false);
        self.trim_place(c);
    }

    /// The viewer shows the handle's picture (at most ~25 jumps a second while dragging; the last one always).
    fn trim_show_handle(&mut self, _c: &mut Ctx, h: u8, last: bool) {
        let now = anim::now();
        let Some(t) = self.ed.trim.as_mut() else { return };
        if !last && now - t.last_seek < crate::util::arg("--trim-seek-ms").and_then(|s| s.parse::<f64>().ok()).map(|m| m / 1000.0).unwrap_or(0.04) {
            return;
        }
        t.last_seek = now;
        // the start: its first kept picture; the end: its last kept picture
        let at = if h == 0 { (t.a + t.fl * 0.45).min(t.dur) } else { t.b.min(t.dur - t.fl * 0.2).max(0.0) };
        if let Some(pl) = &self.vid.player {
            pl.seek(at);
        }
    }

    /// Every 50 ms while dragging / gliding (timers): trim zoom's steps, the glide, scrolling at the ends.
    pub(super) fn trim_tick(&mut self, c: &mut Ctx) {
        if !self.trimming() {
            return;
        }
        let now = anim::now();
        let (x0, x1) = self.trim_track(c.ui);
        let finest = self.trim_finest();
        let mo_ms = c.ui.theme.motion.ms(c.ui.theme.motion.normal).max(1.0) as f64 / 1000.0;
        let mut relayout = false;
        {
            let t = self.ed.trim.as_mut().unwrap();
            // edge scrolling: 2% of the span per 60 Hz tick, by the time since the last tick (the same on any screen),
            // never more than two ticks' worth at once (after a stall)
            let dt = now - t.last_tick;
            let ticks = if t.last_tick > 0.0 && dt < 0.25 { (dt * 60.0).clamp(0.0, 2.0) } else { 1.0 };
            t.last_tick = now;
            if !t.sound_known {
                relayout = true;
            }
            if let Some(Drag::Handle(h)) = t.drag {
                // (the speed decays without moves: a fast move zooms out, a stop then never reads as fast)
                if now - t.last_mouse.1 > 0.06 {
                    t.speed_px *= 0.5;
                    if util::flag("--no-still-fix") && t.speed_px < 90.0 && t.still_since.is_none() {
                        t.still_since = Some(now);
                    }
                }
                let ht = if h == 0 { t.a } else { t.b };
                let frac = ((t.mouse_x - t.grab - x0) / (x1 - x0)).clamp(0.0, 1.0) as f64;
                // ONE level: in once (held still), out to the whole video (a fast move); never further in
                let mut want_span = None;
                let whole = t.span >= t.dur * 0.999;
                if t.still_since.map(|s| now - s >= STILL_S).unwrap_or(false) && whole && finest < t.dur * 0.67 && t.glide.is_none() {
                    want_span = Some(finest);
                    t.still_since = Some(now);
                } else if t.speed_px > 900.0 && !whole && now - t.last_step >= 0.2 && t.glide.is_none() {
                    want_span = Some(t.dur);
                }
                if let Some(s) = want_span {
                    t.last_step = now;
                    t.level = if s >= t.dur * 0.999 { 0 } else { 1 };
                    t.glide = Some((t.span, s, now, mo_ms));
                    util::log(&format!("trim zoom: {:.3} s -> {s:.3} s shown", t.span));
                }
                // (while the span glides the shown part is placed so the handle stays under the pointer; after that it
                // stays where it is and the handle moves with the pointer. 5 Dec 2026: it was placed EVERY tick, so
                // the handle took its time from the shown part and the shown part from the handle: zoomed in, the
                // handle never moved, the filmstrip slid under it instead)
                let gliding = t.glide.is_some();
                if let Some((from, to, st, d)) = t.glide {
                    let p = if d <= 0.0 { 1.0 } else { ((now - st) / d).clamp(0.0, 1.0) };
                    let e = 1.0 - (1.0 - p).powi(3);
                    // evenly in zoom: geometric between the spans
                    t.span = from * (to / from).powf(e);
                    if p >= 1.0 {
                        t.span = to;
                        t.glide = None;
                        // the still wait counts from here: after a fast move the whole video shows for STILL_S
                        // before holding still zooms in again (round 3: it zoomed back in 0.15 s after the glide)
                        if t.still_since.is_some() && !util::flag("--no-still-fix") {
                            t.still_since = Some(now);
                        }
                    }
                    relayout = true;
                }
                if t.span < t.dur * 0.999 {
                    let mut vs = if gliding { ht - frac * t.span } else { t.vs };
                    // near the ends of a zoomed bar: scroll on (faster further out)
                    let m = t.mouse_x - t.grab;
                    let edge = 24.0;
                    if m < x0 + edge {
                        vs -= t.span * 0.02 * ticks * ((x0 + edge - m) / edge).min(2.0) as f64;
                    } else if m > x1 - edge {
                        vs += t.span * 0.02 * ticks * ((m - (x1 - edge)) / edge).min(2.0) as f64;
                    }
                    t.vs = vs.clamp(0.0, (t.dur - t.span).max(0.0));
                } else {
                    t.vs = 0.0;
                }
            } else if let Some((from, to, st, _)) = t.glide {
                // let go: straight back to the whole video
                let _ = (from, to, st);
                t.glide = None;
                t.span = t.dur;
                t.vs = 0.0;
                relayout = true;
            }
        }
        let drag = self.ed.trim.as_ref().and_then(|t| t.drag);
        if let Some(Drag::Handle(h)) = drag {
            let mx = self.ed.trim.as_ref().unwrap().mouse_x;
            self.trim_handle_to(c, h, mx);
        }
        if relayout {
            self.trim_layout(c);
        } else {
            self.trim_place(c);
        }
    }

    /// Every frame while trimming (from video_tick): the playhead follows the video.
    pub(super) fn trim_frame(&mut self, c: &mut Ctx) {
        if self.trimming() && self.vid.player.as_ref().map(|p| p.playing()).unwrap_or(false) {
            self.trim_place(c);
        }
    }

    // ------------------------------------------------------------------ keys

    /// Keys while trimming; true = used (navigation keys are always swallowed: next / previous are off).
    pub(super) fn trim_key(&mut self, c: &mut Ctx, vk: u16, shift: bool, ctrl: bool) -> bool {
        if !self.trimming() {
            return false;
        }
        use windows::Win32::UI::Input::KeyboardAndMouse::*;
        let v = VIRTUAL_KEY(vk);
        if self.key_is(vk, shift, ctrl, "trim") {
            self.trim_end(c);
            return true;
        }
        match v {
            VK_ESCAPE => self.trim_end(c),
            VK_RETURN => self.trim_save(c, fvengine::Goal::KeepQuality),
            VK_SPACE => self.trim_play(c, false),
            VK_TAB => {
                let t = self.ed.trim.as_mut().unwrap();
                t.sel = 1 - t.sel;
                let h = t.sel;
                self.trim_show_handle(c, h, true);
            }
            VK_LEFT | VK_RIGHT => {
                let t = self.ed.trim.as_mut().unwrap();
                let step = if shift { 1.0 } else { t.fl };
                let d = if v == VK_LEFT { -step } else { step };
                if t.sel == 0 {
                    t.a = (t.a + d).clamp(0.0, (t.b - MIN_CLIP).max(0.0));
                } else {
                    t.b = (t.b + d).clamp((t.a + MIN_CLIP).min(t.dur), t.dur);
                }
                let h = t.sel;
                self.trim_show_handle(c, h, true);
                if self.ed.trim.as_ref().unwrap().looping {
                    self.trim_loop_update();
                }
            }
            VK_OEM_4 | VK_OEM_6 => {
                // [ and ]: a handle at the current moment
                let pos = self.vid.player.as_ref().map(|p| p.position()).unwrap_or(0.0);
                let t = self.ed.trim.as_mut().unwrap();
                if v == VK_OEM_4 {
                    t.a = pos.clamp(0.0, (t.b - MIN_CLIP).max(0.0));
                    t.sel = 0;
                } else {
                    t.b = (pos + t.fl * 0.3).clamp((t.a + MIN_CLIP).min(t.dur), t.dur);
                    t.sel = 1;
                }
                // 2.0.0 (final check): the playing loop takes the new end at once, as after an arrow key or a drag
                // (it went on to the old end until the next arrow or drag, while Save used the new one)
                if t.looping && !crate::util::flag("--trim-bracket-old") {
                    self.trim_loop_update();
                }
            }
            _ => {
                // the file must not change while trimming (PageUp / PageDown / Home / End are next / previous / first /
                // last); other keys (volume Up / Down, mute...) still work
                for a in ["next", "previous", "first", "last", "shuffle", "grid", "delete", "crop", "mini", "rotate", "rotateLeft", "saveRotation", "zoomIn", "zoomOut", "fit", "actualSize"] {
                    if self.key_is(vk, shift, ctrl, a) {
                        return true;
                    }
                }
                return false;
            }
        }
        if self.trimming() {
            self.trim_place(c);
        }
        true
    }

    // ------------------------------------------------------------------ play selection

    /// Play selection: the part over and over (again: pause). `button` = the strip's play button.
    pub(super) fn trim_play(&mut self, c: &mut Ctx, button: bool) {
        let Some(pl) = &self.vid.player else { return };
        let Some(t) = self.ed.trim.as_mut() else { return };
        if pl.playing() {
            pl.set_playing(false);
        } else {
            let _ = button;
            t.looping = true;
            pl.set_loop(Some((t.a, t.b)));
            let pos = pl.position();
            if pos < t.a || pos >= t.b - t.fl * 0.5 {
                pl.seek(t.a + t.fl * 0.45);
            }
            pl.set_playing(true);
        }
        self.sync_video_ui(c.ui);
        self.trim_place(c);
    }

    fn trim_loop_update(&mut self) {
        if let (Some(pl), Some(t)) = (&self.vid.player, &self.ed.trim) {
            pl.set_loop(Some((t.a, t.b)));
        }
    }

    // ------------------------------------------------------------------ buttons, menus, the Sound panel

    pub(super) fn trim_event(&mut self, c: &mut Ctx, ev: &Ev) -> bool {
        let Some(t) = self.ed.trim.as_ref() else { return false };
        let (b_play, b_sound, b_gif, b_cancel, b_replace, b_save, b_more) = (t.b_play, t.b_sound, t.b_gif, t.b_cancel, t.b_replace, t.b_save, t.b_more);
        let speed = self.vid.speed;
        let other_speed = (speed - 1.0).abs() > 0.001;
        let keep = MenuItem::check(M_KEEPSPEED, &fvlang::tf("trim.keepSpeed", &[("speed", &(speed_label(speed)).to_string())]), self.s.keep_speed);
        match ev {
            Ev::Click(id) if *id == b_play => self.trim_play(c, true),
            Ev::Click(id) if *id == b_cancel => self.trim_end(c),
            Ev::Click(id) if *id == b_save => {
                if other_speed {
                    let items = vec![keep, MenuItem { kind: ItemKind::Separator, ..MenuItem::item(0, None, "", "") }, MenuItem::item(M_SAVE, Some(I_SAVE), fvlang::t("trim.saveClipKey"), "Enter")];
                    self.trim_menu(c, b_save, items, 1);
                } else {
                    self.trim_save(c, fvengine::Goal::KeepQuality);
                }
            }
            Ev::Click(id) if *id == b_more => {
                // (round 5: "Save clip (as it is)" left: the Save clip button beside it already does that)
                let mut items = vec![
                    MenuItem::item(M_SMALLER, Some('\u{E7B8}'), fvlang::t("trim.smaller"), ""),
                    MenuItem::item(M_COMPAT, Some('\u{E895}'), fvlang::t("trim.compatiblePart"), ""),
                    MenuItem::sep(),
                ];
                // (a narrow bar: Make GIF, when its button doesn't fit, here)
                if self.ed.trim.as_ref().map(|t| !c.ui.n(t.b_gif).shown).unwrap_or(false) {
                    items.push(MenuItem::sub(Some(I_GIF), fvlang::t("trim.makeGif"), gif_items()));
                }
                let burn = self.ed.trim.as_ref().filter(|t| self.has_subs_for(&t.path)).map(|_| self.s.discord_burn);
                items.push(MenuItem::sub(Some(I_DISCORD), fvlang::t("trim.sendDiscord"), discord_items(burn)));
                // (a video known to have no sound has nothing to remove)
                let tracks = self.ed.trim.as_ref().and_then(|t| self.ed.probes.lock().unwrap().get(&t.path).cloned().flatten()).map(|i| i.sound.tracks);
                if tracks != Some(0) {
                    items.push(MenuItem { kind: ItemKind::Separator, ..MenuItem::item(0, None, "", "") });
                    items.push(MenuItem::item(M_NOSOUND, Some('\u{E74F}'), fvlang::t("trim.saveNoSound"), ""));
                    items.push(MenuItem::item(M_REPLACE_NOSOUND, Some('\u{E74F}'), fvlang::t("trim.replaceNoSound"), ""));
                }
                if other_speed {
                    items.push(MenuItem { kind: ItemKind::Separator, ..MenuItem::item(0, None, "", "") });
                    items.push(keep);
                }
                self.trim_menu(c, b_more, items, 2);
            }
            Ev::Click(id) if *id == b_gif => {
                let mut items = gif_items();
                if other_speed {
                    items.push(MenuItem::sep());
                    items.push(keep);
                }
                self.trim_menu(c, b_gif, items, 3);
            }
            Ev::Click(id) if *id == b_replace => self.trim_replace_ask(c),
            Ev::Click(id) if *id == b_sound => self.trim_sound_toggle(c),
            Ev::Menu(owner, item) if self.ed.trim.as_ref().and_then(|t| t.menu).map(|m| m.0 == *owner).unwrap_or(false) => {
                let item = *item;
                match item {
                    M_SAVE => self.trim_save(c, fvengine::Goal::KeepQuality),
                    M_SMALLER => self.trim_save(c, fvengine::Goal::Smaller),
                    M_COMPAT => self.trim_save(c, fvengine::Goal::Compatible),
                    M_NOSOUND => self.trim_save_mute(c),
                    M_REPLACE_NOSOUND => self.trim_replace_ask_as(c, true),
                    M_DISCORD_BURN => {
                        self.s.discord_burn = !self.s.discord_burn;
                        self.save();
                    }
                    M_KEEPSPEED => {
                        self.s.keep_speed = !self.s.keep_speed;
                        self.save();
                        // (a kept speed is a change: Replace original comes or goes)
                        self.trim_place(c);
                    }
                    // (exact numbers: 500 MB's 520 lies between the GIF sizes' 330 and 650)
                    x if [M_GIF + 320, M_GIF + 480, M_GIF + 640].contains(&x) => {
                        self.s.gif_px = x - M_GIF;
                        self.save();
                        self.trim_gif(c);
                    }
                    x if [M_DISCORD + 20, M_DISCORD + 50, M_DISCORD + 500].contains(&x) => {
                        self.s.discord_mb = x - M_DISCORD;
                        self.save();
                        self.trim_discord(c);
                    }
                    _ => {}
                }
            }
            Ev::Dialog(d, i) if self.ed.trim.as_ref().and_then(|t| t.replace_dialog) == Some(*d) => {
                let mute = self.ed.trim.as_ref().map(|t| t.replace_mute).unwrap_or(false);
                self.ed.trim.as_mut().unwrap().replace_dialog = None;
                if *i == 0 && cant_replace_now(self).is_none() {
                    self.trim_replace_as(c, mute);
                }
            }
            Ev::Value(id, v) => {
                let Some(sp) = self.ed.trim.as_ref().and_then(|t| t.sound.as_ref()) else { return false };
                let Some(i) = sp.rows.iter().position(|r| r.0 == *id) else { return false };
                let pct = ((*v / 5.0).round() * 5.0).clamp(0.0, 200.0) as u32;
                self.trim_sound_set(c, i, pct);
            }
            Ev::Click(id) => {
                let Some(sp) = self.ed.trim.as_ref().and_then(|t| t.sound.as_ref()) else { return false };
                let Some(i) = sp.rows.iter().position(|r| r.1 == *id) else { return false };
                // the number: back to 100 %
                if let Some(sl) = self.ed.trim.as_ref().and_then(|t| t.sound.as_ref()).map(|s| s.rows[i].0) {
                    c.ui.set_value(sl, 100.0, true);
                }
                self.trim_sound_set(c, i, 100);
            }
            Ev::Toggle(id, on) => {
                let Some(sp) = self.ed.trim.as_ref().and_then(|t| t.sound.as_ref()) else { return false };
                if sp.separate != *id {
                    return false;
                }
                self.s.sound_separate = *on;
                let rows: Vec<Id> = sp.rows.iter().flat_map(|r| [r.0, r.1]).collect();
                for r in rows {
                    c.ui.nm(r).enabled = !*on;
                    c.ui.touch(r);
                }
                self.save();
            }
            _ => return false,
        }
        true
    }

    fn trim_menu(&mut self, c: &mut Ctx, owner: Id, items: Vec<MenuItem>, which: u8) {
        if let Some(t) = self.ed.trim.as_mut() {
            t.menu = Some((owner, which));
        }
        c.ui.open_menu(owner, items, false);
    }

    /// The Sound panel above the Sound button: a row per source and "Keep the tracks separate".
    fn trim_sound_toggle(&mut self, c: &mut Ctx) {
        let Some(t) = self.ed.trim.as_mut() else { return };
        if let Some(s) = t.sound.take() {
            if c.ui.alive(s.id) {
                c.ui.remove(s.id);
            }
            return;
        }
        let names = self.ed.probes.lock().unwrap().get(&t.path).cloned().flatten().map(|i| i.sound.names.clone()).unwrap_or_default();
        if names.len() < 2 {
            return;
        }
        let ui = &mut *c.ui;
        let anchor = ui.n(t.b_sound).rect;
        let bar = ui.n(t.bar).rect;
        let w = 300.0;
        let h = 16.0 + names.len() as f32 * 40.0 + 44.0;
        let x = (anchor.cx() - w / 2.0).clamp(8.0, (ui.w - w - 8.0).max(8.0));
        let y = (bar.y - h - 10.0).max(8.0);
        let p = ui.add(ui.root, Kind::Panel { fill: Fill::Pop, radius: 14.0, edge: true, shadow: true }, Style::col().w(Size::Px(w)).pad(14.0, 8.0, 10.0, 8.0).gap(0.0).abs(Align::Start, Align::Start, x, y));
        ui.set_name(p, fvlang::t("trim.sound"), "");
        ui.make_layer(p, 24.0);
        let mut rows = Vec::new();
        let mut labs = Vec::new();
        for (i, n) in names.iter().enumerate() {
            let r = ui.add(p, Kind::Spacer, Style::row().w(Size::Fill(1.0)).h(Size::Px(40.0)).gap(8.0).align(Align::Center));
            labs.push(ui.add(r, Kind::Label { text: n.clone(), role: TextRole::Body, wrap: false }, Style::leaf().w(Size::Px(56.0))));
            let v = self.s.sound_vol.get(i).copied().unwrap_or(100) as f32;
            let sl = ui.add(r, Kind::Slider { value: v, min: 0.0, max: 200.0, step: 5.0, shown: Anim::new(v), drag: false, thumb: Anim::new(0.0) }, Style::leaf().w(Size::Fill(1.0)));
            ui.set_name(sl, &fvlang::tf("trim.trackVolume", &[("track", &n.to_string())]), "");
            // (round 5: 56 DIPs cut "100%" to "10..."; 72 holds "200%")
            let b = ui.add(r, Kind::Button { label: fvlang::fmt::percent(v as u32 as f64), icon: None, look: BtnLook::Subtle, toggle: None, on: Anim::new(0.0) }, Style::leaf().w(Size::Px(if util::flag("--sound-narrow") { 56.0 } else { 72.0 })).h(Size::Px(30.0)));
            ui.set_name(b, &fvlang::tf("trim.trackReset", &[("track", &n.to_string())]), fvlang::t("trim.resetTip"));
            rows.push((sl, b));
        }
        let sw = ui.add(p, Kind::Switch { on: self.s.sound_separate, label: fvlang::t("trim.separate").into(), knob: Anim::new(if self.s.sound_separate { 1.0 } else { 0.0 }) }, Style::leaf().w(Size::Fill(1.0)).h(Size::Px(40.0)));
        if self.s.sound_separate {
            for r in &rows {
                ui.nm(r.0).enabled = false;
                ui.nm(r.1).enabled = false;
            }
        }
        // the names column as wide as the longest name (up to 130 DIPs), the panel grown to match
        let lw = labs.iter().map(|&l| ui.measure(l, 1e4, 40.0).0).fold(40.0f32, f32::max).min(130.0).ceil();
        for &l in &labs {
            ui.nm(l).style.w = Size::Px(lw);
        }
        let w2 = w + 16.0 + (lw - 56.0).max(0.0);
        let x2 = (anchor.cx() - w2 / 2.0).clamp(8.0, (ui.w - w2 - 8.0).max(8.0));
        ui.nm(p).style.w = Size::Px(w2);
        ui.nm(p).style.abs = Some(crate::ui::Abs { h: Align::Start, v: Align::Start, x: x2, y, x2: 0.0, y2: 0.0 });
        ui.structure_changed();
        t.sound = Some(SoundPop { id: p, rows, separate: sw });
    }

    fn trim_sound_set(&mut self, c: &mut Ctx, i: usize, pct: u32) {
        while self.s.sound_vol.len() <= i {
            self.s.sound_vol.push(100);
        }
        self.s.sound_vol[i] = pct;
        if let Some(b) = self.ed.trim.as_ref().and_then(|t| t.sound.as_ref()).map(|s| s.rows[i].1) {
            if let Kind::Button { label, .. } = &mut c.ui.nm(b).kind {
                *label = fvlang::fmt::percent(pct as f64);
            }
            c.ui.touch(b);
        }
        // heard at once (the player's own mix)
        crate::tracks::set_gains(&self.s.sound_vol);
        self.save();
    }

    // ------------------------------------------------------------------ saving

    /// The part, speed and turn for a job.
    fn trim_job(&mut self, goal: fvengine::Goal) -> Option<fvengine::VideoJob> {
        let t = self.ed.trim.as_ref()?;
        let mut job = fvengine::VideoJob::new(&t.path, PathBuf::new(), goal);
        job.from = if t.a <= t.fl * 0.31 { None } else { Some(t.a.max(0.0)) };
        job.to = if t.b >= t.dur - 1e-6 { None } else { Some(t.b) };
        job.turn = t.turn;
        let speed = self.vid.speed;
        if (speed - 1.0).abs() > 0.001 && self.s.keep_speed {
            job.speed = speed;
            job.keep_pitch = self.s.keep_pitch;
        }
        let p = t.path.clone();
        job.sound = self.sound_choice(&p, false);
        Some(job)
    }

    pub(super) fn trim_save(&mut self, c: &mut Ctx, goal: fvengine::Goal) {
        self.trim_save_as(c, goal, false);
    }

    /// Save without sound: a copy next to the file, the picture copied as it is (the selected part; the whole video
    /// unless trimmed).
    fn trim_save_mute(&mut self, c: &mut Ctx) {
        self.trim_save_as(c, fvengine::Goal::KeepQuality, true);
    }

    fn trim_save_as(&mut self, c: &mut Ctx, goal: fvengine::Goal, mute: bool) {
        if self.job_busy(c) {
            return;
        }
        let Some(mut job) = self.trim_job(goal) else { return };
        if mute {
            job.sound = fvengine::Sound::Mute;
        }
        let p = job.src.clone();
        let ext = fvengine::result_ext(&job);
        let dir = p.parent().map(Path::to_path_buf).unwrap_or_default();
        let tag = match goal {
            _ if mute => "no sound",
            fvengine::Goal::Smaller => "smaller",
            fvengine::Goal::Compatible => "compatible",
            _ => "clip",
        };
        let name = free_name(&dir, &stem_of(&p), tag, ext);
        let kind = if ext == "mov" { fvlang::t("dialog.mov") } else { fvlang::t("dialog.mp4") };
        let Some(dst) = ask_save(self.hwnd, &dir, &name, ext, kind) else { return };
        if same_file(&dst, &p) {
            c.ui.toast(fvlang::t("trim.cantOverwrite"), I_INFO);
            return;
        }
        job.dst = dst;
        let what = match goal {
            _ if mute => fvlang::t("trim.savingNoSound"),
            fvengine::Goal::Smaller => fvlang::t("trim.savingSmaller"),
            fvengine::Goal::Compatible => fvlang::t("trim.makingCompatible"),
            _ => fvlang::t("trim.savingClip"),
        };
        self.trim_end(c);
        self.job_start(c, fvengine::Job::Video(job), what, After::Saved);
    }

    fn trim_gif(&mut self, c: &mut Ctx) {
        if self.job_busy(c) {
            return;
        }
        let Some(t) = self.ed.trim.as_ref() else { return };
        if t.length() > 60.0 {
            c.ui.toast(fvlang::t("trim.gifTooLong"), I_INFO);
            return;
        }
        let p = t.path.clone();
        let dir = p.parent().map(Path::to_path_buf).unwrap_or_default();
        let name = free_name(&dir, &stem_of(&p), "", "gif");
        let Some(dst) = ask_save(self.hwnd, &dir, &name, "gif", fvlang::t("dialog.gif")) else { return };
        if same_file(&dst, &p) {
            c.ui.toast(fvlang::t("trim.gifOverVideo"), I_INFO);
            return;
        }
        let mut job = fvengine::gif::GifJob::new(&p, &dst, self.s.gif_px);
        job.from = Some(t.a.max(0.0));
        job.to = Some(t.b);
        job.turn = t.turn;
        if (self.vid.speed - 1.0).abs() > 0.001 && self.s.keep_speed {
            job.speed = self.vid.speed;
        }
        self.trim_end(c);
        self.job_start(c, fvengine::Job::Gif(job), fvlang::t("trim.makingGif"), After::Clipboard);
    }

    fn trim_discord(&mut self, c: &mut Ctx) {
        if self.job_busy(c) {
            return;
        }
        let mb = self.s.discord_mb as u64;
        let Some(job) = self.trim_job(fvengine::Goal::Fit { bytes: mb * 990_000 }) else { return };
        self.discord_job(c, job, true);
    }

    /// The video menu's row (29 Dec 2026, the user: nobody looks for it in the trim bar): the trim bar's own choices for
    /// the whole video. A size the video can't fit in and still be nice to watch is dim and says so.
    pub(super) fn discord_row(&self, icon: char, label: &str) -> MenuItem {
        let burn = self.cur.as_ref().filter(|p| self.has_subs_for(p)).map(|_| self.s.discord_burn);
        let mut items = discord_items(burn);
        for it in &mut items {
            if it.id == M_DISCORD_BURN {
                it.id = M_SEND + 1;
            } else if it.id > M_DISCORD {
                let mb = it.id - M_DISCORD;
                it.id = M_SEND + mb;
                if !self.discord_fits(mb as u64) {
                    it.enabled = false;
                    it.tip = fvlang::tf("trim.tooLongFor", &[("mb", &fvlang::tf("unit.mb", &[("n", &mb.to_string())]))]);
                }
            }
        }
        MenuItem::sub(Some(icon), label, items)
    }

    /// The engine's own estimate, from what the player knows (nothing is read here); unknown = the job finds out.
    fn discord_fits(&self, mb: u64) -> bool {
        let Some(p) = &self.cur else { return true };
        let size = self.files.iter().find(|e| &e.path == p).map(|e| e.size).unwrap_or(0);
        if size > 0 && size <= mb * 990_000 {
            return true;
        }
        let Some(pl) = self.vid.player.as_ref().filter(|_| self.vid.file.as_ref() == Some(p)) else { return true };
        let (secs, Some(f)) = (pl.duration(), pl.format()) else { return true };
        let (w, h) = ((f.crop.right - f.crop.left).max(0) as u32, (f.crop.bottom - f.crop.top).max(0) as u32);
        secs <= 0.0 || w == 0 || h == 0 || fvengine::clip::fit_watchable(mb * 990_000, secs, w, h, f.fps, pl.has_sound())
    }

    /// A choice of the video menu's "Send to Discord". True if it was one.
    pub(super) fn discord_pick(&mut self, c: &mut Ctx, item: u32) -> bool {
        match item {
            i if i == M_SEND + 1 => {
                self.s.discord_burn = !self.s.discord_burn;
                self.save();
            }
            i if [M_SEND + 20, M_SEND + 50, M_SEND + 500].contains(&i) => {
                let mb = i - M_SEND;
                let Some(p) = self.vid.file.clone().or_else(|| self.shown.clone()) else { return true };
                if self.job_busy(c) {
                    return true;
                }
                self.s.discord_mb = mb;
                self.save();
                let mut job = fvengine::VideoJob::new(&p, PathBuf::new(), fvengine::Goal::Fit { bytes: mb as u64 * 990_000 });
                job.turn = self.rotations.get(&p).copied().unwrap_or(0).rem_euclid(360) as u32;
                job.sound = self.sound_choice(&p, false);
                self.discord_job(c, job, false);
            }
            _ => return false,
        }
        true
    }

    /// `job` as a copy for Discord, then on the clipboard. `trim`: from the trim bar, which closes.
    fn discord_job(&mut self, c: &mut Ctx, mut job: fvengine::VideoJob, trim: bool) {
        let mb = self.s.discord_mb as u64;
        // into %TEMP%\FastViewer2\Discord (week-old copies go), then on the clipboard for Ctrl+V
        let own = std::env::temp_dir().join("FastViewer2").join(fvlang::t("trim.discord"));
        let dir = util::arg("--save-to").map(PathBuf::from).unwrap_or_else(|| own.clone());
        let _ = std::fs::create_dir_all(&dir);
        // (only FastViewer's own folder is ever tidied)
        if let Some(rd) = std::fs::read_dir(&dir).ok().filter(|_| dir == own) {
            for e in rd.flatten() {
                if e.metadata().and_then(|m| m.modified()).map(|m| m.elapsed().map(|d| d.as_secs() > 7 * 86400).unwrap_or(false)).unwrap_or(false) {
                    let _ = std::fs::remove_file(e.path());
                }
            }
        }
        // Discord shows no subtitle files: "Burn in captions" draws them in (1.x discordBurn)
        if self.s.discord_burn && !util::flag("--no-burn") {
            let src = job.src.clone();
            job.burn = self.burn_for_file(c.ui, &src);
        }
        let name = free_name(&dir, &stem_of(&job.src), &format!("{mb} MB"), "mp4");
        job.dst = dir.join(format!("{name}.mp4"));
        if trim {
            self.trim_end(c);
        }
        self.job_start(c, fvengine::Job::Video(job), &fvlang::tf("trim.fitting", &[("mb", &fvlang::tf("unit.mb", &[("n", &mb.to_string())]))]), After::Clipboard);
    }

    fn trim_replace_ask(&mut self, c: &mut Ctx) {
        self.trim_replace_ask_as(c, false);
    }

    fn trim_replace_ask_as(&mut self, c: &mut Ctx, mute: bool) {
        let Some(t) = self.ed.trim.as_ref() else { return };
        let whole = t.a <= 0.05 && t.b >= t.dur - 0.05;
        let name = files::name(&t.path);
        if let Some(why) = cant_replace_now(self) {
            c.ui.dialog(fvlang::t("trim.cantReplaceTitle"), &why, &[("OK", BtnLook::Accent)]);
            return;
        }
        let speed = if (self.vid.speed - 1.0).abs() > 0.001 && self.s.keep_speed { fvlang::tf("trim.savedAt", &[("place", &(speed_label(self.vid.speed)).to_string())]) } else { String::new() };
        let body = if mute {
            let part = if whole { fvlang::t("trim.theVideo") } else { fvlang::t("trim.thePart") };
            fvlang::tf("trim.noSoundText", &[("part", &part.to_string()), ("speed", &speed.to_string())])
        } else {
            fvlang::tf("trim.replaceText", &[("speed", &speed.to_string())])
        };
        let title = if mute { fvlang::tf("trim.removeSoundTitle", &[("name", &(short_name(&name, 40)).to_string())]) } else { fvlang::tf("trim.replaceTitle", &[("name", &(short_name(&name, 40)).to_string())]) };
        let d = c.ui.dialog(&title, &body, &[(if mute { fvlang::t("trim.removeSound") } else { fvlang::t("trim.replaceBtn") }, BtnLook::Accent), (fvlang::t("trim.cancel"), BtnLook::Standard)]);
        let t = self.ed.trim.as_mut().unwrap();
        t.replace_dialog = Some(d);
        t.replace_mute = mute;
    }

    fn trim_replace(&mut self, c: &mut Ctx) {
        self.trim_replace_as(c, false);
    }

    /// Replace original; `mute`: without sound (the swap then checks for no sound track at all).
    fn trim_replace_as(&mut self, c: &mut Ctx, mute: bool) {
        if self.job_busy(c) {
            return;
        }
        let Some(mut job) = self.trim_job(fvengine::Goal::KeepQuality) else { return };
        let file = job.src.clone();
        // every sound track as it is, whatever the Sound setting says (replacing must never lose tracks), or none
        job.sound = if mute { fvengine::Sound::Mute } else { fvengine::Sound::Separate };
        // (known from the background probe; else counted on the swap's own thread, never on the window's)
        let tracks = if mute { Some(0) } else { self.ed.probes.lock().unwrap().get(&file).cloned().flatten().map(|i| i.sound.tracks) };
        let t = self.ed.trim.as_ref().unwrap();
        let (from, to) = (job.from.unwrap_or(0.0), job.to);
        let part = (t.b.min(t.dur) - t.a.max(0.0)) / job.speed.max(0.01);
        job.dst = free_temp(&file, "fvtrim", "");
        if crate::replace::fail_at("convert") {
            job.dst = PathBuf::from(format!("{}\\nope\\x.fvtrim.tmp", file.parent().map(|p| p.display().to_string()).unwrap_or_default()));
        }
        if let Some(pl) = &self.vid.player {
            pl.set_playing(false);
        }
        self.trim_end(c);
        let what = if mute { fvlang::tf("trim.removingSound", &[("name", &(files::name(&file)).to_string())]) } else { fvlang::tf("trim.replacing", &[("name", &(files::name(&file)).to_string())]) };
        self.job_start(c, fvengine::Job::Video(job), &what, After::Replace { file, tracks, part, from, to });
    }

    // ------------------------------------------------------------------ tests

    pub fn t_trim(&self) -> Option<(f64, f64, f64, f64, u32, usize)> {
        self.ed.trim.as_ref().map(|t| (t.a, t.b, t.vs, t.span, t.level, t.tiles.iter().filter(|x| x.img != 0).count()))
    }
    pub fn t_trim_set(&mut self, c: &mut Ctx, a: f64, b: f64) {
        if let Some(t) = self.ed.trim.as_mut() {
            t.a = a.clamp(0.0, t.dur);
            t.b = b.clamp_ok(t.a, t.dur);
        }
        // (as a handle moved by the pointer: the loop follows while Play selection loops)
        if self.ed.trim.as_ref().map(|t| t.looping).unwrap_or(false) {
            self.trim_loop_update();
        }
        self.trim_place(c);
    }
    pub fn t_trim_ids(&self) -> Option<Vec<(String, Id)>> {
        let t = self.ed.trim.as_ref()?;
        Some(vec![("play".into(), t.b_play), ("sound".into(), t.b_sound), ("gif".into(), t.b_gif), ("cancel".into(), t.b_cancel), ("replace".into(), t.b_replace), ("save".into(), t.b_save), ("more".into(), t.b_more), ("strip".into(), t.strip), ("bar".into(), t.bar), ("ha".into(), t.h_a), ("hb".into(), t.h_b)])
    }
    pub fn t_trim_replace_confirm(&mut self, c: &mut Ctx) {
        if cant_replace_now(self).is_none() {
            self.trim_replace(c);
        }
    }
    /// "Replace original without sound", its question answered Remove sound.
    pub fn t_trim_replace_mute_confirm(&mut self, c: &mut Ctx) {
        if cant_replace_now(self).is_none() {
            self.trim_replace_as(c, true);
        }
    }
    pub fn t_discord_burn(&self) -> bool {
        self.s.discord_burn
    }
    /// The video menu's sizes: label (off: why).
    pub fn t_discord_rows(&self) -> String {
        let crate::ui::ItemKind::Sub(v) = self.discord_row(' ', "").kind else { return String::new() };
        v.iter().filter(|i| i.id != 0).map(|i| if i.enabled { i.label.clone() } else { format!("{} (off: {})", i.label, i.tip) }).collect::<Vec<_>>().join(" | ")
    }
    pub fn t_discord_pick(&mut self, c: &mut Ctx, mb: u32) -> bool {
        self.discord_pick(c, M_SEND + mb.max(1))
    }
    /// Send to Discord's submenu as the More menu would show it now.
    pub fn t_discord_labels(&self) -> Vec<String> {
        let burn = self.ed.trim.as_ref().filter(|t| self.has_subs_for(&t.path)).map(|_| self.s.discord_burn);
        discord_items(burn).iter().map(|i| i.label.clone()).collect()
    }
    pub fn t_trim_menu(&mut self, c: &mut Ctx, item: u32) {
        let owner = self.ed.trim.as_ref().map(|t| t.b_more).unwrap_or(0);
        self.ed.trim.as_mut().map(|t| t.menu = Some((owner, 2)));
        self.trim_event(c, &Ev::Menu(owner, item));
    }
    /// The "More ways to save" menu as it opens: its rows' words (then shut again).
    pub fn t_trim_more_labels(&mut self, c: &mut Ctx) -> Vec<String> {
        let Some(b) = self.ed.trim.as_ref().map(|t| t.b_more) else { return vec![] };
        self.trim_event(c, &Ev::Click(b));
        let mut out = vec![];
        if let Some(m) = c.ui.open_menu {
            let mut todo = vec![m];
            while let Some(n) = todo.pop() {
                if !c.ui.alive(n) {
                    continue;
                }
                if let Kind::Menu { items, .. } = &c.ui.n(n).kind {
                    out.extend(items.iter().map(|i| i.label.clone()));
                }
                todo.extend(c.ui.n(n).children.iter().rev().copied());
            }
            c.ui.close_menu();
        }
        out
    }
    /// The Replace question is open: Some(true) for "Replace original without sound".
    pub fn t_trim_replace_asked(&self) -> Option<bool> {
        self.ed.trim.as_ref().and_then(|t| t.replace_dialog.map(|_| t.replace_mute))
    }
    /// Answers the Replace question with its button `i` (0: Replace / Remove sound), as a click on it does.
    pub fn t_trim_replace_answer(&mut self, c: &mut Ctx, i: usize) {
        if let Some(d) = self.ed.trim.as_ref().and_then(|t| t.replace_dialog) {
            c.ui.close_dialog();
            self.trim_event(c, &Ev::Dialog(d, i));
        }
    }
    pub fn t_trim_press(&mut self, c: &mut Ctx, x: f32, y: f32) -> bool {
        self.trim_press(c, x, y)
    }
    pub fn t_trim_drag(&mut self, c: &mut Ctx, x: f32) {
        self.trim_drag(c, x)
    }
    pub fn t_trim_release(&mut self, c: &mut Ctx) {
        self.trim_release(c)
    }
    /// (x of a time on the strip, the strip's middle y, the finest span, the picture length, the dragging handle's x)
    pub fn t_trim_geo(&self, ui: &Ui, time: f64) -> Option<(f32, f32, f64, f64, f32)> {
        let t = self.ed.trim.as_ref()?;
        let hx = self.trim_x(ui, t.b) + HANDLE / 2.0;
        Some((self.trim_x(ui, time), ui.n(t.strip).rect.cy(), self.trim_finest(), t.fl, hx))
    }
    /// Clicks a trim bar button by its test name (see t_trim_ids).
    pub fn t_trim_click(&mut self, c: &mut Ctx, name: &str) -> bool {
        let Some(id) = self.t_trim_ids().and_then(|v| v.into_iter().find(|(n, _)| n == name).map(|x| x.1)) else { return false };
        self.trim_event(c, &Ev::Click(id))
    }
    /// The Sound panel's rows (None = closed), and a source's volume set as its slider would.
    pub fn t_trim_sound_rows(&self) -> Option<usize> {
        self.ed.trim.as_ref().and_then(|t| t.sound.as_ref()).map(|s| s.rows.len())
    }
    pub fn t_trim_sound_set(&mut self, c: &mut Ctx, i: usize, pct: u32) {
        self.trim_sound_set(c, i, pct);
    }
    pub fn t_sound_vol(&self) -> Vec<u32> {
        self.s.sound_vol.clone()
    }
    pub fn t_job(&self) -> (bool, Option<String>) {
        (self.ed.job.is_some(), self.ed.t_last.clone())
    }
}

fn cant_replace_now(v: &Viewer) -> Option<String> {
    let t = v.ed.trim.as_ref()?;
    crate::replace::cant_replace(&t.path)
}

#[allow(dead_code)]
fn _arc(_: Arc<()>) {}
