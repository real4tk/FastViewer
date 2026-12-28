// The subtitle editor (phase 4c chat 2; 1.x 1.27.0's SubEditor.cs): video "..." > Subtitles > Edit subtitles... /
// Write subtitles..., action editSubs (Ctrl+E).
//
// A pane on the right (45% of the window, 260-360 DIPs), the picture moves left beside it (nothing is covered); it
// stops above the video bar like the Info pane. Undo and close at the top, where the lines came from ("clip.srt ·
// 5 lines · changed"), Shift all (-1 / -0.1 / +0.1 / +1 s), the list of lines ("m:ss.f  text", two lines at most),
// "Add line here", then the chosen line: its text (several lines; Enter = a new line), its English when there is
// some, Start / End with - / + (0.1 s, Shift 0.5 s) and "Now", Merge with next, Delete, Save as... and Save.
// The engine's `fvcaptions::edit::Editor` does every change; what shows over the video follows each one at once.
// Picking a row goes there in the video; while it plays the chosen row follows it (not while typing, nor within 3 s
// of a pick). Save: over the file they came from (the button asks once more: "Replace the file?"), automatic
// captions are kept as this video's, new ones go to Save as. Leaving with changes keeps them for this session and
// says so on the card with "Save as...". Next / previous file is off while it is open; full screen, the mini player,
// Settings, the grid, trimming, cropping and another file close it.
use super::*;
use super::editor::CardAct;
use fvcaptions::edit::Editor;
use fvcaptions::{Cue, CueTrack, Source};

pub(super) const I_EDIT: char = '\u{E70F}';
const I_UNDO: char = '\u{E7A7}';
const I_ADD: char = '\u{E710}';
const I_MERGE: char = '\u{F1E2}';
const ROW: f32 = 44.0;
/// The pane's place: from the window's top and right edge.
pub(super) const TOP: f32 = 70.0;
pub(super) const EDGE: f32 = 14.0;

pub(super) struct SubEdit {
    pub pane: Id,
    pub ed: Editor,
    pub video: PathBuf,
    pub source: Source,
    pub sel: Option<usize>,
    pub width: f32,
    /// When a row was last picked by hand (the list then doesn't follow the video for 3 s).
    picked: f64,
    /// Save asks once more ("Replace the file?").
    confirm: bool,
    /// Its lines had English when they came.
    had_en: bool,
    /// The text box a snapshot was taken for (one undo step per line typed in, as 1.x).
    snap_for: Option<(Id, usize)>,
    sc: Id,
    undo: Id,
    close: Id,
    src: Id,
    shift: Vec<(Id, f64)>,
    pub list: Id,
    add: Id,
    line: Id,
    pub text: Id,
    en_label: Id,
    pub en: Id,
    from: Id,
    to: Id,
    steps: Vec<(Id, bool, f64)>,
    nows: Vec<(Id, bool)>,
    merge: Id,
    delete: Id,
    save_as: Id,
    save: Id,
}

/// 1.x's Clock: "m:ss.f" (h:mm:ss.f past an hour).
pub(super) fn clock(t: f64) -> String {
    let t = (t.max(0.0) * 10.0).round() / 10.0;
    let tenths = ((t * 10.0).round() as i64) % 10;
    let s = t.floor() as i64;
    let (h, m, sec) = (s / 3600, (s / 60) % 60, s % 60);
    if h > 0 { format!("{h}:{m:02}:{sec:02}.{tenths}") } else { format!("{m}:{sec:02}.{tenths}") }
}

fn row_text(c: &Cue) -> String {
    format!("{}\t{}", clock(c.from), c.text.replace('\r', "").replace('\n', " / "))
}

fn shift_label(by: f64) -> &'static str {
    match by {
        x if x <= -0.5 => "\u{2212}1",
        x if x < 0.0 => "\u{2212}0.1",
        x if x < 0.5 => "+0.1",
        _ => "+1",
    }
}

pub(super) fn shift_down() -> bool {
    unsafe { GetKeyState(VK_SHIFT.0 as i32) < 0 }
}

impl Viewer {
    pub(super) fn subed_open(&self) -> bool {
        self.sub_ed.is_some()
    }

    /// The pane's width for the window now (1.x's SubPaneWidth: 45% of the viewing area, 260-360).
    pub(super) fn subed_width(ui: &Ui) -> f32 {
        (ui.w * 0.45).clamp(260.0, 360.0).min((ui.w - 2.0 * EDGE).max(200.0)).floor()
    }

    /// The round play button in the middle stands in the middle of the picture, which is beside the pane while the
    /// pane is open; with no room there for it between the arrows it is left out (the bar has Play too).
    /// (20 Dec 2026: it stayed in the window's middle, over or under the pane.)
    pub(super) fn mid_squeezed(&self, ui: &Ui) -> bool {
        if self.words_over_mid(ui) || self.subs_over_mid(ui) {
            return true;
        }
        let inset = self.subed_inset();
        inset > 0.0 && !crate::util::flag("--cover300-old") && ui.w - inset < if self.ch.small { 50.0 } else { 72.0 } + 96.0
    }

    pub(super) fn place_mid_play(&mut self, ui: &mut Ui) {
        let Some(b) = self.ch.mid_play.filter(|&b| ui.alive(b)) else { return };
        let Some(holder) = ui.n(b).parent else { return };
        let dx = if crate::util::flag("--cover300-old") { 0.0 } else { -(self.subed_inset() / 2.0).round() };
        if let Some(a) = ui.nm(holder).style.abs.as_mut() {
            if a.x != dx {
                a.x = dx;
                a.x2 = dx;
                ui.layout_dirty = true;
            }
        }
        let playing = self.vid.player.as_ref().map(|p| p.playing()).unwrap_or(false);
        let want = self.failed_card.is_none() && !(self.s.center_play == 1 && playing) && !self.mid_squeezed(ui);
        if ui.n(b).shown != want && (self.subed_inset() > 0.0 || self.words_hold() || self.subs_place(ui).is_some() || !ui.n(b).shown) && self.failed_card.is_none() {
            ui.show(b, want);
            ui.layout_dirty = true;
        }
    }

    /// How far the picture moves left while the pane (or My words, in the same place) is open (0 when closed).
    pub(super) fn subed_inset(&self) -> f32 {
        self.sub_ed.as_ref().map(|s| s.width + EDGE + 6.0).unwrap_or(0.0).max(self.words_inset())
    }

    /// Ctrl+E / the menu: open (or close) the editor for the video on screen.
    pub(super) fn subed_toggle(&mut self, c: &mut Ctx) {
        if self.sub_ed.is_some() {
            self.subed_close(c, true);
            return;
        }
        let Some(video) = self.cur.clone().filter(|_| self.is_av()) else { return };
        let failed = self.slots.get(&video).map(|s| s.failed.is_some()).unwrap_or(false);
        if failed || self.vid.file.as_ref() != Some(&video) {
            return;
        }
        // captions of this video being made or translated: the editor would hold the half list, and its Save would
        // write that over the whole one (code review, 21 Dec 2026; the other way round: `subed_blocks`)
        let making = self.cap.job.as_ref().is_some_and(|j| j.video == video && matches!(j.kind, super::capjob::CapKind::Make | super::capjob::CapKind::Translate));
        if making && !util::flag("--subed-early-old") {
            c.ui.toast(fvlang::t("sub.waitForCaptions"), I_INFO);
            return;
        }
        if self.subs_coming(c) {
            return;
        }
        // (1.x: trimming, cropping, the grid, Settings, full screen and the mini player can't be beside it)
        if self.ed.trim.is_some() || self.ed.crop.is_some() || self.editing() {
            return;
        }
        self.words_leave(c, true);
        self.words_close_pane(c);
        if self.grid_open() {
            self.act(c, A::Grid);
        }
        if self.settings_page.is_some() {
            self.close_settings(c.ui);
        }
        if self.fullscreen {
            self.act(c, A::Full);
        }
        if self.vid.mini {
            self.toggle_mini(c);
        }
        if self.info_open {
            self.toggle_info(c.ui, false);
        }
        // nothing yet: an empty list (Add line here, then Save as)
        let (cues, source) = if self.has_subs() {
            (self.cap.track.as_ref().map(|t| t.cues().to_vec()).unwrap_or_default(), self.cap.source.clone().unwrap_or(Source::New))
        } else {
            self.cap.ticket += 1;
            self.cap.file = Some(video.clone());
            self.cap.track = Some(CueTrack::new(Vec::new()));
            self.cap.source = Some(Source::New);
            (Vec::new(), Source::New)
        };
        if !self.subs_on() {
            self.s.set_line("subs", "1");
            self.save();
        }
        let width = Self::subed_width(c.ui);
        let mut se = self.subed_build(c.ui, cues, video.clone(), source, width);
        // changes left unsaved earlier this session stay "changed" (the card about them goes: they are here again)
        se.ed.changed = self.edited_at(&video, &se.source).is_some();
        se.had_en = se.ed.cues.iter().any(|q| q.en.as_ref().is_some_and(|e| !e.is_empty()));
        se.ed.shift_total = self.subplay.by;
        if self.cap.unsaved.as_ref().is_some_and(|u| u.0 == video && u.1 == se.source) {
            self.cap.unsaved = None;
            self.card_close(c.ui);
        }
        let t = self.vid.player.as_ref().map(|p| p.position()).unwrap_or(0.0);
        se.sel = if se.ed.cues.is_empty() { None } else { Some(se.ed.cues.iter().rposition(|c| c.from <= t + 0.001).unwrap_or(0)) };
        self.sub_ed = Some(se);
        // (the "Resumed at" card goes: in a narrow window it lay through the pane's lower rows. 20 Dec)
        let rp = self.vid.resume_pop.take();
        Self::pop_close(c.ui, rp);
        self.subed_fill(c.ui);
        self.subed_slide(c.ui, true);
        self.dock_stage(c.ui);
        self.fit_placed(c.ui);
        self.subed_fit(c.ui);
        self.subs_draw(c.ui);
        self.sync_video_ui(c.ui);
        util::log(&format!("subtitle editor open: {} lines from {:?}", self.sub_ed.as_ref().unwrap().ed.cues.len(), self.sub_ed.as_ref().unwrap().source));
    }

    fn subed_build(&mut self, ui: &mut Ui, cues: Vec<Cue>, video: PathBuf, source: Source, width: f32) -> SubEdit {
        let pane = ui.add(ui.root, Kind::Panel { fill: Fill::Pane, radius: ui.theme.r_card, edge: true, shadow: true }, Style::col().w(Size::Px(width)).h(Size::Px(400.0)).pad(16.0, 12.0, 8.0, 12.0).abs(Align::End, Align::Start, EDGE, TOP));
        ui.set_name(pane, fvlang::t("action.editSubs"), "");
        ui.make_layer(pane, 32.0);
        // everything scrolls as one when the window is short (1.x)
        let sc = ui.add(pane, Kind::Scroll(crate::ui::Scroller::new()), Style::col().w(Size::Fill(1.0)).h(Size::Fill(1.0)).gap(6.0).pad(0.0, 0.0, 8.0, 0.0));
        let btn = |ui: &mut Ui, parent: Id, label: &str, icon: Option<char>, tip: &str, look: BtnLook, w: Size| -> Id {
            let b = ui.add(parent, Kind::Button { label: label.into(), icon, look, toggle: None, on: Anim::new(0.0) }, Style::leaf().w(w).h(Size::Px(32.0)));
            ui.set_name(b, if label.is_empty() { tip } else { label }, tip);
            b
        };
        // 2.0.0 (final check): the rows are laid out by what their words need in this pane (at its narrowest, 260,
        // the shift buttons read "-..." in English too, and Russian lost most of its words). `--subed-fit-old` = before.
        let fit = !crate::util::flag("--subed-fit-old");
        let inner = width - 16.0 - 8.0 - 8.0;
        let tw = |ui: &mut Ui, s: &str| -> f32 {
            let st = ui.theme.body;
            ui.text.layout(s, st, f32::INFINITY).w.ceil()
        };
        // header: title, Undo, close (a long title takes two lines)
        let head = ui.add(sc, Kind::Spacer, Style::row().w(Size::Fill(1.0)).gap(2.0));
        ui.add(head, Kind::Label { text: fvlang::t("action.editSubs").into(), role: TextRole::Subtitle, wrap: fit }, Style::leaf().w(Size::Fill(1.0)));
        let undo = btn(ui, head, "", Some(I_UNDO), fvlang::t("custom.undoTip"), BtnLook::Subtle, Size::Px(36.0));
        let close = btn(ui, head, "", Some(I_CLOSE), fvlang::t("btn.closeEsc"), BtnLook::Subtle, Size::Px(36.0));
        let src = ui.add(sc, Kind::Label { text: String::new(), role: TextRole::Secondary, wrap: false }, Style::leaf().w(Size::Fill(1.0)));
        // Shift all
        // fixed widths: buttons sized by their label overflowed the pane in the pill looks (Halo, 9 Dec)
        let lw = tw(ui, fvlang::t("sub.shiftAll")) + 2.0;
        let bw = tw(ui, shift_label(-0.1)) + 28.0;
        // the label beside the four buttons only if all of it fits; else on its own line above them
        let beside = !fit || lw.max(62.0) + 4.0 * (bw + 4.0) <= inner;
        if !beside {
            ui.add(sc, Kind::Label { text: fvlang::t("sub.shiftAll").into(), role: TextRole::Body, wrap: true }, Style::leaf().w(Size::Fill(1.0)));
        }
        let sr = ui.add(sc, Kind::Spacer, Style::row().w(Size::Fill(1.0)).gap(4.0));
        if beside {
            ui.add(sr, Kind::Label { text: fvlang::t("sub.shiftAll").into(), role: TextRole::Body, wrap: false }, Style::leaf().w(Size::Px(if fit { lw.max(62.0) } else { 62.0 })));
        }
        let mut shift = Vec::new();
        for by in [-1.0f64, -0.1, 0.1, 1.0] {
            let s = fvlang::fmt::dec(by.abs(), if by.abs() < 0.5 { 1 } else { 0 });
            let tip = fvlang::tf(if by > 0.0 { "sub.laterAll" } else { "sub.earlierAll" }, &[("s", &s)]);
            let b = btn(ui, sr, shift_label(by), None, &tip, BtnLook::Standard, Size::Fill(1.0));
            shift.push((b, by));
        }
        // the lines
        let list = ui.add(sc, Kind::List { items: Vec::new(), icons: Vec::new(), row: ROW, rail: false, sel: None, hot: None, sel_y: Anim::new(0.0), hot_y: Anim::new(0.0), scroll: crate::ui::Scroller::new() }, Style::leaf().w(Size::Fill(1.0)).h(Size::Px(160.0)));
        ui.set_name(list, fvlang::t("custom.icons.lines"), "");
        ui.add(sc, Kind::Panel { fill: Fill::Divider, radius: 0.0, edge: false, shadow: false }, Style::leaf().w(Size::Fill(1.0)).h(Size::Px(1.0)));
        // the chosen line: "Line 2 of 3" with Add line here, Merge with next and Delete beside it (4d: Add line here
        // was a row of its own under the list; as an icon here the list shows one row more)
        let lr = ui.add(sc, Kind::Spacer, Style::row().w(Size::Fill(1.0)).gap(2.0));
        let line = ui.add(lr, Kind::Label { text: String::new(), role: TextRole::Secondary, wrap: fit }, Style::leaf().w(Size::Fill(1.0)));
        let add = btn(ui, lr, "", Some(I_ADD), fvlang::t("sub.addHereTip"), BtnLook::Subtle, Size::Px(36.0)); ui.set_name(add, fvlang::t("sub.addHere"), fvlang::t("sub.addHereTip"));
        let merge = btn(ui, lr, "", Some(I_MERGE), fvlang::t("sub.mergeTip"), BtnLook::Subtle, Size::Px(36.0));
        let delete = btn(ui, lr, "", Some(I_DELETE), fvlang::t("sub.deleteTip"), BtnLook::Subtle, Size::Px(36.0));
        let text = ui.add(sc, Kind::TextBox(Box::new(crate::textbox::TextBox::multi_line(fvlang::t("sub.textName")))), Style::leaf().w(Size::Fill(1.0)).h(Size::Px(60.0)));
        ui.set_name(text, fvlang::t("sub.textName"), "");
        let en_label = ui.add(sc, Kind::Label { text: fvlang::t("speech.en").into(), role: TextRole::Secondary, wrap: false }, Style::leaf().w(Size::Fill(1.0)));
        let en = ui.add(sc, Kind::TextBox(Box::new(crate::textbox::TextBox::multi_line(fvlang::t("speech.en")))), Style::leaf().w(Size::Fill(1.0)).h(Size::Px(60.0)));
        ui.set_name(en, fvlang::t("speech.en"), "");
        // Start / End: [-] time [+] Now
        let mut steps = Vec::new();
        let mut nows = Vec::new();
        let mut vals = Vec::new();
        // (the name beside its row only if the row then still has room for the time; else on its own line above)
        let name_w = tw(ui, fvlang::t("sub.start")).max(tw(ui, fvlang::t("sub.end"))) + 2.0;
        let now_w = if fit { (tw(ui, fvlang::t("sub.now")) + 28.0).max(64.0) } else { 64.0 };
        let name_beside = !fit || name_w.max(42.0) + 36.0 + 62.0 + 36.0 + now_w + 16.0 <= inner;
        for start in [true, false] {
            let name = if start { fvlang::t("sub.start") } else if fit { fvlang::t("sub.end") } else { "End" };
            if !name_beside {
                ui.add(sc, Kind::Label { text: name.into(), role: TextRole::Body, wrap: false }, Style::leaf().w(Size::Fill(1.0)));
            }
            let r = ui.add(sc, Kind::Spacer, Style::row().w(Size::Fill(1.0)).gap(4.0));
            if name_beside {
                ui.add(r, Kind::Label { text: name.into(), role: TextRole::Body, wrap: false }, Style::leaf().w(Size::Px(if fit { name_w.max(42.0) } else { 42.0 })));
            }
            let m = btn(ui, r, "\u{2212}", None, &fvlang::tf("sub.earlierTip", &[("name", &name.to_string())]), BtnLook::Standard, Size::Px(36.0));
            let v = ui.add(r, Kind::Label { text: "-".into(), role: TextRole::Body, wrap: false }, Style::leaf().w(Size::Fill(1.0)).pad(6.0, 0.0, 0.0, 0.0));
            ui.set_name(v, &fvlang::tf("sub.timeName", &[("name", &name.to_string())]), "");
            let p = btn(ui, r, "+", None, &fvlang::tf("sub.laterTip", &[("name", &name.to_string())]), BtnLook::Standard, Size::Px(36.0));
            let n = btn(ui, r, fvlang::t("sub.now"), None, &fvlang::tf("sub.nowTip", &[("name", &name.to_string())]), BtnLook::Standard, Size::Px(now_w));
            steps.push((m, start, -0.1));
            steps.push((p, start, 0.1));
            nows.push((n, start));
            vals.push(v);
        }
        // Save as... and Save side by side, or one above the other when their words need more than half the pane
        let save_w = tw(ui, fvlang::t("sub.saveAs")).max(tw(ui, fvlang::t("crop.save"))) + 28.0;
        let sv_style = if fit && 2.0 * save_w + 8.0 > inner { Style::col().gap(6.0) } else { Style::row().gap(8.0).justify(Align::End) };
        let sv = ui.add(sc, Kind::Spacer, sv_style.w(Size::Fill(1.0)).pad(0.0, 4.0, 0.0, 0.0));
        let save_as = btn(ui, sv, fvlang::t("sub.saveAs"), None, fvlang::t("sub.saveAsTip"), BtnLook::Standard, Size::Fill(1.0));
        let save = btn(ui, sv, fvlang::t("crop.save"), None, "", BtnLook::Accent, Size::Fill(1.0));
        SubEdit {
            pane,
            ed: Editor::new(cues),
            video,
            source,
            sel: None,
            width,
            picked: 0.0,
            confirm: false,
            had_en: false,
            snap_for: None,
            sc,
            undo,
            close,
            src,
            shift,
            list,
            add,
            line,
            text,
            en_label,
            en,
            from: vals[0],
            to: vals[1],
            steps,
            nows,
            merge,
            delete,
            save_as,
            save,
        }
    }

    /// Slides the pane in / out like the Info pane, the right arrow beside it.
    fn subed_slide(&mut self, ui: &mut Ui, open: bool) {
        let Some(se) = self.sub_ed.as_ref() else { return };
        let (pane, w) = (se.pane, se.width);
        let mo = ui.theme.motion.clone();
        let l = ui.layer(pane);
        if open {
            l.opacity.set(0.0);
            l.dx.set(w + EDGE);
            l.opacity.to_comp(1.0, mo.ms(mo.normal), Curve::Out3);
            l.dx.to_comp(0.0, if mo.moves() { mo.slow } else { 0.0 }, Curve::Out3);
        }
        if let Some(a) = self.ch.next_arrow.filter(|&a| ui.alive(a)) {
            let l = ui.layer(a);
            l.dx.to_comp(if open { -(w + EDGE) } else { 0.0 }, if mo.moves() { mo.normal } else { 0.0 }, Curve::Out3);
        }
    }

    /// Esc / the close button / something that can't be beside it. `tell`: unsaved changes are kept for this
    /// session and the card says so, with "Save as...".
    pub(super) fn subed_close(&mut self, c: &mut Ctx, tell: bool) {
        let Some(se) = self.sub_ed.take() else { return };
        if c.ui.focus.is_some_and(|f| f == se.text || f == se.en || f == se.list) {
            c.ui.set_focus(None);
        }
        if c.ui.alive(se.pane) {
            c.ui.remove(se.pane);
        }
        if let Some(a) = self.ch.next_arrow.filter(|&a| c.ui.alive(a)) {
            let mo = c.ui.theme.motion.clone();
            let to = if self.info_open { Self::arrow_shift(c.ui.w) } else { 0.0 };
            c.ui.layer(a).dx.to_comp(to, if mo.moves() { mo.normal } else { 0.0 }, Curve::Out3);
        }
        let dirty = se.ed.changed;
        if dirty {
            self.edited_drop(&se.video, &se.source);
            self.cap.edited.push((se.video.clone(), se.source.clone(), se.ed.cues.clone()));
            if tell {
                self.card_show(c.ui, fvlang::t("sub.unsaved"), None, &[(fvlang::t("sub.saveAs"), CardAct::SaveSubs), ("OK", CardAct::Close)], anim::now() + 10.0);
                self.cap.unsaved = Some((se.video.clone(), se.source.clone()));
            }
        }
        self.dock_stage(c.ui);
        self.place_mid_play(c.ui);
        self.fit_placed(c.ui);
        self.subs_draw(c.ui);
        self.sync_video_ui(c.ui);
        util::log(&format!("subtitle editor closed (changed {dirty})"));
    }

    /// The card's "Save as..." after leaving with changes: the edited lines of that video, saved as a file.
    pub(super) fn subed_save_unsaved(&mut self, c: &mut Ctx) {
        self.card_close(c.ui);
        let Some((video, src)) = self.cap.unsaved.take() else { return };
        let Some(cues) = self.edited_at(&video, &src).cloned() else { return };
        if let Some(target) = self.subed_ask_target(&video, &src) {
            match self.subed_write(&video, &target, &cues, true) {
                Ok(()) => {
                    self.edited_drop(&video, &src);
                    self.subs_timing_saved(&video, &Source::File(target.clone()));
                    self.cap.chosen.insert(video.clone(), target.clone());
                    if self.cap.file.as_ref() == Some(&video) {
                        self.cap.source = Some(Source::File(target.clone()));
                    }
                    c.ui.toast(&fvlang::tf("card.saved", &[("name", &(files::name(&target)).to_string())]), I_DONE);
                }
                Err(e) => c.ui.toast(&fvlang::tf("toast.cantSave", &[("why", &crate::util::why(&e.to_string()))]), '\u{E783}'),
            }
        }
    }

    // ------------------------------------------------------------------ showing

    /// The list, the chosen line and the buttons from the editor's state.
    fn subed_fill(&mut self, ui: &mut Ui) {
        let Some(se) = self.sub_ed.as_mut() else { return };
        let items: Vec<String> = se.ed.cues.iter().map(row_text).collect();
        let n = items.len();
        if let Some(s) = se.sel {
            se.sel = if n == 0 { None } else { Some(s.min(n - 1)) };
        } else if n > 0 {
            se.sel = Some(0);
        }
        let sel = se.sel;
        if let Kind::List { items: it, sel: ls, sel_y, scroll, .. } = &mut ui.nm(se.list).kind {
            *it = items;
            if *ls != sel {
                *ls = sel;
                sel_y.set(sel.unwrap_or(0) as f32 * ROW);
            }
            scroll.max = (n as f32 * ROW - 1.0).max(0.0);
        }
        ui.changed(se.list);
        self.subed_scroll_to_sel(ui);
        self.subed_line(ui, true);
    }

    /// Keeps the chosen row in sight.
    fn subed_scroll_to_sel(&mut self, ui: &mut Ui) {
        let Some(se) = self.sub_ed.as_ref() else { return };
        let (list, sel) = (se.list, se.sel);
        let h = ui.n(list).rect.h.max(ROW);
        if let (Some(i), Kind::List { scroll, items, .. }) = (sel, &mut ui.nm(list).kind) {
            scroll.max = (items.len() as f32 * ROW - h).max(0.0);
            let y = i as f32 * ROW;
            let off = scroll.offset.target();
            if y < off {
                scroll.to(y, 160.0);
            } else if y + ROW > off + h {
                scroll.to(y + ROW - h, 160.0);
            }
        }
        ui.touch(list);
    }

    /// The chosen line's boxes, times and the buttons; `boxes`: refill the text boxes (not while typing in them).
    fn subed_line(&mut self, ui: &mut Ui, boxes: bool) {
        let inside = match self.sub_ed.as_ref().map(|s| &s.source) {
            Some(Source::Inside(id)) => Some(self.inside_label(*id)),
            _ => None,
        };
        let Some(se) = self.sub_ed.as_mut() else { return };
        let n = se.ed.cues.len();
        let sel = se.sel.filter(|&i| i < n);
        let cue = sel.map(|i| se.ed.cues[i].clone());
        let english = se.ed.cues.iter().any(|c| c.en.as_ref().is_some_and(|e| !e.is_empty()));
        if boxes {
            for (id, v) in [(se.text, cue.as_ref().map(|c| c.text.clone()).unwrap_or_default()), (se.en, cue.as_ref().and_then(|c| c.en.clone()).unwrap_or_default())] {
                if let Kind::TextBox(tb) = &mut ui.nm(id).kind {
                    if tb.text != v {
                        // (`--subed-old-refill`: before the review fix, Ctrl+Z brought the line before's words back)
                        if util::flag("--subed-old-refill") { tb.set(&v) } else { tb.set_fresh(&v) }
                        tb.scroll = 0.0;
                    }
                }
                ui.touch(id);
            }
        }
        ui.show(se.en_label, english);
        ui.show(se.en, english);
        let on = |ui: &mut Ui, id: Id, e: bool| {
            if ui.n(id).enabled != e {
                ui.nm(id).enabled = e;
                ui.touch(id);
            }
        };
        on(ui, se.text, sel.is_some());
        on(ui, se.en, sel.is_some());
        on(ui, se.delete, sel.is_some());
        on(ui, se.merge, sel.is_some_and(|i| i + 1 < n));
        for &(b, _, _) in &se.steps {
            on(ui, b, sel.is_some());
        }
        for &(b, _) in &se.nows {
            on(ui, b, sel.is_some());
        }
        on(ui, se.undo, se.ed.can_undo());
        for &(b, _) in &se.shift {
            on(ui, b, n > 0);
        }
        ui.set_text(se.line, &match sel {
            Some(i) => fvlang::tf("sub.lineOf", &[("i", &(i + 1).to_string()), ("n", &n.to_string())]),
            None if n == 0 => fvlang::t("sub.noLines").into(),
            None => String::new(),
        });
        ui.set_text(se.from, &cue.as_ref().map(|c| clock(c.from)).unwrap_or("-".into()));
        ui.set_text(se.to, &cue.as_ref().map(|c| clock(c.to)).unwrap_or("-".into()));
        let file = match &se.source {
            Source::File(p) if p.exists() => Some(p.clone()),
            _ => None,
        };
        let from = match (&se.source, &file) {
            (Source::Auto, _) => fvlang::t("sub.fromAuto").to_string(),
            (Source::New, _) => fvlang::t("sub.new").to_string(),
            (_, Some(p)) => files::name(p),
            (Source::Inside(id), _) => inside.unwrap_or_else(|| id.to_string()),
            _ => fvlang::t("cap.subtitles").to_string(),
        };
        let mut s = fvlang::tn("sub.lines", n as i64, &[("from", &from)]);
        if se.ed.shift_total.abs() >= 0.05 {
            let by = format!("{}{}", if se.ed.shift_total > 0.0 { "+" } else { "\u{2212}" }, fvlang::fmt::dec(se.ed.shift_total.abs(), 1));
            s.push_str(&fvlang::tf("sub.shifted", &[("by", &by)]));
        }
        if se.ed.changed {
            s.push_str(fvlang::t("sub.changed"));
        }
        ui.set_text(se.src, &s);
        ui.nm(se.src).tip = file.as_ref().map(|p| p.display().to_string()).unwrap_or_default();
        // (short: the pane can be narrow; the tip names the file)
        let label = if se.confirm { if file.is_some() { fvlang::t("sub.replaceFile") } else { fvlang::t("sub.replaceThem") } } else { fvlang::t("crop.save") };
        if let Kind::Button { label: l, .. } = &mut ui.nm(se.save).kind {
            if l != label {
                *l = label.into();
                ui.nm(se.save).name = label.into();
                ui.a11y_dirty = true;
            }
        }
        ui.nm(se.save).tip = match (&se.source, &file) {
            (_, Some(p)) => fvlang::tf("sub.savesOver", &[("name", &(files::name(p)).to_string())]),
            (Source::Auto, _) => fvlang::t("sub.keepsAsAuto").into(),
            _ => fvlang::t("sub.saveAsTip").into(),
        };
        on(ui, se.save, se.ed.changed || se.source == Source::New || self.subplay.by != 0.0);
        ui.touch(se.save);
        ui.layout_dirty = true;
    }

    /// The timing keys while the pane is open: its own "Shift all". False = it isn't open.
    pub(super) fn subed_shift(&mut self, c: &mut Ctx, by: f64) -> bool {
        let Some(se) = self.sub_ed.as_mut() else { return false };
        se.ed.shift_all(by);
        self.subplay.by = (se.ed.shift_total * 10.0).round() / 10.0;
        self.subed_changed(c, true);
        true
    }

    /// What shows over the video follows every change at once.
    fn subed_changed(&mut self, c: &mut Ctx, refill: bool) {
        let Some(se) = self.sub_ed.as_mut() else { return };
        se.confirm = false;
        if self.cap.file.as_ref() == Some(&se.video) {
            self.cap.track = Some(CueTrack::new(se.ed.cues.clone()));
        }
        self.cap.drawn = Default::default();
        if refill {
            self.subed_fill(c.ui);
        } else {
            // only the chosen row's text changed
            let se = self.sub_ed.as_ref().unwrap();
            if let (Some(i), Kind::List { items, .. }) = (se.sel, &mut c.ui.nm(se.list).kind) {
                if let Some(row) = items.get_mut(i) {
                    *row = row_text(&se.ed.cues[i]);
                }
            }
            c.ui.touch(se.list);
            self.subed_line(c.ui, false);
        }
        self.subs_draw(c.ui);
        self.sync_video_ui(c.ui);
    }

    /// How tall a pane at the right may be: from under the top bar to 12 above the video bar.
    pub(super) fn pane_room(&self, ui: &Ui) -> f32 {
        let bars = self.bar_buttons_top(ui) + 6.0;
        let mut bottom = ui.h;
        for id in [Some(self.ch.bottom), self.ch.vbar].into_iter().flatten() {
            if ui.alive(id) && ui.n(id).shown && ui.n(id).rect.h > 0.0 && ui.n(id).rect.y > ui.h * 0.4 {
                let y = if matches!(ui.n(id).kind, Kind::Panel { fill: Fill::ScrimBottom, .. }) { ui.h - 110.0 } else { ui.n(id).rect.y };
                bottom = bottom.min(y);
            }
        }
        // (20 Dec 2026: never shorter than 200, so in a 400 x 300 window it ran over the video bar's buttons; now it
        // stops above the bar whatever the height, and its rows scroll. `--cover300-old` = before.)
        let least = if crate::util::flag("--cover300-old") { 200.0 } else { 96.0 };
        if !crate::util::flag("--cover300-old") {
            // (Ink's pill of video buttons was not seen by the rule above: the pane ran under it)
            bottom = bottom.min(bars);
        }
        (bottom - 12.0 - TOP).max(least).floor()
    }

    /// The pane's height: from under the top bar to 12 above the video bar (the Info pane's rule); the list takes
    /// what the rest leaves, at least 3 rows (else everything scrolls as one).
    pub(super) fn subed_fit(&mut self, ui: &mut Ui) {
        self.place_mid_play(ui);
        self.words_pane_fit(ui);
        self.words_place_card(ui);
        if self.sub_ed.is_none() {
            return;
        }
        let room = self.pane_room(ui);
        let Some(se) = self.sub_ed.as_mut() else { return };
        let w = Self::subed_width(ui);
        if (w - se.width).abs() > 0.5 {
            se.width = w;
            ui.nm(se.pane).style.w = Size::Px(w);
        }
        let (pane, sc, list) = (se.pane, se.sc, se.list);
        // (4d) measured from a real layout with the list at none: the room left inside the scroll area is what the
        // list may take (an estimate of the padding left ~50 px under Save and one row short, 10 Dec 2026)
        ui.nm(pane).style.h = Size::Px(room);
        ui.nm(list).style.h = Size::Px(0.0);
        ui.nm(sc).style.h = Size::Fill(1.0);
        ui.layout();
        let sr = ui.n(sc).rect;
        let used = ui.n(sc).children.iter().filter(|&&k| ui.n(k).shown).map(|&k| ui.n(k).rect.y + ui.n(k).rect.h).fold(sr.y, f32::max);
        let free = (sr.y + sr.h - used).max(0.0);
        // whole rows only (a row cut through its text looked broken), at least 2; the pane gives back what is left
        // over, so nothing stands empty under Save
        let lh = ((free / ROW).floor() * ROW).max(2.0 * ROW);
        let spare = (free - lh).max(0.0).floor();
        ui.nm(list).style.h = Size::Px(lh);
        ui.nm(pane).style.h = Size::Px(room - spare);
        ui.layout_dirty = true;
        ui.changed(pane);
    }

    /// Every frame while playing (from `subs_draw`): the chosen row follows the line being said (not while typing,
    /// nor within 3 s of a pick). Also: things that can't be beside the pane close it.
    pub(super) fn subed_follow(&mut self, c: &mut Ctx) {
        let Some(se) = self.sub_ed.as_ref() else { return };
        let away = self.fullscreen || self.vid.mini || self.settings_page.is_some() || self.grid_open() || self.ed.trim.is_some() || self.ed.crop.is_some() || self.editing() || self.vid.file.as_ref() != Some(&se.video) || !c.ui.alive(se.pane);
        if away {
            self.subed_close(c, true);
            return;
        }
        let playing = self.vid.player.as_ref().is_some_and(|p| p.playing());
        let typing = c.ui.focus.is_some_and(|f| f == se.text || f == se.en);
        if !playing || typing || anim::now() - se.picked < 3.0 {
            return;
        }
        let t = self.vid.player.as_ref().map(|p| p.position()).unwrap_or(0.0);
        let Some(i) = se.ed.cues.iter().rposition(|c| c.from <= t + 0.001) else { return };
        if Some(i) == se.sel {
            return;
        }
        let se = self.sub_ed.as_mut().unwrap();
        se.sel = Some(i);
        se.snap_for = None;
        let list = se.list;
        let mo = c.ui.theme.motion.clone();
        if let Kind::List { sel, sel_y, .. } = &mut c.ui.nm(list).kind {
            *sel = Some(i);
            sel_y.to(i as f32 * ROW, mo.ms(mo.normal), Curve::Out3);
        }
        self.subed_scroll_to_sel(c.ui);
        self.subed_line(c.ui, true);
    }

    fn subed_seek(&mut self, c: &mut Ctx, t: f64) {
        self.vid.tick_until = anim::clock() + 0.8;
        if let Some(p) = &self.vid.player {
            p.seek(t.max(0.0));
        }
        self.video_update(c.ui, true);
    }

    fn subed_now(&self) -> f64 {
        self.vid.player.as_ref().map(|p| p.position()).unwrap_or(0.0)
    }

    // ------------------------------------------------------------------ events

    /// A click, a pick or typing in the pane; true = it was the pane's.
    pub(super) fn subed_event(&mut self, c: &mut Ctx, ev: &Ev) -> bool {
        let Some(se) = self.sub_ed.as_ref() else { return false };
        match ev {
            Ev::Select(id, i) if *id == se.list => {
                let i = *i;
                let t = se.ed.cues.get(i).map(|c| c.from);
                let se = self.sub_ed.as_mut().unwrap();
                se.sel = Some(i);
                se.picked = anim::now();
                se.snap_for = None;
                self.subed_line(c.ui, true);
                if let Some(t) = t {
                    self.subed_seek(c, t);
                }
                true
            }
            Ev::Click(id) if *id == se.list => {
                // the chosen row again: back to its start
                if let Some(t) = se.sel.and_then(|i| se.ed.cues.get(i)).map(|c| c.from) {
                    self.sub_ed.as_mut().unwrap().picked = anim::now();
                    self.subed_seek(c, t);
                }
                true
            }
            Ev::Text(id) if *id == se.text || *id == se.en => {
                let (id, english) = (*id, *id == se.en);
                let Some(i) = se.sel else { return true };
                let v = if let Kind::TextBox(tb) = &c.ui.n(id).kind { tb.text.clone() } else { return true };
                let se = self.sub_ed.as_mut().unwrap();
                // one undo step per line typed in (1.x took it when the box got focus)
                if se.snap_for != Some((id, i)) {
                    se.ed.snapshot();
                    se.snap_for = Some((id, i));
                }
                if english { se.ed.set_english(i, &v) } else { se.ed.set_text(i, &v) }
                self.subed_changed(c, false);
                true
            }
            Ev::Click(id) => {
                let id = *id;
                if id == se.close {
                    self.subed_close(c, true);
                } else if id == se.undo {
                    self.subed_undo(c);
                } else if let Some(&(_, by)) = se.shift.iter().find(|b| b.0 == id) {
                    self.sub_ed.as_mut().unwrap().ed.shift_all(by);
                    self.subed_changed(c, true);
                } else if let Some(&(_, start, by)) = se.steps.iter().find(|b| b.0 == id) {
                    let by = if shift_down() { by * 5.0 } else { by };
                    if let Some(i) = se.sel {
                        let se = self.sub_ed.as_mut().unwrap();
                        se.sel = Some(se.ed.nudge(i, start, by));
                        se.snap_for = None;
                        self.subed_changed(c, true);
                    }
                } else if let Some(&(_, start)) = se.nows.iter().find(|b| b.0 == id) {
                    let now = self.subed_now();
                    if let Some(i) = self.sub_ed.as_ref().unwrap().sel {
                        let se = self.sub_ed.as_mut().unwrap();
                        se.sel = Some(se.ed.set_now(i, start, now));
                        se.snap_for = None;
                        self.subed_changed(c, true);
                    }
                } else if id == se.add {
                    let now = self.subed_now();
                    let se = self.sub_ed.as_mut().unwrap();
                    se.sel = Some(se.ed.add(now));
                    se.picked = anim::now();
                    se.snap_for = None;
                    let text = se.text;
                    self.subed_changed(c, true);
                    // type its text next
                    c.ui.set_focus(Some(text));
                } else if id == se.delete {
                    self.subed_delete(c);
                } else if id == se.merge {
                    if let Some(i) = se.sel {
                        let se = self.sub_ed.as_mut().unwrap();
                        se.sel = Some(se.ed.merge(i));
                        se.snap_for = None;
                        self.subed_changed(c, true);
                    }
                } else if id == se.save_as {
                    self.subed_save(c, true);
                } else if id == se.save {
                    self.subed_save(c, false);
                } else {
                    return false;
                }
                true
            }
            _ => false,
        }
    }

    fn subed_undo(&mut self, c: &mut Ctx) {
        let Some(se) = self.sub_ed.as_mut() else { return };
        let sel = se.sel.unwrap_or(0);
        if !se.ed.can_undo() {
            return;
        }
        se.sel = se.ed.undo(sel);
        se.snap_for = None;
        self.subed_changed(c, true);
    }

    fn subed_delete(&mut self, c: &mut Ctx) {
        let Some(se) = self.sub_ed.as_mut() else { return };
        let Some(i) = se.sel else { return };
        se.sel = se.ed.delete(i);
        se.snap_for = None;
        self.subed_changed(c, true);
    }

    /// Keys while the pane is open; true = done here. Esc leaves the text box, then the pane; Ctrl+Z undoes (the
    /// boxes have their own); Delete on the list deletes the line (never the video); next / previous file are off.
    pub(super) fn subed_key(&mut self, c: &mut Ctx, vk: u16, shift: bool, ctrl: bool) -> bool {
        let Some(se) = self.sub_ed.as_ref() else { return false };
        let k = VIRTUAL_KEY(vk);
        let typing = c.ui.focus.is_some_and(|f| f == se.text || f == se.en);
        if k == VK_ESCAPE {
            if typing {
                c.ui.set_focus(None);
            } else {
                self.subed_close(c, true);
            }
            return true;
        }
        if typing {
            return true; // (the box took what it wanted; the rest is no shortcut while typing)
        }
        if ctrl && !shift && k == VK_Z {
            self.subed_undo(c);
            return true;
        }
        if c.ui.focus == Some(se.list) && k == VK_DELETE && !ctrl && !shift {
            self.subed_delete(c);
            return true;
        }
        // next / previous file are off while it is open
        if ["next", "previous", "first", "last"].iter().any(|a| self.key_is(vk, shift, ctrl, a)) {
            return true;
        }
        false
    }

    // ------------------------------------------------------------------ saving

    /// Save (over the file they came from, asking once more; automatic captions kept as the video's; new ones go
    /// to Save as) or Save as.
    fn subed_save(&mut self, c: &mut Ctx, as_new: bool) {
        let Some(se) = self.sub_ed.as_ref() else { return };
        let (video, source) = (se.video.clone(), se.source.clone());
        let (cues, had_en) = (se.ed.to_save(), se.had_en);
        let file = match &source {
            Source::File(p) if p.exists() => Some(p.clone()),
            _ => None,
        };
        if as_new || source == Source::New || (file.is_none() && source != Source::Auto) {
            let playing = self.vid.player.as_ref().is_some_and(|p| p.playing());
            if playing {
                self.toggle_play(c);
            }
            let Some(target) = self.subed_ask_target(&video, &source) else { return };
            match self.subed_write(&video, &target, &cues, had_en) {
                Ok(()) => {
                    self.cap.chosen.insert(video.clone(), target.clone()); // from now on this video shows them
                    self.subed_saved(c, Source::File(target.clone()));
                    c.ui.toast(&fvlang::tf("card.saved", &[("name", &(files::name(&target)).to_string())]), I_DONE);
                }
                Err(e) => c.ui.toast(&fvlang::tf("toast.cantSave", &[("why", &crate::util::why(&e.to_string()))]), '\u{E783}'),
            }
            return;
        }
        if !se.confirm {
            self.sub_ed.as_mut().unwrap().confirm = true;
            self.subed_line(c.ui, false);
            return;
        }
        self.sub_ed.as_mut().unwrap().confirm = false;
        let store = captions::cap_config().store;
        let r = match &file {
            Some(f) => self.subed_write(&video, f, &cues, had_en),
            None => store.keep_captions(&video, &cues).map(|_| ()).and_then(|_| if en_stays(&cues, had_en) { Ok(()) } else { store.keep_english(&video, &Source::Auto, &cues).map(|_| ()) }),
        };
        match r {
            Ok(()) => {
                let src = file.clone().map(Source::File).unwrap_or(Source::Auto);
                self.subed_saved(c, src);
                c.ui.toast(&match &file {
                    Some(f) => fvlang::tf("card.saved", &[("name", &(files::name(f)).to_string())]),
                    None => fvlang::t("sub.kept").into(),
                }, I_DONE);
            }
            Err(e) => {
                c.ui.toast(&fvlang::tf("toast.cantSave", &[("why", &crate::util::why(&e.to_string()))]), '\u{E783}');
                self.subed_line(c.ui, false);
            }
        }
    }

    /// Where Save as writes: a save window next to the video ("<video>.srt", or "(edited)" when that is taken);
    /// tests: `--save-to`.
    fn subed_ask_target(&self, video: &Path, source: &Source) -> Option<PathBuf> {
        let folder = video.parent().map(|p| p.to_path_buf()).unwrap_or_default();
        let stem = video.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or("subtitles".into());
        let plain = folder.join(format!("{stem}.srt"));
        let name = if plain.exists() || matches!(source, Source::File(p) if *p == plain) { fvlang::tf("sub.edited", &[("stem", &stem.to_string())]) } else { stem };
        editor::ask_save(self.hwnd, &folder, &name, "srt", fvlang::t("cap.subtitles")).map(|p| sub_target(&p))
    }

    /// Writes the lines through a temporary file (a failed save never leaves half a file), with the English beside
    /// them in the shared store. A .vtt stays WebVTT (it was written as SubRip, which players reject in a .vtt:
    /// READINESS B2, 19 Dec 2026); everything else is .srt.
    fn subed_write(&self, video: &Path, target: &Path, cues: &[Cue], had_en: bool) -> Result<(), String> {
        let tmp = PathBuf::from(format!("{}.fvsubs.tmp", target.display()));
        let vtt = target.extension().is_some_and(|e| e.eq_ignore_ascii_case("vtt")) && !crate::util::flag("--vtt-old");
        if vtt {
            fvcaptions::subs::write_text(&tmp, &fvcaptions::subs::to_vtt(cues))?;
        } else {
            fvcaptions::subs::write_srt(&tmp, cues)?;
        }
        if let Err(e) = std::fs::rename(&tmp, target) {
            let _ = std::fs::remove_file(&tmp);
            return Err(fvengine::plain_io("The new file can't be saved under that name", &e));
        }
        if !en_stays(cues, had_en) {
            let _ = captions::cap_config().store.keep_english(video, &Source::File(target.to_path_buf()), cues);
        }
        Ok(())
    }

    fn subed_saved(&mut self, c: &mut Ctx, src: Source) {
        let Some(se) = self.sub_ed.as_mut() else { return };
        let was = std::mem::replace(&mut se.source, src.clone());
        se.ed.changed = false;
        se.confirm = false;
        se.had_en = se.ed.cues.iter().any(|q| q.en.as_ref().is_some_and(|e| !e.is_empty()));
        let video = se.video.clone();
        self.edited_drop(&video, &was);
        self.subs_timing_saved(&video, &src);
        if self.cap.file.as_ref() == Some(&video) {
            self.cap.source = Some(src);
        }
        self.subed_line(c.ui, false);
    }

    // ------------------------------------------------------------------ tests

    /// (open, lines, chosen, source text, save label, save enabled)
    pub fn t_subed(&self, ui: &Ui) -> Option<(usize, Option<usize>, String, String, bool)> {
        let se = self.sub_ed.as_ref()?;
        let txt = |id: Id| if let Kind::Label { text, .. } = &ui.n(id).kind { text.clone() } else { String::new() };
        let save = if let Kind::Button { label, .. } = &ui.n(se.save).kind { label.clone() } else { String::new() };
        Some((se.ed.cues.len(), se.sel, txt(se.src), save, ui.n(se.save).enabled))
    }
    /// A node of the pane by its name ("Save", "Undo (Ctrl+Z)", "+1", "Now"...): the n-th with that name.
    pub fn t_subed_node(&self, ui: &Ui, name: &str, nth: usize) -> Option<Id> {
        let se = self.sub_ed.as_ref()?;
        let mut found = Vec::new();
        let mut stack = vec![se.pane];
        while let Some(id) = stack.pop() {
            if ui.n(id).name == name {
                found.push(id);
            }
            for &k in ui.n(id).children.iter().rev() {
                stack.push(k);
            }
        }
        found.get(nth).copied()
    }
    /// An action's key text ("Ctrl+E").
    pub fn t_keyt(&self, action: &str) -> String {
        self.keyt(action)
    }
    /// The Subtitles side menu's rows.
    pub fn t_subs_menu_labels(&self) -> Vec<String> {
        self.subs_rows().into_iter().flat_map(|m| match m.kind {
            crate::ui::ItemKind::Sub(items) => items.into_iter().map(|i| i.label).collect::<Vec<_>>(),
            _ => vec![m.label],
        }).collect()
    }
    pub fn t_subed_cues(&self) -> Vec<Cue> {
        self.sub_ed.as_ref().map(|s| s.ed.cues.clone()).unwrap_or_default()
    }
    pub fn t_subed_pane(&self) -> Option<Id> {
        self.sub_ed.as_ref().map(|s| s.pane)
    }
    pub fn t_subed_ids(&self) -> Option<(Id, Id, Id)> {
        self.sub_ed.as_ref().map(|s| (s.list, s.text, s.en))
    }
    pub fn t_subed_toggle(&mut self, c: &mut Ctx) {
        self.subed_toggle(c)
    }
    pub fn t_subed_event(&mut self, c: &mut Ctx, ev: Ev) -> bool {
        self.subed_event(c, &ev)
    }
    pub fn t_subed_key(&mut self, c: &mut Ctx, vk: u16, shift: bool, ctrl: bool) -> bool {
        self.subed_key(c, vk, shift, ctrl)
    }
}

/// The burn's side of "Save a copy with captions": the drawer is made on the job's thread the first time a picture
/// asks (DirectWrite/Direct2D objects stay on that thread); a line is drawn once and handed out until the next.
struct BurnState {
    cues: Vec<Cue>,
    style: fvcaptions::burn::BurnStyle,
    burner: Option<fvcaptions::burn::Burner>,
    failed: bool,
    lines: usize,
    last: Option<std::sync::Arc<fvengine::Overlay>>,
}
// only ever used under the Mutex, on the job's one thread
unsafe impl Send for BurnState {}

fn burn_for(cues: Vec<Cue>, style: fvcaptions::burn::BurnStyle) -> fvengine::Burn {
    let st = std::sync::Mutex::new(BurnState { cues, style, burner: None, failed: false, lines: usize::MAX, last: None });
    fvengine::Burn(std::sync::Arc::new(move |t: f64, w: u32, h: u32| {
        let mut g = st.lock().unwrap();
        let s = &mut *g;
        if s.burner.is_none() && !s.failed {
            match fvcaptions::burn::Burner::new(&s.cues, 0.0, s.style.clone()) {
                Ok(b) => s.burner = Some(b),
                Err(e) => {
                    util::log(&format!("burn: no drawer: {e}"));
                    s.failed = true;
                }
            }
        }
        let b = s.burner.as_mut()?;
        if b.picture_at(t, w, h).is_none() {
            s.last = None;
            return None;
        }
        if b.lines != s.lines || s.last.is_none() {
            let p = b.picture_at(t, w, h)?; // the same line: kept, not drawn again
            s.last = Some(std::sync::Arc::new(fvengine::Overlay { bgra: p.bgra.clone(), x: p.x, y: p.y, w: p.w, h: p.h }));
            s.lines = b.lines;
        }
        s.last.clone()
    }))
}

impl Viewer {
    /// The subtitles found (or edited) for this video, if it has any lines.
    pub(super) fn has_subs_for(&self, p: &Path) -> bool {
        self.cap.file.as_deref() == Some(p) && self.cap.track.as_ref().is_some_and(|t| !t.cues().is_empty())
    }

    /// The captions of `p` as shown now (the edits, the size, original / English, the look's font and corners)
    /// for a copy's pictures; None without subtitles.
    pub(super) fn burn_for_file(&self, ui: &Ui, p: &Path) -> Option<fvengine::Burn> {
        if !self.has_subs_for(p) {
            return None;
        }
        let cues = self.cap.track.as_ref()?.cues().to_vec();
        let t = &ui.theme;
        let (family, collection) = ui.text.family_of(t.body.font);
        let style = fvcaptions::burn::BurnStyle {
            size: [0.027, 0.035, 0.046][self.sub_size()],
            family,
            radius: t.r_small as f64,
            original: self.subs_orig(),
            english: self.subs_en(),
            collection,
        };
        Some(burn_for(cues, style))
    }

    /// "Save a copy with captions..." (1.x Burn.cs): the video as it is, with its subtitles (as shown now: the
    /// edits, the size, original / English) drawn into the pictures, as "<name> (captions).mp4".
    pub(super) fn burn_copy(&mut self, c: &mut Ctx) {
        let Some(p) = self.vid.file.clone().or_else(|| self.shown.clone()) else { return };
        if !self.has_subs_for(&p) {
            c.ui.toast(fvlang::t("sub.noneYet"), I_INFO);
            return;
        }
        if self.job_busy(c) || self.subs_coming(c) {
            return;
        }
        if self.vid.player.as_ref().is_some_and(|pl| pl.playing()) {
            self.toggle_play(c);
        }
        let dir = p.parent().map(Path::to_path_buf).unwrap_or_default();
        let name = super::editor::free_name(&dir, &super::editor::stem_of(&p), "captions", "mp4");
        let Some(dst) = super::editor::ask_save(self.hwnd, &dir, &name, "mp4", fvlang::t("dialog.mp4")) else { return };
        if super::editor::same_file(&dst, &p) {
            c.ui.toast(fvlang::t("card.compatOver"), I_INFO);
            return;
        }
        let mut job = fvengine::VideoJob::new(&p, &dst, fvengine::Goal::KeepQuality);
        job.turn = self.rotations.get(&p).copied().unwrap_or(0).rem_euclid(360) as u32;
        job.sound = self.sound_choice(&p, false);
        // tests: `--no-burn` saves the copy without the text (the control: burncheck.py must FAIL)
        job.burn = if util::flag("--no-burn") { None } else { self.burn_for_file(c.ui, &p) };
        self.job_start(c, fvengine::Job::Video(job), fvlang::t("sub.savingCopy"), super::editor::After::Saved);
    }
}

impl Viewer {
    /// Make captions / Translate while the subtitle editor is open would be written over by the editor's own copy
    /// of the lines (and Save would drop the English): told to close it first.
    pub(super) fn subed_blocks(&mut self, c: &mut Ctx) -> bool {
        if self.sub_ed.is_some() && !util::flag("--subed-no-block") {
            c.ui.toast(fvlang::t("sub.closeFirst"), I_INFO);
            return true;
        }
        false
    }
}

/// These lines had no English when the editor opened and have none now: what was translated since (or by another window) is
/// left alone; it was deleted (second code review, D3). English taken out here is taken out.
fn en_stays(cues: &[Cue], had_en: bool) -> bool {
    !had_en && !cues.iter().any(|q| q.en.as_ref().is_some_and(|e| !e.is_empty()))
}

/// Save as never writes subtitles over another kind of file (the video's own name typed in the save window, and
/// "replace?" answered with yes, put the text over the video; 20 Dec): such a name gets ".srt" after it.
pub(super) fn sub_target(p: &Path) -> PathBuf {
    crate::shell::own_type(p.to_path_buf(), &["srt", "vtt"])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn save_as_keeps_off_other_files() {
        assert_eq!(sub_target(Path::new(r"C:\a\movie.srt")), PathBuf::from(r"C:\a\movie.srt"));
        assert_eq!(sub_target(Path::new(r"C:\a\movie.VTT")), PathBuf::from(r"C:\a\movie.VTT"));
        assert_eq!(sub_target(Path::new(r"C:\a\movie.mp4")), PathBuf::from(r"C:\a\movie.mp4.srt"));
        assert_eq!(sub_target(Path::new(r"C:\a\movie")), PathBuf::from(r"C:\a\movie.srt"));
    }
}
