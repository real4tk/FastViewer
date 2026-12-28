// Practice (built ahead in FastViewer2-practice, 21 Dec 2026): the words saved while watching come back as cards.
// The scene where the word was saved plays, and one of two things is asked (`Ask`, the lib says which): what the word
// marked in the Russian line means, or, once that was known on several days, which word is blanked out of it, with the
// English line there and the scene silent until the answer (else one only has to hear it). One thinks of it or picks it
// from four, then sees the word with its stress, what it means and the English line. What comes back when, the cards
// and the progress file are the lib's (fvpractice); this file is the screen.
//
// The scene has a player of its own: the file on screen, its place ("Continue where you left off"), the recent files
// and the folder are not touched. The word list is only read. Every answer is saved at once, so stopping (Esc, the
// back button, closing the window) needs no question.
use super::*;
use crate::player::{Player, WM_APP_VIDEO};
use crate::sound::Wish;
use crate::util::Rect;
use fvpractice::card::BLANK;
use fvpractice::{Ask, Card, Clock, Grade, How, Pick, Progress, Prompt, SavedWord, Session, card, moved, session, words};

/// WM_APP_VIDEO's wparam when a card's video has been looked up.
pub(super) const MSG_FOUND: usize = 40;
const I_BACK: char = '\u{E72B}';
const I_AGAIN: char = '\u{E72C}';
const I_UNDO: char = '\u{E7A7}';
/// The card's column (DIPs).
const CARD_W: f32 = 660.0;
/// "Slower": the scene at this speed, its voices as high as they are.
const SLOWER: f64 = 0.75;
/// The scene's bar: its height, and its distance from the picture's edges.
const BAR_H: f32 = 40.0;
const BAR_GAP: f32 = 8.0;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Do {
    Stop,
    Show,
    Mode,
    Choose(usize),
    Missed,
    Knew,
    Next,
    Guessed,
    Again,
    Play,
    Mute,
    Slower,
    Undo,
    More,
    Anyway,
    Retry,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Step {
    Ask,
    /// The answer shows; the choice that was picked (None = thought of).
    Answer(Option<usize>),
    End,
    NoWords,
    Nothing,
    CantRead,
}

/// Where a card's video is now, and what its subtitles say there.
#[derive(Clone, Debug, Default)]
struct Found {
    path: Option<PathBuf>,
    /// The line's end by the subtitles, and its English.
    end: Option<f64>,
    en: String,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Scene {
    /// Being looked up (the drive may be asleep): its place is kept free.
    Wait,
    On,
    /// The sentence alone: false = the video is gone, true = it can't be played.
    Off(bool),
    /// Nothing to say about it (a word saved without a video).
    None,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Shape {
    /// The scene above the card.
    Tall,
    /// Beside it: a wide window that is not high.
    Side,
}

/// What the scene's bar has room for.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Fit {
    w: f32,
    btn: f32,
    /// The speaker (not while the scene is silent for its gap card); the slider beside it.
    sound: bool,
    volume: bool,
    /// "Slower" by its name (else as "0.75x").
    label: bool,
}

/// The scene's own controls, on the picture while the mouse is there.
struct Bar {
    id: Id,
    fit: Fit,
    play: Id,
    seek: Id,
    speaker: Option<Id>,
    volume: Option<Id>,
    slower: Id,
}

pub(super) struct Practice {
    page: Id,
    /// The scene's picture, its "Play again" (a layer over it).
    stage: Option<Id>,
    again: Option<Id>,
    /// The size of "Play again".
    pill: (f32, f32),
    bar: Option<Bar>,
    /// The bar shows (or fades in); and until when it does without the mouse (a volume key was pressed).
    bar_on: bool,
    bar_until: f64,
    /// The mouse has left the window.
    away: bool,
    /// The time bar is being dragged; whether the scene played before that.
    scrub: Option<bool>,
    /// The card's part of the page: nothing of the scene's may reach it.
    area: Option<Id>,
    /// The sentence that is asked about (tests: is it in view?).
    sentence: Option<Id>,
    /// "Slower" is on; Even out volume's gain for the scene's file.
    slower: bool,
    level: f32,
    btns: Vec<(Id, Do)>,
    words: Vec<SavedWord>,
    prog: Option<Progress>,
    ses: Option<Session>,
    /// The session before "More words", while its last answer can still be taken back.
    old: Option<Session>,
    step: Step,
    /// Four choices instead of thinking of it.
    pick: bool,
    choices: Vec<String>,
    right: usize,
    scene: Scene,
    found: Found,
    /// Which lookup is the newest (an older one's answer is dropped), and where the answer lands.
    want: u32,
    got: Arc<Mutex<Option<(u32, Found)>>>,
    /// The last answer given with a number key.
    graded_at: f64,
    player: Option<Player>,
    /// The file the player has, and the piece it plays.
    file: PathBuf,
    part: (f64, f64),
    shape: Shape,
    save_failed: bool,
    /// Everything of the viewer that was showing, hidden while practising.
    hidden: Vec<Id>,
    /// The video that was playing plays on afterwards; one just about to start starts then.
    resume: Option<PathBuf>,
    due: bool,
}

/// The word list (1.34's, only read) and the progress file next to it. `--words <file>`, `--practice <file>`: tests.
fn files_of() -> (PathBuf, PathBuf) {
    let dir = settings::path().parent().map(|d| d.to_path_buf()).unwrap_or_default();
    (util::arg("--words").map(PathBuf::from).unwrap_or_else(|| dir.join("words.jsonl")), util::arg("--practice").map(PathBuf::from).unwrap_or_else(|| dir.join("practice.jsonl")))
}

/// Tests: days added to the clock.
static AHEAD: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(0);

fn clock() -> Clock {
    let t = std::time::SystemTime::now() + std::time::Duration::from_secs(AHEAD.load(std::sync::atomic::Ordering::Relaxed) as u64 * 86400);
    let now = t.duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    match fvlang::fmt::Civil::local(t) {
        Some(l) => Clock::local(now, l.y as i64, l.m as i64, l.d as i64, l.h as i64, l.mi as i64),
        None => Clock { now, utc_offset: 0 },
    }
}

/// Off the UI thread: the card's video (or the file it was renamed to: only one whose subtitles say the same line
/// there), and that line's end and English.
fn look_up(card: &Card) -> Found {
    let store = super::captions::cap_config().store;
    let cue = |video: &Path| -> Option<(f64, String, String)> {
        let cues = match fvcaptions::find_subtitles(&store, video, None) {
            Some((_, cues)) => cues,
            // (the video's own subtitles: the track that says the line at that moment)
            None => {
                let has = |v: &[fvcaptions::Cue]| v.iter().any(|c| (c.from - card.at).abs() < 1.5 && moved::same_line(&c.text, &card.line));
                let never = std::sync::atomic::AtomicBool::new(false);
                fvcaptions::inside::look(video).tracks.iter().find_map(|t| {
                    let mut part = None;
                    let all = fvcaptions::inside::read_track(video, t.id, card.at, &never, &mut |v| {
                        if has(v) {
                            part = Some(v.to_vec());
                        }
                        part.is_none()
                    });
                    part.or(all).filter(|v| has(v))
                })?
            }
        };
        let c = cues.iter().filter(|c| (c.from - card.at).abs() < 1.5).min_by(|a, b| {
            let k = |c: &fvcaptions::Cue| (!moved::same_line(&c.text, &card.line), ((c.from - card.at).abs() * 1000.0) as i64);
            k(a).cmp(&k(b))
        })?;
        let mut en = c.en.clone().unwrap_or_default();
        if en.is_empty() {
            // "Dexter.en.srt" beside "Dexter.srt": what it says during this line
            let f = video.with_extension("en.srt");
            if let Ok(l) = fvcaptions::subs::load(&f) {
                let t: Vec<&str> = l.cues.iter().filter(|e| e.from.max(c.from) + 0.2 < e.to.min(c.to) || (e.from + e.to) / 2.0 > c.from && (e.from + e.to) / 2.0 < c.to).map(|e| e.text.as_str()).collect();
                en = t.join("\n");
            }
        }
        Some((c.to, c.text.clone(), en))
    };
    if card.file.is_empty() {
        return Found::default();
    }
    let f = Path::new(&card.file);
    if f.is_file() {
        // (another video under the same name: its line there is not this word's: second code review, F5)
        let c = cue(f).filter(|c| card.line.is_empty() || moved::same_line(&c.1, &card.line));
        return Found { path: Some(f.to_path_buf()), end: c.as_ref().map(|c| c.0), en: c.map(|c| c.2).unwrap_or_default() };
    }
    for (p, same) in moved::candidates(f) {
        match cue(&p) {
            Some((to, text, en)) if card.line.is_empty() || moved::same_line(&text, &card.line) => return Found { path: Some(p), end: Some(to), en },
            // the same name without subtitles: it is that file; another name must prove itself
            None if same => return Found { path: Some(p), ..Default::default() },
            _ => {}
        }
    }
    Found::default()
}

/// fvdict's "verb, imperfective" in the app's language, part by part.
fn kind_text(k: &str) -> String {
    k.split(", ").map(|p| fvlang::tr_from(&["practice.kind."], p)).collect::<Vec<_>>().join(", ")
}

fn when_text(days: i64) -> String {
    match days {
        0 => fvlang::t("practice.back").into(),
        1 => fvlang::t("practice.backTomorrow").into(),
        n => fvlang::tn("practice.backDays", n, &[]),
    }
}

impl Practice {
    /// The sound's device is gone: the scene stops too (true = it did).
    pub(super) fn unplugged(&self) -> bool {
        let Some(p) = self.player.as_ref().filter(|p| p.sound_gone()) else { return false };
        p.set_playing(false);
        true
    }
    /// The scene plays right now (the screen stays on).
    pub(super) fn plays(&self) -> bool {
        self.player.as_ref().is_some_and(|p| p.playing() && !p.ended())
    }
}

impl Viewer {
    pub(super) fn practice_open(&self) -> bool {
        self.prac.is_some()
    }

    /// Opens practice. The one entry point: a button, a menu line or a key calls this.
    pub(super) fn open_practice(&mut self, c: &mut Ctx) {
        if self.prac.is_some() || self.vid.mini || self.editing() || self.trimming() || self.ed.crop.is_some() || self.dialog.is_some() || c.ui.modal.is_some() {
            return;
        }
        if self.grid_open() {
            self.close_grid(c);
        }
        if self.settings_page.is_some() {
            self.close_settings(c.ui);
        }
        self.subed_close(c, true);
        if self.slide.is_some() {
            self.toggle_slideshow(c);
        }
        let mut resume = None;
        if self.vid.player.as_ref().is_some_and(|p| p.playing()) {
            self.toggle_play(c);
            resume = self.vid.file.clone();
        }
        let due = self.vid.due.take().is_some();
        self.pops_close(c.ui);
        self.toggle_info(c.ui, false);
        self.prac = Some(Practice {
            page: 0,
            stage: None,
            again: None,
            pill: (0.0, 0.0),
            bar: None,
            bar_on: false,
            bar_until: 0.0,
            away: false,
            scrub: None,
            area: None,
            sentence: None,
            slower: false,
            level: 1.0,
            btns: Vec::new(),
            words: Vec::new(),
            prog: None,
            ses: None,
            old: None,
            step: Step::Nothing,
            pick: false,
            choices: Vec::new(),
            right: 0,
            scene: Scene::None,
            found: Found::default(),
            want: 0,
            got: Arc::new(Mutex::new(None)),
            graded_at: -9.0,
            player: None,
            file: PathBuf::new(),
            part: (0.0, 0.0),
            shape: Shape::Tall,
            save_failed: false,
            hidden: Vec::new(),
            resume,
            due,
        });
        c.ui.video_live = None;
        c.ui.toasts_low = true;
        self.prac_read(c);
    }

    /// Reads the words and the progress, and starts with what is due.
    fn prac_read(&mut self, c: &mut Ctx) {
        let (wf, pf) = files_of();
        let Some(p) = self.prac.as_mut() else { return };
        let (w, g) = (words::read(&wf, "ru"), Progress::open(&pf));
        util::log(&format!("practice: {} words, progress {}", w.as_ref().map(|w| w.len().to_string()).unwrap_or_else(|e| format!("can't be read ({e})")), g.as_ref().map(|_| "read".to_string()).unwrap_or_else(|e| format!("can't be read ({e})"))));
        match (w, g) {
            (Ok(w), Ok(g)) => {
                p.words = w;
                p.pick = g.pick();
                p.slower = g.slower();
                p.prog = Some(g);
                self.prac_start(c, Pick::Due);
            }
            _ => {
                p.step = Step::CantRead;
                self.prac_build(c);
            }
        }
    }

    fn prac_start(&mut self, c: &mut Ctx, pick: Pick) {
        let Some(p) = self.prac.as_mut() else { return };
        let Some(prog) = p.prog.as_mut() else { return };
        // (what another window answered meanwhile counts)
        let _ = prog.refresh();
        let s = Session::plan(&p.words, prog, clock(), pick, session::SIZE);
        p.save_failed = false;
        if s.card().is_none() {
            p.step = if session::next_in(&p.words, prog, clock()).is_none() { Step::NoWords } else { Step::Nothing };
            p.ses = None;
            self.prac_build(c);
            return;
        }
        p.ses = Some(s);
        self.prac_card(c);
    }

    /// The session's next card (or its end) comes on screen, and its scene is looked up.
    fn prac_card(&mut self, c: &mut Ctx) {
        let h = self.hwnd;
        let Some(p) = self.prac.as_mut() else { return };
        let card = p.ses.as_ref().and_then(|s| s.card()).cloned();
        p.want += 1;
        p.found = Found::default();
        if let Some(pl) = &p.player {
            pl.set_playing(false);
        }
        let Some(card) = card else {
            p.step = Step::End;
            p.scene = Scene::None;
            self.prac_player_away(c);
            self.prac_build(c);
            return;
        };
        p.step = Step::Ask;
        let (ch, right) = p.ses.as_ref().and_then(|s| s.choices()).unwrap_or_default();
        (p.choices, p.right) = (ch, right);
        p.scene = if card.file.is_empty() { Scene::None } else { Scene::Wait };
        if card.file.is_empty() {
            self.prac_player_away(c);
        } else {
            let (got, n) = (p.got.clone(), p.want);
            let _ = std::thread::Builder::new().name("practice".into()).spawn(move || {
                let f = look_up(&card);
                {
                    // (a slower answer for the card before never takes the place of this one's: F8)
                    let mut g = got.lock().unwrap();
                    if g.as_ref().is_none_or(|g| g.0 <= n) {
                        *g = Some((n, f));
                    }
                }
                unsafe {
                    let _ = PostMessageW(Some(HWND(h as _)), WM_APP_VIDEO, WPARAM(MSG_FOUND), LPARAM(0));
                }
            });
        }
        self.prac_build(c);
    }

    fn prac_player_away(&mut self, c: &mut Ctx) {
        if let Some(pl) = self.prac.as_mut().and_then(|p| p.player.take()) {
            pl.retire();
        }
        c.ui.video_live = None;
        c.ui.base_dirty = true;
    }

    /// The card's video was looked up: its scene plays, or the sentence stands alone.
    fn prac_found(&mut self, c: &mut Ctx) {
        let h = self.hwnd;
        let Some(p) = self.prac.as_mut() else { return };
        let Some((n, f)) = p.got.lock().unwrap().take() else { return };
        let Some(card) = p.ses.as_ref().and_then(|s| s.card()).cloned().filter(|_| n == p.want) else { return };
        util::log(&format!("practice: scene {:?} at {:.2}, line ends {:?}, English {}", f.path.as_ref().map(|p| files::name(p)), card.at, f.end, if f.en.is_empty() { "no" } else { "yes" }));
        p.found = f;
        let Some(path) = p.found.path.clone() else {
            p.scene = Scene::Off(false);
            self.prac_player_away(c);
            self.prac_build(c);
            return;
        };
        p.part = card::scene(card.at, p.found.end, &card.line);
        p.scene = Scene::On;
        p.scrub = None;
        p.level = crate::loudness::known(&path).map(|m| crate::loudness::gain_of(&m)).unwrap_or(1.0);
        if self.s.even_volume && crate::loudness::known(&path).is_none() {
            // (measured in the background, like a video that is opened: message 5 says when)
            crate::loudness::want(&path, move || unsafe {
                let _ = PostMessageW(Some(HWND(h as _)), WM_APP_VIDEO, WPARAM(5), LPARAM(0));
            });
        }
        let (keep_pitch, gain, speed) = self.prac_sound();
        let p = self.prac.as_mut().unwrap();
        let again = p.player.as_ref().is_some_and(|pl| pl.error().is_none()) && p.file == path;
        if again {
            // the same episode: its player jumps
            let pl = p.player.as_ref().unwrap();
            pl.set_sound(keep_pitch, gain);
            pl.set_speed(speed);
            pl.seek(p.part.0);
            pl.set_playing(true);
        } else {
            self.prac_player_away(c);
            let p = self.prac.as_mut().unwrap();
            let pl = Player::open(&path, h, p.part.0, true, speed, false, Some(Wish { playing: false, speed, keep_pitch, gain, looping: None, tracks: None }));
            c.ui.video_live = Some(pl.sh.clone());
            p.player = Some(pl);
            p.file = path;
        }
        // (the answer may be on screen already: its English line may have come with the lookup)
        self.prac_build(c);
    }

    /// How the scene sounds: same pitch (always when slower), the app's own volume, the speed.
    fn prac_sound(&self) -> (bool, f32, f64) {
        let (slower, level) = self.prac.as_ref().map(|p| (p.slower, p.level)).unwrap_or((false, 1.0));
        let held = self.prac.as_ref().is_some_and(|p| p.held());
        let gain = if held || self.s.muted { 0.0 } else { self.s.volume * if self.s.even_volume { level.max(0.01) } else { 1.0 } };
        (slower || self.s.keep_pitch, gain, if slower { SLOWER } else { 1.0 })
    }
    fn prac_sound_now(&self) {
        let (keep_pitch, gain, speed) = self.prac_sound();
        if let Some(pl) = self.prac.as_ref().and_then(|p| p.player.as_ref()) {
            pl.set_sound(keep_pitch, gain);
            pl.set_speed(speed);
        }
    }

    /// (Nothing while the scene is silent for its gap card: there is no volume to hear then.)
    /// Changes the app's volume the way its own bar does (what a slider drag, the wheel and a step up mean for 100%
    /// and for "muted", the number over the speaker): the scene's bar stands in for it meanwhile.
    fn prac_volume(&mut self, c: &mut Ctx, change: impl FnOnce(&mut Self, &mut Ctx)) {
        let Some((id, speaker, slider)) = self.prac.as_ref().filter(|p| p.scene == Scene::On).and_then(|p| p.bar.as_ref()).and_then(|b| Some((b.id, b.speaker?, b.volume))) else { return };
        let real = (self.ch.vbar.replace(id), self.ch.vvol.replace(speaker), std::mem::replace(&mut self.ch.vvol_slider, slider), std::mem::replace(&mut self.bars_shown, true));
        // (the pill of the viewer's own speaker is another one)
        change(self, c);
        (self.ch.vbar, self.ch.vvol, self.ch.vvol_slider, self.bars_shown) = real;
        for sl in [slider, self.ch.vvol_slider].into_iter().flatten() {
            if c.ui.alive(sl) && !matches!(c.ui.n(sl).kind, Kind::Slider { drag: true, .. }) {
                c.ui.set_value(sl, self.s.volume * 100.0, true);
            }
        }
        self.sync_video_ui(c.ui);
        self.prac_sound_now();
        self.prac_tick(c);
    }

    /// The wheel over the scene (or its buttons): the volume, 5 a notch, past 100 without a stop. The volume slider
    /// takes the wheel itself, 10 a notch.
    pub(super) fn prac_wheel(&mut self, c: &mut Ctx, notches: f32) {
        let (x, y) = c.ui.mouse;
        if self.prac.as_ref().is_some_and(|p| p.scene == Scene::On && p.over(c.ui, x, y)) {
            self.prac_volume(c, |v, c| v.set_volume(c, v.s.volume + 0.05 * notches, false));
        }
    }

    /// The mouse moved (`true`), or left the window.
    pub(super) fn prac_pointer(&mut self, c: &mut Ctx, here: bool) {
        if let Some(p) = self.prac.as_mut() {
            p.away = !here;
            self.prac_tick(c);
        }
    }

    /// The scene is playing (media keys and a headset's button mean the scene while practising).
    pub(super) fn prac_playing(&self) -> bool {
        self.prac.as_ref().and_then(|p| p.player.as_ref()).is_some_and(|p| p.playing() && !p.ended())
    }

    /// Pause, or play on; from the start when the scene is over.
    pub(super) fn prac_play(&mut self, c: &mut Ctx) {
        let Some(p) = self.prac.as_ref().filter(|p| p.scene == Scene::On) else { return };
        match p.player.as_ref().filter(|_| !p.over_already()) {
            Some(pl) => {
                pl.set_playing(!pl.playing());
                self.prac_tick(c);
            }
            None => self.prac_again(c),
        }
    }

    fn prac_slower(&mut self, c: &mut Ctx) {
        let Some(p) = self.prac.as_mut().filter(|p| p.scene == Scene::On) else { return };
        p.slower = !p.slower;
        let on = p.slower;
        if let Some(Err(e)) = p.prog.as_mut().map(|g| g.set_slower(on)) {
            util::log(&format!("practice: \"Slower\" can't be saved: {e}"));
        }
        if let Some(b) = p.bar.as_ref().map(|b| b.slower) {
            let mo = c.ui.theme.motion.clone();
            if let Kind::Button { toggle, on: a, .. } = &mut c.ui.nm(b).kind {
                // (a click has turned it already)
                if *toggle != Some(on) {
                    *toggle = Some(on);
                    a.to(if on { 1.0 } else { 0.0 }, mo.ms(mo.fast), Curve::Out3);
                }
            }
            c.ui.changed(b);
        }
        // (by its key: the bar shows what it did)
        p.bar_until = anim::clock() + 1.5;
        self.prac_sound_now();
        self.prac_tick(c);
    }

    fn prac_again(&mut self, c: &mut Ctx) {
        let (keep_pitch, gain, speed) = self.prac_sound();
        let Some(p) = self.prac.as_mut() else { return };
        if p.scene != Scene::On {
            return;
        }
        p.scrub = None;
        if let Some(pl) = &p.player {
            pl.set_sound(keep_pitch, gain);
            pl.set_speed(speed);
            pl.seek(p.part.0);
            pl.set_playing(true);
        } else {
            // (the graphics card was lost: the scene gets a new player)
            *p.got.lock().unwrap() = Some((p.want, p.found.clone()));
            self.prac_found(c);
        }
        self.prac_tick(c);
    }

    /// The answer comes on screen. A gap card's scene plays again with its sound: now the word can be heard.
    fn prac_answer(&mut self, c: &mut Ctx, picked: Option<usize>) {
        let Some(p) = self.prac.as_mut() else { return };
        let silent = p.held();
        p.step = Step::Answer(picked);
        self.prac_build(c);
        if silent {
            self.prac_again(c);
        }
    }

    /// The answer to the card is final: saved, and the next card comes.
    fn prac_grade(&mut self, c: &mut Ctx, g: Grade, how: How) {
        self.prac_save(g, how);
        self.prac_card(c);
    }

    /// The last answer is taken back: its card is on screen again with its answer showing, to be answered anew.
    fn prac_undo(&mut self, c: &mut Ctx) {
        let Some(p) = self.prac.as_mut().filter(|p| p.can_undo().is_some()) else { return };
        if let Some(old) = p.old.take() {
            p.ses = Some(old);
        }
        let (Some(s), Some(pr)) = (p.ses.as_mut(), p.prog.as_mut()) else { return };
        let r = s.undo(pr);
        if let Err(e) = &r {
            util::log(&format!("practice: taking the answer back can't be saved: {e}"));
        }
        p.save_failed = r.is_err();
        self.prac_card(c);
        if let Some(p) = self.prac.as_mut().filter(|p| p.step == Step::Ask) {
            p.step = Step::Answer(None);
            self.prac_build(c);
        }
    }
    fn prac_save(&mut self, g: Grade, how: How) {
        let Some(p) = self.prac.as_mut() else { return };
        if let (Some(s), Some(pr)) = (p.ses.as_mut(), p.prog.as_mut()) {
            let r = s.answer(pr, g, how, clock());
            if let Err(e) = &r {
                util::log(&format!("practice: the answer can't be saved: {e}"));
            }
            p.save_failed = r.is_err();
            // ("Undo" is for "Knew it" and "Didn't know it"; a word that was picked has its answer from the choice)
            if how == How::Picked {
                s.no_undo();
            }
            p.old = None;
        }
    }

    /// Stops practising: back to the file on screen, as it was.
    pub(super) fn close_practice(&mut self, c: &mut Ctx) {
        // a word picked from four has its answer already: it counts, also without "Next"
        if let Some(Practice { step: Step::Answer(Some(i)), right, .. }) = &self.prac {
            let g = if i == right { Grade::Knew } else { Grade::Missed };
            self.prac_save(g, How::Picked);
        }
        self.prac_player_away(c);
        let Some(p) = self.prac.take() else { return };
        if c.ui.alive(p.page) {
            c.ui.remove(p.page);
        }
        c.ui.marks.clear();
        self.pops_close(c.ui);
        c.ui.wheel_skip = self.ch.vseek;
        c.ui.stage = Some(self.stage);
        for id in p.hidden {
            if c.ui.alive(id) {
                c.ui.show(id, true);
            }
        }
        if self.vid.file.as_ref().is_some_and(|f| files::media_of(f) == Some(Media::Video)) {
            c.ui.video_live = self.vid.player.as_ref().map(|p| p.sh.clone());
        }
        c.ui.toasts_low = false;
        c.ui.set_focus(None);
        self.sync_hidden(c.ui);
        self.apply_width(c.ui);
        self.subs_draw(c.ui);
        if p.due {
            self.vid.due = Some(anim::clock());
        }
        if p.resume.is_some() && self.vid.file == p.resume && self.vid.player.as_ref().is_some_and(|p| !p.playing()) {
            self.toggle_play(c);
        }
        c.ui.base_dirty = true;
        self.last_activity = anim::now();
    }

    /// Nothing of the viewer shows through while practising: the picture, song card, subtitles, strip and cards
    /// that lie on the window (menus, tips and messages are the overlay's and stay).
    fn prac_cover(&mut self, ui: &mut Ui) {
        let top = self.ch.top;
        // (the volume's number over the scene's own speaker)
        let pop = self.vid.vol_pop.as_ref().map(|p| p.id);
        let Some(p) = self.prac.as_mut() else { return };
        // (bars built again meanwhile: the old ones are gone and their numbers may be something else's now)
        p.hidden.retain(|&i| ui.alive(i) && ui.n(i).parent == Some(ui.root) && !ui.n(i).shown);
        for id in ui.n(ui.root).children.clone() {
            let going = ui.n(id).layer.as_ref().is_some_and(|l| l.closing);
            if id != p.page && id != top && id != ui.overlay && Some(id) != pop && !going && !ui.n(id).drag && ui.n(id).shown {
                ui.show(id, false);
                p.hidden.push(id);
            }
        }
    }

    fn prac_shape(ui: &Ui) -> Shape {
        if ui.w >= 720.0 && ui.w > ui.h * 1.45 && ui.h < 600.0 { Shape::Side } else { Shape::Tall }
    }

    /// The whole page from what is known now. Cheap (some twenty controls), so every step builds it again.
    fn prac_build(&mut self, c: &mut Ctx) {
        let ui = &mut *c.ui;
        let Some(p) = self.prac.as_mut() else { return };
        if ui.alive(p.page) && p.page != 0 {
            ui.remove(p.page);
        }
        p.shape = Self::prac_shape(ui);
        p.btns.clear();
        p.again = None;
        p.stage = None;
        p.bar = None;
        p.area = None;
        p.sentence = None;
        // (built again in the middle of a drag: the time bar let go)
        if p.scrub.take() == Some(true) {
            if let Some(pl) = &p.player {
                pl.set_playing(true);
            }
        }
        ui.set_focus(None);
        ui.marks.clear(); // (node numbers are used again: the last card's mark would land on another text)
        let root = ui.root;
        let top_pad = (ui.menu_top + 6.0).max(56.0);
        // solid in every look: text on a see-through window would lie on whatever is behind it
        let page = ui.add(root, Kind::Panel { fill: Fill::FlyoutSolid, radius: 0.0, edge: false, shadow: false }, Style::col().pad(0.0, top_pad, 0.0, 0.0).abs_edges(Align::Stretch, Align::Stretch, 0.0, 0.0, 0.0, 0.0));
        ui.set_name(page, fvlang::t("practice.title"), "");
        // under the window's top bar
        {
            let top = self.ch.top;
            let kids = &mut ui.nm(root).children;
            if let Some(pos) = kids.iter().position(|&k| k == page) {
                kids.remove(pos);
                let at = kids.iter().position(|&k| k == top).unwrap_or(kids.len());
                kids.insert(at, page);
            }
        }
        p.page = page;
        let (w, h) = (ui.w, ui.h);
        let asking = matches!(p.step, Step::Ask | Step::Answer(_));

        // ---- the header: back, the name, how far
        let header = ui.add(page, Kind::Spacer, Style::row().w(Size::Fill(1.0)).align(Align::Center).gap(8.0).pad(12.0, 0.0, 20.0, 8.0));
        let back = ui.add(header, Kind::Button { label: String::new(), icon: Some(I_BACK), look: BtnLook::Subtle, toggle: None, on: Anim::new(0.0) }, Style::leaf().w(Size::Px(36.0)).h(Size::Px(36.0)));
        ui.set_name(back, fvlang::t("practice.stop"), if asking { fvlang::t("practice.stopTip") } else { fvlang::t("practice.stop") });
        p.btns.push((back, Do::Stop));
        ui.add(header, Kind::Label { text: fvlang::t("practice.title").into(), role: TextRole::Subtitle, wrap: false }, Style::leaf());
        ui.add(header, Kind::Spacer, Style::leaf().w(Size::Fill(1.0)).h(Size::Px(1.0)));
        // the last "Knew it" / "Didn't know it" can be taken back until the next card has its answer
        if let Some(word) = p.can_undo().map(|c| c.base.clone().unwrap_or_else(|| c.word.clone())) {
            let wide = w >= 480.0;
            let b = ui.add(header, Kind::Button { label: if wide { fvlang::t("edit.undo").into() } else { String::new() }, icon: Some(I_UNDO), look: BtnLook::Subtle, toggle: None, on: Anim::new(0.0) }, if wide { Style::leaf().h(Size::Px(36.0)) } else { Style::leaf().w(Size::Px(36.0)).h(Size::Px(36.0)) });
            ui.set_name(b, fvlang::t("edit.undo"), &fvlang::tf("practice.undoTip", &[("word", &word)]));
            p.btns.push((b, Do::Undo));
        }
        if let Some((done, total)) = p.ses.as_ref().filter(|_| asking).map(|s| s.place()) {
            ui.add(header, Kind::Label { text: fvlang::tf("practice.left", &[("n", &(total - done).to_string())]), role: TextRole::Secondary, wrap: false }, Style::leaf());
        }

        let btn = |ui: &mut Ui, btns: &mut Vec<(Id, Do)>, at: Id, label: &str, tip: &str, look: BtnLook, d: Do, st: Style| -> Id {
            let b = ui.add(at, Kind::Button { label: label.into(), icon: None, look, toggle: None, on: Anim::new(0.0) }, st);
            ui.set_name(b, label, tip);
            btns.push((b, d));
            b
        };
        let low = h < 460.0 && matches!(p.scene, Scene::Wait | Scene::On) && p.shape == Shape::Tall;
        let big = || Style::leaf().h(Size::Px(if low { 36.0 } else { 40.0 }));
        let mut first = None;
        let mut choices: Vec<Id> = Vec::new();

        if !asking {
            // ---- the end of a session, or nothing to ask: one quiet column in the middle
            ui.stage = Some(page);
            let body = ui.add(page, Kind::Spacer, Style::col().fill().align(Align::Center).pad(24.0, 8.0, 24.0, 24.0));
            let col = ui.add(body, Kind::Spacer, Style::col().w(Size::Fill(1.0)).h(Size::Fill(1.0)).max_w(560.0).justify(if p.step == Step::End { Align::Start } else { Align::Center }).gap(8.0));
            let say = |ui: &mut Ui, title: &str, text: &str| {
                ui.add(col, Kind::Label { text: title.into(), role: TextRole::Title, wrap: true }, Style::leaf().w(Size::Fill(1.0)));
                if !text.is_empty() {
                    ui.add(col, Kind::Label { text: text.into(), role: TextRole::Secondary, wrap: true }, Style::leaf().w(Size::Fill(1.0)));
                }
            };
            let row = Style::row().w(Size::Fill(1.0)).gap(8.0).pad(0.0, 16.0, 0.0, 0.0);
            match p.step {
                Step::NoWords => {
                    say(ui, fvlang::t("practice.noWords"), fvlang::t("practice.noWordsHow"));
                    let r = ui.add(col, Kind::Spacer, row);
                    first = Some(btn(ui, &mut p.btns, r, fvlang::t("practice.close"), "", BtnLook::Standard, Do::Stop, big()));
                }
                Step::CantRead => {
                    say(ui, fvlang::t("practice.cantRead"), fvlang::t("practice.cantReadWhy"));
                    let r = ui.add(col, Kind::Spacer, row);
                    first = Some(btn(ui, &mut p.btns, r, fvlang::t("practice.retry"), "", BtnLook::Accent, Do::Retry, big()));
                    btn(ui, &mut p.btns, r, fvlang::t("practice.close"), "", BtnLook::Standard, Do::Stop, big());
                }
                Step::Nothing => {
                    let days = p.prog.as_ref().and_then(|g| session::next_in(&p.words, g, clock())).unwrap_or(1).max(1);
                    let when = if days == 1 { fvlang::t("practice.nothingTomorrow").to_string() } else { fvlang::tn("practice.nothingDays", days, &[]) };
                    say(ui, fvlang::t("practice.nothing"), &when);
                    let r = ui.add(col, Kind::Spacer, row);
                    first = Some(btn(ui, &mut p.btns, r, fvlang::t("practice.close"), "", BtnLook::Accent, Do::Stop, big()));
                    btn(ui, &mut p.btns, r, fvlang::t("practice.anyway"), "", BtnLook::Standard, Do::Anyway, big());
                }
                _ => {
                    ui.add(col, Kind::Label { text: fvlang::t("practice.done").into(), role: TextRole::Title, wrap: true }, Style::leaf().w(Size::Fill(1.0)));
                    if p.save_failed {
                        ui.add(col, Kind::Label { text: fvlang::t("practice.saveFailed").into(), role: TextRole::Secondary, wrap: true }, Style::leaf().w(Size::Fill(1.0)));
                    }
                    let list = ui.add(col, Kind::Scroll(Scroller::new()), Style::col().w(Size::Fill(1.0)).h(Size::Fill(1.0)));
                    let inner = ui.add(list, Kind::Spacer, Style::col().w(Size::Fill(1.0)).pad(0.0, 0.0, 16.0, 0.0));
                    let sum = p.ses.as_ref().map(|s| s.summary()).unwrap_or_default();
                    for (missed, head) in [(true, "practice.learning"), (false, "practice.known")] {
                        let these: Vec<_> = sum.iter().filter(|d| (d.missed > 0) == missed).collect();
                        if these.is_empty() {
                            continue;
                        }
                        ui.add(inner, Kind::Label { text: fvlang::t(head).into(), role: TextRole::Heading, wrap: false }, Style::leaf().pad(0.0, 12.0, 0.0, 4.0));
                        for d in these {
                            let r = ui.add(inner, Kind::Spacer, Style::row().w(Size::Fill(1.0)).align(Align::Center).gap(12.0).pad(0.0, 6.0, 0.0, 6.0));
                            let t = ui.add(r, Kind::Spacer, Style::col().w(Size::Fill(1.0)));
                            ui.add(t, Kind::Label { text: d.card.base.clone().unwrap_or_else(|| d.card.word.clone()), role: TextRole::Strong, wrap: false }, Style::leaf());
                            if !d.card.meaning.is_empty() {
                                ui.add(t, Kind::Label { text: d.card.meaning.clone(), role: TextRole::Secondary, wrap: true }, Style::leaf().w(Size::Fill(1.0)));
                            }
                            ui.add(r, Kind::Label { text: when_text(d.days), role: TextRole::Caption2, wrap: false }, Style::leaf());
                        }
                    }
                    let r = ui.add(col, Kind::Spacer, row);
                    first = Some(btn(ui, &mut p.btns, r, fvlang::t("practice.close"), "", BtnLook::Accent, Do::Stop, big()));
                    if p.prog.as_ref().is_some_and(|g| session::waiting(&p.words, g, clock()) > 0) {
                        btn(ui, &mut p.btns, r, fvlang::t("practice.more"), "", BtnLook::Standard, Do::More, big());
                    }
                }
            }
        } else if let Some(card) = p.ses.as_ref().and_then(|s| s.card()).cloned() {
            let scene = matches!(p.scene, Scene::Wait | Scene::On);
            let side = scene && p.shape == Shape::Side;
            let body = ui.add(page, Kind::Spacer, if side { Style::row().fill().align(Align::Stretch) } else { Style::col().fill().align(Align::Center) });
            // ---- the scene
            if scene {
                let (vw, vh) = p.player.as_ref().and_then(|p| p.format()).map(shown_size).unwrap_or((1920.0, 1080.0));
                let st = ui.add(
                    body,
                    Kind::Image { id: 0, w: vw, h: vh, opacity: Anim::new(1.0), zoom: Anim::new(1.0), px: Anim::new(0.0), py: Anim::new(0.0), rot: Anim::new(0.0), max_fit: f32::INFINITY },
                    if side { Style::leaf().w(Size::Fill(if w < 900.0 { 1.15 } else { 1.35 })).h(Size::Fill(1.0)) } else { Style::leaf().fill() },
                );
                ui.set_name(st, fvlang::t("practice.scene"), "");
                ui.stage = Some(st);
                p.stage = Some(st);
                let pill = ui.add(page, Kind::Panel { fill: Fill::FlyoutSolid, radius: 18.0, edge: true, shadow: false }, Style::row().align(Align::Center).abs(Align::Start, Align::Start, 0.0, 0.0));
                ui.make_layer(pill, 0.0);
                let b = ui.add(pill, Kind::Button { label: fvlang::t("practice.again").into(), icon: Some(I_AGAIN), look: BtnLook::Subtle, toggle: None, on: Anim::new(0.0) }, Style::leaf().h(Size::Px(36.0)));
                ui.set_name(b, fvlang::t("practice.again"), fvlang::t("practice.againTip"));
                p.btns.push((b, Do::Again));
                p.again = Some(pill);
                p.pill = ui.measure(pill, w, h);
                ui.show(pill, false);
            } else {
                ui.stage = Some(page);
            }
            // ---- the card: its texts scroll when the window is small, its buttons stay
            // Under a scene it is as high as its answer will be (measured), so nothing moves when the answer comes, and
            // the scene gets the rest. (A small window: the answer takes more of it than the question did.)
            let ask = p.ask();
            // (a word saved without a meaning has nothing to pick from)
            let pick = p.pick && p.choices.len() > 1;
            // the choices: two by two; below each other in a narrow window that is high enough
            let (narrow, ch_h) = (w < 480.0 && h >= 640.0, if h < 460.0 { 36.0 } else if w < 480.0 { 40.0 } else { 44.0 });
            // (a very low window: the sentence and the choices say enough by themselves, and stand closer)
            let tight = scene && !side && h < 460.0;
            let (above, between, below, foot) = if tight { (8.0, 8.0, 12.0, 36.0) } else { (16.0, 12.0, 20.0, 40.0) };
            let en = if card.line_tr.is_empty() { p.found.en.split_whitespace().collect::<Vec<_>>().join(" ") } else { card.line_tr.clone() };
            let card_h = if scene && !side {
                let probe = ui.add(page, Kind::Spacer, Style::col().w(Size::Px((w - 48.0).min(CARD_W) - 24.0)));
                answer_texts(ui, probe, &card, &en, pick.then_some(""), 0.0);
                let answer = ui.measure(probe, CARD_W, 4000.0).1;
                ui.remove(probe);
                let probe = ui.add(page, Kind::Spacer, Style::col().w(Size::Px((w - 48.0).min(CARD_W) - 24.0)));
                ask_texts(ui, probe, &card, ask, Some(&en), !tight, true, 0.0);
                let question = ui.measure(probe, CARD_W, 4000.0).1 + if pick { between + if narrow { 4.0 * ch_h + 24.0 } else { 2.0 * ch_h + 8.0 } } else { 0.0 };
                ui.remove(probe);
                // (node numbers are used again: a mark of what was only measured would lie on another text, and show on the
                // question where the missing word stands and how long it is)
                ui.marks.clear();
                let need = answer.max(question) + above + between + foot + below;
                Size::Px(need.min((h - top_pad - 44.0) * if p.step != Step::Ask { 0.8 } else if pick && h < 640.0 { 0.68 } else { 0.6 }).round())
            } else {
                Size::Fill(1.0)
            };
            let area = ui.add(body, Kind::Spacer, Style::col().w(Size::Fill(1.0)).h(card_h).max_w(if side { f32::INFINITY } else { CARD_W + 48.0 }).pad(24.0, if side { 0.0 } else { above }, 24.0, below).justify(if scene { Align::Start } else { Align::Center }).gap(if scene { between } else { 24.0 }));
            p.area = Some(area);
            // (alone, the sentence and its buttons stand together in the middle; with a scene the buttons keep one place)
            let texts = if scene || h < 460.0 {
                let s = ui.add(area, Kind::Scroll(Scroller::new()), Style::col().w(Size::Fill(1.0)).h(Size::Fill(1.0)));
                ui.add(s, Kind::Spacer, Style::col().w(Size::Fill(1.0)).align(Align::Center).pad(12.0, 0.0, 12.0, 0.0))
            } else {
                ui.add(area, Kind::Spacer, Style::col().w(Size::Fill(1.0)).align(Align::Center))
            };
            if p.save_failed {
                label(ui, texts, fvlang::t("practice.saveFailed"), TextRole::Caption2, 0.0);
            }
            if let Scene::Off(cant) = p.scene {
                label(ui, texts, fvlang::t(if cant { "practice.noPlay" } else { "practice.noVideo" }), TextRole::Caption2, 0.0);
            }
            let gap = if p.save_failed || matches!(p.scene, Scene::Off(_)) { 12.0 } else { 0.0 };
            let row = || Style::row().w(Size::Fill(1.0)).justify(Align::Center).gap(8.0);
            match p.step {
                Step::Ask => {
                    // (its English may still come with the lookup: its place is kept)
                    let hint = (p.scene != Scene::Wait || !en.is_empty()).then_some(en.as_str());
                    p.sentence = Some(ask_texts(ui, texts, &card, ask, hint, !tight, scene, gap));
                    if pick {
                        let grid = ui.add(area, Kind::Spacer, Style::col().w(Size::Fill(1.0)).gap(8.0));
                        let mut row = 0;
                        for (i, ch) in p.choices.iter().enumerate() {
                            if narrow || i % 2 == 0 {
                                row = ui.add(grid, Kind::Spacer, Style::row().w(Size::Fill(1.0)).gap(8.0));
                            }
                            let tip = fvlang::tf("practice.keyTip", &[("what", ch), ("key", &(i + 1).to_string())]);
                            let b = btn(ui, &mut p.btns, row, ch, &tip, BtnLook::Standard, Do::Choose(i), Style::leaf().w(Size::Fill(1.0)).h(Size::Px(ch_h)));
                            choices.push(b);
                            first = first.or(Some(b));
                        }
                    }
                    let r = ui.add(area, Kind::Spacer, row());
                    let show_tip = fvlang::t(if ask == Ask::Meaning { "practice.showMeaningTip" } else { "practice.showTip" });
                    if pick {
                        btn(ui, &mut p.btns, r, fvlang::t("practice.show"), show_tip, BtnLook::Subtle, Do::Show, big());
                        btn(ui, &mut p.btns, r, fvlang::t("practice.noPick"), fvlang::t("practice.noPickTip"), BtnLook::Subtle, Do::Mode, big());
                    } else {
                        first = Some(btn(ui, &mut p.btns, r, fvlang::t("practice.show"), show_tip, BtnLook::Accent, Do::Show, big()));
                        if p.choices.len() > 1 {
                            btn(ui, &mut p.btns, r, fvlang::t("practice.pick"), fvlang::t("practice.pickTip"), BtnLook::Subtle, Do::Mode, big());
                        }
                    }
                }
                Step::Answer(picked) => {
                    let said = picked.map(|i| if i == p.right { fvlang::t("practice.right").to_string() } else { fvlang::tf("practice.wrong", &[("word", &p.choices[i])]) });
                    answer_texts(ui, texts, &card, &en, said.as_deref(), gap);
                    let r = ui.add(area, Kind::Spacer, row());
                    if let Some(i) = picked {
                        first = Some(btn(ui, &mut p.btns, r, fvlang::t("practice.next"), fvlang::t("practice.nextTip"), BtnLook::Accent, Do::Next, big()));
                        if i == p.right {
                            btn(ui, &mut p.btns, r, fvlang::t("practice.guessed"), fvlang::t("practice.guessedTip"), BtnLook::Subtle, Do::Guessed, big());
                        }
                    } else {
                        btn(ui, &mut p.btns, r, fvlang::t("practice.missed"), fvlang::t("practice.missedTip"), BtnLook::Standard, Do::Missed, big());
                        btn(ui, &mut p.btns, r, fvlang::t("practice.knew"), fvlang::t("practice.knewTip"), BtnLook::Standard, Do::Knew, big());
                    }
                }
                _ => {}
            }
        }
        // the keyboard's place moves with the card (its ring shows only for who uses the keyboard)
        if let Some(b) = first.filter(|_| ui.focus_visible) {
            ui.set_focus(Some(b));
        }
        self.sync_hidden(ui);
        self.prac_cover(ui);
        ui.structure_changed();
        ui.layout();
        // "to worry, to be upset" on a button too narrow for both: "to worry" (its tip and name keep the whole)
        for b in choices {
            let (room, body) = (ui.n(b).rect.w - 24.0, ui.theme.body);
            let Kind::Button { label, .. } = &ui.n(b).kind else { continue };
            let mut t = label.clone();
            while let Some((short, _)) = t.clone().rsplit_once(", ").filter(|_| ui.text.layout(&t, body, f32::INFINITY).w > room) {
                t = short.into();
            }
            if let Kind::Button { label, .. } = &mut ui.nm(b).kind {
                *label = t;
            }
        }
        ui.base_dirty = true;
        self.prac_tick(c);
    }

    /// What fits in a bar for a picture this wide, in a place this wide.
    fn prac_fit(ui: &mut Ui, picture: f32, place: f32, sound: bool) -> Fit {
        let body = ui.theme.body;
        let text = |ui: &mut Ui, s: &str| (ui.text.layout(s, body, f32::INFINITY).w + 24.0).ceil();
        let (long, short) = (text(ui, fvlang::t("practice.slower")), text(ui, &super::video::speed_label(SLOWER)));
        let need = |btn: f32, volume: bool, chip: f32, seek: f32| 8.0 + 3.0 * btn + seek + chip + if volume { 72.0 + 5.0 * 2.0 } else { 4.0 * 2.0 } - if sound { 0.0 } else { btn + 2.0 };
        let room = picture - 2.0 * BAR_GAP;
        let least = need(32.0, false, short, 52.0);
        let w = room.min(640.0).max(least.min(place - 2.0 * BAR_GAP)).floor();
        let (label, volume, btn) = if !sound {
            (w >= need(36.0, false, long, 96.0), false, if w >= need(36.0, false, short, 72.0) { 36.0 } else { 32.0 })
        } else if w >= need(36.0, true, long, 96.0) {
            (true, true, 36.0)
        } else if w >= need(36.0, true, short, 72.0) {
            (false, true, 36.0)
        } else {
            (false, false, if w >= need(36.0, false, short, 72.0) { 36.0 } else { 32.0 })
        };
        Fit { w, btn, sound, volume, label }
    }

    /// The scene's bar: FastViewer's own video bar, small. Play / pause, Play again, the scene's own time, the
    /// volume, Slower.
    fn prac_bar(&mut self, ui: &mut Ui, fit: Fit) {
        let (muted, volume) = (self.s.muted || self.s.volume <= 0.0, self.s.volume * 100.0);
        let mute_tip = self.tipk(fvlang::t("bar.muteTip"), "mute");
        let Some(p) = self.prac.as_mut() else { return };
        if let Some(b) = p.bar.take() {
            p.btns.retain(|x| ![b.play, b.slower].contains(&x.0) && !ui.inside(x.0, b.id));
            ui.remove(b.id);
        }
        let playing = p.player.as_ref().is_some_and(|p| p.playing());
        // The look's solid menu surface, not the big bar's glass: this bar is small, a scene can be all white, and it
        // can lie partly on the page. (Measured over white: "Slower" while on was 3.6:1 on Halo's glass, 1.5:1 on
        // Liquid Glass's dark one.)
        let (fill, r) = (Fill::FlyoutSolid, ui.theme.r_float.min(BAR_H / 2.0));
        let id = ui.add(p.page, Kind::Panel { fill, radius: r, edge: true, shadow: true }, Style::row().w(Size::Px(fit.w)).h(Size::Px(BAR_H)).pad(4.0, 0.0, 4.0, 0.0).gap(2.0).align(Align::Center).abs(Align::Start, Align::Start, 0.0, 0.0));
        ui.make_layer(id, 24.0);
        ui.layer(id).opacity.set(if p.bar_on { 1.0 } else { 0.0 });
        ui.set_name(id, fvlang::t("pill.video"), "");
        let sq = || Style::leaf().w(Size::Px(fit.btn)).h(Size::Px(fit.btn));
        let mut btn = |ui: &mut Ui, icon: char, name: &str, tip: &str, d: Do| {
            let b = ui.add(id, Kind::Button { label: String::new(), icon: Some(icon), look: BtnLook::Subtle, toggle: None, on: Anim::new(0.0) }, sq());
            ui.set_name(b, name, tip);
            p.btns.push((b, d));
            b
        };
        let play = btn(ui, if playing { super::video::I_PAUSE } else { I_PLAY }, fvlang::t(if playing { "menu.pause" } else { "menu.play" }), fvlang::t("practice.playTip"), Do::Play);
        btn(ui, I_AGAIN, fvlang::t("practice.again"), fvlang::t("practice.againTip"), Do::Again);
        let slider = |ui: &mut Ui, value: f32, max: f32, w: Size, name: &str| {
            let s = ui.add(id, Kind::Slider { value, min: 0.0, max, step: 0.0, shown: Anim::new(value), drag: false, thumb: Anim::new(0.0) }, Style::leaf().w(w));
            ui.set_name(s, name, "");
            s
        };
        let seek = slider(ui, 0.0, 1000.0, Size::Fill(1.0), fvlang::t("practice.time"));
        ui.key_steps.push((seek, 100.0));
        let speaker = fit.sound.then(|| btn(ui, if muted { super::video::I_MUTE } else { super::video::I_VOLUME }, fvlang::t("menu.mute"), &mute_tip, Do::Mute));
        let vol = fit.volume.then(|| slider(ui, volume, 200.0, Size::Px(72.0), fvlang::t("name.volume")));
        if let Some(v) = vol {
            // (the same steps as on FastViewer's own bar)
            ui.key_steps.push((v, 5.0));
            ui.wheel_steps.push((v, 10.0));
        }
        let label = if fit.label { fvlang::t("practice.slower").to_string() } else { super::video::speed_label(SLOWER) };
        let slower = ui.add(id, Kind::Button { label, icon: None, look: BtnLook::Subtle, toggle: Some(p.slower), on: Anim::new(if p.slower { 1.0 } else { 0.0 }) }, Style::leaf().h(Size::Px(32.0)));
        ui.set_name(slower, fvlang::t("practice.slower"), &fvlang::tf("practice.slowerTip", &[("speed", &super::video::speed_label(SLOWER))]));
        p.btns.push((slower, Do::Slower));
        p.bar = Some(Bar { id, fit, play, seek, speaker, volume: vol, slower });
        ui.structure_changed();
        ui.layout();
    }

    /// The bar is where the scene's picture is, as wide as fits, and there while the mouse is on the scene.
    fn prac_bar_tick(&mut self, c: &mut Ctx) {
        let Some(p) = self.prac.as_mut() else { return };
        let Some(st) = p.stage.filter(|&s| c.ui.alive(s) && p.scene == Scene::On) else { return };
        if c.ui.layout_dirty {
            c.ui.layout();
        }
        let (pic, place) = (p_box(c.ui, st), c.ui.n(st).rect);
        let fit = Self::prac_fit(c.ui, pic.w, place.w, !p.held());
        if p.bar.as_ref().is_none_or(|b| b.fit != fit || !c.ui.alive(b.id)) {
            self.prac_bar(c.ui, fit);
        }
        let Some(p) = self.prac.as_mut() else { return };
        let Some(b) = p.bar.as_ref() else { return };
        prac_place(c.ui, p.page, b.id, (pic.cx() - fit.w / 2.0).max(place.x + BAR_GAP), pic.b() - BAR_H - BAR_GAP);
        c.ui.wheel_skip = Some(b.seek); // (the wheel over the time bar is the scene's: the volume)
        // the time bar let go: the scene plays on if it did
        let held = |id: Id| matches!(c.ui.n(id).kind, Kind::Slider { drag: true, .. });
        let (seeking, turning) = (held(b.seek), b.volume.is_some_and(held));
        if !seeking {
            if p.scrub.take() == Some(true) {
                if let Some(pl) = &p.player {
                    pl.set_playing(true);
                }
            }
            let at = p.player.as_ref().map(|pl| ((pl.position() - p.part.0) / (p.part.1 - p.part.0).max(0.01)).clamp(0.0, 1.0)).unwrap_or(0.0);
            c.ui.set_value(b.seek, at as f32 * 1000.0, false);
        }
        let playing = p.player.as_ref().is_some_and(|p| p.playing()) || p.scrub == Some(true);
        let (icon, name) = if playing { (super::video::I_PAUSE, "menu.pause") } else { (I_PLAY, "menu.play") };
        c.ui.set_icon(b.play, icon);
        if c.ui.n(b.play).name != fvlang::t(name) {
            c.ui.set_name(b.play, fvlang::t(name), fvlang::t("practice.playTip"));
        }
        if let Some(s) = b.speaker {
            c.ui.set_icon(s, if self.s.muted || self.s.volume <= 0.0 { super::video::I_MUTE } else { super::video::I_VOLUME });
        }
        // there while the mouse is on the scene, while something on it is held, for who goes through the page with
        // the keyboard, and shortly after a key changed the sound
        let (x, y) = c.ui.mouse;
        let on = seeking || turning || c.ui.focus_visible || anim::clock() < p.bar_until || !p.away && p.over(c.ui, x, y);
        if on != p.bar_on {
            p.bar_on = on;
            // (in and out like FastViewer's own bars)
            let mo = c.ui.theme.motion.clone();
            let l = c.ui.layer(b.id);
            l.opacity.to_comp(if on { 1.0 } else { 0.0 }, mo.ms(if on { mo.fast } else { mo.slow }), Curve::Out3);
            if mo.moves() {
                l.dy.to_comp(if on { 0.0 } else { mo.travel(6.0) }, if on { mo.fast } else { mo.slow }, mo.curve);
            }
        }
    }

    /// Every frame while a scene plays: it stops at the end of its line, and "Play again" shows when it is over.
    pub(super) fn prac_tick(&mut self, c: &mut Ctx) {
        if self.prac.is_none() {
            // (`--practice-now 1`: try.ps1 starts with it open)
            static NOW: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
            if self.shown.is_some() && util::flag("--practice-now") && !NOW.swap(true, std::sync::atomic::Ordering::Relaxed) {
                self.open_practice(c);
            }
            return;
        }
        if self.vid.vol_pop.is_some() {
            self.pop_tick(c.ui);
        }
        self.prac_cover(c.ui);
        let Some(p) = self.prac.as_mut() else { return };
        // (a player the viewer made meanwhile must not take the picture's place)
        let live = p.player.as_ref().filter(|_| p.scene == Scene::On || p.scene == Scene::Wait).map(|p| p.sh.clone());
        if live.as_ref().map(|s| s.id) != c.ui.video_live.as_ref().map(|s| s.id) {
            c.ui.video_live = live;
            c.ui.base_dirty = true;
        }
        if let Some(pl) = p.player.as_ref().filter(|p| p.playing()) {
            if pl.position() >= p.part.1 {
                pl.set_playing(false);
            }
        }
        let (Some(st), Some(pill)) = (p.stage.filter(|&s| c.ui.alive(s)), p.again.filter(|&a| c.ui.alive(a))) else { return };
        if let Some(f) = p.player.as_ref().and_then(|p| p.format()) {
            let (vw, vh) = shown_size(f);
            if let Kind::Image { w, h, .. } = &mut c.ui.nm(st).kind {
                if (*w, *h) != (vw, vh) {
                    (*w, *h) = (vw, vh);
                    c.ui.base_dirty = true;
                }
            }
        }
        self.prac_bar_tick(c);
        let number = self.t_vol_pop_rect(c.ui);
        let Some(p) = self.prac.as_mut() else { return };
        if c.ui.layout_dirty {
            c.ui.layout();
        }
        // in the middle of the picture, clear of the bar's place. A picture too low for both (the smallest windows):
        // the bar, which has the same button, takes over while it shows; so does the volume's number.
        let (r, (pw, ph)) = (p_box(c.ui, st), p.pill);
        let both = r.h >= BAR_H + ph + 3.0 * BAR_GAP;
        let y = if both { (r.cy() - ph / 2.0).min(r.b() - BAR_H - 2.0 * BAR_GAP - ph) } else { (r.cy() - ph / 2.0).max(r.y) };
        let at = Rect::new(r.cx() - pw / 2.0, y, pw, ph);
        let number = number.is_some_and(|n| n.intersect(&at).w > 0.0 && n.intersect(&at).h > 0.0);
        let still = p.scene == Scene::On && p.scrub.is_none() && p.over_already() && (both || !p.bar_on) && !number;
        if c.ui.n(pill).shown != still {
            c.ui.show(pill, still);
        }
        if still {
            prac_place(c.ui, p.page, pill, at.x, at.y);
        }
    }

    /// The window is minimized: the scene stops.
    pub(super) fn prac_pause(&mut self) {
        if let Some(pl) = self.prac.as_ref().and_then(|p| p.player.as_ref()) {
            pl.set_playing(false);
        }
    }

    pub(super) fn prac_wants_ticks(&self) -> bool {
        self.prac.as_ref().is_some_and(|p| p.player.as_ref().is_some_and(|p| p.playing()) || p.scrub.is_some() || p.bar_on && p.bar_until > anim::clock() || self.vid.vol_pop.is_some())
    }

    /// The player's messages while practising are the scene's; true = taken. A late one of a scene that is gone must
    /// not be read as the viewer's own video ending or failing (that would forget its place).
    pub(super) fn prac_msg(&mut self, c: &mut Ctx, what: usize) -> bool {
        if self.prac.is_none() {
            return match what {
                MSG_FOUND => true,
                2 => self.vid.player.as_ref().is_some_and(|p| p.error().is_none()),
                3 => self.vid.player.as_ref().is_some_and(|p| !p.ended()),
                _ => false,
            };
        }
        match what {
            MSG_FOUND => self.prac_found(c),
            5 => {
                // (Even out volume knows a file's loudness now: the scene's, or the one behind it)
                if let Some(p) = self.prac.as_mut() {
                    if let Some(m) = crate::loudness::known(&p.file) {
                        p.level = crate::loudness::gain_of(&m);
                    }
                }
                self.prac_sound_now();
                return false;
            }
            1 | 3 => {
                // (its first picture is ready: only a page drawn again takes it in)
                c.ui.base_dirty = true;
                self.prac_tick(c);
            }
            2 => {
                let p = self.prac.as_mut().unwrap();
                if let Some(e) = p.player.as_ref().and_then(|p| p.error()) {
                    util::log(&format!("practice: the scene can't be played: {e}"));
                    p.scene = Scene::Off(true);
                    self.prac_player_away(c);
                    self.prac_build(c);
                }
            }
            _ => return false,
        }
        true
    }

    /// The graphics card was lost: the scene's player goes; "Play again" makes a new one.
    pub(super) fn prac_device_reset(&mut self, c: &mut Ctx) {
        if let Some(pl) = self.prac.as_mut().and_then(|p| p.player.take()) {
            pl.let_go();
        }
        self.prac_tick(c);
    }

    pub(super) fn prac_resized(&mut self, c: &mut Ctx) {
        if self.prac.is_some() {
            self.prac_build(c);
        }
    }

    fn prac_do(&mut self, c: &mut Ctx, d: Do) {
        let Some(p) = self.prac.as_mut() else { return };
        match (d, p.step) {
            (Do::Stop, _) => self.close_practice(c),
            (Do::Again, _) => self.prac_again(c),
            (Do::Play, _) => self.prac_play(c),
            (Do::Mute, _) => self.prac_volume(c, |v, c| v.toggle_mute(c)),
            (Do::Slower, _) => self.prac_slower(c),
            (Do::Undo, _) => self.prac_undo(c),
            (Do::Show, Step::Ask) => self.prac_answer(c, None),
            (Do::Mode, Step::Ask) => {
                p.pick = !p.pick;
                let on = p.pick;
                if let Some(g) = p.prog.as_mut() {
                    if let Err(e) = g.set_pick(on) {
                        util::log(&format!("practice: the choice of mode can't be saved: {e}"));
                    }
                }
                self.prac_build(c);
            }
            (Do::Choose(i), Step::Ask) if i < p.choices.len() => {
                self.prac_answer(c, Some(i))
            }
            (Do::Missed, Step::Answer(None)) => self.prac_grade(c, Grade::Missed, How::Thought),
            (Do::Knew, Step::Answer(None)) => self.prac_grade(c, Grade::Knew, How::Thought),
            (Do::Next, Step::Answer(Some(i))) => {
                let g = if i == p.right { Grade::Knew } else { Grade::Missed };
                self.prac_grade(c, g, How::Picked)
            }
            (Do::Guessed, Step::Answer(Some(_))) => self.prac_grade(c, Grade::Missed, How::Picked),
            (Do::More, Step::End) => {
                if p.can_undo().is_some() {
                    p.old = p.ses.take();
                }
                self.prac_start(c, Pick::Due)
            }
            (Do::Anyway, Step::Nothing) => self.prac_start(c, Pick::Early),
            (Do::Retry, Step::CantRead) => self.prac_read(c),
            _ => {}
        }
    }

    /// true = handled (nothing else of the viewer acts while practising).
    pub(super) fn prac_event(&mut self, c: &mut Ctx, ev: &Ev) -> bool {
        let Some(p) = self.prac.as_ref() else { return false };
        match ev {
            Ev::Click(id) | Ev::Toggle(id, _) => match p.btns.iter().find(|b| b.0 == *id).map(|b| b.1) {
                Some(d) => {
                    if !c.ui.focus_visible {
                        c.ui.set_focus(None); // (Space goes on with the card, not with the button clicked last)
                    }
                    self.prac_do(c, d);
                    true
                }
                None => false, // the window's own buttons
            },
            Ev::Value(id, v) => {
                let (id, v) = (*id, *v);
                let Some(b) = p.bar.as_ref() else { return false };
                if id == b.seek {
                    self.prac_seek(c, v);
                } else if Some(id) == b.volume {
                    self.prac_volume(c, |x, c| x.set_volume(c, v / 100.0, true));
                } else {
                    return false;
                }
                true
            }
            Ev::SliderDone(id) if p.bar.as_ref().is_some_and(|b| b.seek == *id || b.volume == Some(*id)) => {
                if !c.ui.focus_visible {
                    c.ui.set_focus(None);
                }
                self.prac_tick(c);
                true
            }
            Ev::Context(..) => true,
            _ => false,
        }
    }

    /// The time bar was moved: 0..1000 is the scene, not the file. It waits while it is held.
    fn prac_seek(&mut self, c: &mut Ctx, v: f32) {
        let Some(p) = self.prac.as_mut() else { return };
        if let Some(pl) = &p.player {
            if p.scrub.is_none() {
                p.scrub = Some(pl.playing());
                pl.set_playing(false);
            }
            pl.seek(p.part.0 + v as f64 / 1000.0 * (p.part.1 - p.part.0));
        }
        self.prac_tick(c);
    }

    /// A press on the scene is the scene's, not the page's under it (what lies over it keeps its own).
    pub(super) fn prac_takes(&self, ui: &Ui, x: f32, y: f32) -> bool {
        let Some(p) = &self.prac else { return false };
        p.stage.is_some_and(|s| ui.alive(s) && p_box(ui, s).contains(x, y)) && ui.hit(x, y).is_none_or(|h| h == p.page)
    }

    /// A press on the scene pauses it or plays it on; anywhere else on the page it does nothing.
    pub(super) fn prac_press(&mut self, c: &mut Ctx, x: f32, y: f32) -> bool {
        let Some(p) = self.prac.as_ref() else { return false };
        let Some(st) = p.stage.filter(|&s| c.ui.alive(s)) else { return true };
        // (between the bar's buttons nothing happens)
        if p_box(c.ui, st).contains(x, y) && !p.on_bar(c.ui, x, y) {
            c.ui.focus_visible = false;
            c.ui.set_focus(None);
            self.prac_play(c);
        }
        true
    }

    /// Every key while practising: its own, the volume, and nothing of the file behind it.
    pub(super) fn prac_key(&mut self, c: &mut Ctx, vk: u16, shift: bool, ctrl: bool) -> bool {
        let k = VIRTUAL_KEY(vk);
        let Some(p) = self.prac.as_ref() else { return false };
        if k == VK_ESCAPE {
            self.prac_do(c, Do::Stop);
            return true;
        }
        for (id, up) in [("mute", 0.0), ("volumeUp", 0.05), ("volumeDown", -0.05)] {
            if self.key_is(vk, shift, ctrl, id) {
                // (the bar comes up to show it; without a scene there is nothing to hear)
                if let Some(p) = self.prac.as_mut() {
                    p.bar_until = anim::clock() + 1.5;
                }
                self.prac_volume(c, |v, c| if up == 0.0 { v.toggle_mute(c) } else { v.set_volume(c, v.s.volume + up, false) });
                return true;
            }
        }
        if vk == 0x5A && ctrl && !shift {
            self.prac_do(c, Do::Undo);
            return true;
        }
        if ctrl || shift {
            return true;
        }
        // (a number held down answered the next card too: second code review, F6)
        if crate::window::KEY_HELD.get() && ((0x31..=0x39).contains(&vk) || (0x61..=0x69).contains(&vk)) {
            return true;
        }
        // (a number pressed twice by a nervous finger: the second one came for the next card: F6)
        let number = (0x31..=0x34).contains(&vk) || (0x61..=0x64).contains(&vk);
        if number && p.step == Step::Ask && anim::clock() - p.graded_at < 0.15 {
            return true;
        }
        let d = match (vk, p.step) {
            (0x52, _) => Do::Again,  // R
            (0x4B, _) => Do::Play,   // K, as for any video (Space is the card's)
            (0x53, _) => Do::Slower, // S
            (0x50, Step::Ask) => Do::Mode, // P
            (0x47, Step::Answer(Some(i))) if i == p.right => Do::Guessed, // G
            (0x31..=0x34, Step::Ask) if p.pick => Do::Choose((vk - 0x31) as usize),
            (0x61..=0x64, Step::Ask) if p.pick => Do::Choose((vk - 0x61) as usize),
            (0x31 | 0x61, Step::Answer(None)) => Do::Missed,
            (0x32 | 0x62, Step::Answer(None)) => Do::Knew,
            (0x20 | 0x0D, Step::Ask) => Do::Show,
            // (Space says nothing about a word one thought of: pressed twice by accident it would count as known)
            (0x20 | 0x0D, Step::Answer(Some(_))) => Do::Next,
            (0x0D, Step::CantRead) => Do::Retry,
            (0x0D, Step::End | Step::Nothing | Step::NoWords) => Do::Stop,
            _ => return true,
        };
        if matches!(d, Do::Missed | Do::Knew) {
            if let Some(p) = self.prac.as_mut() {
                p.graded_at = anim::clock();
            }
        }
        self.prac_do(c, d);
        true
    }
}

impl Practice {
    /// What the card on screen asks.
    fn ask(&self) -> Ask {
        self.ses.as_ref().map(|s| s.ask()).unwrap_or(Ask::Meaning)
    }
    /// The word that is asked for would be heard: the scene is silent.
    fn held(&self) -> bool {
        self.step == Step::Ask && self.ask() == Ask::Gap
    }
    /// The scene stands at its end (or its player is gone): what comes next is its start.
    fn over_already(&self) -> bool {
        self.player.as_ref().is_none_or(|p| !p.playing() && (p.ended() || p.position() >= self.part.1 - 0.05))
    }
    fn on_bar(&self, ui: &Ui, x: f32, y: f32) -> bool {
        self.bar_on && self.bar.as_ref().is_some_and(|b| ui.alive(b.id) && ui.n(b.id).rect.contains(x, y))
    }
    /// On the scene's picture, or on its bar.
    fn over(&self, ui: &Ui, x: f32, y: f32) -> bool {
        self.stage.is_some_and(|s| ui.alive(s) && p_box(ui, s).contains(x, y)) || self.on_bar(ui, x, y)
    }
    /// The word whose answer "Undo" takes back; none once the card on screen has one (picked from four).
    fn can_undo(&self) -> Option<&Card> {
        if matches!(self.step, Step::Answer(Some(_))) {
            return None;
        }
        self.ses.as_ref().and_then(|s| s.can_undo()).or_else(|| self.old.as_ref().and_then(|s| s.can_undo()))
    }
}

/// Puts a layer of the page at a place in the window (it is placed from the page's own room, under its header's
/// padding).
fn prac_place(ui: &mut Ui, page: Id, id: Id, x: f32, y: f32) {
    let n = ui.n(page);
    let (x, y) = ((x - n.rect.x).round(), (y - n.rect.y - n.style.pad[1]).round());
    if let Some(a) = ui.nm(id).style.abs.as_mut() {
        if (a.x, a.y) != (x, y) {
            (a.x, a.y) = (x, y);
            ui.layout_dirty = true;
            ui.layout();
        }
    }
}

fn label(ui: &mut Ui, at: Id, text: &str, role: TextRole, top: f32) -> Id {
    let l = ui.add(at, Kind::Label { text: text.into(), role, wrap: true }, Style::leaf().pad(0.0, top, 0.0, 0.0));
    ui.centred.insert(l);
    l
}

/// The question. What a word means: its line with the word marked (the word by itself when it is not in it), nothing in
/// English. Which word it is: the line without it and the English (`None` = that may still come), or else what the word
/// means; for a word that is not in its line only that. `head` = what is asked, in words; `scene` = there is one, silent
/// until the answer. Returns the sentence.
#[allow(clippy::too_many_arguments)]
fn ask_texts(ui: &mut Ui, at: Id, card: &Card, ask: Ask, en: Option<&str>, head: bool, scene: bool, top: f32) -> Id {
    let what = match (&card.prompt, ask) {
        (_, Ask::Meaning) => "practice.meaning",
        (Prompt::Line(_), Ask::Gap) if scene => "practice.gapSilent",
        (Prompt::Line(_), Ask::Gap) => "practice.gap",
        (Prompt::Meaning(_), Ask::Gap) => "practice.which",
    };
    let top = if head {
        label(ui, at, fvlang::t(what), TextRole::Secondary, top);
        4.0
    } else {
        top
    };
    match (&card.prompt, ask) {
        (Prompt::Line(_), Ask::Meaning) => {
            let l = label(ui, at, &card.line, TextRole::Subtitle, top);
            ui.marks.insert(l, card.marks.clone());
            ui.set_name(l, &card.line, "");
            l
        }
        (Prompt::Meaning(_), Ask::Meaning) => {
            let l = label(ui, at, card.shown(), TextRole::Title, top);
            if !card.line.is_empty() {
                label(ui, at, &card.line, TextRole::Secondary, 4.0);
            }
            l
        }
        (Prompt::Line(q), Ask::Gap) => {
            let l = label(ui, at, q, TextRole::Subtitle, top);
            ui.set_name(l, &q.replace(BLANK, &format!("({})", fvlang::t("practice.blank"))), "");
            match en {
                Some("") if card.meaning.is_empty() => {}
                Some("") => _ = label(ui, at, &card.meaning, TextRole::Secondary, 4.0),
                en => _ = label(ui, at, en.unwrap_or(" "), TextRole::Secondary, 4.0),
            }
            l
        }
        (Prompt::Meaning(m), Ask::Gap) => label(ui, at, m, TextRole::Subtitle, top),
    }
}

/// The answer: the line with the word in it, its English, what one picked ("" = its room only), the word with its
/// stress, its base form and kind, what it means.
fn answer_texts(ui: &mut Ui, at: Id, card: &Card, en: &str, said: Option<&str>, top: f32) {
    if !card.line.is_empty() {
        let l = label(ui, at, &card.line, TextRole::Subtitle, top);
        ui.marks.insert(l, card.marks.clone());
    }
    if !en.is_empty() {
        label(ui, at, en, TextRole::Secondary, 4.0);
    }
    if let Some(s) = said {
        label(ui, at, if s.is_empty() { " " } else { s }, TextRole::Caption2, 14.0);
    }
    label(ui, at, &card.word, TextRole::Title, if said.is_some() { 0.0 } else { 12.0 });
    let what: Vec<String> = card.base.iter().cloned().chain((!card.kind.is_empty()).then(|| kind_text(&card.kind))).collect();
    if !what.is_empty() {
        label(ui, at, &what.join("  ·  "), TextRole::Secondary, 2.0);
    }
    if !card.meaning.is_empty() {
        label(ui, at, &card.meaning, TextRole::Strong, 4.0);
    }
}

/// The video's size as shown (its pixels' shape and the file's own turn).
fn shown_size(f: crate::mf::Format) -> (f32, f32) {
    let (w, h) = ((f.crop.right - f.crop.left).max(1) as f32 * f.par.0.max(1) as f32 / f.par.1.max(1) as f32, (f.crop.bottom - f.crop.top).max(1) as f32);
    if f.rotation % 180 == 90 { (h, w) } else { (w, h) }
}

/// Where the scene's picture is inside its place.
fn p_box(ui: &Ui, st: Id) -> Rect {
    let r = ui.n(st).rect;
    if let Kind::Image { w, h, .. } = &ui.n(st).kind {
        let s = (r.w / w.max(1.0)).min(r.h / h.max(1.0));
        return Rect::new(r.cx() - w * s / 2.0, r.cy() - h * s / 2.0, w * s, h * s);
    }
    r
}

// tests
impl Viewer {
    pub fn t_practice_open(&mut self, c: &mut Ctx) {
        self.open_practice(c)
    }
    pub fn t_practice_ahead(days: i64) {
        AHEAD.fetch_add(days, std::sync::atomic::Ordering::Relaxed);
    }
    /// Picks the right (or a wrong) one of the four, the way its key does.
    pub fn t_practice_choose(&mut self, c: &mut Ctx, right: bool) {
        if let Some(p) = &self.prac {
            let i = if right { p.right } else { (p.right + 1) % p.choices.len().max(1) };
            self.prac_key(c, 0x31 + i as u16, false, false);
        }
    }
    pub fn t_practice_lost(&mut self, c: &mut Ctx) {
        self.prac_device_reset(c)
    }
    /// A part of the scene's picture (0..1), as a place in the window.
    pub fn t_practice_at(&self, ui: &Ui, fx: f32, fy: f32) -> Option<(f32, f32)> {
        let r = p_box(ui, self.prac.as_ref()?.stage?);
        Some((r.x + r.w * fx, r.y + r.h * fy))
    }
    /// The mouse on it, and the wheel turned there.
    pub fn t_practice_mouse(&mut self, c: &mut Ctx, fx: f32, fy: f32, notches: f32) {
        let Some((x, y)) = self.t_practice_at(c.ui, fx, fy) else { return };
        c.ui.mouse_move(x, y);
        self.prac_pointer(c, true);
        if notches != 0.0 {
            self.t_wheel(c, x, y, notches);
        }
    }
    /// The wheel over a control of the bar; the mouse gone from the window.
    pub fn t_practice_wheel_on(&mut self, c: &mut Ctx, name: &str, notches: f32) -> bool {
        let Some((x, y)) = c.ui.find_shown(name, 0.5) else { return false };
        c.ui.mouse_move(x, y);
        self.prac_pointer(c, true);
        self.t_wheel(c, x, y, notches);
        true
    }
    pub fn t_practice_away(&mut self, c: &mut Ctx) {
        self.prac_pointer(c, false)
    }
    /// The scene's bar and what is over the scene: does any of it reach the card, or leave the scene's place?
    fn t_practice_bar(&self, ui: &Ui) -> String {
        let Some(p) = &self.prac else { return String::new() };
        let sound = p.player.as_ref().and_then(|p| p.t_sound()).unwrap_or((false, -1.0, 0.0));
        let Some((b, st)) = p.bar.as_ref().filter(|b| ui.alive(b.id)).zip(p.stage) else { return "pbar=none".into() };
        let place = ui.n(st).rect;
        let mut over: Vec<Rect> = vec![ui.n(b.id).rect];
        over.extend(p.again.filter(|&a| ui.n(a).shown).map(|a| ui.n(a).rect));
        let number = self.t_vol_pop_rect(ui);
        let area = p.area.map(|a| ui.n(a).rect);
        let bad = over.iter().any(|r| r.x < place.x || r.y < place.y || r.r() > place.r() || r.b() > place.b() || area.is_some_and(|a| r.intersect(&a).w > 0.5 && r.intersect(&a).h > 0.5));
        // (the volume's number may stand above a very low picture, never on the card)
        let bad = bad || number.zip(area).is_some_and(|(r, a)| r.intersect(&a).w > 0.5 && r.intersect(&a).h > 0.5);
        let pill = p.again.filter(|&a| ui.n(a).shown).map(|a| ui.n(a).rect).is_some_and(|a| { let i = a.intersect(&over[0]); i.w > 0.5 && i.h > 0.5 });
        let value = |i: Id| if let Kind::Slider { value, .. } = ui.n(i).kind { value } else { -1.0 };
        format!(
            "pbar={} pbarw={:.0} pbtn={:.0} pvolbar={} plabel={} pcovers={} ptime={:.0} pvolume={:.0} pgain={:.3} plevel={:.5} ppitch={} pnumber={}",
            p.bar_on, b.fit.w, b.fit.btn, b.volume.is_some(), b.fit.label, bad || pill, value(b.seek), b.volume.map(value).unwrap_or(-1.0), sound.1, sound.2, sound.0, self.t_vol_pop_rect(ui).is_some()
        )
    }
    /// How much of the sentence that is asked about is in view (its height in DIPs, what is scrolled away not counted).
    fn t_practice_seen(&self, ui: &Ui) -> f32 {
        let Some(p) = self.prac.as_ref().filter(|p| p.step == Step::Ask) else { return -1.0 };
        let Some(l) = p.sentence.filter(|&l| ui.alive(l)) else { return -1.0 };
        let mut r = ui.n(l).rect;
        let mut up = ui.n(l).parent;
        while let Some(i) = up {
            r = r.intersect(&ui.n(i).rect);
            up = ui.n(i).parent;
        }
        if r.w > 0.0 { r.h.max(0.0) } else { 0.0 }
    }
    /// Does anything on the page (texts, names, tips) say what is asked before the answer? What a word means: its whole
    /// meaning or its English line anywhere, the right one outside its button; which word it is: the word itself.
    fn t_practice_leak(&self, ui: &Ui) -> bool {
        let Some(p) = self.prac.as_ref().filter(|p| p.step == Step::Ask) else { return false };
        let Some(card) = p.ses.as_ref().and_then(|s| s.card()) else { return false };
        let pick = p.pick && p.choices.len() > 1;
        let mut said: Vec<String> = Vec::new();
        let mut todo = vec![p.page];
        while let Some(i) = todo.pop() {
            let n = ui.n(i);
            todo.extend(&n.children);
            if pick && p.btns.iter().any(|b| b.0 == i && matches!(b.1, Do::Choose(_))) {
                continue;
            }
            // (what was answered last may be named by "Undo")
            if p.btns.iter().any(|b| b.0 == i && b.1 == Do::Undo) {
                continue;
            }
            said.extend([n.name.clone(), n.tip.clone()]);
            if let Kind::Label { text, .. } | Kind::Button { label: text, .. } = &n.kind {
                said.push(text.clone());
            }
        }
        let en = p.found.en.split_whitespace().collect::<Vec<_>>().join(" ");
        let secret: Vec<String> = match p.ask() {
            Ask::Meaning => vec![card.meaning.clone(), card.line_tr.clone(), en, p.choices.get(p.right).cloned().unwrap_or_default()],
            Ask::Gap if matches!(card.prompt, Prompt::Line(_)) => vec![card.line.clone(), card.word.clone(), words::plain(&card.word)],
            Ask::Gap => vec![card.word.clone(), words::plain(&card.word)],
        };
        // ("orde" is not said by "Woorden")
        let whole = |t: &str, s: &str| t.match_indices(s).any(|(i, _)| !t[..i].ends_with(char::is_alphabetic) && !t[i + s.len()..].starts_with(char::is_alphabetic));
        // (nothing but the asked word in its own line is marked)
        let marked = ui.marks.keys().any(|&i| ui.alive(i) && !matches!((&ui.n(i).kind, p.ask()), (Kind::Label { text, .. }, Ask::Meaning) if *text == card.line));
        marked || said.iter().any(|t| secret.iter().any(|s| s.chars().count() > 2 && whole(t, s)))
    }
    pub fn t_practice(&self, ui: &Ui) -> String {
        let Some(p) = &self.prac else { return "pstep=off".into() };
        let (done, total) = p.ses.as_ref().map(|s| s.place()).unwrap_or_default();
        let card = p.ses.as_ref().and_then(|s| s.card());
        format!(
            "pstep={:?} pask={:?} pknown={} pheld={} pleak={} pseen={:.0} pdone={done} ptotal={total} pword={} pagain={} pscene={:?} pfile={} pplaying={} ppos={:.2} pfrom={:.2} pto={:.2} plate={:.2} preplay={} pslower={} pspeed={} pundo={} pshape={:?} pbehind={} {}",
            p.step,
            p.ask(),
            card.and_then(|c| p.prog.as_ref()?.state(&c.id)).map(|s| s.known).unwrap_or(0),
            p.held(),
            self.t_practice_leak(ui),
            self.t_practice_seen(ui),
            card.map(|c| c.id.clone()).unwrap_or_default(),
            p.ses.as_ref().is_some_and(|s| s.again()),
            p.scene,
            files::name(&p.file).replace(' ', "_"),
            p.player.as_ref().is_some_and(|p| p.playing()),
            p.player.as_ref().map(|p| p.position()).unwrap_or(-1.0),
            p.part.0,
            p.part.1,
            p.player.as_ref().map(|q| (q.position() - p.part.1).max(0.0)).unwrap_or(0.0),
            p.again.is_some_and(|a| ui.alive(a) && ui.n(a).shown),
            p.slower,
            self.prac_sound().2,
            p.can_undo().map(|c| c.id.clone()).unwrap_or("none".into()),
            p.shape,
            ui.n(ui.root).children.iter().filter(|&&k| k != p.page && k != self.ch.top && k != ui.overlay && !ui.n(k).drag && ui.n(k).shown && self.vid.vol_pop.as_ref().map(|p| p.id) != Some(k) && !ui.n(k).layer.as_ref().is_some_and(|l| l.closing)).count(),
            self.t_practice_bar(ui),
        )
    }
}
