// Clickable words in the subtitles (2.0.0-beta.5; FastViewer 1.34.0's Learn.cs and Words.cs, the same settings, word
// list and dictionary). Pointing at the subtitles pauses the video and marks the word under the pointer; a click opens
// a card above them: the word's base form with its stress mark, what it is in this line, its meanings (the one that
// fits is marked), examples, and the whole line translated. Save keeps it in My words (W): a pane beside the picture
// where a click plays the word's moment again and which exports to Anki. Moving away closes the card and plays on.
//
// Nothing here runs for a file without subtitles, and a line of subtitles only pays one look at a number while no word
// is saved. The dictionary, the translator and the word list's extra forms work on threads of their own.
use super::captions::cap_config;
use super::editor::CardAct;
use super::subedit::{EDGE, TOP};
use super::*;
use crate::dict::{self, Engine};
use crate::json::J;
use crate::text::Run;
use crate::ui::{Para, Rich, SubMarks, subs_lay};
use crate::words::{self, Word};
use fvcaptions::AddonId;

/// WM_APP_VIDEO code of this module: an answer came from a thread.
pub(super) const MSG_WORDS: usize = 22;
pub(super) const M_SUBS_WORDS: u32 = 1309;
/// How long the pointer may be away before the card closes and the video plays on.
const LEAVE: f64 = 0.38;
/// Rows put into the My words pane at a time (more as it is scrolled).
const PORTION: usize = 60;
const I_STAR: char = '\u{E734}';
const I_STAR_ON: char = '\u{E735}';
const I_WORDS: char = '\u{E82D}';
const I_EXPORT: char = '\u{EDE1}';
const I_CLOSE: char = '\u{E8BB}';
const I_DELETE: char = '\u{E74D}';
const I_ERROR: char = '\u{E783}';

/// The word clicked, and where it is.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Pick {
    english: bool,
    /// Its place in the text drawn (UTF-16).
    start: u32,
    len: u32,
    word: String,
    /// The text of its subtitle, and that subtitle's other language if it has one.
    line: String,
    other: Option<String>,
    /// How many words come before it in `line`.
    n: usize,
    at: f64,
    file: PathBuf,
}

enum Line {
    None,
    Wait(&'static str),
    Done(&'static str, String),
    Bad(String),
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Do {
    Save,
    Forms,
    Instead(usize),
}

struct WordCard {
    id: Id,
    sc: Id,
    pick: Pick,
    to: &'static str,
    ticket: u64,
    /// The dictionary's answer (None: it didn't answer).
    ans: Option<J>,
    /// Which of its readings is shown, and each reading's meaning that fits the line.
    res: usize,
    fits: Vec<Option<usize>>,
    line: Line,
    /// The line's translation went along with the question already.
    asked_with: bool,
    forms: bool,
    btns: Vec<(Id, Do)>,
    /// Taken out of My words with this card's Save button: Save puts exactly that back; the "Undo" card comes when
    /// this one closes (on top of it, it would hide the words).
    gone: Vec<Word>,
}

struct PaneRow {
    row: Id,
    press: Id,
    del: Id,
}

struct WordsPane {
    pane: Id,
    sc: Id,
    count: Id,
    /// Practice (viewer_practice.rs): there with the first Russian word.
    practice: Id,
    export: Id,
    close: Id,
    width: f32,
    version: u64,
    /// Newest first.
    list: Vec<Word>,
    rows: Vec<PaneRow>,
}

enum Answer {
    Looked(u64, bool, Option<J>, Pick, &'static str),
    Fits(u64, Option<J>),
    Line(u64, Result<String, String>),
    Key(Result<String, String>),
    /// The list was read or changed: the underlines and the pane follow by its version.
    List,
    /// A change of the list was written, or not: (the card it came from, what, the words taken out).
    Did(u64, Did, Result<Vec<Word>, String>),
}

/// Changes of the saved words, written on a thread (the disk, or a program holding the file, never holds the window up).
enum Did {
    /// Save on the card: (base form, language).
    Save(String, String),
    /// The card's Saved clicked again.
    CardOut,
    /// ... and Save once more: exactly these back.
    CardBack(Vec<Word>),
    /// Taken out in My words.
    PaneOut,
    Undo(Vec<Word>),
}

#[derive(Default)]
pub(super) struct WordsUi {
    /// The video this module paused (pointing at the subtitles), to play on afterwards.
    paused: Option<PathBuf>,
    /// This module plays / pauses now (not the user).
    toggling: bool,
    last: Option<(f32, f32)>,
    /// The pointer is (or was, less than LEAVE ago) over the subtitles or the card.
    over: bool,
    /// The card opened by itself (its dictionary has just arrived): it waits for the pointer to come.
    sticky: bool,
    leave_at: Option<f64>,
    hot: Option<(bool, u32, u32)>,
    card: Option<WordCard>,
    ticket: u64,
    /// The word list's version the underlines were made with.
    pub seen: u64,
    asked_list: bool,
    answers: Arc<Mutex<Vec<Answer>>>,
    pane: Option<WordsPane>,
    /// A word whose dictionary is being downloaded.
    wanted: Option<Pick>,
    /// Open this video at this moment (a word of My words was clicked).
    jump: Option<(PathBuf, f64)>,
    undo: Vec<Word>,
    /// Undo waits for the card of a job: (looked at again, given up).
    undo_due: Option<(f64, f64)>,
    /// Changes being written now.
    busy: u32,
    /// Settings: what the Yandex key row says, and the key as stored -> as typed.
    pub key_note: String,
    key: Option<(String, String)>,
    pub key_busy: bool,
}

/// A grammar phrase of the dictionary (fvdict writes English) in the language shown: the longest known pieces first,
/// what isn't known stays as it is.
pub(super) fn gram(en: &str) -> String {
    if fvlang::lang() == fvlang::Lang::En {
        return en.to_string();
    }
    let atom = |p: &str| -> Option<String> {
        if let (Some(a), true) = (p.find('«'), p.ends_with('»')) {
            let pat = format!("{}«{{w}}»", &p[..a]);
            let t = fvlang::tr_from(&["gram."], &pat);
            return (t != pat).then(|| t.replace("{w}", &p[a + '«'.len_utf8()..p.len() - '»'.len_utf8()]));
        }
        let t = fvlang::tr_from(&["gram."], p);
        (t != p).then(|| t.to_string())
    };
    let (mut out, mut rest) = (String::new(), en);
    while !rest.is_empty() {
        let mut ends: Vec<(usize, &str)> = [", ", " or ", ": "].iter().flat_map(|s| rest.match_indices(s).map(|(i, _)| (i, *s)).collect::<Vec<_>>()).filter(|e| e.0 > 0).collect();
        ends.push((rest.len(), ""));
        ends.sort_by_key(|e| std::cmp::Reverse(e.0));
        let (text, (end, sep)) = match ends.iter().find_map(|e| atom(&rest[..e.0]).map(|t| (t, *e))) {
            Some(x) => x,
            None => {
                let e = *ends.last().unwrap();
                (rest[..e.0].to_string(), e)
            }
        };
        out.push_str(&text);
        match sep {
            " or " => out.push_str(&format!(" {} ", fvlang::tr_from(&["gram."], "or"))),
            s => out.push_str(s),
        }
        rest = &rest[end + sep.len()..];
    }
    out
}

/// The card's and the pane's texts all start 16 in; what can be pressed has its hover box from 4 (as in menus).
const SIDE: f32 = 4.0;
const IN: f32 = 12.0;

fn rich(ui: &mut Ui, parent: Id, mut r: Rich) -> Id {
    if !r.press {
        (r.pad[0], r.pad[2]) = (IN, IN);
    }
    ui.add(parent, Kind::Rich(Box::new(r)), Style::leaf().w(Size::Fill(1.0)))
}
fn para(runs: Vec<Run>, size: f32, gap: f32) -> Para {
    Para { runs, size, gap, ..Default::default() }
}
fn button(ui: &mut Ui, parent: Id, label: &str, icon: Option<char>, name: &str, tip: &str, w: Size) -> Id {
    let b = ui.add(parent, Kind::Button { label: label.into(), icon, look: BtnLook::Subtle, toggle: None, on: Anim::new(0.0) }, Style::leaf().w(w).h(Size::Px(32.0)));
    ui.set_name(b, name, tip);
    b
}
fn line_break(ui: &mut Ui, parent: Id) {
    let s = ui.add(parent, Kind::Spacer, Style::col().w(Size::Fill(1.0)).pad(IN, 12.0, IN, 12.0));
    ui.add(s, Kind::Panel { fill: Fill::Divider, radius: 0.0, edge: false, shadow: false }, Style::leaf().w(Size::Fill(1.0)).h(Size::Px(1.0)));
}
fn flat(s: &str) -> String {
    s.replace('\n', " ")
}

impl Viewer {
    // ------------------------------------------------------------------ settings (1.34's lines)

    pub(super) fn words_on(&self) -> bool {
        self.s.line("learnWords").map(|v| v != "0").unwrap_or(true)
    }
    fn words_pause(&self) -> bool {
        self.s.line("learnPause").map(|v| v != "0").unwrap_or(true)
    }
    pub(super) fn words_choice(&self, line: &str, max: usize) -> usize {
        self.s.line(line).and_then(|v| v.trim().parse::<f64>().ok()).unwrap_or(0.0).clamp(0.0, max as f64) as usize
    }
    /// The user's Yandex key (taken out of its encryption only when it is needed).
    pub(crate) fn yandex_key(&mut self) -> String {
        let stored = self.s.line("yandexKey").unwrap_or("").to_string();
        match &self.words.key {
            Some((s, k)) if *s == stored => k.clone(),
            _ => {
                let k = dict::unprotect(&stored);
                self.words.key = Some((stored, k.clone()));
                k
            }
        }
    }
    pub(crate) fn set_yandex_key(&mut self, key: &str) {
        let stored = dict::protect(key.trim());
        self.s.set_line("yandexKey", &stored);
        self.save();
        self.words.key = Some((stored, key.trim().to_string()));
    }

    /// Words can be pointed at now: the setting is on and nothing that has the picture to itself is open.
    fn words_active(&self) -> bool {
        self.words_on() && !self.vid.mini && self.sub_ed.is_none() && self.ed.trim.is_none() && self.ed.crop.is_none() && self.settings_page.is_none() && !self.grid_open() && !self.editing() && self.dialog.is_none()
    }

    pub(super) fn words_card_open(&self) -> bool {
        self.words.card.is_some()
    }
    /// The subtitles keep their place while they are pointed at or a card stands on them.
    pub(super) fn words_hold(&self) -> bool {
        self.words.over || self.words.card.is_some()
    }

    /// The round play button in the middle steps aside while a word card is open, and where it would lie on the
    /// subtitles being pointed at (a low window, large letters).
    pub(super) fn words_over_mid(&self, ui: &Ui) -> bool {
        // (under a card it would stick out half)
        self.words.card.is_some()
            || self.words_hold()
            && self.cap.node.zip(self.ch.mid_play).is_some_and(|(n, b)| {
                ui.alive(n) && ui.alive(b) && {
                    let (s, m) = (ui.n(n).rect, ui.n(b).rect);
                    m.h > 0.0 && s.x < m.x + m.w && m.x < s.x + s.w && s.y < m.y + m.h && m.y < s.y + s.h
                }
            })
    }

    // ------------------------------------------------------------------ marks (from subs_draw)

    /// The marks for a line that has just come up: saved words (any of their forms).
    pub(super) fn words_marks(&mut self, text: &str, en: &str, same: bool) -> SubMarks {
        if !same {
            // (a word marked in the line before isn't in this one)
            self.words.hot = None;
        }
        self.words.seen = words::version();
        let mut m = SubMarks { hot: self.words.hot, saved: Vec::new() };
        // (no word saved, none pointed at: nothing to look up)
        if self.words.seen == 0 && m.hot.is_none() {
            return m;
        }
        let keys = words::keys();
        if keys.is_empty() && m.hot.is_none() {
            return m;
        }
        if !self.words_on() {
            m.hot = None;
            return m;
        }
        if !keys.is_empty() {
            for (english, t) in [(false, text), (true, en)] {
                m.saved.extend(words::words(t).iter().filter(|f| keys.contains(&words::key(f.word))).map(|f| (english, f.start, f.len)));
            }
        }
        m
    }

    /// A subtitle line comes up (from a file, made captions, the editor): the word list is read, once, on a thread.
    pub(super) fn words_ready(&mut self) {
        if !self.words.asked_list && self.words_on() {
            self.words.asked_list = true;
            self.words_thread(|| {
                words::load();
                Some(Answer::List)
            });
        }
    }
    /// The window became active: the list again if 1.34 (or another program) changed it.
    pub(super) fn words_sync(&mut self) {
        if words::version() > 0 {
            self.words_thread(|| {
                words::sync();
                Some(Answer::List)
            });
        }
    }

    fn words_thread(&self, f: impl FnOnce() -> Option<Answer> + Send + 'static) -> bool {
        let (out, hwnd) = (self.words.answers.clone(), self.hwnd);
        std::thread::Builder::new().name("words".into()).spawn(move || {
            if let Some(a) = f() {
                out.lock().unwrap_or_else(|e| e.into_inner()).push(a);
                unsafe {
                    let _ = PostMessageW(Some(HWND(hwnd as _)), crate::player::WM_APP_VIDEO, WPARAM(MSG_WORDS), LPARAM(0));
                }
            }
        })
        .is_ok()
    }

    fn words_change(&mut self, did: Did, f: impl FnOnce() -> Result<Vec<Word>, String> + Send + 'static) {
        let card = self.words.card.as_ref().map(|k| k.ticket).unwrap_or(0);
        if self.words_thread(move || Some(Answer::Did(card, did, f()))) {
            self.words.busy += 1;
        }
    }
    fn words_did(&mut self, c: &mut Ctx, card: u64, did: Did, r: Result<Vec<Word>, String>) {
        self.words.busy = self.words.busy.saturating_sub(1);
        let mut card = self.words.card.as_mut().filter(|k| k.ticket == card);
        let mut failed = None;
        match (did, r) {
            (Did::Save(lemma, lang), Ok(_)) => {
                util::log("my words: saved one");
                // its other forms, so they are underlined and bold too
                self.words_thread(move || {
                    let f = dict::forms(&cap_config().addons, &lemma, &lang);
                    if f.is_empty() {
                        return None;
                    }
                    if let Err(e) = words::set_forms(&lemma, &lang, f) {
                        util::log(&format!("my words: the forms weren't kept: {e}"));
                    }
                    Some(Answer::List)
                });
            }
            (Did::Save(..), Err(e)) => failed = Some(("words.couldntSave", e)),
            (Did::CardOut | Did::PaneOut, Err(e)) => failed = Some(("words.couldntChange", e)),
            (Did::CardOut, Ok(gone)) if card.is_some() => card.as_mut().unwrap().gone = gone,
            (Did::CardOut | Did::PaneOut, Ok(gone)) if !gone.is_empty() => self.words_offer_undo(c.ui, gone),
            // (not written: the words are still there to put back)
            (Did::CardBack(w), Err(e)) => {
                failed = Some(("words.couldntSave", e));
                match card {
                    Some(k) => k.gone = w,
                    None => self.words_offer_undo(c.ui, w),
                }
            }
            (Did::Undo(w), Err(e)) => {
                failed = Some(("words.couldntChange", e));
                self.words_offer_undo(c.ui, w);
            }
            _ => {}
        }
        if let Some((key, e)) = failed {
            c.ui.toast(&fvlang::tf(key, &[("e", &e)]), I_ERROR);
        }
        self.words_fill_card(c.ui);
        self.words_list_changed(c.ui);
    }

    fn words_mark(&mut self, ui: &mut Ui, hot: Option<(bool, u32, u32)>) {
        if self.words.hot == hot {
            return;
        }
        self.words.hot = hot;
        if let Some(n) = self.cap.node.filter(|&n| ui.alive(n)) {
            if let Kind::Subs { marks, .. } = &mut ui.nm(n).kind {
                marks.hot = hot;
            }
            ui.touch(n);
        }
    }

    // ------------------------------------------------------------------ pointing

    pub(super) fn over_subs(&self, ui: &Ui, x: f32, y: f32) -> bool {
        self.cap.node.is_some_and(|n| ui.alive(n) && ui.n(n).shown && ui.hit(x, y) == Some(n))
    }
    fn over_card(&self, ui: &Ui, x: f32, y: f32) -> bool {
        self.words.card.as_ref().is_some_and(|k| ui.alive(k.id) && ui.hit(x, y).is_some_and(|h| ui.inside(h, k.id)))
    }
    /// A press here is for a word, not for the picture.
    pub(super) fn words_takes(&self, ui: &Ui, x: f32, y: f32) -> bool {
        self.cap.node.is_some() && self.words_active() && self.over_subs(ui, x, y)
    }

    /// The word at a point: (in the English line, where it starts, its length). The nearest within 6 px counts, so
    /// the space between two words still belongs to one of them.
    fn word_at(&self, ui: &mut Ui, x: f32, y: f32) -> Option<(bool, u32, u32)> {
        let n = self.cap.node.filter(|&n| ui.alive(n))?;
        let r = ui.n(n).rect;
        let (dx, dy) = ui.n(n).layer.as_ref().map(|l| (l.dx.peek(), l.dy.peek())).unwrap_or((0.0, 0.0));
        let (x, y) = (x - dx, y - dy);
        let Kind::Subs { text, en, size, .. } = &ui.n(n).kind else { return None };
        let (text, en, size, t) = (text.clone(), en.clone(), *size, ui.theme.clone());
        let mut best: Option<(f32, (bool, u32, u32))> = None;
        for (english, lx, ly, l) in subs_lay(&mut ui.text, &t, &text, &en, size, r) {
            for f in words::words(if english { &en } else { &text }) {
                for (rx, ry, rw, rh) in crate::text::TextSys::range_rects(&l.layout.0, f.start, f.len) {
                    let (a, b) = (lx + rx, ly + ry);
                    if y < b - 2.0 || y > b + rh + 2.0 {
                        continue;
                    }
                    let d = (a - x).max(x - a - rw).max(0.0);
                    if d <= 6.0 && best.is_none_or(|b| d < b.0) {
                        best = Some((d, (english, f.start, f.len)));
                    }
                }
            }
        }
        best.map(|b| b.1)
    }

    /// Every pointer move and key (from `activity`).
    pub(super) fn words_move(&mut self, c: &mut Ctx) {
        if self.practice_open() {
            return;
        }
        let (x, y) = c.ui.mouse;
        // (Windows also sends a "move" when something appears under a pointer that lies still: that pauses nothing)
        let moved = self.words.last.is_some_and(|(a, b)| (a - x).abs() > 0.4 || (b - y).abs() > 0.4);
        self.words.last = Some((x, y));
        if self.words.pane.is_some() {
            self.words_pane_hot(c.ui);
        }
        if self.cap.node.is_none() || !self.words.over && self.words.card.is_none() && !(c.ui.mouse_in && self.words_active()) {
            return;
        }
        let on_subs = c.ui.mouse_in && c.ui.open_menu.is_none() && self.words_active() && self.over_subs(c.ui, x, y);
        if on_subs {
            if !moved && !self.words.over {
                return;
            }
            self.words_over_now(c, moved);
            if self.words.card.is_none() {
                let w = self.word_at(c.ui, x, y);
                self.words_mark(c.ui, w);
            }
        } else if c.ui.mouse_in && self.over_card(c.ui, x, y) {
            self.words.leave_at = None;
            self.words.sticky = false;
        } else if !self.words.sticky && self.words.leave_at.is_none() && (self.words.over || self.words.card.is_some()) {
            self.words.leave_at = Some(anim::now() + LEAVE);
        }
    }

    /// The pointer is on the subtitles; `pause`: the video waits, if that is on.
    fn words_over_now(&mut self, c: &mut Ctx, pause: bool) {
        self.words.leave_at = None;
        self.words.sticky = false;
        if !std::mem::replace(&mut self.words.over, true) {
            self.place_mid_play(c.ui);
        }
        if pause && self.words_pause() && self.words.paused.is_none() && self.vid.player.as_ref().is_some_and(|p| p.playing() && !p.ended()) {
            self.words_play_pause(c);
            self.words.paused = self.vid.file.clone();
        }
    }

    fn words_play_pause(&mut self, c: &mut Ctx) {
        self.words.toggling = true;
        self.toggle_play(c);
        self.words.toggling = false;
    }
    /// Play / pause by anyone else (a key, the button, the taskbar): this module no longer plays on by itself.
    pub(super) fn words_toggled(&mut self) {
        if !self.words.toggling {
            self.words.paused = None;
        }
    }

    pub(super) fn words_cursor(&self, ui: &Ui, x: f32, y: f32) -> u8 {
        if self.words.over && self.words.hot.is_some() && self.words_takes(ui, x, y) { 8 } else { 0 }
    }

    pub(super) fn words_due(&self) -> f64 {
        self.words.leave_at.unwrap_or(f64::INFINITY)
    }
    pub(super) fn words_timer(&mut self, c: &mut Ctx) {
        if !self.words.leave_at.is_some_and(|t| anim::now() >= t - 0.01) {
            return;
        }
        self.words.leave_at = None;
        let (x, y) = c.ui.mouse;
        if c.ui.open_menu.is_some() {
            self.words.leave_at = Some(anim::now() + LEAVE);
        } else if !(c.ui.mouse_in && (self.words_active() && self.over_subs(c.ui, x, y) || self.over_card(c.ui, x, y))) {
            self.words_leave(c, true);
        }
    }

    /// The grid opens over the subtitles: the video this module paused, for the grid to play on when it closes.
    pub(super) fn words_to_grid(&mut self, c: &mut Ctx) -> Option<PathBuf> {
        let f = self.words.paused.take().filter(|f| self.vid.file.as_ref() == Some(f));
        self.words_leave(c, false);
        f
    }

    /// Space: a word button clicked with the mouse keeps the focus but not the key (see Viewer::takes_key).
    pub(super) fn words_has(&self, ui: &Ui, id: Id) -> bool {
        self.words.card.as_ref().is_some_and(|k| ui.alive(k.id) && ui.inside(id, k.id)) || self.words.pane.as_ref().is_some_and(|p| ui.alive(p.pane) && ui.inside(id, p.pane))
    }

    /// Away from the subtitles: the card closes, the mark goes, and the video plays on if it waited for this.
    pub(super) fn words_leave(&mut self, c: &mut Ctx, play: bool) {
        self.words.leave_at = None;
        self.words.over = false;
        self.words.sticky = false;
        self.words_close_card(c.ui);
        self.words_mark(c.ui, None);
        if let Some(f) = self.words.paused.take() {
            let still = self.vid.file.as_ref() == Some(&f) && self.vid.player.as_ref().is_some_and(|p| !p.playing());
            if play && still && self.dialog.is_none() && self.settings_page.is_none() && !self.grid_open() {
                self.words_play_pause(c);
            }
        }
        // (they go where the bars let them now)
        if self.cap.node.is_some() {
            self.subs_draw(c.ui);
        }
        self.place_mid_play(c.ui);
    }

    /// Another file: nothing of the last one stays.
    pub(super) fn words_new_file(&mut self, ui: &mut Ui) {
        self.words.paused = None;
        self.words.leave_at = None;
        self.words.over = false;
        self.words.sticky = false;
        self.words.hot = None;
        self.words_close_card(ui);
    }

    // ------------------------------------------------------------------ a click

    /// A press on the picture's side of things; true = it was for the subtitles (they never play, pause or drag).
    pub(super) fn words_press(&mut self, c: &mut Ctx, x: f32, y: f32, clicks: u32) -> bool {
        if !self.words_takes(c.ui, x, y) {
            if self.words.card.is_some() {
                self.words_close_card(c.ui);
                self.words_mark(c.ui, None);
            }
            return false;
        }
        if clicks > 1 {
            return true;
        }
        if util::flag("--subplay-old") {
            self.words_release(c, x, y);
        } else {
            // (it opens on the release: a press may also be the start of a drag)
            self.subs_grab(c.ui, x, y, clicks, true);
        }
        true
    }
    /// The subtitles are being dragged: the card and the mark go, the video waits on.
    pub(super) fn words_put_away(&mut self, c: &mut Ctx) {
        self.words_close_card(c.ui);
        self.words_mark(c.ui, None);
    }
    /// The word that was clicked opens its card.
    pub(super) fn words_release(&mut self, c: &mut Ctx, x: f32, y: f32) {
        match self.word_at(c.ui, x, y).and_then(|w| self.words_pick(c.ui, w)) {
            Some(p) => {
                // (the line may have come up under a pointer that lay still: no move came before this click)
                self.words_over_now(c, true);
                self.words_open(c, p);
            }
            None => {
                self.words_close_card(c.ui);
                self.words_mark(c.ui, None);
            }
        }
    }

    /// The word at a place of the text drawn, with the subtitle it belongs to (several can be on at once).
    fn words_pick(&self, ui: &Ui, (english, start, len): (bool, u32, u32)) -> Option<Pick> {
        let node = self.cap.node.filter(|&n| ui.alive(n))?;
        let Kind::Subs { text, en, .. } = &ui.n(node).kind else { return None };
        let word = words::words(if english { en } else { text }).into_iter().find(|f| f.start == start && f.len == len)?.word.to_string();
        let cues = self.cap.track.as_ref()?.cues();
        let mut from = 0u32;
        for cue in self.cap.drawn.0.iter().filter_map(|&i| cues.get(i)) {
            let (t, o) = if english { (cue.en.as_deref().unwrap_or(""), Some(cue.text.as_str())) } else { (cue.text.as_str(), cue.en.as_deref()) };
            if t.is_empty() {
                continue;
            }
            let n16 = t.encode_utf16().count() as u32;
            if start < from + n16 {
                let n = words::words(t).iter().filter(|f| f.start + from < start).count();
                return Some(Pick { english, start, len, word, line: t.to_string(), other: o.filter(|s| !s.trim().is_empty()).map(str::to_string), n, at: cue.from, file: self.vid.file.clone()? });
            }
            from += n16 + 1;
        }
        None
    }

    fn words_to(&self, p: &Pick) -> &'static str {
        if words::is_cyrillic(&p.word) {
            if self.words_choice("learnTo", 1) == 1 { "nl" } else { "en" }
        } else if self.words_choice("learnEnTo", 1) == 1 {
            "nl"
        } else {
            "ru"
        }
    }

    fn words_open(&mut self, c: &mut Ctx, p: Pick) {
        self.words_mark(c.ui, Some((p.english, p.start, p.len)));
        if !cap_config().addons.installed(AddonId::Dictionary) {
            self.words_close_card(c.ui);
            self.words.wanted = Some(p);
            self.addon_offer(c, AddonId::Dictionary, super::capjob::Then::Word);
            return;
        }
        self.words.ticket += 1;
        let (ticket, to) = (self.words.ticket, self.words_to(&p));
        let tr = self.words_quick_line(&p, to);
        self.words_thread(move || {
            let a = dict::lookup(&cap_config().addons, &p.word, to, &p.line, Some(p.n), tr.as_deref());
            Some(Answer::Looked(ticket, tr.is_some(), a, p, to))
        });
    }

    /// The dictionary has arrived: the card of the word that asked for it, if its line is still up.
    pub(super) fn words_open_wanted(&mut self, c: &mut Ctx) {
        let Some(p) = self.words.wanted.take() else { return };
        let same = self.words_active() && self.words_pick(c.ui, (p.english, p.start, p.len)).is_some_and(|q| q == p);
        if same {
            self.words.over = true;
            self.words.sticky = true;
            self.words_open(c, p);
        } else {
            c.ui.toast(&fvlang::tf("addon.ready", &[("name", fvlang::t("cap.addon.dictionary"))]), I_DONE);
        }
    }

    /// The line in the card's language when it is known already (its other subtitle, or translated before).
    fn words_quick_line(&mut self, p: &Pick, to: &str) -> Option<String> {
        if lang_of(&p.line) == to {
            return None;
        }
        if let Some(o) = p.other.as_ref().filter(|o| lang_of(o) == to) {
            return Some(flat(o));
        }
        dict::cached(self.words_engine()?, to, &flat(&p.line))
    }
    fn words_engine(&self) -> Option<Engine> {
        match self.words_choice("lineEngine", 2) {
            0 => Some(Engine::Pc),
            1 => Some(Engine::Yandex),
            _ => None,
        }
    }

    /// What the card says under "This line", and the translator started when it is needed.
    fn words_line(&mut self, p: &Pick, to: &'static str, ticket: u64) -> Line {
        if lang_of(&p.line) == to {
            return Line::None;
        }
        if let Some(o) = p.other.as_ref().filter(|o| lang_of(o) == to) {
            return Line::Done(if p.english { "words.srcOriginal" } else { "words.srcEnglish" }, flat(o));
        }
        let Some(engine) = self.words_engine() else { return Line::None };
        let source = if engine == Engine::Yandex { "words.srcYandex" } else { "words.srcPc" };
        let text = flat(&p.line);
        if let Some(t) = dict::cached(engine, to, &text) {
            return Line::Done(source, t);
        }
        let from = lang_of(&p.line);
        match engine {
            Engine::Yandex => {
                let key = self.yandex_key();
                if key.is_empty() {
                    return Line::Bad(fvlang::t("words.needKey").into());
                }
                self.words_thread(move || Some(Answer::Line(ticket, dict::yandex(&text, from, to, &key))));
            }
            Engine::Pc => {
                let addons = cap_config().addons;
                if !addons.installed(AddonId::Translate) {
                    return Line::Bad(fvlang::t("words.needTranslator").into());
                }
                self.words_thread(move || {
                    let r = dict::on_this_pc(&addons, &text, to).map_err(|e| fvlang::tf("words.lineFailed", &[("why", fvlang::message(&e).trim_end_matches('.'))]));
                    Some(Answer::Line(ticket, r))
                });
            }
        }
        Line::Wait(source)
    }

    /// Answers from the threads.
    pub(super) fn words_msg(&mut self, c: &mut Ctx) {
        let list = std::mem::take(&mut *self.words.answers.lock().unwrap_or_else(|e| e.into_inner()));
        for a in list {
            match a {
                Answer::Looked(ticket, with, ans, p, to) => {
                    // (another word was clicked meanwhile, or the pointer went away, or another file came)
                    if ticket != self.words.ticket || !self.words_active() || self.vid.file.as_ref() != Some(&p.file) || !self.words.over {
                        continue;
                    }
                    let line = self.words_line(&p, to, ticket);
                    util::log(&format!("word card: {} ({to}), {} readings", p.word, ans.as_ref().map(|a| a.list("results").len() as i32).unwrap_or(-1)));
                    self.words_show_card(c.ui, ticket, ans, p, to, with, line);
                }
                Answer::Fits(ticket, Some(a)) => {
                    let Some(k) = self.words.card.as_mut().filter(|k| k.ticket == ticket) else { continue };
                    let new = fits_of(&a);
                    let mut changed = false;
                    if let Some(old) = &k.ans {
                        for (i, r) in old.list("results").iter().enumerate() {
                            let same = a.list("results").iter().position(|q| q.text("lemma") == r.text("lemma") && q.text("head") == r.text("head"));
                            if let Some(f) = same.and_then(|j| new.get(j).copied()).filter(|f| k.fits.get(i) != Some(f)) {
                                k.fits[i] = f;
                                changed = true;
                            }
                        }
                    }
                    if changed {
                        self.words_fill_card(c.ui);
                    }
                }
                Answer::Fits(_, None) => {}
                Answer::Line(ticket, r) => {
                    let Some(k) = self.words.card.as_mut().filter(|k| k.ticket == ticket) else { continue };
                    let source = if let Line::Wait(s) = k.line { s } else { "words.srcPc" };
                    let ok = r.as_ref().ok().cloned();
                    k.line = match r {
                        Ok(t) => Line::Done(source, t),
                        Err(e) => Line::Bad(e),
                    };
                    // the line is known now: which meaning fits it (asked again, once)
                    if let (Some(tr), false, true) = (ok, k.asked_with, k.ans.is_some()) {
                        k.asked_with = true;
                        let (p, to) = (k.pick.clone(), k.to);
                        self.words_thread(move || Some(Answer::Fits(ticket, dict::lookup(&cap_config().addons, &p.word, to, &p.line, Some(p.n), Some(&tr)))));
                    }
                    self.words_fill_card(c.ui);
                }
                Answer::Key(r) => {
                    self.words.key_busy = false;
                    self.words.key_note = match r {
                        Ok(t) => fvlang::tf("set.keyWorks", &[("tr", &t)]),
                        Err(e) => e,
                    };
                    if self.settings_page.is_some() {
                        self.rebuild_settings(c.ui);
                    }
                }
                Answer::List => {
                    // (it couldn't be read: again with a next line)
                    if words::version() == 0 {
                        self.words.asked_list = false;
                    }
                }
                Answer::Did(card, did, r) => self.words_did(c, card, did, r),
            }
        }
        self.words_list_changed(c.ui);
    }

    /// The list changed (here, in another window or in 1.34): the underlines, an open card's star and the pane.
    fn words_list_changed(&mut self, ui: &mut Ui) {
        if self.words.seen != words::version() && self.cap.node.is_some() {
            self.subs_draw(ui);
        }
        self.words_pane_follow(ui);
    }

    // ------------------------------------------------------------------ the card

    #[allow(clippy::too_many_arguments)]
    fn words_show_card(&mut self, ui: &mut Ui, ticket: u64, ans: Option<J>, pick: Pick, to: &'static str, with: bool, line: Line) {
        self.words_close_card(ui);
        let ans = ans.filter(|a| a.bool("ok"));
        let fits = ans.as_ref().map(fits_of).unwrap_or_default();
        let id = ui.add(ui.root, Kind::Panel { fill: Fill::Reading, radius: ui.theme.r_card, edge: true, shadow: true }, Style::col().abs(Align::Start, Align::End, 12.0, 0.0));
        ui.set_name(id, fvlang::t("words.card"), "");
        ui.make_layer(id, 24.0);
        let sc = ui.add(id, Kind::Scroll(crate::ui::Scroller::new()), Style::col().w(Size::Fill(1.0)).pad(SIDE, 12.0, SIDE, 14.0));
        self.words.card = Some(WordCard { id, sc, pick, to, ticket, ans, res: 0, fits, line, asked_with: with, forms: false, btns: Vec::new(), gone: Vec::new() });
        self.words_fill_card(ui);
        self.place_mid_play(ui);
        // it grows out of the subtitles, and goes back the same way
        let mo = ui.theme.motion.clone();
        let r = ui.n(id).rect;
        let l = ui.layer(id);
        l.origin = (r.w / 2.0, r.h);
        l.opacity.set(0.0);
        l.opacity.to_comp(1.0, mo.ms(mo.fast), Curve::Out3);
        if mo.moves() {
            l.dy.set(6.0);
            l.dy.to_comp(0.0, mo.ms(mo.fast), Curve::Out3);
            l.scale.set(0.98);
            l.scale.to_comp(1.0, mo.ms(mo.fast), Curve::Out3);
        }
    }

    fn words_close_card(&mut self, ui: &mut Ui) {
        self.words.ticket += 1; // (an answer still coming isn't wanted any more)
        let Some(k) = self.words.card.take() else { return };
        if !ui.alive(k.id) {
            return;
        }
        if !k.gone.is_empty() {
            self.words_offer_undo(ui, k.gone);
        }
        if ui.focus.is_some_and(|f| ui.inside(f, k.id)) {
            ui.set_focus(None);
        }
        let mo = ui.theme.motion.clone();
        let l = ui.layer(k.id);
        l.closing = true;
        l.opacity.to_comp(0.0, mo.ms(mo.fast), Curve::Out3);
        if mo.moves() {
            l.dy.to_comp(6.0, mo.ms(mo.fast), Curve::Out3);
            l.scale.to_comp(0.98, mo.ms(mo.fast), Curve::Out3);
        }
        ui.a11y_dirty = true;
        self.place_mid_play(ui);
    }

    /// The card's contents (again after a change), and its size and place.
    fn words_fill_card(&mut self, ui: &mut Ui) {
        let key = self.keyt("words");
        let Some(k) = self.words.card.as_mut().filter(|k| ui.alive(k.id)) else { return };
        let focused = ui.focus.and_then(|f| k.btns.iter().find(|b| b.0 == f)).map(|b| b.1);
        let sc = k.sc;
        for ch in ui.n(sc).children.clone() {
            ui.remove(ch);
        }
        k.btns.clear();
        let none = J::Null;
        let results = k.ans.as_ref().map(|a| a.list("results")).unwrap_or(&[]);
        let r = results.get(k.res).unwrap_or(&none);
        let found = !results.is_empty();
        let clicked = k.ans.as_ref().and_then(|a| a.text("shown")).unwrap_or_else(|| k.pick.word.clone());
        let lemma = r.text("lemma").unwrap_or_else(|| clicked.clone());
        let base = r.text("w").unwrap_or_else(|| lemma.clone());
        let lang = k.ans.as_ref().and_then(|a| a.text("lang")).unwrap_or_else(|| lang_of(&k.pick.word).into());
        let small = |t: String| Run::new(t).size(12.0).second();

        // the word, and Save beside it
        let head = ui.add(sc, Kind::Spacer, Style::row().w(Size::Fill(1.0)).align(Align::Start).pad(0.0, 0.0, IN, 0.0));
        let mut paras = vec![Para { runs: vec![Run::new(base.clone())], size: 22.0, title: true, ..Default::default() }];
        if found && words::key(&base) != words::key(&clicked) {
            paras.push(para(vec![Run::new(fvlang::tf("words.inLine", &[("word", &clicked)])).second()], 12.0, 0.0));
        }
        rich(ui, head, Rich { paras, ..Default::default() });
        if found {
            let on = words::is_saved(&lemma, &lang);
            let key = if key.is_empty() { key } else { format!(" ({key})") };
            let tip = if on { fvlang::tf("words.savedTip", &[("key", &key)]) } else { fvlang::t("words.saveTip").into() };
            let b = button(ui, head, fvlang::t(if on { "words.saved" } else { "words.save" }), Some(if on { I_STAR_ON } else { I_STAR }), fvlang::t(if on { "words.savedName" } else { "words.saveName" }), &tip, Size::Auto);
            k.btns.push((b, Do::Save));
        } else {
            let t = match &k.ans {
                None => "words.noAnswer",
                Some(a) if a.bool("maybeName") => "words.maybeName",
                _ => "words.notFound",
            };
            rich(ui, sc, Rich { paras: vec![para(vec![Run::new(fvlang::t(t)).second()], 14.0, 6.0)], ..Default::default() });
        }

        // what kind of word it is, and what it is in this line
        let mut paras = Vec::new();
        if let Some(h) = r.text("head") {
            let mut t = gram(&h);
            if k.ans.as_ref().is_some_and(|a| a.bool("guess")) {
                t = format!("{t} \u{B7} {}", fvlang::t("words.bestGuess"));
            }
            paras.push(para(vec![Run::new(t).second()], 13.0, 4.0));
        }
        let here = r.strings("here");
        if !here.is_empty() {
            let sure = r.get("hereSure").is_none_or(|_| r.bool("hereSure"));
            let mut runs = vec![Run::new(format!("{} ", fvlang::t(if sure { "words.here" } else { "words.hereProbably" }))).bold(), Run::new(here.iter().map(|h| gram(h)).collect::<Vec<_>>().join("; "))];
            if let Some(w) = r.text("hereWhy") {
                runs.push(small(format!("  ({})", gram(&w))));
            }
            paras.push(para(runs, 13.0, 8.0));
        }
        if !paras.is_empty() {
            rich(ui, sc, Rich { paras, ..Default::default() });
        }
        let other = r.strings("hereOther");
        if !other.is_empty() {
            let row = ui.add(sc, Kind::Spacer, Style::row().w(Size::Fill(1.0)).pad(0.0, 2.0, 0.0, 0.0));
            let label = fvlang::tf("words.otherForms", &[("n", &other.len().to_string())]);
            let b = button(ui, row, &label, Some(if k.forms { '\u{E70E}' } else { '\u{E70D}' }), fvlang::t(if k.forms { "words.hideForms" } else { "words.showForms" }), "", Size::Auto);
            k.btns.push((b, Do::Forms));
            if k.forms {
                rich(ui, sc, Rich { paras: other.iter().map(|h| para(vec![Run::new(gram(h)).second()], 13.0, 2.0)).collect(), ..Default::default() });
            }
        }
        let aspect = r.text("aspect").map(|a| gram(&a)).unwrap_or_default();
        let partner = match (r.text("pair"), r.text("pairText")) {
            (Some(p), Some(t)) => fvlang::tf("words.partner", &[("pair", &p), ("kind", &gram(&t))]),
            (Some(p), None) => fvlang::tf("words.partnerPlain", &[("pair", &p)]),
            _ => String::new(),
        };
        let note = format!("{aspect} {partner}").trim().to_string();
        if !note.is_empty() {
            rich(ui, sc, Rich { paras: vec![para(vec![Run::new(note).second()], 12.0, 6.0)], ..Default::default() });
        }

        // meanings: numbered, the one that fits this line marked
        let ms = r.list("meanings");
        let many = ms.len().min(6) > 1;
        let fit = k.fits.get(k.res).copied().flatten().filter(|_| many);
        for (i, m) in ms.iter().take(6).enumerate() {
            let mut runs = vec![Run::new(m.text("text").unwrap_or_default())];
            if let Some(n) = m.text("note") {
                runs.push(small(format!("  ({n})")));
            }
            let s = ui.add(sc, Kind::Spacer, Style::col().w(Size::Fill(1.0)).pad(0.0, if i == 0 { 10.0 } else { 4.0 }, 0.0, 0.0));
            let p = Para { runs, size: 14.0, num: if many { format!("{}.", i + 1) } else { String::new() }, ..Default::default() };
            let id = rich(ui, s, Rich { paras: vec![p], bar: fit == Some(i), ..Default::default() });
            if fit == Some(i) {
                ui.set_name(id, fvlang::t("words.fits"), fvlang::t("words.fits"));
            }
        }
        if !ms.is_empty() && r.text("meaningsLang").is_some_and(|l| l == "en") && k.to != "en" {
            rich(ui, sc, Rich { paras: vec![para(vec![Run::new(fvlang::t(if k.to == "nl" { "words.noDutch" } else { "words.noRussian" })).second()], 12.0, 4.0)], ..Default::default() });
        }

        // examples
        let ex = r.list("examples");
        if !ex.is_empty() {
            line_break(ui, sc);
            let mut paras = vec![para(vec![Run::new(fvlang::t("words.examples")).bold().second()], 12.0, 0.0)];
            for (i, e) in ex.iter().take(3).enumerate() {
                paras.push(para(vec![Run::new(e.text("text").unwrap_or_default())], 13.0, if i == 0 { 4.0 } else { 8.0 }));
                if let Some(t) = e.text("tr") {
                    paras.push(para(vec![Run::new(t).second()], 12.0, 1.0));
                }
            }
            rich(ui, sc, Rich { paras, ..Default::default() });
        }

        // the whole line
        let title = |src: Option<&str>| {
            let mut runs = vec![Run::new(fvlang::t("words.thisLine")).bold().second()];
            if let Some(s) = src {
                runs.push(Run::new(format!(" \u{B7} {}", fvlang::t(s))).second());
            }
            para(runs, 12.0, 0.0)
        };
        let line = match &k.line {
            Line::None => None,
            Line::Wait(s) => Some(vec![title(Some(s)), para(vec![Run::new(fvlang::t("words.translating")).second()], 13.0, 4.0)]),
            Line::Done(s, t) => Some(vec![title(Some(s)), para(vec![Run::new(t.clone())], 13.0, 4.0)]),
            Line::Bad(e) => Some(vec![title(None), para(vec![Run::new(e.clone()).second()], 13.0, 4.0)]),
        };
        if let Some(paras) = line {
            line_break(ui, sc);
            rich(ui, sc, Rich { paras, ..Default::default() });
        }

        // the same spelling as another word
        if results.len() > 1 {
            line_break(ui, sc);
            rich(ui, sc, Rich { paras: vec![para(vec![Run::new(fvlang::t("words.couldBe")).bold().second()], 12.0, 0.0)], ..Default::default() });
            for (i, q) in results.iter().enumerate().filter(|(i, _)| *i != k.res) {
                let w = q.text("w").or(q.text("lemma")).unwrap_or_default();
                let about: Vec<String> = [q.text("head").map(|h| gram(&h)), q.list("meanings").first().and_then(|m| m.text("text"))].into_iter().flatten().collect();
                let p = para(vec![Run::new(w.clone()).bold(), Run::new(format!("  {}", about.join(" \u{B7} "))).second()], 13.0, 0.0);
                let b = rich(ui, sc, Rich { paras: vec![p], press: true, pad: [IN, 7.0, IN, 7.0], bar: false });
                ui.set_name(b, &fvlang::tf("words.showInstead", &[("word", &w)]), "");
                k.btns.push((b, Do::Instead(i)));
            }
        }
        let back = focused.and_then(|d| k.btns.iter().find(|b| b.1 == d)).map(|b| b.0);
        if let Some(b) = back {
            ui.set_focus(Some(b));
        }
        self.words_place_card(ui);
    }

    /// Above the subtitles, centred on its word, inside the window; it scrolls when there isn't room for all of it.
    pub(super) fn words_place_card(&mut self, ui: &mut Ui) {
        let Some(k) = self.words.card.as_ref().filter(|k| ui.alive(k.id)) else { return };
        let Some(node) = self.cap.node.filter(|&n| ui.alive(n)) else { return };
        if ui.layout_dirty {
            ui.layout();
        }
        let (id, sc, p) = (k.id, k.sc, k.pick.clone());
        let r = ui.n(node).rect;
        // (bars built anew for another window size would stand over it; the overlay with its menus and tooltips stays
        // above it)
        let (root, over) = (ui.root, ui.overlay);
        if util::flag("--card-over-old") {
            let kids = &mut ui.nm(root).children;
            kids.retain(|&k| k != id);
            kids.push(id);
        } else if !ui.n(root).children.windows(2).any(|w| w == [id, over]) {
            let kids = &mut ui.nm(root).children;
            kids.retain(|&k| k != id);
            let at = kids.iter().position(|&k| k == over).unwrap_or(kids.len());
            kids.insert(at, id);
        }
        let mut mid = r.cx();
        if let Kind::Subs { text, en, size, .. } = &ui.n(node).kind {
            let (text, en, size, t) = (text.clone(), en.clone(), *size, ui.theme.clone());
            for (english, lx, _, l) in subs_lay(&mut ui.text, &t, &text, &en, size, r) {
                if english == p.english {
                    if let Some(q) = crate::text::TextSys::range_rects(&l.layout.0, p.start, p.len).first() {
                        mid = lx + q.0 + q.2 / 2.0;
                    }
                }
            }
        }
        let right = ui.w - self.subed_inset();
        let w = (right - 24.0).clamp(160.0, 360.0).floor();
        let room = (r.y - 8.0 - 12.0).max(120.0).floor();
        ui.nm(id).style.w = Size::Px(w);
        ui.nm(id).style.h = Size::Auto;
        ui.nm(sc).style.h = Size::Auto;
        let h = ui.measure(id, w, f32::INFINITY).1.ceil();
        if h > room {
            ui.nm(id).style.h = Size::Px(room);
            ui.nm(sc).style.h = Size::Fill(1.0);
        }
        let x = (mid - w / 2.0).min(right - 12.0 - w).max(12.0).round();
        // (never off the top of a very small window: then over the subtitles)
        let up = (ui.h - r.y + 8.0).min(ui.h - 12.0 - h.min(room)).max(8.0).round();
        if let Some(a) = ui.nm(id).style.abs.as_mut() {
            (a.x, a.x2, a.y, a.y2) = (x, x, up, up);
        }
        ui.structure_changed();
        ui.layout();
        ui.touch(id);
    }

    fn words_save(&mut self, c: &mut Ctx) {
        if self.words.busy > 0 {
            return; // (the click before is still being written)
        }
        let Some(k) = self.words.card.as_ref() else { return };
        let Some(a) = k.ans.as_ref() else { return };
        let Some(r) = a.list("results").get(k.res) else { return };
        let Some(lemma) = r.text("lemma") else { return };
        let lang = a.text("lang").unwrap_or_else(|| lang_of(&k.pick.word).into());
        if words::is_saved(&lemma, &lang) {
            self.words_change(Did::CardOut, move || words::remove(&lemma, &lang));
        } else if k.gone.iter().any(|w| w.is(&words::key(&lemma), &lang)) {
            let gone = std::mem::take(&mut self.words.card.as_mut().unwrap().gone);
            self.words_change(Did::CardBack(gone.clone()), move || words::put_back(&gone).map(|_| Vec::new()));
        } else {
            // ("glas; glas": two meanings with one translation)
            let mut meaning: Vec<String> = Vec::new();
            for m in r.list("meanings").iter().take(3).filter_map(|m| m.text("text")) {
                if !meaning.contains(&m) {
                    meaning.push(m);
                }
            }
            let w = Word {
                word: Some(a.text("shown").unwrap_or_else(|| k.pick.word.clone())),
                lemma: lemma.clone(),
                shown: Some(r.text("w").unwrap_or_else(|| lemma.clone())),
                lang: lang.clone(),
                kind: r.text("head"),
                meaning: Some(meaning.join("; ")),
                meaning_lang: r.text("meaningsLang"),
                line: Some(k.pick.line.clone()),
                line_tr: if let Line::Done(_, t) = &k.line { Some(t.clone()) } else { None },
                file: Some(k.pick.file.display().to_string()),
                at: k.pick.at,
                added: util::stamp(),
                forms: Vec::new(),
            };
            self.words_change(Did::Save(lemma, lang), move || words::add(w).map(|_| Vec::new()));
        }
    }

    fn words_take_out(&mut self, lemma: &str, lang: &str) {
        let (lemma, lang) = (lemma.to_string(), lang.to_string());
        self.words_change(Did::PaneOut, move || words::remove(&lemma, &lang));
    }
    fn words_offer_undo(&mut self, ui: &mut Ui, gone: Vec<Word>) {
        // (a plain label can't draw the stress mark where it belongs)
        let name = gone[0].name().replace('\u{301}', "");
        // (one after another: Undo brings back all that went while its card is up, not only the last)
        let up = self.ed.card.as_ref().is_some_and(|k| k.btns.iter().any(|b| b.1 == CardAct::UndoWord));
        if !up && self.words.undo_due.is_none() {
            self.words.undo.clear();
        }
        self.words.undo.retain(|w| !gone.iter().any(|g| g.lemma == w.lemma && g.lang == w.lang));
        self.words.undo.extend(gone);
        // (a job has the card, with its Cancel button: Undo comes when that is done: second code review, E2)
        if self.card_busy() {
            self.words.undo_due = Some((anim::now() + 1.0, anim::now() + 180.0));
            return;
        }
        self.words.undo_due = None;
        self.card_show(ui, &fvlang::tf("words.tookOut", &[("word", &name)]), None, &[(fvlang::t("edit.undo"), CardAct::UndoWord)], anim::now() + 6.0);
    }
    pub(super) fn words_undo_due(&self) -> Option<f64> {
        self.words.undo_due.map(|d| d.0)
    }
    /// Undo waits for a job's card to go (three minutes at most).
    pub(super) fn words_undo_late(&mut self, c: &mut Ctx) {
        let Some((_, end)) = self.words.undo_due.filter(|d| anim::now() >= d.0 - 0.01) else { return };
        if anim::now() > end || self.words.undo.is_empty() {
            self.words.undo_due = None;
            self.words.undo.clear();
        } else if self.card_busy() || self.ed.card.is_some() {
            self.words.undo_due = Some((anim::now() + 1.0, end));
        } else {
            let gone = std::mem::take(&mut self.words.undo);
            self.words_offer_undo(c.ui, gone);
        }
    }
    pub(super) fn words_undo(&mut self, c: &mut Ctx) {
        self.card_close(c.ui);
        let gone = std::mem::take(&mut self.words.undo);
        self.words_change(Did::Undo(gone.clone()), move || words::put_back(&gone).map(|_| Vec::new()));
    }

    // ------------------------------------------------------------------ My words (the pane)

    pub(super) fn words_inset(&self) -> f32 {
        self.words.pane.as_ref().map(|p| p.width + EDGE + 6.0).unwrap_or(0.0)
    }

    /// W / the menu / Settings: open (or close) My words.
    pub(super) fn words_toggle(&mut self, c: &mut Ctx) {
        if self.words.pane.is_some() {
            return self.words_close_pane(c);
        }
        // (1.34: trimming, cropping, arranging the bars and the mini player have the window to themselves)
        if self.vid.mini || self.ed.trim.is_some() || self.ed.crop.is_some() || self.editing() || self.dialog.is_some() {
            return;
        }
        self.words_leave(c, true);
        if self.grid_open() {
            self.act(c, A::Grid);
        }
        if self.settings_page.is_some() {
            self.set.back_to_mini = false;
            self.close_settings(c.ui);
        }
        if self.fullscreen {
            self.act(c, A::Full);
        }
        self.subed_close(c, true);
        if self.info_open {
            self.toggle_info(c.ui, false);
        }
        // (the first time here and now, a small file; later changes come in by themselves)
        if words::version() == 0 {
            words::load();
        }
        self.words_sync();
        let ui = &mut *c.ui;
        let width = Self::subed_width(ui);
        let pane = ui.add(ui.root, Kind::Panel { fill: Fill::Pane, radius: ui.theme.r_card, edge: true, shadow: true }, Style::col().w(Size::Px(width)).pad(SIDE, 12.0, SIDE, 12.0).abs(Align::End, Align::Start, EDGE, TOP));
        ui.set_name(pane, fvlang::t("words.title"), "");
        ui.make_layer(pane, 32.0);
        let head = ui.add(pane, Kind::Spacer, Style::row().w(Size::Fill(1.0)).gap(2.0).align(Align::Center).pad(IN, 0.0, 8.0, 0.0));
        ui.add(head, Kind::Label { text: fvlang::t("words.title").into(), role: TextRole::Subtitle, wrap: true }, Style::leaf().w(Size::Fill(1.0)));
        let export = button(ui, head, "", Some(I_EXPORT), fvlang::t("words.export"), fvlang::t("words.export"), Size::Px(36.0));
        let close = button(ui, head, "", Some(I_CLOSE), fvlang::t("btn.closeEsc"), fvlang::t("btn.closeEsc"), Size::Px(36.0));
        let holder = ui.add(pane, Kind::Spacer, Style::col().w(Size::Fill(1.0)).pad(IN, 2.0, IN, 8.0));
        let count = ui.add(holder, Kind::Label { text: String::new(), role: TextRole::Secondary, wrap: true }, Style::leaf().w(Size::Fill(1.0)));
        let slot = ui.add(holder, Kind::Spacer, Style::row().pad(0.0, 8.0, 0.0, 0.0));
        let practice = ui.add(slot, Kind::Button { label: fvlang::t("practice.title").into(), icon: None, look: BtnLook::Standard, toggle: None, on: Anim::new(0.0) }, Style::leaf().h(Size::Px(32.0)));
        ui.set_name(practice, fvlang::t("practice.title"), "");
        let sc = ui.add(pane, Kind::Scroll(crate::ui::Scroller::new()), Style::col().w(Size::Fill(1.0)).gap(2.0));
        self.words.pane = Some(WordsPane { pane, sc, count, practice, export, close, width, version: u64::MAX, list: Vec::new(), rows: Vec::new() });
        let rp = self.vid.resume_pop.take();
        Self::pop_close(c.ui, rp);
        self.words_pane_follow(c.ui);
        self.words_pane_slide(c.ui, true);
        self.dock_stage(c.ui);
        self.place_mid_play(c.ui);
        self.fit_placed(c.ui);
        self.words_pane_fit(c.ui);
        self.subs_draw(c.ui);
        self.sync_video_ui(c.ui);
        util::log(&format!("my words open: {} words", self.words.pane.as_ref().map(|p| p.list.len()).unwrap_or(0)));
    }

    pub(super) fn words_close_pane(&mut self, c: &mut Ctx) {
        let Some(p) = self.words.pane.take() else { return };
        let mo = c.ui.theme.motion.clone();
        if c.ui.alive(p.pane) {
            if c.ui.focus.is_some_and(|f| c.ui.inside(f, p.pane)) {
                c.ui.set_focus(None);
            }
            // back out the way it came in
            let l = c.ui.layer(p.pane);
            l.closing = true;
            l.opacity.to_comp(0.0, mo.ms(mo.normal), Curve::Out3);
            l.dx.to_comp(p.width + EDGE, if mo.moves() { mo.normal } else { 0.0 }, Curve::Out3);
        }
        let to = if self.info_open { Self::arrow_shift(c.ui.w) } else { 0.0 };
        self.words_arrow(c.ui, to);
        self.dock_stage(c.ui);
        self.place_mid_play(c.ui);
        self.fit_placed(c.ui);
        self.subs_draw(c.ui);
        self.sync_video_ui(c.ui);
        util::log("my words closed");
    }

    fn words_arrow(&self, ui: &mut Ui, to: f32) {
        if let Some(a) = self.ch.next_arrow.filter(|&a| ui.alive(a)) {
            let mo = ui.theme.motion.clone();
            ui.layer(a).dx.to_comp(to, if mo.moves() { mo.normal } else { 0.0 }, Curve::Out3);
        }
    }

    fn words_pane_slide(&mut self, ui: &mut Ui, open: bool) {
        let Some(p) = self.words.pane.as_ref() else { return };
        let (pane, w) = (p.pane, p.width);
        let mo = ui.theme.motion.clone();
        if open {
            let l = ui.layer(pane);
            l.opacity.set(0.0);
            l.dx.set(w + EDGE);
            l.opacity.to_comp(1.0, mo.ms(mo.normal), Curve::Out3);
            l.dx.to_comp(0.0, if mo.moves() { mo.slow } else { 0.0 }, Curve::Out3);
        }
        self.words_arrow(ui, -(w + EDGE));
    }

    /// The pane's list follows My words (a word saved, taken out, a change by 1.34).
    fn words_pane_follow(&mut self, ui: &mut Ui) {
        let Some(p) = self.words.pane.as_mut().filter(|p| ui.alive(p.pane)) else { return };
        let v = words::version();
        if p.version == v {
            return;
        }
        p.version = v;
        // the row the keyboard was on (its place in the list)
        let at = ui.focus.and_then(|f| p.rows.iter().position(|r| ui.inside(f, r.row)));
        let had = p.rows.len();
        for r in p.rows.drain(..) {
            ui.remove(r.row);
        }
        p.list = words::list();
        p.list.reverse();
        let n = p.list.len();
        let text = if n == 0 { fvlang::t("words.none").to_string() } else { fvlang::tf("words.hint", &[("count", &fvlang::tn("words.count", n as i64, &[]))]) };
        ui.set_text(p.count, &text);
        ui.show(p.export, n > 0);
        ui.show(p.practice, p.list.iter().any(|w| w.lang == "ru"));
        self.words_pane_more(ui, had.max(PORTION));
        if let (Some(i), Some(p)) = (at, self.words.pane.as_ref()) {
            let f = p.rows.get(i.min(p.rows.len().saturating_sub(1))).map(|r| r.press).unwrap_or(p.close);
            ui.set_focus(Some(f));
        }
        self.words_pane_fit(ui);
    }

    /// More rows at the end of the list.
    fn words_pane_more(&mut self, ui: &mut Ui, n: usize) {
        let Some(p) = self.words.pane.as_mut() else { return };
        for w in p.list.iter().skip(p.rows.len()).take(n) {
            let meaning = w.meaning.as_deref().unwrap_or("");
            let mut paras = vec![para(vec![Run::new(w.name()).bold(), Run::new(format!("  {meaning}")).second()], 14.0, 0.0)];
            let line: Vec<Run> = words::line_pieces(w).into_iter().map(|(t, hit)| if hit { Run::new(t).bold() } else { Run::new(t) }).collect();
            if !line.is_empty() {
                paras.push(Para { runs: line, size: 12.0, gap: 2.0, lines: 2, ..Default::default() });
            }
            paras.push(Para { runs: vec![Run::new(format!("{} \u{B7} {}", words::video_name(w), clock_text(w.at))).second()], size: 12.0, gap: 2.0, lines: 1, ..Default::default() });
            let row = ui.add(p.sc, Kind::Spacer, Style::row().w(Size::Fill(1.0)).align(Align::Start));
            let press = rich(ui, row, Rich { paras, press: true, pad: [IN, 8.0, 6.0, 8.0], bar: false });
            ui.set_name(press, &fvlang::tf("words.rowName", &[("word", w.name()), ("meaning", meaning)]), "");
            let slot = ui.add(row, Kind::Spacer, Style::col().w(Size::Px(42.0)).align(Align::Start).pad(2.0, 4.0, 8.0, 0.0));
            let del = button(ui, slot, "", Some(I_DELETE), fvlang::t("words.takeOut"), fvlang::t("words.takeOut"), Size::Px(32.0));
            ui.show(del, false);
            p.rows.push(PaneRow { row, press, del });
        }
    }

    /// A row's bin shows while the row is pointed at or has the keyboard.
    fn words_pane_hot(&mut self, ui: &mut Ui) {
        let Some(p) = self.words.pane.as_ref().filter(|p| ui.alive(p.pane)) else { return };
        let (x, y) = ui.mouse;
        let view = ui.n(p.sc).rect;
        for r in &p.rows {
            let rr = ui.n(r.row).rect;
            let on = ui.mouse_in && view.contains(x, y) && rr.contains(x, y) || ui.focus_visible && ui.focus.is_some_and(|f| ui.inside(f, r.row));
            if ui.n(r.del).shown != on {
                ui.show(r.del, on);
            }
        }
    }

    /// The pane's height: as tall as its words need, at most from under the top bar to 12 above the video bar.
    pub(super) fn words_pane_fit(&mut self, ui: &mut Ui) {
        let room = self.pane_room(ui);
        let w = Self::subed_width(ui);
        let Some(p) = self.words.pane.as_mut().filter(|p| ui.alive(p.pane)) else { return };
        let changed = (w - p.width).abs() > 0.5;
        if changed {
            p.width = w;
        }
        let (pane, sc) = (p.pane, p.sc);
        let was = ui.n(pane).style.clone();
        ui.nm(pane).style.w = Size::Px(w);
        ui.nm(pane).style.h = Size::Auto;
        ui.nm(sc).style.h = Size::Auto;
        let h = ui.measure(pane, w, f32::INFINITY).1;
        if h > room {
            ui.nm(pane).style.h = Size::Px(room);
            ui.nm(sc).style.h = Size::Fill(1.0);
        }
        if was.h != ui.n(pane).style.h || was.w != ui.n(pane).style.w {
            ui.layout_dirty = true;
            ui.changed(pane);
        }
        if changed {
            self.words_arrow(ui, -(w + EDGE));
            self.dock_stage(ui);
        }
    }

    /// Every frame: things that can't be beside the pane close it, more rows come as it is scrolled, a card whose
    /// place is gone closes.
    pub(super) fn words_tick(&mut self, c: &mut Ctx) {
        if self.words.card.is_some() && !self.words_active() {
            self.words_leave(c, true);
        }
        let Some(p) = self.words.pane.as_ref() else { return };
        let away = self.fullscreen || self.vid.mini || self.settings_page.is_some() || self.grid_open() || self.ed.trim.is_some() || self.ed.crop.is_some() || self.editing() || self.sub_ed.is_some() || self.info_open || !c.ui.alive(p.pane);
        if away {
            return self.words_close_pane(c);
        }
        let (sc, rows, all) = (p.sc, p.rows.len(), p.list.len());
        if rows < all {
            if let Kind::Scroll(s) = &c.ui.n(sc).kind {
                if s.offset.target() + 600.0 > s.max {
                    self.words_pane_more(c.ui, PORTION);
                    self.words_pane_fit(c.ui);
                }
            }
        }
        if p_version(self) != words::version() {
            self.words_pane_follow(c.ui);
        }
        self.words_pane_hot(c.ui);
    }

    // ------------------------------------------------------------------ a word's moment again

    fn words_play(&mut self, c: &mut Ctx, w: &Word) {
        let Some(f) = w.file.as_ref().map(PathBuf::from) else { return };
        let at = (w.at - 0.4).max(0.0);
        if self.vid.player.is_some() && self.vid.file.as_deref().is_some_and(|v| super::editor::same_file(v, &f)) {
            self.words.paused = None;
            self.ab_leave_outside(c.ui, at);
            if let Some(p) = &self.vid.player {
                p.seek(at);
                p.set_playing(true);
            }
            self.video_update(c.ui, true);
            self.sync_video_ui(c.ui);
            return;
        }
        if !f.is_file() {
            c.ui.toast(&fvlang::tf("words.videoGone", &[("name", &files::name(&f))]), I_ERROR);
            return;
        }
        let f = files::own_path(&f);
        self.words.jump = Some((f.clone(), at));
        self.open(c, &f);
    }
    /// The place a video opened for a word starts at (it plays from there, without the "Resumed at" card).
    pub(super) fn words_jump(&mut self, p: &Path) -> Option<f64> {
        self.words.jump.take().filter(|(f, _)| f == p).map(|(_, t)| t)
    }

    // ------------------------------------------------------------------ Anki

    fn words_export(&mut self, c: &mut Ctx) {
        words::load();
        let list = words::list();
        if list.is_empty() {
            c.ui.toast(fvlang::t("words.nothingToExport"), I_INFO);
            return;
        }
        let name = format!("{}.txt", fvlang::t("words.fileName"));
        let Some(f) = shell::save_dialog(HWND(self.hwnd as _), &shell::documents(), &name, "txt", "Anki text file") else { return };
        match std::fs::write(&f, words::anki_text(&list, &clock_text)) {
            Ok(()) => {
                util::log(&format!("my words: exported {} to {}", list.len(), f.display()));
                c.ui.toast(&fvlang::tn("words.exported", list.len() as i64, &[("file", &files::name(&f))]), I_DONE);
            }
            Err(e) => c.ui.toast(&fvlang::tf("words.couldntExport", &[("e", &e.to_string())]), I_ERROR),
        }
    }

    // ------------------------------------------------------------------ events and keys

    pub(super) fn words_event(&mut self, c: &mut Ctx, ev: &Ev) -> bool {
        let Ev::Click(id) = ev else { return false };
        if let Some(d) = self.words.card.as_ref().and_then(|k| k.btns.iter().find(|b| b.0 == *id)).map(|b| b.1) {
            match d {
                Do::Save => self.words_save(c),
                Do::Forms => {
                    let k = self.words.card.as_mut().unwrap();
                    k.forms = !k.forms;
                    self.words_fill_card(c.ui);
                }
                Do::Instead(i) => {
                    let k = self.words.card.as_mut().unwrap();
                    k.res = i;
                    k.forms = false;
                    if let Kind::Scroll(s) = &mut c.ui.nm(k.sc).kind {
                        s.offset.set(0.0);
                    }
                    self.words_fill_card(c.ui);
                }
            }
            return true;
        }
        let Some(p) = self.words.pane.as_ref() else { return false };
        if *id == p.close {
            self.words_close_pane(c);
        } else if *id == p.export {
            self.words_export(c);
        } else if *id == p.practice {
            self.words_leave(c, true);
            self.open_practice(c);
        } else if let Some(i) = p.rows.iter().position(|r| r.press == *id) {
            let w = p.list[i].clone();
            self.words_play(c, &w);
        } else if let Some(i) = p.rows.iter().position(|r| r.del == *id) {
            let w = p.list[i].clone();
            self.words_take_out(&w.lemma, &w.lang);
            self.words_list_changed(c.ui);
        } else {
            return false;
        }
        true
    }

    /// Esc: the card first, then My words. Delete on a row of the list takes that word out.
    pub(super) fn words_key(&mut self, c: &mut Ctx, vk: u16) -> bool {
        let k = VIRTUAL_KEY(vk);
        if self.words.card.is_none() && self.words.pane.is_none() || self.settings_page.is_some() || c.ui.focus.is_some_and(|f| matches!(c.ui.n(f).kind, Kind::TextBox(_))) {
            return false;
        }
        if k == VK_ESCAPE {
            if self.words.card.is_some() {
                self.words_close_card(c.ui);
                self.words_mark(c.ui, None);
            } else {
                self.words_close_pane(c);
            }
            return true;
        }
        if k == VK_DELETE {
            // (held down it took out the next word, and the next: second code review, Q8)
            if crate::window::KEY_HELD.get() && !util::flag("--hold-delete-old") {
                return true;
            }
            let row = self.words.pane.as_ref().and_then(|p| c.ui.focus.and_then(|f| p.rows.iter().position(|r| c.ui.inside(f, r.row))).map(|i| p.list[i].clone()));
            if let Some(w) = row {
                self.words_take_out(&w.lemma, &w.lang);
                self.words_list_changed(c.ui);
                return true;
            }
        }
        false
    }

    // ------------------------------------------------------------------ Settings

    /// "Check" on the Yandex key's row: one word is sent.
    pub(super) fn words_check_key(&mut self, c: &mut Ctx) {
        let key = self.yandex_key();
        if key.is_empty() || self.words.key_busy {
            return;
        }
        self.words.key_busy = true;
        self.words.key_note = fvlang::t("set.keyChecking").into();
        self.rebuild_settings(c.ui);
        dict::forget_line(Engine::Yandex, "en", "привет");
        self.words_thread(move || Some(Answer::Key(dict::yandex("привет", "ru", "en", &key))));
    }

    /// A setting of Learning words changed.
    pub(super) fn words_setting(&mut self, c: &mut Ctx) {
        self.words.seen = u64::MAX;
        self.words_ready();
        if !self.words_on() || !self.words_pause() {
            self.words_leave(c, true);
        }
    }
}

fn p_version(v: &Viewer) -> u64 {
    v.words.pane.as_ref().map(|p| p.version).unwrap_or(0)
}

/// ru or en, by its letters (1.34's rule).
fn lang_of(s: &str) -> &'static str {
    if words::is_cyrillic(s) { "ru" } else { "en" }
}

/// Which meaning of each reading fits the line (its number in `meanings`; the card shows the first six).
fn fits_of(a: &J) -> Vec<Option<usize>> {
    a.list("results").iter().map(|r| r.num("fits").filter(|f| (0.0..6.0).contains(f)).map(|f| f as usize)).collect()
}

// ------------------------------------------------------------------ tests
impl Viewer {
    /// (the card's words, its rect).
    pub fn t_word_card(&self, ui: &Ui) -> Option<(String, crate::util::Rect)> {
        let k = self.words.card.as_ref().filter(|k| ui.alive(k.id))?;
        let mut out = String::new();
        let mut todo = vec![k.sc];
        while let Some(n) = todo.pop() {
            match &ui.n(n).kind {
                Kind::Rich(r) => out.push_str(&(r.words() + if r.bar { " <fits>" } else { "" } + "\n")),
                Kind::Button { label, .. } => out.push_str(&format!("[{label}]\n")),
                _ => {}
            }
            todo.extend(ui.n(n).children.iter().rev());
        }
        Some((out, ui.n(k.id).rect))
    }
    /// The words drawn, with where each is in the window: (in the English line, word, its middle).
    /// The open card's box.
    pub fn t_words_card(&self, ui: &Ui) -> crate::util::Rect {
        self.words.card.as_ref().filter(|k| ui.alive(k.id)).map(|k| ui.n(k.id).rect).unwrap_or(crate::util::Rect::new(0.0, 0.0, 0.0, 0.0))
    }
    /// Pointed at (`click`: and clicked), and it stays so: in a hidden test Windows says at once that the pointer left.
    pub fn t_words_on(&mut self, c: &mut Ctx, word: &str, click: bool) -> bool {
        let Some((x, y)) = self.t_words_places(c.ui).into_iter().find(|p| p.1 == word).map(|p| (p.2, p.3)) else { return false };
        self.words_over_now(c, true);
        if click {
            self.words_release(c, x, y);
        } else {
            let w = self.word_at(c.ui, x, y);
            self.words_mark(c.ui, w);
        }
        self.words.sticky = true;
        self.words.over
    }
    pub fn t_words_places(&self, ui: &mut Ui) -> Vec<(bool, String, f32, f32)> {
        let Some(n) = self.cap.node.filter(|&n| ui.alive(n) && ui.n(n).shown) else { return Vec::new() };
        let r = ui.n(n).rect;
        let Kind::Subs { text, en, size, .. } = &ui.n(n).kind else { return Vec::new() };
        let (text, en, size, t) = (text.clone(), en.clone(), *size, ui.theme.clone());
        let mut out = Vec::new();
        for (english, lx, ly, l) in subs_lay(&mut ui.text, &t, &text, &en, size, r) {
            for f in words::words(if english { &en } else { &text }) {
                if let Some(q) = crate::text::TextSys::range_rects(&l.layout.0, f.start, f.len).first() {
                    out.push((english, f.word.to_string(), lx + q.0 + q.2 / 2.0, ly + q.1 + q.3 / 2.0));
                }
            }
        }
        out
    }
    pub fn t_word_marks(&self, ui: &Ui) -> SubMarks {
        match self.cap.node.filter(|&n| ui.alive(n)).map(|n| &ui.n(n).kind) {
            Some(Kind::Subs { marks, .. }) => marks.clone(),
            _ => SubMarks::default(),
        }
    }
    pub fn t_word_press(&mut self, c: &mut Ctx, x: f32, y: f32) -> bool {
        // (a whole click: the card opens on the release)
        let taken = self.takes_press(c.ui, x, y) && self.drag_begin(c, x, y, 1);
        self.subs_drop(c, x, y);
        taken
    }
    pub fn t_word_move(&mut self, c: &mut Ctx, x: f32, y: f32) {
        c.ui.mouse_move(x, y);
        self.words_move(c);
    }
    pub fn t_word_paused(&self) -> bool {
        self.words.paused.is_some()
    }
    /// Clicks a button of the card: "save", "forms", or a number (Could also be).
    pub fn t_word_do(&mut self, c: &mut Ctx, what: &str) -> bool {
        let want = match what {
            "save" => Do::Save,
            "forms" => Do::Forms,
            n => Do::Instead(n.parse().unwrap_or(0)),
        };
        let id = self.words.card.as_ref().and_then(|k| k.btns.iter().find(|b| b.1 == want)).map(|b| b.0);
        let r = id.is_some_and(|id| self.words_event(c, &Ev::Click(id)));
        self.t_words_settle(c);
        r
    }
    /// My words: (its rect, the count's words, the rows' words, words in all).
    pub fn t_words_pane(&self, ui: &Ui) -> Option<(crate::util::Rect, String, Vec<String>, usize)> {
        let p = self.words.pane.as_ref()?;
        let rows = p.rows.iter().map(|r| if let Kind::Rich(k) = &ui.n(r.press).kind { k.words() } else { String::new() }).collect();
        let count = if let Kind::Label { text, .. } = &ui.n(p.count).kind { text.clone() } else { String::new() };
        Some((ui.n(p.pane).rect, count, rows, p.list.len()))
    }
    /// Clicks in the pane: "play" / "del" (row), "export", "close".
    pub fn t_words_pane_do(&mut self, c: &mut Ctx, what: &str, row: usize) -> bool {
        let id = self.words.pane.as_ref().and_then(|p| match what {
            "play" => p.rows.get(row).map(|r| r.press),
            "del" => p.rows.get(row).map(|r| r.del),
            "export" => Some(p.export),
            _ => Some(p.close),
        });
        let r = id.is_some_and(|id| self.words_event(c, &Ev::Click(id)));
        self.t_words_settle(c);
        r
    }
    pub fn t_words_row_at(&self, ui: &Ui, row: usize) -> Option<(crate::util::Rect, Id, bool)> {
        let r = self.words.pane.as_ref()?.rows.get(row)?;
        Some((ui.n(r.row).rect, r.press, ui.n(r.del).shown))
    }
    pub fn t_word_undo(&mut self, c: &mut Ctx) {
        self.words_undo(c);
        self.t_words_settle(c);
    }
    pub fn t_words_sync(&mut self) {
        self.words_sync();
    }
    pub fn t_player_file(&self) -> Option<PathBuf> {
        self.vid.file.clone()
    }
    /// Settings > Videos and songs, scrolled to a heading.
    pub fn t_settings_open_at(&mut self, c: &mut Ctx, key: &str) {
        if self.settings_page.is_none() {
            self.open_settings(c.ui);
            self.t_settings_go(c, 4);
            return;
        }
        let Some(sc) = self.settings_scroll.filter(|&s| c.ui.alive(s)) else { return };
        let want = fvlang::t(key);
        let mut todo = c.ui.n(sc).children.clone();
        while let Some(n) = todo.pop() {
            if matches!(&c.ui.n(n).kind, Kind::Label { text, .. } if text == want) {
                let y = c.ui.n(n).rect.y - c.ui.n(sc).rect.y;
                return self.t_settings_scroll(c, y - 12.0);
            }
            todo.extend(c.ui.n(n).children.iter());
        }
    }
    pub fn t_line_set(&mut self, k: &str, v: &str) {
        self.s.set_line(k, v);
    }
    pub fn t_line_get(&self, k: &str) -> String {
        self.s.line(k).unwrap_or("").to_string()
    }
    /// Waits until the changes of the list are written.
    pub fn t_words_settle(&mut self, c: &mut Ctx) {
        for _ in 0..1000 {
            if self.words.busy == 0 {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
            self.words_msg(c);
        }
    }
    /// A press on a word with no move before it.
    pub fn t_word_press_still(&mut self, c: &mut Ctx, x: f32, y: f32) {
        self.words.over = false;
        self.words_press(c, x, y, 1);
        self.subs_drop(c, x, y);
    }
    pub fn t_word_btn(&self, what: &str) -> Option<Id> {
        let want = if what == "save" { Do::Save } else { Do::Forms };
        self.words.card.as_ref().and_then(|k| k.btns.iter().find(|b| b.1 == want)).map(|b| b.0)
    }
    /// Undo without waiting for the disk.
    pub fn t_word_undo_now(&mut self, c: &mut Ctx) {
        self.words_undo(c);
    }
    pub fn t_addons(&self) -> fvcaptions::Addons {
        cap_config().addons
    }
}
