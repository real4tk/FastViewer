// What is inside a video beside its pictures and sound (beta.7): text subtitles and chapters. The reading is
// `fvcaptions::inside`; here: which track shows, its rows in the Subtitles menu, and the chapters on the time bar.
//
// A subtitle file beside the video or captions made before still come first, as always. Without those, the video's own
// subtitles show by themselves: the language picked last, else the app's, else what the file says. `--inside-old` =
// before (nothing inside is looked for), `--chapters-old` = no chapters on the bar.
use super::captions::cap_config;
use super::*;
use fvcaptions::inside::{Chapter, Inside, TextTrack};
use fvcaptions::{Cue, CueTrack, Source};
use std::sync::atomic::{AtomicBool, Ordering};

/// Menu ids: a track by its place in the list; the file or captions outside it.
pub(super) const M_TRACK_IN: u32 = 1400;
pub(super) const M_TRACK_OUT: u32 = 1499;
const MOST_TRACKS: usize = 90;

/// One answer of the "subtitles" thread: (ticket, video, lines and where they are from).
pub(super) type Found = (u64, PathBuf, Option<(Source, Vec<Cue>)>);

#[derive(Default)]
pub(super) struct InFile {
    /// What the file on screen has inside.
    pub has: Option<(PathBuf, Inside)>,
    pub found: Arc<Mutex<Option<(PathBuf, Inside)>>>,
    /// Picked this session: video -> its track.
    pub picked: HashMap<PathBuf, u64>,
    /// The subtitle file or captions this video has beside its own (to go back to).
    pub outside: Option<Source>,
    /// The same, found while a track inside was picked (its row stays in the menu): second code review, C5.
    pub outside_found: Arc<Mutex<Option<(PathBuf, Source)>>>,
    /// The thread reading for the file before stops.
    stop: Arc<AtomicBool>,
    /// The lines on screen are the first of more: the thread is still reading a file without an index.
    coming: Arc<AtomicBool>,
    /// The video's own English for the lines on screen, read on a thread: (ticket, lines).
    english: Arc<Mutex<Option<(u64, Option<Vec<Cue>>)>>>,
    /// The video whose own English was no use for these lines (Translate then translates them).
    no_english: Option<(PathBuf, u64)>,
}

/// "русский" -> "Русский"; unknown -> "".
fn own_name(lang: &str) -> String {
    use windows::Win32::Globalization::{GetLocaleInfoEx, LOCALE_SNATIVELANGUAGENAME};
    if lang.is_empty() {
        return String::new();
    }
    let mut b = [0u16; 128];
    let n = unsafe { GetLocaleInfoEx(&windows::core::HSTRING::from(lang), LOCALE_SNATIVELANGUAGENAME, Some(&mut b)) };
    let s = String::from_utf16_lossy(&b[..(n.max(1) - 1) as usize]);
    // (Windows calls a language it doesn't know "Unknown language (xx)")
    if s.contains('(') {
        return lang.into();
    }
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
}

/// "Русский", "English (SDH)", "Track 3".
fn track_label(t: &TextTrack, i: usize) -> String {
    let lang = own_name(&t.lang);
    let name = t.name.trim();
    let same = name.to_lowercase().contains(&lang.to_lowercase());
    match (lang.is_empty(), name.is_empty()) {
        (true, true) => fvlang::tf("track.n", &[("n", &(i + 1).to_string())]),
        (true, false) => name.into(),
        (false, true) => lang,
        (false, false) if same => name.into(),
        _ => format!("{lang} ({name})"),
    }
}

impl Viewer {
    /// Looks for the subtitles of `p` on a thread: picked or beside it or made before; then what is inside the video;
    /// and with nothing outside it, the track inside that suits best.
    pub(super) fn subs_look(&mut self, p: &Path, only_look: bool) {
        self.cap.inside.stop.store(true, Ordering::Relaxed);
        let stop = Arc::new(AtomicBool::new(false));
        self.cap.inside.stop = stop.clone();
        let coming = Arc::new(AtomicBool::new(false));
        self.cap.inside.coming = coming.clone();
        let (ticket, video, chosen, out, hwnd) = (self.cap.ticket, p.to_path_buf(), self.cap.chosen.get(p).cloned(), self.cap.found.clone(), self.hwnd);
        let (inside, picked) = (self.cap.inside.found.clone(), self.cap.inside.picked.get(p).copied());
        let beside = self.cap.inside.outside_found.clone();
        let last = self.s.line("subLang").unwrap_or_default().to_string();
        let near = self.vid.player.as_ref().map(|p| p.position()).unwrap_or(0.0);
        let store = cap_config().store;
        let old = util::flag("--inside-old");
        let _ = std::thread::Builder::new().name("subtitles".into()).spawn(move || {
            use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL};
            unsafe {
                let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
            }
            let post = || unsafe {
                let _ = PostMessageW(Some(HWND(hwnd as _)), crate::player::WM_APP_VIDEO, WPARAM(super::captions::MSG_SUBS_FOUND), LPARAM(0));
            };
            let tell = |r| {
                // (an answer for the file before never takes the place of the new file's: second code review, D13)
                let mut o = out.lock().unwrap();
                if o.as_ref().is_none_or(|o| o.0 <= ticket) {
                    *o = Some((ticket, video.clone(), r));
                }
                drop(o);
                post();
            };
            let mut answered = only_look;
            if picked.is_none() && !only_look {
                let r = fvcaptions::find_subtitles(&store, &video, chosen.as_deref());
                if r.is_some() || old {
                    answered = true;
                    tell(r);
                }
            }
            if old || stop.load(Ordering::Relaxed) {
                return;
            }
            if picked.is_some() && !only_look {
                // (back at a video whose track inside was picked: the .srt beside it was gone from the menu)
                if let Some((src, _)) = fvcaptions::find_subtitles(&store, &video, chosen.as_deref()) {
                    *beside.lock().unwrap() = Some((video.clone(), src));
                    post();
                }
            }
            unsafe {
                let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
            }
            let t = anim::now();
            let has = fvcaptions::inside::look(&video);
            if !has.tracks.is_empty() || !has.chapters.is_empty() {
                util::log(&format!("inside: {} text tracks, {} chapters in {} ({:.1} ms)", has.tracks.len(), has.chapters.len(), files::name(&video), (anim::now() - t) * 1e3));
            }
            let id = picked.filter(|p| has.tracks.iter().any(|t| t.id == *p)).or_else(|| fvcaptions::inside::best(&has.tracks, &[&last, fvlang::lang().code()]).map(|t| t.id));
            if stop.load(Ordering::Relaxed) {
                return;
            }
            *inside.lock().unwrap() = Some((video.clone(), has));
            post();
            if answered {
                return;
            }
            let Some(id) = id else { return tell(None) };
            let src = Source::Inside(id);
            let lines = |cues: &[Cue]| {
                let mut v = cues.to_vec();
                store.attach_english(&video, &src, &mut v);
                (!v.is_empty()).then(|| (src.clone(), v))
            };
            let mut part = |v: &[Cue]| {
                coming.store(true, Ordering::Relaxed);
                tell(lines(v));
                true
            };
            let all = fvcaptions::inside::read_track(&video, id, near, &stop, &mut part);
            // (tests: as if the file had no index and was read for 3 seconds, a part of the lines first)
            if let Some(v) = all.as_ref().filter(|_| util::flag("--slow-inside")) {
                part(&v[v.len() / 2..]);
                std::thread::sleep(std::time::Duration::from_secs(3));
            }
            if let Some(v) = all {
                tell(lines(&v));
            }
            coming.store(false, Ordering::Relaxed);
        });
    }

    /// The lines on screen are only the first of them, more are on their way (said): the editor, Translate and a copy with
    /// captions would work with half the list (second code review, C2 and D8).
    pub(super) fn subs_coming(&mut self, c: &mut Ctx) -> bool {
        let more = self.cap.inside.coming.load(Ordering::Relaxed) || matches!(self.cap.source, Some(Source::Inside(_))) && self.cap.found.lock().unwrap().as_ref().is_some_and(|f| f.0 == self.cap.ticket);
        if more {
            c.ui.toast(fvlang::t("sub.stillReading"), I_INFO);
        }
        more
    }

    /// What is inside the file arrived.
    pub(super) fn inside_found(&mut self, ui: &mut Ui) {
        if let Some((p, src)) = self.cap.inside.outside_found.lock().unwrap().take() {
            if self.vid.file.as_ref() == Some(&p) && self.cap.inside.outside.is_none() && !matches!(src, Source::Inside(_)) {
                self.cap.inside.outside = Some(src);
            }
        }
        let Some(r) = self.cap.inside.found.lock().unwrap().take() else { return };
        if self.vid.file.as_ref() == Some(&r.0) {
            self.cap.inside.has = Some(r);
            self.chapter_marks(ui);
        }
    }

    /// Another file comes: nothing of the one before stays.
    pub(super) fn inside_clear(&mut self, ui: &mut Ui) {
        self.cap.inside.stop.store(true, Ordering::Relaxed);
        self.cap.inside.has = None;
        self.cap.inside.outside = None;
        self.chapter_marks(ui);
    }

    fn inside_now(&self) -> Option<&Inside> {
        self.cap.inside.has.as_ref().filter(|h| self.vid.file.as_ref() == Some(&h.0)).map(|h| &h.1)
    }

    // ------------------------------------------------------------------ the Subtitles menu

    /// The choices, when there is something to choose: every track inside, and the file beside the video or the
    /// captions made for it.
    pub(super) fn subs_track_rows(&self) -> Vec<MenuItem> {
        let Some(h) = self.inside_now() else { return Vec::new() };
        let out = self.cap.inside.outside.as_ref();
        if h.tracks.is_empty() || h.tracks.len() + (out.is_some() as usize) < 2 && self.has_subs() {
            return Vec::new();
        }
        let shown = self.cap.source.as_ref().filter(|_| self.has_subs());
        let mut v = Vec::new();
        if let Some(o) = out {
            let label = match o {
                Source::File(f) => files::name(f),
                _ => fvlang::t("sub.fromAuto").into(),
            };
            v.push(MenuItem::check(M_TRACK_OUT, &label, shown == Some(o)));
        }
        let mut seen: HashMap<String, usize> = HashMap::new();
        for (i, t) in h.tracks.iter().enumerate().take(MOST_TRACKS) {
            let label = track_label(t, i);
            let n = seen.entry(label.clone()).and_modify(|n| *n += 1).or_insert(1);
            let label = if *n > 1 { format!("{label} {n}") } else { label };
            v.push(MenuItem::check(M_TRACK_IN + i as u32, &label, shown == Some(&Source::Inside(t.id))));
        }
        v
    }

    /// The name of the track the lines are from (the subtitle editor says it).
    pub(super) fn inside_label(&self, id: u64) -> String {
        self.inside_now().and_then(|h| h.tracks.iter().enumerate().find(|t| t.1.id == id)).map(|(i, t)| track_label(t, i)).unwrap_or_else(|| fvlang::t("cap.subtitles").into())
    }

    /// A row of `subs_track_rows` was picked. True if it was one.
    pub(super) fn track_pick(&mut self, c: &mut Ctx, item: u32) -> bool {
        let Some(video) = self.cur.clone().filter(|p| self.vid.file.as_ref() == Some(p)) else { return false };
        if item == M_TRACK_OUT {
            self.cap.inside.picked.remove(&video);
        } else {
            let Some(t) = item.checked_sub(M_TRACK_IN).and_then(|i| self.inside_now()?.tracks.get(i as usize)).cloned() else { return false };
            self.cap.inside.picked.insert(video.clone(), t.id);
            if !t.lang.is_empty() {
                self.s.set_line("subLang", &t.lang);
            }
        }
        if !self.subs_on() {
            self.s.set_line("subs", "1");
        }
        self.save();
        self.subs_find(c.ui, &video);
        self.sync_video_ui(c.ui);
        true
    }

    /// "Translate to English" while the video has English subtitles itself: those, line by line at the same moment.
    /// True when it did.
    pub(super) fn english_inside(&mut self, c: &mut Ctx) -> bool {
        let Some(Source::Inside(now)) = self.cap.source.clone() else { return false };
        let (Some(h), Some(video)) = (self.inside_now(), self.cap.file.clone()) else { return false };
        let en: Vec<TextTrack> = h.tracks.iter().filter(|t| t.lang == "en" && t.id != now).cloned().collect();
        if h.tracks.iter().any(|t| t.id == now && t.lang == "en") {
            return false;
        }
        let Some(id) = fvcaptions::inside::best(&en, &["en"]).map(|t| t.id) else { return false };
        if self.cap.inside.no_english.as_ref() == Some(&(video.clone(), now)) {
            return false;
        }
        // (its lines are where the index says; a file without one is walked, as long as that takes: on a thread, it held
        // the window for seconds: second code review, C3 and D7)
        let (ticket, out, stop, hwnd) = (self.cap.ticket, self.cap.inside.english.clone(), self.cap.inside.stop.clone(), self.hwnd);
        let _ = std::thread::Builder::new().name("own english".into()).spawn(move || {
            let r = fvcaptions::inside::read_track(&video, id, 0.0, &stop, &mut |_| true);
            if util::flag("--slow-inside") {
                std::thread::sleep(std::time::Duration::from_secs(3));
            }
            *out.lock().unwrap() = Some((ticket, r));
            unsafe {
                let _ = PostMessageW(Some(HWND(hwnd as _)), crate::player::WM_APP_VIDEO, WPARAM(super::captions::MSG_SUBS_FOUND), LPARAM(0));
            }
        });
        true
    }

    /// The video's own English was read: beside the lines on screen; when it is no use, the lines are translated.
    pub(super) fn english_inside_done(&mut self, c: &mut Ctx) {
        let Some((ticket, lines)) = self.cap.inside.english.lock().unwrap().take() else { return };
        let (Some(video), Some(Source::Inside(now))) = (self.cap.file.clone(), self.cap.source.clone()) else { return };
        if ticket != self.cap.ticket {
            return;
        }
        if !lines.is_some_and(|l| self.english_beside(c, &video, now, l)) {
            self.cap.inside.no_english = Some((video, now));
            self.caps_translate(c);
        }
    }

    fn english_beside(&mut self, c: &mut Ctx, video: &Path, now: u64, lines: Vec<Cue>) -> bool {
        let (en, by) = (CueTrack::new(lines), self.subplay.by);
        let Some(t) = self.cap.track.as_mut() else { return false };
        let mut n = 0;
        for i in 0..t.len() {
            let Some(q) = t.cue_mut(i) else { continue };
            let said: Vec<&str> = en
                .cues()
                .iter()
                .filter(|e| {
                    let (from, to) = (q.from - by, q.to - by);
                    let (over, mid) = (e.to.min(to) - e.from.max(from), (e.from + e.to) / 2.0);
                    over > 0.0 && (mid >= from && mid <= to || over > 0.5 * (to - from))
                })
                .map(|e| e.text.as_str())
                .collect();
            if !said.is_empty() {
                q.en = Some(said.join("\n"));
                n += 1;
            }
        }
        if n == 0 {
            return false;
        }
        let _ = cap_config().store.keep_english(video, &Source::Inside(now), &self.subs_untimed());
        self.english_to_edited();
        util::log(&format!("inside: {n} lines got the video's own English"));
        self.s.set_line("subsEn", "1");
        self.s.set_line("subs", "1");
        self.save();
        self.subs_draw(c.ui);
        self.sync_video_ui(c.ui);
        true
    }

    // ------------------------------------------------------------------ chapters

    /// The chapters' places on the time bar.
    pub(super) fn chapter_marks(&self, ui: &mut Ui) {
        let d = self.vid.player.as_ref().map(|p| p.duration()).unwrap_or(0.0);
        let at: Vec<f32> = match self.inside_now().filter(|_| d > 0.0 && !util::flag("--chapters-old")) {
            Some(h) => h.chapters.iter().filter(|c| c.at > 0.5 && c.at < d - 0.5).map(|c| (c.at / d) as f32).collect(),
            None => Vec::new(),
        };
        if ui.chapters == at {
            return;
        }
        ui.chapters = at;
        if let Some(s) = self.ch.vseek.filter(|&s| ui.alive(s)) {
            ui.changed(s);
        }
    }

    /// The video's time at `x` on the time bar: a chapter's start when `x` is within 4 of it (Shift: exactly there).
    pub(super) fn seek_time(&self, ui: &Ui, s: Id, x: f32) -> Option<f64> {
        let d = self.vid.player.as_ref().map(|p| p.duration()).filter(|d| *d > 0.0)?;
        let v = ui.slider_at(s, x) as f64;
        if !super::subedit::shift_down() && !ui.chapters.is_empty() {
            // (how far 4 is on this bar: the ends of the line are not the ends of the node)
            let near = (ui.slider_at(s, x + 4.0) as f64 - v).max(v - ui.slider_at(s, x - 4.0) as f64);
            let c = ui.chapters.iter().map(|c| *c as f64 * 1000.0).min_by(|a, b| (a - v).abs().total_cmp(&(b - v).abs())).filter(|c| (c - v).abs() <= near);
            if let Some(c) = c.and_then(|c| self.chapters().iter().map(|x| x.at).min_by(|a, b| (a / d * 1000.0 - c).abs().total_cmp(&(b / d * 1000.0 - c).abs()))) {
                return Some(c);
            }
        }
        Some(v / 1000.0 * d)
    }

    pub(super) fn chapters(&self) -> &[Chapter] {
        self.inside_now().filter(|_| !util::flag("--chapters-old")).map(|h| h.chapters.as_slice()).unwrap_or(&[])
    }

    /// The name of the chapter `t` is in ("" = none, or it has no name).
    pub(super) fn chapter_name(&self, t: f64) -> &str {
        self.chapters().iter().rev().find(|c| c.at <= t + 0.02).map(|c| c.name(fvlang::lang().code())).unwrap_or("")
    }

    // ------------------------------------------------------------------ tests

    pub fn t_inside(&self, ui: &Ui) -> String {
        let src = match self.cap.source.as_ref().filter(|_| self.has_subs()) {
            None => "-".into(),
            Some(Source::Inside(i)) => format!("in{i}"),
            Some(Source::File(f)) => files::name(f).replace(' ', "_"),
            Some(s) => format!("{s:?}"),
        };
        let has = self.inside_now();
        let say = |s: &str| if s.is_empty() { "-".to_string() } else { s.replace([' ', '\n'], "_") };
        format!(
            "subsrc={src} intracks={} chapters={} marks={} subtext={} subenglish={} wordcard={}",
            has.map(|h| h.tracks.len()).unwrap_or(0),
            has.map(|h| h.chapters.len()).unwrap_or(0),
            ui.chapters.len(),
            say(&self.cap.drawn.1),
            say(&self.cap.drawn.2),
            say(&self.t_word_card(ui).map(|k| k.0).unwrap_or_default()),
        )
    }
}
