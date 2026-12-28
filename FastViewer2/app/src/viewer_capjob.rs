// Caption jobs (phase 4c): "Make captions automatically" (Whisper / Parakeet, 1.x's Captions.cs MakeCaptions) and
// "Translate to English" (1.x's Translate.cs), run by fvcaptions on its own thread. Like the editor's jobs: ONE job at
// a time (an editor job or a caption job), the window polls 10 times a second, the editor's card at the top shows the
// step, a filling line and Cancel. Lines show on the video as soon as they are written (1.x); the finished list
// replaces them. A missing add-on gets 1.x's offer ("... need a one-time download of N MB.") with Download.
use super::*;
use super::editor::CardAct;
use fvcaptions::{AddonId, Cue, CueTrack, Event, Source};

#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum CapKind {
    Make,
    Translate,
    /// Make smoother (viewer_smooth.rs).
    Smooth,
}

/// What runs after an add-on arrives.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Then {
    Make,
    Translate,
    /// Make smoother, 2x or 4x (phase 5: its RIFE add-on).
    Smooth(u32),
    /// The word card (beta.5: the dictionary).
    Word,
}

pub(super) struct CapRun {
    pub handle: Option<fvcaptions::Handle>,
    pub kind: CapKind,
    pub video: PathBuf,
    pub events: Arc<Mutex<Vec<Event>>>,
    /// The lines written so far (Make); the lines being translated, their English filled in as it comes (Translate).
    pub live: Vec<Cue>,
    /// Where the lines being translated came from (their English is kept under that name).
    pub source: Option<Source>,
    pub t0: f64,
    pub cancelled: bool,
    pub what: &'static str,
    pub logged_pct: i32,
}

impl Viewer {
    /// A caption job is running.
    pub(super) fn cap_busy(&self) -> bool {
        self.cap.job.is_some()
    }

    /// Video "..." > Subtitles > Make captions automatically / Make the captions again.
    pub(super) fn caps_make(&mut self, c: &mut Ctx) {
        let failed = self.cur.as_ref().and_then(|p| self.slots.get(p)).map(|s| s.failed.is_some()).unwrap_or(false);
        let Some(video) = self.cur.clone().filter(|_| self.is_av() && !failed) else { return };
        if self.any_job_busy(c) || self.subed_blocks(c) {
            return;
        }
        let cfg = super::captions::cap_config();
        if !cfg.addons.installed(AddonId::Whisper) {
            self.addon_offer(c, AddonId::Whisper, Then::Make);
            return;
        }
        let mut job = fvcaptions::CaptionJob::new(&video);
        job.language = self.s.line("captionLang").filter(|v| fvcaptions::whisper::LANGUAGE_CODES.contains(v)).unwrap_or("auto").to_string();
        job.engine = fvcaptions::Engine::from_setting(self.s.line("captionEngine").and_then(|v| v.parse().ok()).unwrap_or(0));
        util::log(&format!("captions: make for {} (language {}, engine {:?})", files::name(&video), job.language, job.engine));
        self.cap_start(c, fvcaptions::Job::Captions(job), CapKind::Make, video, fvlang::t("cap.making"), cfg);
    }

    /// Any other job run like a caption job (Make smoother).
    pub(super) fn cap_start_job(&mut self, c: &mut Ctx, job: fvcaptions::Job, kind: CapKind, video: PathBuf, what: &'static str) {
        self.cap_start(c, job, kind, video, what, super::captions::cap_config());
    }

    fn cap_start(&mut self, c: &mut Ctx, job: fvcaptions::Job, kind: CapKind, video: PathBuf, what: &'static str, cfg: fvcaptions::Config) {
        let events: Arc<Mutex<Vec<Event>>> = Arc::new(Mutex::new(Vec::new()));
        let (ev2, hwnd) = (events.clone(), self.hwnd);
        let h = fvcaptions::start(job, cfg, move |e| {
            // progress is polled; lines and English are told at once (they show on the video)
            let tell = !matches!(e, Event::Progress(_));
            if tell {
                ev2.lock().unwrap().push(e);
                unsafe {
                    let _ = PostMessageW(Some(HWND(hwnd as _)), crate::player::WM_APP_VIDEO, WPARAM(super::captions::MSG_CAP_EVENT), LPARAM(0));
                }
            }
        });
        let (live, source) = if kind == CapKind::Translate { (self.subs_untimed(), self.cap.source.clone()) } else { (Vec::new(), None) };
        self.cap.job = Some(CapRun { handle: Some(h), kind, video, events, live, source, t0: anim::now(), cancelled: false, what, logged_pct: -1 });
        self.card_show(c.ui, &format!("{what}..."), Some(0.0), &[(fvlang::t("trim.cancel"), CardAct::Cancel)], 0.0);
    }

    /// One thing at a time: an editor job, a turn being saved, a caption job, an add-on downloading.
    pub(super) fn any_job_busy(&mut self, c: &mut Ctx) -> bool {
        if let Some(r) = &self.cap.job {
            c.ui.toast(&fvlang::tf("card.oneAtATime", &[("what", &r.what.to_string())]), I_INFO);
            return true;
        }
        if self.cap.getting.is_some() {
            c.ui.toast(fvlang::t("addon.stillDownloading"), I_INFO);
            return true;
        }
        self.job_busy(c)
    }

    /// Lines / English told by the job (WM_APP_VIDEO MSG_CAP_EVENT).
    pub(super) fn cap_events(&mut self, c: &mut Ctx) {
        let Some(run) = self.cap.job.as_mut() else { return };
        let evs: Vec<Event> = std::mem::take(&mut *run.events.lock().unwrap());
        if evs.is_empty() || run.cancelled {
            return;
        }
        let video = run.video.clone();
        let mut lines_changed = false;
        let translate = run.kind == CapKind::Translate;
        let mut english: Vec<(usize, String)> = Vec::new();
        for e in evs {
            match e {
                Event::Line(cue) => {
                    run.live.push(cue);
                    lines_changed = true;
                }
                Event::English { index, text } if run.kind == CapKind::Translate => {
                    if let Some(c) = run.live.get_mut(index) {
                        c.en = Some(text.clone());
                    }
                    english.push((index, text));
                }
                Event::LinesReset => {
                    run.live.clear();
                    lines_changed = true;
                }
                Event::English { index, text } => english.push((index, text)),
                Event::Progress(_) => {}
            }
        }
        let here = self.cur.as_deref() == Some(video.as_path()) && self.cap.file.as_deref() == Some(video.as_path());
        if lines_changed && here && !translate {
            // each line shows as soon as it exists, while the rest is still being written (1.x)
            let live = self.cap.job.as_ref().unwrap().live.clone();
            self.cap.ticket += 1;
            if !self.subs_on() {
                self.s.set_line("subs", "1");
                self.save();
            }
            self.cap.track = Some(CueTrack::new(live));
            self.cap.source = Some(Source::Auto);
            self.subplay.by = 0.0;
            self.subs_draw(c.ui);
            self.sync_video_ui(c.ui);
        }
        // (another track or file picked while it runs: those lines are not the ones translated: second code review, D4)
        let same = self.cap.job.as_ref().is_some_and(|r| r.kind != CapKind::Translate || r.source == self.cap.source && self.cap.track.as_ref().is_some_and(|t| t.len() == r.live.len()));
        if !english.is_empty() && here && same {
            self.subs_english_arrived(c, &english);
        }
    }

    /// Every 0.1 s while a caption job runs (from jobs_tick): the card follows; a finished job is taken in.
    pub(super) fn caps_tick(&mut self, c: &mut Ctx) {
        self.addon_tick(c);
        let Some(run) = self.cap.job.as_mut() else { return };
        let Some(h) = run.handle.as_ref() else { return };
        if !h.finished() {
            if run.cancelled {
                return;
            }
            let p = h.progress();
            let step = if p.step.is_empty() { format!("{}...", run.what) } else { fvlang::message(&p.step) };
            let text = fvlang::tf("card.progress", &[("what", &step.to_string()), ("pct", &(fvlang::fmt::percent((p.fraction * 100.0).floor())).to_string())]);
            let pct = (p.fraction * 100.0).floor() as i32;
            if pct != run.logged_pct {
                run.logged_pct = pct;
                util::log(&format!("captions: progress {:.1} s: {pct}% ({step})", anim::now() - run.t0));
            }
            if let Some(card) = &self.ed.card {
                c.ui.set_text(card.label, &text);
                c.ui.set_progress(card.bar, Some(p.fraction as f32));
            }
            return;
        }
        // the last lines told before the end
        self.cap_events(c);
        let mut run = self.cap.job.take().unwrap();
        let r = run.handle.take().unwrap().wait();
        let took = anim::now() - run.t0;
        let video = run.video.clone();
        let here = self.cur.as_deref() == Some(video.as_path());
        let song = files::media_of(&video) == Some(Media::Music);
        let r = if run.cancelled { Err(fvcaptions::Error::Cancelled) } else { r };
        match r {
            Ok(fvcaptions::Done::Captions(cap)) => {
                util::log(&format!("captions: done in {took:.1} s: {} lines, {} ({}), language {}, how: {}", cap.cues.len(), cap.engine, cap.saved.as_ref().map(|p| p.display().to_string()).unwrap_or_default(), cap.language, cap.how));
                self.cap.t_last = Some(format!("done: {} lines, {}", cap.cues.len(), cap.engine));
                let msg = fvlang::message(&cap.message(song));
                if cap.cues.is_empty() {
                    if here && self.cap.source == Some(Source::Auto) {
                        self.subs_find(c.ui, &video); // the half-made ones go
                    }
                    self.card_show(c.ui, &msg, None, &[], anim::now() + 6.0);
                } else {
                    self.subs_timing_saved(&video, &Source::Auto); // (made anew: right by themselves)
                    if cap.saved.is_none() {
                        // (not kept: they stay for this session, and the editor's Save still can)
                        self.edited_drop(&video, &Source::Auto);
                        self.cap.edited.push((video.clone(), Source::Auto, cap.cues.clone()));
                    }
                    if here {
                        self.cap.ticket += 1;
                        if !self.subs_on() {
                            self.s.set_line("subs", "1");
                            self.save();
                        }
                        self.cap.file = Some(video.clone());
                        self.cap.track = Some(CueTrack::new(cap.cues));
                        self.cap.source = Some(Source::Auto);
                        self.subplay.by = 0.0;
                        self.subs_draw(c.ui);
                        self.sync_video_ui(c.ui);
                    }
                    self.card_show(c.ui, &msg, None, &[], anim::now() + 6.0);
                }
            }
            Ok(fvcaptions::Done::Smoothed(sm)) => self.smooth_done(c, sm, took),
            Ok(fvcaptions::Done::Translated(t)) => {
                let done = self.translate_keep(&run);
                util::log(&format!("captions: translate: done in {took:.1} s on the {}: {} new, {done} of {} lines in English", t.on, t.done, run.live.len()));
                self.cap.t_last = Some(format!("translated {done} of {} on the {}", run.live.len(), t.on));
                self.card_show(c.ui, &fvlang::tf("cap.englishReady", &[("done", &done.to_string())]), None, &[], anim::now() + 6.0);
            }
            Err(fvcaptions::Error::Cancelled) if run.kind == CapKind::Translate => {
                let done = self.translate_keep(&run);
                util::log(&format!("captions: translate: cancelled, {done} lines in English kept"));
                self.cap.t_last = Some(format!("cancelled, {done} in English"));
                self.card_show(c.ui, &fvlang::tf("cap.stoppedKept", &[("done", &done.to_string())]), None, &[], anim::now() + 4.0);
            }
            Err(fvcaptions::Error::Cancelled) => {
                util::log(&format!("captions: {}: cancelled", run.what));
                self.cap.t_last = Some("cancelled".into());
                if run.kind == CapKind::Make && here && self.cap.source == Some(Source::Auto) {
                    self.subs_find(c.ui, &video); // the half-made ones go (the ones made before come back)
                }
                self.card_show(c.ui, fvlang::t("card.canceled"), None, &[], anim::now() + 4.0);
            }
            Err(fvcaptions::Error::NeedsAddon(a)) => {
                util::log(&format!("captions: {}: needs the add-on {:?}", run.what, a));
                self.cap.t_last = Some(format!("needs {a:?}"));
                self.card_close(c.ui);
                self.addon_offer(c, a, if run.kind == CapKind::Make { Then::Make } else { Then::Translate });
            }
            Err(fvcaptions::Error::Failed { message, detail }) => {
                if run.kind == CapKind::Translate {
                    self.translate_keep(&run);
                }
                util::log(&format!("captions: {}: FAILED: {message} ({detail})", run.what));
                self.cap.t_last = Some(format!("failed: {message}"));
                if run.kind == CapKind::Make && here && self.cap.source == Some(Source::Auto) {
                    self.subs_find(c.ui, &video);
                }
                self.card_error(c.ui, &fvlang::message(&message));
            }
        }
    }

    /// Cancel on the card (or the window closing).
    pub(super) fn cap_cancel(&mut self, c: &mut Ctx) -> bool {
        if let Some(r) = self.cap.job.as_mut() {
            r.cancelled = true;
            if let Some(h) = r.handle.as_ref() {
                h.cancel();
            }
            if let Some(k) = &self.ed.card {
                c.ui.set_text(k.label, fvlang::t("card.canceling"));
            }
            return true;
        }
        if self.cap.getting.as_ref().is_some_and(|g| g.on_card) && self.addon_cancel(c) {
            return true;
        }
        false
    }

    /// The window is closing: a running caption job stops and is waited for (its helpers end, its temp goes).
    pub(super) fn caps_close(&mut self) {
        if let Some(mut r) = self.cap.job.take() {
            if let Some(h) = r.handle.take() {
                h.cancel();
                let _ = h.wait();
            }
        }
        self.addon_close();
        self.fix_close();
    }

    /// The card's due time: 0.1 s while a caption job or a download runs.
    pub(super) fn caps_due(&self) -> f64 {
        if self.cap.job.is_some() || self.cap.getting.is_some() { anim::now() + 0.1 } else { f64::INFINITY }
    }

    // ------------------------------------------------------------------ English (1.x's Translate.cs)

    /// Video "..." > Subtitles > Translate to English / Finish the English translation: from the line being watched
    /// to the end, then the start (1.x).
    pub(super) fn caps_translate(&mut self, c: &mut Ctx) {
        let Some(video) = self.cur.clone().filter(|_| self.has_subs()) else { return };
        if self.any_job_busy(c) || self.subed_blocks(c) || self.subs_coming(c) {
            return;
        }
        if self.english_inside(c) {
            return;
        }
        let cfg = super::captions::cap_config();
        if !cfg.addons.installed(AddonId::Translate) {
            self.addon_offer(c, AddonId::Translate, Then::Translate);
            return;
        }
        let track = self.cap.track.as_ref().unwrap();
        let at = self.vid.player.as_ref().map(|p| p.position()).unwrap_or(0.0);
        let n_lines = track.len();
        let cues = track.cues();
        let here = cues.iter().position(|q| q.to > at).unwrap_or(0);
        let job = fvcaptions::TranslateJob::new(cues, here);
        if job.have.iter().zip(cues).all(|(h, q)| *h || q.text.trim().is_empty()) {
            c.ui.toast(fvlang::t("cap.alreadyEnglish"), I_DONE);
            return;
        }
        if !self.subs_en() {
            self.s.set_line("subsEn", "1");
            self.save();
        }
        if !self.subs_on() {
            self.s.set_line("subs", "1");
            self.save();
        }
        util::log(&format!("captions: translate {} lines of {} from line {here}", n_lines, files::name(&video)));
        self.cap_start(c, fvcaptions::Job::Translate(job), CapKind::Translate, video, fvlang::t("cap.translating"), cfg);
        self.sync_video_ui(c.ui);
    }

    /// The English of some lines arrived: the lines on screen get it at once.
    pub(super) fn subs_english_arrived(&mut self, c: &mut Ctx, english: &[(usize, String)]) {
        if let Some(t) = self.cap.track.as_mut() {
            for (i, e) in english {
                if let Some(q) = t.cue_mut(*i) {
                    q.en = Some(e.clone());
                }
            }
        }
        self.english_to_edited();
        self.subs_draw(c.ui);
    }

    /// The English of the lines on screen goes to the unsaved changes of the same lines too (it was gone at the next file:
    /// second code review, D3).
    pub(super) fn english_to_edited(&mut self) {
        let (Some(v), Some(src), Some(t)) = (self.cap.file.clone(), self.cap.source.clone(), self.cap.track.as_ref()) else { return };
        let now: Vec<(String, Option<String>)> = t.cues().iter().map(|q| (q.text.clone(), q.en.clone())).collect();
        if let Some(e) = self.edited_at(&v, &src) {
            for (q, (text, en)) in e.iter_mut().zip(now) {
                if q.text == text && en.is_some() {
                    q.en = en;
                }
            }
        }
    }

    /// What was translated is kept, also after Cancel (next time only the rest). Returns how many lines have English.
    fn translate_keep(&mut self, run: &CapRun) -> usize {
        let done = run.live.iter().filter(|q| q.en.as_ref().is_some_and(|e| !e.is_empty())).count();
        if let Some(src) = &run.source {
            match super::captions::cap_config().store.keep_english(&run.video, src, &run.live) {
                Ok(p) => util::log(&format!("captions: English kept in {}", p.map(|p| p.display().to_string()).unwrap_or_default())),
                Err(e) => util::log(&format!("captions: English NOT kept: {e}")),
            }
        }
        done
    }

    /// The lines have some English.
    pub(super) fn subs_has_english(&self) -> bool {
        self.has_subs() && self.cap.track.as_ref().is_some_and(|t| t.cues().iter().any(|q| q.en.as_ref().is_some_and(|e| !e.is_empty())))
    }
    /// Every line with words has English.
    pub(super) fn subs_all_english(&self) -> bool {
        self.subs_has_english() && self.cap.track.as_ref().is_some_and(|t| t.cues().iter().all(|q| q.en.as_ref().is_some_and(|e| !e.is_empty()) || q.text.trim().is_empty()))
    }

    /// Show original / Show English (one of them always shows, 1.x).
    pub(super) fn subs_toggle_lang(&mut self, c: &mut Ctx, english: bool) {
        let (mut o, mut e) = (self.subs_orig(), self.subs_en());
        if english {
            e = !e;
            if !o && !e {
                o = true;
            }
        } else {
            o = !o;
            if !o && !e {
                e = true;
            }
        }
        self.s.set_line("subsOrig", if o { "1" } else { "0" });
        self.s.set_line("subsEn", if e { "1" } else { "0" });
        self.save();
        self.subs_draw(c.ui);
        if !self.bars_shown {
            let msg = if english { if e { fvlang::t("cap.enOn") } else { fvlang::t("cap.enOff") } } else if o { fvlang::t("cap.origOn") } else { fvlang::t("cap.origOff") };
            c.ui.toast(msg, '\u{E7F0}');
        }
    }

    /// Save captions as a file... / Save English as a file... (an .srt next to the video, 1.x).
    pub(super) fn subs_save_as(&mut self, c: &mut Ctx, english: bool) {
        let (Some(video), Some(track)) = (self.cap.file.clone(), self.cap.track.as_ref()) else { return };
        let cues: Vec<Cue> = if english {
            track.cues().iter().filter(|q| q.en.as_ref().is_some_and(|e| !e.is_empty())).map(|q| Cue { text: q.en.clone().unwrap_or_default(), en: None, ..q.clone() }).collect()
        } else {
            track.cues().to_vec()
        };
        if cues.is_empty() {
            return;
        }
        let dir = video.parent().map(|p| p.to_path_buf()).unwrap_or_default();
        let stem = super::editor::stem_of(&video);
        let name = if english { format!("{stem}.en") } else { stem };
        let Some(target) = super::editor::ask_save(self.hwnd, &dir, &name, "srt", fvlang::t("cap.srtType")) else { return };
        // (a .vtt chosen there gets WebVTT, as in the subtitle editor; through a temporary file: half a file never stays)
        let tmp = PathBuf::from(format!("{}.fvsubs.tmp", target.display()));
        let vtt = target.extension().is_some_and(|e| e.eq_ignore_ascii_case("vtt"));
        let made = if vtt { fvcaptions::subs::write_text(&tmp, &fvcaptions::subs::to_vtt(&cues)) } else { fvcaptions::subs::write_srt(&tmp, &cues) }.map_err(|e| e.to_string());
        let made = made.and_then(|_| {
            std::fs::rename(&tmp, &target).map_err(|e| {
                let _ = std::fs::remove_file(&tmp);
                fvengine::plain_io("The new file can't be saved under that name", &e)
            })
        });
        match made {
            Ok(()) => c.ui.toast(&fvlang::tf("card.saved", &[("name", &(files::name(&target)).to_string())]), I_DONE),
            Err(e) => c.ui.toast(&fvlang::tf("toast.cantSave", &[("why", &crate::util::why(&e.to_string()))]), '\u{E783}'),
        }
    }

    // ------------------------------------------------------------------ tests
    pub fn t_cap_make(&mut self, c: &mut Ctx) {
        self.caps_make(c);
    }
    pub fn t_cap_translate(&mut self, c: &mut Ctx) {
        self.caps_translate(c);
    }
    /// Lines with English now.
    pub fn t_subs_english(&self) -> usize {
        self.cap.track.as_ref().map(|t| t.cues().iter().filter(|q| q.en.as_ref().is_some_and(|e| !e.is_empty())).count()).unwrap_or(0)
    }
    pub fn t_cap_running(&self) -> bool {
        self.cap.job.is_some()
    }
    pub fn t_cap_last(&self) -> Option<String> {
        self.cap.t_last.clone()
    }
    pub fn t_cap_cancel(&mut self, c: &mut Ctx) {
        self.cap_cancel(c);
    }
}
