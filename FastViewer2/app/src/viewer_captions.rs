// Subtitles and captions (phase 4c): FastViewer2-captions (`fvcaptions`) connected, with 1.x's behaviour.
//
// Each time a video or song appears, its subtitles are looked for on a thread of their own (1.x's FindSubtitles: a
// file picked this session, else "name.srt" / "name.vtt", else "name.*.srt", else the automatic captions made
// before, kept in the folder 2.0 shares with 1.x); the answer is dropped if another file came meanwhile (1.x's
// ticket). Lines are drawn by the player's clock (the heard sound while playing, the picture while paused or
// scrubbing), all lines that are on, in 1.x's look: white on 75% black, 2.7 / 3.5 / 4.6% of the viewing area's
// height (subSize= 0/1/2), at most 82% wide, gliding clear of the video bar. Hidden while trimming, cropping,
// editing the bars, in the grid and Settings. S (action "subtitles", settings line subs=) turns them on and off.
use super::*;
use crate::util::Rect;
use fvcaptions::{Cue, CueTrack, Source, Store};

/// WM_APP_VIDEO codes of this module.
pub(super) const MSG_SUBS_FOUND: usize = 20;
pub(super) const MSG_CAP_EVENT: usize = 21;
/// Menu ids of the Subtitles side menu.
pub(super) const M_SUBS_CHOOSE: u32 = 1300;
pub(super) const M_SUBS_MAKE: u32 = 1301;
pub(super) const M_SUBS_ORIG: u32 = 1302;
pub(super) const M_SUBS_EN: u32 = 1303;
pub(super) const M_SUBS_TRANSLATE: u32 = 1304;
pub(super) const M_SUBS_SAVE: u32 = 1305;
pub(super) const M_SUBS_SAVE_EN: u32 = 1306;
pub(super) const M_SUBS_EDIT: u32 = 1307;
pub(super) const M_SUBS_BURN: u32 = 1308;

#[derive(Default)]
pub(super) struct Caps {
    /// The lines of the file on screen (None: it has none).
    pub track: Option<CueTrack>,
    pub source: Option<Source>,
    /// The file they belong to.
    pub file: Option<PathBuf>,
    pub ticket: u64,
    pub found: Arc<Mutex<Option<super::inside_file::Found>>>,
    /// The video's own subtitles and chapters (viewer_inside.rs).
    pub inside: super::inside_file::InFile,
    /// "Choose subtitles..." this session: video -> the file picked.
    pub chosen: HashMap<PathBuf, PathBuf>,
    /// What is drawn now: (line indexes, original shown, English shown, size).
    pub drawn: (Vec<usize>, String, String, f32),
    /// Subtitle editor changes not saved, kept this session (1.x's editedSubs): per video and per track or file they came
    /// from (picking another one didn't stick, and its lines could take the unsaved ones' place: second code review, D9).
    /// The one edited last stands last.
    pub edited: Vec<(PathBuf, Source, Vec<Cue>)>,
    /// The video (and which of its subtitles) whose unsaved changes the card offers to save.
    pub unsaved: Option<(PathBuf, Source)>,
    /// Where the box sits sideways (the subtitle editor's pane moves it left with the picture).
    shift_x: f32,
    pub node: Option<Id>,
    /// Distance of the box from the window's bottom it glides to (DIPs).
    pub lift: f32,
    /// The window (its size, its bar) that place was worked out for.
    at_key: (f32, f32, Id),
    /// The line's box (and the window) an open word card was placed for.
    card_at: Option<(f32, f32, f32, f32, f32, f32)>,
    /// Lifted over something: for (window, bar, own place, letters), so high.
    up: Option<((f32, f32, Id, f32, f32), f32)>,
    /// A caption job running (viewer_capjob.rs).
    pub job: Option<super::capjob::CapRun>,
    /// An add-on downloading (viewer_addons.rs).
    pub getting: Option<super::addons::Getting>,
    /// The add-on offered on the card, and what follows once it is there.
    pub offer: Option<(fvcaptions::AddonId, super::capjob::Then)>,
    /// Tests: the last caption job's result.
    pub t_last: Option<String>,
    /// A download asked for in Settings that failed: shown on its row.
    pub addon_error: Option<(fvcaptions::AddonId, String)>,
}

/// Where captions are kept and the add-ons are. Tests: `--captions-store <dir>` (never the real folders), `--addons
/// <root>` (1.x's add-on folders or test copies).
pub(super) fn cap_config() -> fvcaptions::Config {
    let mut c = fvcaptions::Config::default();
    if let Some(d) = util::arg("--captions-store") {
        c.store = Store::in_folder(Path::new(&d));
    } else if util::arg("--test").is_some() {
        c.store = Store::in_folder(&std::env::temp_dir().join("fv2-test-captions"));
    }
    if let Some(a) = util::arg("--addons") {
        c.addons = fvcaptions::Addons::at(Path::new(&a));
    }
    c
}

impl Viewer {
    // ------------------------------------------------------------------ settings (1.x's lines)

    pub(super) fn subs_on(&self) -> bool {
        self.s.line("subs").map(|v| v == "1").unwrap_or(true)
    }
    /// 0 small, 1 medium, 2 large.
    pub(super) fn sub_size(&self) -> usize {
        self.s.line("subSize").and_then(|v| v.parse::<usize>().ok()).unwrap_or(1).min(2)
    }
    pub(super) fn subs_orig(&self) -> bool {
        self.s.line("subsOrig").map(|v| v != "0").unwrap_or(true)
    }
    pub(super) fn subs_en(&self) -> bool {
        self.s.line("subsEn").map(|v| v != "0").unwrap_or(true)
    }

    // ------------------------------------------------------------------ finding

    /// A video or song appears: its subtitles are looked for on a thread (nothing of the file before stays).
    pub(super) fn subs_find(&mut self, ui: &mut Ui, p: &Path) {
        self.cap.ticket += 1;
        self.cap.track = None;
        self.cap.source = None;
        self.subplay = Default::default();
        self.cap.file = Some(p.to_path_buf());
        // edited this session and not saved: those (1.x's UseEditedSubs)
        if let Some((cues, src)) = self.edited_for(p) {
            self.cap.track = Some(CueTrack::new(cues));
            self.cap.source = Some(src);
            self.subs_draw(ui);
            self.subs_look(p, true);
            return;
        }
        self.subs_draw(ui);
        if util::flag("--no-captions") {
            return; // tests: the control (subtitles never looked for)
        }
        self.subs_look(p, false);
    }

    /// The unsaved changes to show for `p`: those of the track or file picked for it, else the ones made last.
    fn edited_for(&self, p: &Path) -> Option<(Vec<Cue>, Source)> {
        let i = &self.cap.inside;
        let want = i.picked.get(p).map(|t| Source::Inside(*t)).or_else(|| self.cap.chosen.get(p).map(|f| Source::File(f.clone()))).or_else(|| i.outside.clone().filter(|_| i.has.as_ref().is_some_and(|h| h.0 == p)));
        self.cap.edited.iter().rev().find(|e| e.0 == p && want.as_ref().is_none_or(|w| *w == e.1)).map(|e| (e.2.clone(), e.1.clone()))
    }
    pub(super) fn edited_at(&mut self, p: &Path, src: &Source) -> Option<&mut Vec<Cue>> {
        self.cap.edited.iter_mut().find(|e| e.0 == p && e.1 == *src).map(|e| &mut e.2)
    }
    pub(super) fn edited_drop(&mut self, p: &Path, src: &Source) {
        self.cap.edited.retain(|e| !(e.0 == p && e.1 == *src));
    }

    /// The finder's answer (dropped when another file came meanwhile).
    pub(super) fn subs_found(&mut self, ui: &mut Ui) {
        self.inside_found(ui);
        let Some((ticket, video, r)) = self.cap.found.lock().unwrap().take() else { return };
        if ticket != self.cap.ticket || self.cap.file.as_deref() != Some(video.as_path()) {
            return;
        }
        match r {
            Some((src, cues)) => {
                util::log(&format!("subtitles: {} lines from {:?} for {}", cues.len(), src, files::name(&video)));
                self.cap.track = Some(CueTrack::new(cues));
                if !matches!(src, Source::Inside(_)) {
                    self.cap.inside.outside = Some(src.clone());
                }
                self.cap.source = Some(src);
                self.subs_timed();
            }
            None => {
                self.cap.track = None;
                self.cap.source = None;
            }
        }
        self.subs_draw(ui);
        self.place_mid_play(ui);
        self.sync_video_ui(ui);
    }

    /// The file on screen has subtitles.
    pub(super) fn has_subs(&self) -> bool {
        self.cap.track.as_ref().is_some_and(|t| !t.is_empty()) && self.cap.file.is_some() && self.cap.file == self.vid.file
    }

    // ------------------------------------------------------------------ drawing

    /// The lines for the player's clock now (every frame while playing; after a jump; when found or turned on/off).
    pub(super) fn subs_draw(&mut self, ui: &mut Ui) {
        let hide = !self.subs_on()
            || !self.has_subs()
            || self.ed.trim.is_some()
            || self.ed.crop.is_some()
            || self.editing()
            || self.grid_open()
            || self.settings_page.is_some();
        let mut want: (Vec<usize>, String, String, f32) = (Vec::new(), String::new(), String::new(), 0.0);
        if !hide {
            let t = self.vid.player.as_ref().map(|p| p.position()).unwrap_or(0.0);
            let track = self.cap.track.as_ref().unwrap();
            let sh = track.at(t);
            if !sh.lines.is_empty() {
                let cues = track.cues();
                let orig: Vec<&str> = sh.lines.iter().filter_map(|&i| cues.get(i)).map(|c| c.text.as_str()).filter(|s| !s.is_empty()).collect();
                let en: Vec<&str> = sh.lines.iter().filter_map(|&i| cues.get(i)).filter_map(|c| c.en.as_deref()).filter(|s| !s.is_empty()).collect();
                let (o, e) = (self.subs_orig(), self.subs_en());
                // one of the two is always on (1.x); English only when there is some
                let show_o = o || en.is_empty() || !e;
                want.0 = sh.lines.clone();
                if show_o {
                    want.1 = orig.join("\n");
                }
                if e && !en.is_empty() {
                    want.2 = en.join("\n");
                }
                // 1.x: 2.7 / 3.5 / 4.6% of the viewing area's height
                want.3 = ([0.027f32, 0.035, 0.046][self.sub_size()] * ui.h).clamp(12.0, 56.0).round();
            }
        }
        // (pointed at, or under a word card: they stay where they are; not in a window of another size, or with other bars:
        // that place was the old window's, and they lay behind the bar of the full screen. 29 Dec 2026, the user)
        let at_key = (ui.w, ui.h, self.ch.bottom);
        let same_window = self.cap.at_key == at_key;
        let had = self.cap.node.is_some_and(|n| ui.alive(n) && ui.n(n).shown);
        let hold = (self.words_hold() || self.subs_dragging()) && !want.0.is_empty() && self.cap.node.is_some_and(|n| ui.alive(n)) && same_window;
        // Bars just made have no box yet: the window's own `before_frame` lays them out and comes here again, before
        // anything is drawn.
        let unlaid = ui.layout_dirty && self.bars_shown && ui.alive(self.ch.bottom) && ui.n(self.ch.bottom).shown && ui.n(self.ch.bottom).rect.h <= 0.0;
        let mut lift = self.cap.lift;
        let mut inset = self.subs_inset(ui, lift, want.3);
        if !unlaid && !want.0.is_empty() {
            for _ in 0..2 {
                let (w, h) = self.subs_size(ui, &want, inset);
                let cx = ui.w / 2.0 - (inset / 2.0).round();
                let was = self.cap.lift;
                lift = self.subs_lift(ui, Rect::new(cx - w / 2.0, 0.0, w, h), want.3);
                if hold {
                    // (a bar that comes up over a line pointed at: that line still goes over it)
                    lift = if self.subs_dragging() || self.words_card_open() { was } else { lift.max(was) };
                }
                let i = self.subs_inset(ui, lift, want.3);
                if (i - inset).abs() < 0.5 {
                    break;
                }
                inset = i;
            }
            self.cap.at_key = at_key;
        }
        let shift_x = -(inset / 2.0).round();
        if want == self.cap.drawn && self.cap.node.is_some_and(|n| ui.alive(n)) && (lift - self.cap.lift).abs() < 0.5 && shift_x == self.cap.shift_x && self.words.seen == crate::words::version() {
            return;
        }
        let empty = want.1.is_empty() && want.2.is_empty();
        let same = want.1 == self.cap.drawn.1 && want.2 == self.cap.drawn.2;
        if !want.0.is_empty() {
            self.words_ready();
        }
        let new_marks = self.words_marks(&want.1, &want.2, same);
        self.cap.drawn = want.clone();
        let node = match self.cap.node.filter(|&n| ui.alive(n)) {
            Some(n) => n,
            None => {
                let n = ui.add(ui.root, Kind::Subs { text: String::new(), en: String::new(), size: 16.0, marks: Default::default() }, Style::leaf().abs(Align::Center, Align::End, 0.0, lift));
                ui.set_name(n, fvlang::t("cap.subtitles"), "");
                ui.make_layer(n, 2.0);
                self.cap.node = Some(n);
                self.cap.lift = lift;
                n
            }
        };
        if let Kind::Subs { text, en, size, marks } = &mut ui.nm(node).kind {
            *marks = new_marks;
            *text = want.1;
            *en = want.2;
            *size = want.3;
        }
        ui.nm(node).style.max_w = ((ui.w - inset.abs()) * 0.82).max(120.0);
        if shift_x != self.cap.shift_x {
            // (glides beside the File info pane as it slides in, like the lift below)
            let d = shift_x - self.cap.shift_x;
            self.cap.shift_x = shift_x;
            if let Some(a) = ui.nm(node).style.abs.as_mut() {
                a.x = shift_x;
                a.x2 = shift_x;
            }
            if !same_window {
                ui.layer(node).dx.set(0.0);
            } else if !empty && !util::flag("--subs-info-old") {
                let mo = ui.theme.motion.clone();
                let l = ui.layer(node);
                l.dx.set(-d);
                l.dx.to_comp(0.0, mo.ms(mo.normal), Curve::Out3);
            }
        }
        if (lift - self.cap.lift).abs() >= 0.5 {
            // glide clear of the video bar (1.x's SubHolder): the box sits at its new place, moved back by the
            // difference, which then runs out on the compositor
            let d = lift - self.cap.lift;
            self.cap.lift = lift;
            if let Some(a) = ui.nm(node).style.abs.as_mut() {
                a.y = lift;
                a.y2 = lift;
            }
            // (only a line that stands there already glides: a new one, or one in a window of another size, is at its
            // place at once)
            if !same_window || !same || !had {
                ui.layer(node).dy.set(0.0);
            } else if !empty && !self.subs_dragging() {
                let mo = ui.theme.motion.clone();
                let l = ui.layer(node);
                l.dy.set(d);
                l.dy.to_comp(0.0, mo.ms(mo.fast), Curve::Out3);
            }
        }
        ui.show(node, !empty);
        ui.changed(node);
        ui.layout_dirty = true;
    }

    /// How much of the window's right side the subtitles keep clear of: the subtitle editor, or the File info pane
    /// (300 wide, 14 from the edge; they ran under it, cut off; agent round, 19 Dec 2026; `--subs-info-old` =
    /// before). They sit in the middle of what is left.
    /// Only while the pane reaches down to the subtitles' height (a short pane in a tall window leaves them be).
    fn subs_inset(&self, ui: &Ui, lift: f32, size: f32) -> f32 {
        let pane = (self.info_open && !util::flag("--subs-info-old") && self.info_pane != 0 && ui.alive(self.info_pane)).then(|| ui.n(self.info_pane).rect);
        let top = match self.cap.node.filter(|&n| ui.alive(n) && ui.n(n).rect.h > 0.0) {
            Some(n) => ui.n(n).rect.y.min(ui.h - lift - size * 1.4),
            None => ui.h - lift - size * 2.8,
        };
        let info = pane.filter(|r| r.b() > top - 6.0).map(|r| ui.w - r.x + 16.0).unwrap_or(0.0);
        self.subed_inset().max(info.clamp(0.0, ui.w * 0.6))
    }

    /// Before a frame is drawn (window.rs `frame`): the bars have their boxes, so the subtitles get their place for this
    /// window now, not when the video plays on.
    pub(super) fn subs_place_now(&mut self, ui: &mut Ui) {
        if self.cap.node.is_none() || self.cap.drawn.0.is_empty() {
            return;
        }
        if ui.layout_dirty {
            ui.layout();
        }
        let was = self.cap.lift;
        self.subs_draw(ui);
        if was != self.cap.lift {
            self.place_mid_play(ui);
        }
        // (an open word card stands over the line, wherever that went: after full screen it lay on the line)
        if self.words_card_open() {
            if ui.layout_dirty {
                ui.layout();
            }
            let at = self.cap.node.map(|n| ui.n(n).rect).map(|r| (r.x, r.y, r.w, r.h, ui.w, ui.h));
            if at != self.cap.card_at {
                self.cap.card_at = at;
                self.words_place_card(ui);
            }
        } else {
            self.cap.card_at = None;
        }
        // tests: every frame that is drawn, not only the ones a step looks at
        if util::flag("--subs-watch") {
            self.subs_watch(ui);
        }
    }

    /// Bars built anew stand over the subtitles, and so do the shades that come with them: "Dim the video while the
    /// controls show" and Ink's shade behind its buttons, which took a fifth to a third of the text's light away, often
    /// from a part of a line only. The subtitles go over the shades (they stand above Ink's buttons, subs_lift), still
    /// under every other bar. `--subs-scrim-old` = before.
    pub(super) fn subs_over_shade(&self, ui: &mut Ui) {
        let Some(n) = self.cap.node.filter(|&n| ui.alive(n)) else { return };
        if util::flag("--subs-scrim-old") {
            return;
        }
        let root = ui.root;
        let kids = ui.n(root).children.clone();
        let shade = |&k: &Id| matches!(ui.n(k).kind, Kind::Panel { fill: Fill::Scrim | Fill::Shade(_) | Fill::ScrimBottom, .. });
        if let (Some(i), Some(j)) = (kids.iter().position(|&k| k == n), kids.iter().rposition(shade)) {
            if i < j {
                let kids = &mut ui.nm(root).children;
                kids.remove(i);
                kids.insert(j, n);
                ui.layout_dirty = true;
            }
        }
    }

    /// The box the lines take, in DIPs.
    fn subs_size(&self, ui: &mut Ui, want: &(Vec<usize>, String, String, f32), inset: f32) -> (f32, f32) {
        let t = ui.theme.clone();
        crate::ui::subs_measure(&mut ui.text, &t, &want.1, &want.2, want.3, ((ui.w - inset.abs()) * 0.82).max(120.0))
    }

    /// Where they stand when nothing is in their way, above the window's bottom: near it (1.x), or where the user put them.
    pub(super) fn subs_at(&self, ui: &Ui) -> f32 {
        let home = (ui.h * 0.035).max(10.0);
        match self.subs_place(ui) {
            Some(at) => at.min(self.subs_highest(ui, [0.027f32, 0.035, 0.046][self.sub_size()] * ui.h)).max(home),
            None => home,
        }
    }

    /// How far above the window's bottom the subtitles sit (`r`: their box; its y doesn't count). They only leave their
    /// place when that box would touch something that shows: a button, the time, a bar, a card (29 Dec 2026, the user:
    /// in Ink they jumped up with nothing in their way). Once up they stay up while the same bars show, also under a
    /// shorter line: never up and down from line to line.
    fn subs_lift(&mut self, ui: &Ui, r: Rect, size: f32) -> f32 {
        let at = self.subs_at(ui);
        let mut lift = at;
        if self.bars_shown {
            let key = (ui.w, ui.h, self.ch.bottom, at, size);
            if let Some((k, up)) = self.cap.up {
                if k == key {
                    lift = lift.max(up);
                }
            }
            lift = subs_clear(ui.h, r, lift, &self.subs_obstacles(ui));
            self.cap.up = (lift > at + 0.5).then_some((key, lift));
        } else {
            self.cap.up = None;
        }
        self.subs_over_resume(ui, r, lift)
    }
    /// The lowest place they can be dragged to.
    pub(super) fn subs_low(&self, ui: &Ui) -> f32 {
        let home = (ui.h * 0.035).max(10.0);
        let Some(r) = self.cap.node.filter(|&n| ui.alive(n)).map(|n| ui.n(n).rect) else { return home };
        let lift = if self.bars_shown { subs_clear(ui.h, r, home, &self.subs_obstacles(ui)) } else { home };
        self.subs_over_resume(ui, r, lift)
    }
    /// Over the "Resumed at" card while it shows (it covered the line; agent round, 19 Dec 2026).
    fn subs_over_resume(&self, ui: &Ui, r: Rect, lift: f32) -> f32 {
        match self.vid.resume_pop.as_ref().map(|p| p.id).filter(|&p| ui.alive(p) && ui.n(p).shown && ui.n(p).rect.h > 0.0) {
            Some(p) if !util::flag("--subs-card-old") => subs_clear(ui.h, r, lift, &[vec![ui.n(p).rect]]),
            _ => lift,
        }
    }

    /// What shows in the lower part of the window, bar by bar. Ink's bar is no box but a shade over the whole width:
    /// there it is the time and each button (or pill of buttons) on it. The side arrows and the round Play button in
    /// the middle don't count: nobody wants the lines above those.
    fn subs_obstacles(&self, ui: &Ui) -> Vec<Vec<Rect>> {
        fn boxes(ui: &Ui, id: Id, out: &mut Vec<Rect>) {
            let n = ui.n(id);
            if !n.shown || n.rect.h <= 0.0 || n.rect.w <= 0.0 {
                return;
            }
            match &n.kind {
                Kind::Spacer | Kind::Panel { fill: Fill::None | Fill::ScrimBottom | Fill::ScrimTop | Fill::Scrim | Fill::Shade(_), .. } => n.children.iter().for_each(|&k| boxes(ui, k, out)),
                Kind::Label { text, .. } if text.is_empty() => {}
                _ => out.push(n.rect),
            }
        }
        let mut list: Vec<Vec<Rect>> = Vec::new();
        let strip = self.grid.strip.filter(|&s| ui.alive(s)).map(|s| ui.n(s).parent.filter(|&p| p != ui.root).unwrap_or(s));
        for id in self.ch.pills.iter().filter(|p| !matches!(p.kind, super::bars::PillKind::Arrow(_) | super::bars::PillKind::Hold)).map(|p| p.root).chain(strip) {
            if ui.alive(id) {
                let mut b = Vec::new();
                boxes(ui, id, &mut b);
                b.retain(|r| r.y > ui.h * 0.4);
                list.push(b);
            }
        }
        // (the position line at the window's edge: as thick as it is drawn)
        if let Some((_, rest, _)) = ui.edge.as_ref().filter(|e| ui.alive(e.0) && ui.n(e.0).shown && e.1 > 0.0) {
            list.push(vec![Rect::new(0.0, ui.h - rest, ui.w, *rest)]);
        }
        list.retain(|b| !b.is_empty());
        list
    }

    // ------------------------------------------------------------------ actions

    /// S: subtitles on / off (1.x).
    pub(super) fn subs_toggle(&mut self, c: &mut Ctx) {
        // 1.x: a file without subtitles keeps the setting as it is and says so
        if !self.has_subs() {
            let song = self.cur.as_ref().and_then(|p| files::media_of(p)) == Some(Media::Music);
            c.ui.toast(fvlang::t(if song { "cap.noSubsSong" } else { "cap.noSubsVideo" }), '\u{E7F0}');
            return;
        }
        let on = !self.subs_on();
        self.s.set_line("subs", if on { "1" } else { "0" });
        self.save();
        // the lit CC button says it already while the bars show (1.x)
        if !self.bars_shown {
            c.ui.toast(if on { fvlang::t("cap.on") } else { fvlang::t("cap.off") }, '\u{E7F0}');
        }
        self.subs_draw(c.ui);
        self.place_mid_play(c.ui);
        self.sync_video_ui(c.ui);
    }

    // ------------------------------------------------------------------ the video "..." menu's Subtitles side menu

    /// 1.x's SubtitleMenuItem: one row with everything about subtitles beside it.
    pub(super) fn subs_rows(&self) -> Vec<MenuItem> {
        let failed = self.cur.as_ref().and_then(|p| self.slots.get(p)).map(|s| s.failed.is_some()).unwrap_or(false);
        if failed || !self.is_av() {
            return Vec::new();
        }
        let has = self.has_subs();
        let mut list = Vec::new();
        if has {
            let id = crate::keys::index("subtitles").map(|i| super::menus::M_ACTION + i as u32).unwrap_or(0);
            let mut m = MenuItem::check(id, fvlang::t("cap.show"), self.subs_on());
            m.key = self.keyt("subtitles");
            list.push(m);
        }
        // (a handful right here; a film with dozens of languages has them after everything else)
        let tracks = self.subs_track_rows();
        let many = tracks.len() > 8;
        if !tracks.is_empty() && !many {
            list.extend(tracks.iter().cloned());
            list.push(MenuItem::sep());
        }
        list.push(MenuItem::item(M_SUBS_CHOOSE, None, if has { fvlang::t("cap.chooseOther") } else { fvlang::t("cap.choose") }, ""));
        let auto = has && self.cap.source == Some(Source::Auto);
        let making = self.cap.job.as_ref().is_some_and(|j| j.kind == super::capjob::CapKind::Make);
        let translating = self.cap.job.as_ref().is_some_and(|j| j.kind == super::capjob::CapKind::Translate);
        let mk = if making { fvlang::t("cap.makingMenu") } else if auto { fvlang::t("cap.makeAgain") } else { fvlang::t("action.captions") };
        list.push(MenuItem::item(M_SUBS_MAKE, None, mk, &self.keyt("autoCaptions")));
        // English (1.x's EnglishMenuItems)
        if has {
            let (any, all) = (self.subs_has_english(), self.subs_all_english());
            if any {
                list.push(MenuItem::check(M_SUBS_ORIG, fvlang::t("cap.showOrig"), self.subs_orig()));
                list.push(MenuItem::check(M_SUBS_EN, fvlang::t("cap.showEn"), self.subs_en()));
            }
            if !all {
                let t = if translating { fvlang::t("cap.translatingMenu") } else if any { fvlang::t("cap.finishTranslation") } else { fvlang::t("cap.translate") };
                list.push(MenuItem::item(M_SUBS_TRANSLATE, None, t, ""));
            }
            if any {
                list.push(MenuItem::item(M_SUBS_SAVE_EN, Some('\u{E74E}'), fvlang::t("cap.saveEn"), ""));
            }
        }
        if auto {
            list.push(MenuItem::item(M_SUBS_SAVE, None, fvlang::t("cap.saveCaps"), ""));
        }
        list.extend(self.subs_timing_rows());
        // (1.27.0, the subtitle editor; 1.25.0, burned-in captions: videos only)
        list.push(MenuItem::item(M_SUBS_EDIT, Some(super::subedit::I_EDIT), if has { fvlang::t("cap.edit") } else { fvlang::t("cap.write") }, &self.keyt("editSubs")));
        let video = self.vid.player.as_ref().map(|p| !p.audio_only()).unwrap_or(false);
        if has && video {
            list.push(MenuItem::item(M_SUBS_BURN, None, fvlang::t("cap.saveCopy"), &self.keyt("burnCaptions")));
        }
        list.push(MenuItem::item(super::words_ui::M_SUBS_WORDS, Some('\u{E82D}'), fvlang::t("words.menu"), &self.keyt("words")));
        if many {
            list.push(MenuItem::sep());
            list.extend(tracks);
        }
        vec![MenuItem::sub(Some('\u{E7F0}'), fvlang::t("cap.subtitles"), list)]
    }

    /// A row of the Subtitles side menu was picked. True if it was one of these.
    pub(super) fn subs_menu_item(&mut self, c: &mut Ctx, item: u32) -> bool {
        match item {
            M_SUBS_CHOOSE => self.subs_choose(c),
            M_SUBS_MAKE => self.caps_make(c),
            M_SUBS_ORIG => self.subs_toggle_lang(c, false),
            M_SUBS_EN => self.subs_toggle_lang(c, true),
            M_SUBS_TRANSLATE => self.caps_translate(c),
            M_SUBS_SAVE => self.subs_save_as(c, false),
            M_SUBS_SAVE_EN => self.subs_save_as(c, true),
            M_SUBS_EDIT => self.subed_toggle(c),
            super::words_ui::M_SUBS_WORDS => self.words_toggle(c),
            M_SUBS_BURN => self.burn_copy(c),
            super::subplay::M_SUBS_EARLIER | super::subplay::M_SUBS_LATER => {
                self.subs_shift(c, item == super::subplay::M_SUBS_LATER);
            }
            _ => return self.track_pick(c, item),
        }
        true
    }

    /// "Choose subtitles...": any .srt / .vtt for this video, this session (1.x: the video pauses while the window
    /// is open, the window opens in the video's folder).
    fn subs_choose(&mut self, c: &mut Ctx) {
        let Some(video) = self.cur.clone().filter(|_| self.is_av()) else { return };
        let playing = self.vid.player.as_ref().is_some_and(|p| p.playing());
        if playing {
            self.toggle_play(c);
        }
        let file = shell::open_subtitles(HWND(self.hwnd as _), &video);
        if let Some(f) = file {
            self.subs_use_file(c, &video, &f);
        }
        if playing && self.cur.as_ref() == Some(&video) && !self.vid.player.as_ref().is_some_and(|p| p.playing()) {
            self.toggle_play(c);
        }
    }

    /// 1.x's UseSubtitleFile.
    pub(super) fn subs_use_file(&mut self, c: &mut Ctx, video: &Path, file: &Path) {
        let mut l = match fvcaptions::subs::load(file) {
            Ok(l) => l,
            Err(e) => {
                c.ui.toast(&fvlang::tf("cap.couldntRead", &[("e", &util::why(&e.to_string()))]), '\u{E783}');
                return;
            }
        };
        if l.cues.is_empty() {
            c.ui.toast(&fvlang::tf("cap.noneIn", &[("name", &(files::name(file)).to_string())]), '\u{E783}');
            return;
        }
        self.cap.chosen.insert(video.to_path_buf(), file.to_path_buf());
        let src = Source::File(file.to_path_buf());
        self.cap.inside.picked.remove(video);
        self.cap.inside.outside = Some(src.clone());
        cap_config().store.attach_english(video, &src, &mut l.cues);
        if self.cur.as_deref() != Some(video) {
            return;
        }
        self.cap.ticket += 1; // a search still running for this file is not wanted any more
        if !self.subs_on() {
            self.s.set_line("subs", "1");
            self.save();
        }
        self.cap.file = Some(video.to_path_buf());
        self.cap.track = Some(CueTrack::new(l.cues));
        self.cap.source = Some(src);
        self.subs_timed();
        util::log(&format!("subtitles: chose {}", files::name(file)));
        self.subs_draw(c.ui);
        self.sync_video_ui(c.ui);
        c.ui.toast(&fvlang::tf("cap.using", &[("name", &(files::name(file)).to_string())]), '\u{E7F0}');
    }

    // ------------------------------------------------------------------ tests

    /// What the subtitle box shows: (original, English, size, its rect).
    pub fn t_subs(&self, ui: &Ui) -> (String, String, f32, Option<crate::util::Rect>) {
        let r = self.cap.node.filter(|&n| ui.alive(n) && ui.n(n).shown).map(|n| ui.n(n).rect);
        (self.cap.drawn.1.clone(), self.cap.drawn.2.clone(), self.cap.drawn.3, r)
    }
    /// Why the subtitles show or not (test logs).
    pub fn t_subs_why(&self) -> String {
        format!(
            "has {} on {} at {:.2} trim {} crop {} editing {} grid {} settings {} cap {:?} vid {:?}",
            self.has_subs(),
            self.subs_on(),
            self.vid.player.as_ref().map(|p| p.position()).unwrap_or(-1.0),
            self.ed.trim.is_some(),
            self.ed.crop.is_some(),
            self.editing(),
            self.grid_open(),
            self.settings_page.is_some(),
            self.cap.file.as_ref().map(|f| files::name(f)),
            self.vid.file.as_ref().map(|f| files::name(f))
        )
    }
    /// A jump the way the keys and the time bar make one (the video's controls follow at once).
    pub fn t_jump(&mut self, c: &mut Ctx, t: f64) {
        self.t_seek(t);
        self.video_update(c.ui, true);
    }
    pub fn t_subs_on(&self) -> bool {
        self.subs_on()
    }
    /// The CC button: (shown, lit).
    pub fn t_subs_btn(&self, ui: &Ui) -> Option<(bool, bool)> {
        self.ch.vsubs.filter(|&b| ui.alive(b)).map(|b| (ui.n(b).shown, matches!(ui.n(b).kind, Kind::Button { toggle: Some(true), .. })))
    }
    pub fn t_set_sub_size(&mut self, c: &mut Ctx, n: usize) {
        self.s.set_line("subSize", &n.to_string());
        self.subs_draw(c.ui);
    }
    /// Bench: each text in turn on screen (its own one-line track): microseconds for `subs_draw` alone and for
    /// `subs_draw` + the frame made after it, per change; then `subs_draw` with nothing changed (every frame of a
    /// playing video), nanoseconds a call.
    pub fn t_subs_bench(&mut self, c: &mut Ctx, texts: &[(String, Option<String>)]) -> (Vec<f64>, Vec<f64>, f64) {
        let mut tracks: Vec<CueTrack> = texts.iter().map(|(t, e)| CueTrack::new(vec![Cue { from: 0.0, to: 1.0e9, text: t.clone(), en: e.clone(), ..Default::default() }])).collect();
        self.cap.file = self.vid.file.clone();
        let (mut draw, mut all) = (Vec::new(), Vec::new());
        for t in tracks.drain(..) {
            self.cap.track = Some(t);
            self.cap.drawn.0.clear();
            let t0 = std::time::Instant::now();
            self.subs_draw(c.ui);
            draw.push(t0.elapsed().as_secs_f64() * 1e6);
            let _ = c.ui.build_frame(None);
            all.push(t0.elapsed().as_secs_f64() * 1e6);
        }
        let n = 20000;
        let t0 = std::time::Instant::now();
        for _ in 0..n {
            self.subs_draw(c.ui);
        }
        (draw, all, t0.elapsed().as_secs_f64() * 1e9 / n as f64)
    }
    pub fn t_subs_count(&self) -> usize {
        self.cap.track.as_ref().map(|t| t.len()).unwrap_or(0)
    }
}

impl Viewer {
    /// Tests: what covers what on screen now ("subs/info", "subs/resume", "toast/search", "toast/subs"; "-" = none).
    /// A rectangle counts while its node shows (the File info pane once it is mostly in).
    pub fn t_covers(&self, ui: &Ui) -> String {
        let shown = |id: Id| -> Option<crate::util::Rect> {
            (id != 0 && ui.alive(id) && ui.n(id).shown && ui.n(id).rect.w > 0.0).then(|| ui.n(id).rect)
        };
        let hit = |a: crate::util::Rect, b: crate::util::Rect| a.x < b.r() - 1.0 && b.x < a.r() - 1.0 && a.y < b.b() - 1.0 && b.y < a.b() - 1.0;
        let subs = self.cap.node.and_then(|n| shown(n)).filter(|_| !(self.cap.drawn.1.is_empty() && self.cap.drawn.2.is_empty()));
        let info = if self.info_open && ui.n(self.info_pane).layer.as_ref().is_some_and(|l| l.dx.get() < 40.0) { shown(self.info_pane) } else { None };
        let resume = self.vid.resume_pop.as_ref().and_then(|p| shown(p.id));
        let search = if self.grid_open() { shown(self.grid.search) } else { None };
        let toasts: Vec<crate::util::Rect> = ui.t_toast_rects();
        let mut out = Vec::new();
        if let (Some(s), Some(i)) = (subs, info) {
            if hit(s, i) { out.push("subs/info"); }
        }
        if let (Some(s), Some(r)) = (subs, resume) {
            if hit(s, r) { out.push("subs/resume"); }
        }
        for t in &toasts {
            if search.is_some_and(|s| hit(*t, s)) { out.push("toast/search"); }
            if subs.is_some_and(|s| hit(*t, s)) { out.push("toast/subs"); }
        }
        if out.is_empty() { "-".into() } else { out.join(",") }
    }
}

impl Viewer {
    /// Tests: a line in the log for each new place of the subtitles, `SUBSBAD` when they touch something or glide in a
    /// window that just got another size.
    fn subs_watch(&self, ui: &mut Ui) {
        thread_local!(static LAST: std::cell::RefCell<(String, (f32, f32))> = Default::default());
        if ui.layout_dirty {
            ui.layout();
        }
        let at = self.t_subs_at(ui);
        let glide = at.split("subglide=").nth(1).and_then(|s| s.split(' ').next()).and_then(|s| s.parse::<f32>().ok()).unwrap_or(0.0).abs() > 0.5;
        let place = format!("{} {}", at.split(" subglide").next().unwrap_or(""), at.split("subtouch=").nth(1).unwrap_or(""));
        LAST.with(|l| {
            let mut l = l.borrow_mut();
            let sized = l.1 != (ui.w, ui.h);
            if sized || l.0 != place {
                let bad = !at.contains("subtouch=- ") || sized && glide;
                util::log(&format!("{} {:.0}x{:.0} bars={} glide={glide} {place}", if bad { "SUBSBAD" } else { "subsframe" }, ui.w, ui.h, self.bars_shown));
                *l = (place, (ui.w, ui.h));
            }
        });
    }
    /// Tests: the subtitles' box as it is drawn now, whether it still glides, and what it touches ("-": nothing).
    pub fn t_subs_at(&self, ui: &Ui) -> String {
        let Some(n) = self.cap.node.filter(|&n| ui.alive(n) && ui.n(n).shown) else { return "subrect=- subglide=0 subtouch=-".into() };
        let (r, d) = (ui.n(n).rect, ui.n(n).layer.as_ref().map(|l| l.dy.peek()).unwrap_or(0.0));
        let hit = |b: &Rect| r.x < b.r() && b.x < r.r() && r.y < b.b() && b.y < r.b();
        let mut bad: Vec<String> = Vec::new();
        if self.bars_shown {
            bad.extend(self.subs_obstacles(ui).iter().flatten().filter(|b| hit(b)).map(|b| format!("{:.0},{:.0}_{:.0}x{:.0}", b.x, b.y, b.w, b.h)));
        }
        if self.words_card_open() && hit(&self.t_words_card(ui)) {
            bad.push("card".into());
        }
        if r.y < 0.0 || r.b() > ui.h + 0.5 || r.x < 0.0 || r.r() > ui.w + 0.5 {
            bad.push("outside".into());
        }
        if (ui.h - r.b() - self.cap.lift).abs() > 1.5 {
            bad.push(format!("drawn_at_{:.0}", ui.h - r.b()));
        }
        format!("subrect={:.0},{:.0},{:.0},{:.0} subglide={:.1} subtouch={} subup={}", r.x, r.y, r.w, r.h, d, if bad.is_empty() { "-".into() } else { bad.join("/") }, self.cap.up.is_some())
    }
}

/// How far up a box `r` (its x, width and height) must stand to touch none of the bars; `lift` when it touches nothing
/// there. A bar it does touch is passed whole: over its highest button, so there are only two places, not one for each.
fn subs_clear(h: f32, r: Rect, lift: f32, bars: &[Vec<Rect>]) -> f32 {
    let mut lift = lift;
    for _ in 0..=bars.len() {
        let y = h - lift - r.h;
        let hit = |b: &Rect| r.x < b.r() + 12.0 && b.x - 12.0 < r.r() && y < b.b() + 5.0 && b.y - 5.0 < y + r.h;
        let to = bars.iter().filter(|b| b.iter().any(hit)).map(|b| h - b.iter().fold(f32::MAX, |m, b| m.min(b.y)) + 10.0).fold(lift, f32::max);
        if to <= lift + 0.5 {
            break;
        }
        lift = to;
    }
    lift
}
