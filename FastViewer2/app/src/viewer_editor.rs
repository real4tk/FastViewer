// The editor's jobs (phase 4b, 4 Dec 2026): FastViewer2-engine connected. ONE job at a time on the engine's own
// thread (`fvengine::start`); the window only polls its progress 10 times a second, so switching files stays
// instant while a job runs. A card at the top shows the step, a filling line and Cancel; when done: what was made
// and "Show in folder" (and "Copy to paste" after a GIF / Send to Discord); a failure shows the engine's plain message
// as it is. Save windows open next to the file (`ask_save`); tests pass `--save-to <folder>` instead.
//
// Also here: Make compatible copy (whole file), Save a frame (PNG, as shown), saving a VIDEO's turn into the file
// (photos: rotations.rs), Convert to JPG / PNG, and the background `probe` the trim bar and the menus read.
use super::*;
use std::sync::Arc;

pub(super) const I_SCISSORS: char = '\u{E8C6}';
pub(super) const I_CROP: char = '\u{E7A8}';
/// Send to Discord = shrink to fit: four arrows pointing in (round 4: no Discord logo, no brand logos in the
/// app, a compress icon instead; was the logo, before that Segoe's thin paper plane)
pub(super) const I_DISCORD: char = '\u{F1E0}';
/// Make GIF: a loop round a play triangle (round 4: the letters beside the word read "GIF GIF")
pub(super) const I_GIF: char = '\u{F1E1}';
pub(super) const I_REPLACE: char = '\u{E8AB}';
pub(super) const I_SOUND: char = '\u{E767}';
pub(super) const I_ERROR: char = '\u{E7BA}';
pub(super) const I_CANCEL: char = '\u{E711}';

#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum CardAct {
    Cancel,
    Show,
    Copy,
    Close,
    /// Download the add-on offered (captions, translation).
    Get,
    /// "Save as..." for subtitle changes left unsaved (the subtitle editor).
    SaveSubs,
    /// "Open it": the new file in the viewer (Make smoother, 1.x).
    Open,
    /// The updater's card and the error report (viewer_system.rs, phase 4d).
    Update,
    WhatsNew,
    UpdateCancel,
    CopyReport,
    GoBack,
    /// "Make a playable copy" (a video whose sound Windows can't open, phase 5).
    MakePlayable,
    /// Undo after Delete: the file back from the Recycle Bin (agent round, 19 Dec 2026).
    UndoDelete,
    /// Undo after taking a word out of My words.
    UndoWord,
}

/// What follows when a job finishes.
#[derive(Clone, Debug)]
pub(super) enum After {
    /// A new file: "Saved <name>" + Show in folder.
    Saved,
    /// Send to Discord / GIF: the file goes on the clipboard (Ctrl+V pastes it).
    Clipboard,
    /// Replace original: the clip takes the file's place (the safe swap runs on its own thread afterwards).
    /// `from` / `to`: the part of the original (None = to its end), `part`: how long the pictures of it are when saved.
    Replace { file: PathBuf, tracks: Option<usize>, part: f64, from: f64, to: Option<f64> },
    /// Crop "Save": the cropped copy takes the file's place, the original to the Recycle Bin.
    CropSave { file: PathBuf },
}

pub(super) struct Run {
    pub handle: Option<fvengine::Handle>,
    pub what: String,
    pub src: PathBuf,
    pub dst: PathBuf,
    pub after: After,
    pub t0: f64,
    /// The swap after a Replace / crop Save, running on its own thread: its answer (None = still running).
    pub swap: Option<Arc<Mutex<Option<Result<(), String>>>>>,
    pub outcome: String,
    /// A saved video's length as told on the cards (" (3.0 s)"; empty for other saves).
    pub secs: String,
    /// Cancel was pressed: whatever the engine still finished is thrown away (never swapped in).
    pub cancelled: bool,
    /// The save goes over a file that was there: a job that finished just as Cancel came has replaced it, so its
    /// result stays (removing it would leave neither; code review, 21 Dec 2026).
    pub over: bool,
    /// What the health log counts it as (FastViewer2-health), and the source's size then.
    pub health: (fvhealth::Saved, u64),
    /// The video's sound is left out (Replace original without sound): the cards say so (not told by `what`'s words,
    /// which are translated).
    pub mute: bool,
    /// At its own speed (the sound tracks' lengths can be compared then).
    pub plain_speed: bool,
}

/// A video's turn being saved into it: the turned copy is made on a thread (stage 0), then the players let go and
/// the copy is swapped in on another thread (stage 1).
pub(super) struct TurnSave {
    pub p: PathBuf,
    pub turn: i32,
    pub tmp: PathBuf,
    pub ans: Arc<Mutex<Option<Result<(), String>>>>,
    pub stage: u8,
    pub at: Option<(f64, bool)>,
}

/// `a` and `b` are the same file (any case, any spelling): a save must never write over its own source.
pub(super) fn same_file(a: &Path, b: &Path) -> bool {
    if a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase() {
        return true;
    }
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(x), Ok(y)) => x.to_string_lossy().to_lowercase() == y.to_string_lossy().to_lowercase(),
        _ => false,
    }
}

/// A temporary name next to the file that isn't taken ("<file>.fvtrim.tmp", then "<file>.fvtrim2.tmp"...).
pub(super) fn free_temp(file: &Path, tag: &str, ext: &str) -> PathBuf {
    let base = file.to_string_lossy().to_string();
    let stem = file.with_extension("").to_string_lossy().to_string();
    for n in 1..100 {
        let k = if n == 1 { String::new() } else { n.to_string() };
        let p = if ext.is_empty() { PathBuf::from(format!("{base}.{tag}{k}.tmp")) } else { PathBuf::from(format!("{stem}.{tag}{k}.{ext}")) };
        if !p.exists() {
            return p;
        }
    }
    PathBuf::from(format!("{base}.{tag}{}.tmp", std::process::id()))
}

fn com_sta() {
    unsafe {
        let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED);
    }
}

pub(super) struct Card {
    pub id: Id,
    pub label: Id,
    pub bar: Id,
    pub btns: Vec<(Id, CardAct)>,
    pub until: f64,
}

#[derive(Default)]
pub(super) struct Ed {
    pub job: Option<Run>,
    /// The bars were rebuilt while trimming / cropping (a look change): the next tick lays the editor bar out and
    /// fits the picture above it again (the stage may have moved).
    pub refit: bool,
    pub card: Option<Card>,
    pub trim: Option<super::trim_ui::Trim>,
    pub crop: Option<super::crop_ui::Crop>,
    /// C / Ctrl+T pressed on a video whose player isn't open yet (right after a switch): (file, trim?, until). Runs
    /// once the player knows the file; dropped on a switch or after a few seconds (agent round, 19 Dec 2026: the
    /// key said "Crop is for photos and videos" or was lost).
    pub wish: Option<(PathBuf, bool, f64)>,
    /// Facts of files (the engine's probe, read on a thread of its own): path -> Info (None = could not).
    pub probes: Arc<Mutex<HashMap<PathBuf, Option<Arc<fvengine::probe::Info>>>>>,
    pub probing: Vec<PathBuf>,
    /// The last file made, for "Copy to paste" / "Show in folder".
    pub last: Option<PathBuf>,
    /// Tests: the last job's result line.
    pub t_last: Option<String>,
    /// A video's turn being saved into it: (file, turn, the copy, its answer).
    pub turning: Option<TurnSave>,
    /// Save as: the copy being made (viewer_copy.rs).
    pub copy: super::save_copy::CopySlot,
    /// The window is closing: no new video turn save starts.
    pub closing: bool,
}

/// Tests: `--save-to <folder>`: no save window, the suggested name in that folder.
pub(super) fn ask_save(owner: isize, dir: &Path, name: &str, ext: &str, kind: &str) -> Option<PathBuf> {
    if let Some(t) = util::arg("--save-to") {
        let p = Path::new(&t).join(format!("{name}.{ext}"));
        return Some(crate::shell::typed_name(Path::new(&t), ext).unwrap_or(p));
    }
    crate::shell::save_dialog(HWND(owner as _), dir, &format!("{name}.{ext}"), ext, kind)
}

/// "name (clip)" -> the first of "name (clip).mp4", "name (clip 2).mp4"... that isn't taken (the suggestion).
pub(super) fn free_name(dir: &Path, stem: &str, tag: &str, ext: &str) -> String {
    for n in 1..1000 {
        let s = if tag.is_empty() {
            if n == 1 { stem.to_string() } else { format!("{} ({})", stem, n) }
        } else if n == 1 {
            format!("{} ({})", stem, tag)
        } else {
            format!("{stem} ({tag} {n})")
        };
        // (tests: `--save-to` is where it goes, so the name must be free there too)
        // (nor one that another window is writing just now: second code review, M3)
        let taken = |d: &Path| d.join(format!("{s}.{ext}")).exists() || d.join(format!("{s}.{ext}.fvpart")).exists();
        if !taken(dir) && !util::arg("--save-to").map(|t| taken(Path::new(&t))).unwrap_or(false) {
            return s;
        }
    }
    format!("{} ({})", stem, tag)
}

pub(super) fn stem_of(p: &Path) -> String {
    p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "video".into())
}

pub(super) fn secs_text(s: f64) -> String {
    if s < 60.0 { fvlang::fmt::secs(s) } else { fvlang::fmt::clock(s.round()) }
}

pub(super) fn mb_text(b: u64) -> String {
    fvlang::fmt::mb(b as f64 / 1_000_000.0)
}

impl Viewer {
    // ------------------------------------------------------------------ facts (probe)

    /// The engine's facts of a file, read once on a thread of its own (0.1-0.3 s for a Medal clip); None until then.
    pub(super) fn probe_of(&mut self, p: &Path) -> Option<Arc<fvengine::probe::Info>> {
        if let Some(v) = self.ed.probes.lock().unwrap().get(p) {
            return v.clone();
        }
        if !self.ed.probing.iter().any(|x| x == p) {
            self.ed.probing.push(p.to_path_buf());
            let (path, store, hwnd) = (p.to_path_buf(), self.ed.probes.clone(), self.hwnd);
            let _ = std::thread::Builder::new().name("probe".into()).spawn(move || {
                unsafe {
                    let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
                }
                let r = fvengine::probe::probe(&path, true).ok().map(Arc::new);
                if r.is_none() {
                    util::log(&format!("probe: {} could not be read", files::name(&path)));
                }
                store.lock().unwrap().insert(path, r);
                unsafe {
                    let _ = PostMessageW(Some(HWND(hwnd as _)), crate::app::WM_APP_NOTE, WPARAM(0), LPARAM(0));
                }
            });
        }
        None
    }

    pub(super) fn probe_known(&self, p: &Path) -> bool {
        self.ed.probes.lock().unwrap().contains_key(p)
    }

    /// Forgets what is known about a file (it was replaced).
    pub(super) fn probe_forget(&mut self, p: &Path) {
        self.ed.probes.lock().unwrap().remove(p);
        self.ed.probing.retain(|x| x != p);
    }

    // ------------------------------------------------------------------ the job runner

    pub(super) fn job_busy(&self, c: &mut Ctx) -> bool {
        if let Some(r) = &self.cap.job {
            c.ui.toast(&fvlang::tf("card.oneAtATime", &[("what", &r.what.to_string())]), I_INFO);
            return true;
        }
        if let Some(r) = &self.ed.job {
            c.ui.toast(&fvlang::tf("card.oneAtATime", &[("what", &r.what.to_string())]), I_INFO);
            return true;
        }
        if self.ed.turning.is_some() {
            c.ui.toast(fvlang::t("card.turnSavingVideo"), I_INFO);
            return true;
        }
        if self.cover.is_some() {
            c.ui.toast(fvlang::t("cover.busy"), I_INFO);
            return true;
        }
        if self.fix.is_some() {
            c.ui.toast(fvlang::t("fix.busy"), I_INFO);
            return true;
        }
        false
    }

    /// Starts a job (the caller checked `job_busy`). `what` = the card's first words ("Saving the clip").
    pub(super) fn job_start(&mut self, c: &mut Ctx, job: fvengine::Job, what: &str, after: After) {
        use fvhealth::Saved as S;
        let kind = match (&job, &after) {
            (_, After::CropSave { .. }) => S::Crop,
            (_, After::Replace { .. }) => S::ReplaceOriginal,
            (fvengine::Job::Gif(_), _) => S::Gif,
            (fvengine::Job::Photo(p), _) => if p.crop.is_some() { S::Crop } else { S::Convert },
            (fvengine::Job::Video(v), _) => match v.goal {
                fvengine::Goal::Smaller => S::SmallerFile,
                fvengine::Goal::Compatible => S::CompatibleCopy,
                fvengine::Goal::Fit { .. } => S::Discord,
                _ => if v.crop.is_some() { S::Crop } else { S::Clip },
            },
        };
        // (at every job: after the graphics card was lost the window has a new device, and the old one makes nothing)
        if let Some(d) = crate::mf::dev() {
            fvengine::mf::share_device(&d.d3d);
        }
        let (src, dst) = match &job {
            fvengine::Job::Video(j) => (j.src.clone(), j.dst.clone()),
            fvengine::Job::Gif(j) => (j.src.clone(), j.dst.clone()),
            fvengine::Job::Photo(j) => (j.src.clone(), j.dst.clone()),
        };
        util::log(&format!("job: {what}: {} -> {}", files::name(&src), dst.display()));
        let mute = matches!(&job, fvengine::Job::Video(v) if matches!(v.sound, fvengine::Sound::Mute));
        let plain_speed = !matches!(&job, fvengine::Job::Video(v) if (v.speed - 1.0).abs() > 0.001);
        let over = dst.exists() && !util::flag("--cancel-old");
        let h = fvengine::start(job, |_| {});
        let src_bytes = std::fs::metadata(&src).map(|m| m.len()).unwrap_or(0);
        self.ed.job = Some(Run { handle: Some(h), what: what.to_string(), src, dst, after, t0: anim::now(), swap: None, outcome: String::new(), secs: String::new(), cancelled: false, over, health: (kind, src_bytes), mute, plain_speed });
        self.card_show(c.ui, &format!("{what}..."), Some(0.0), &[(fvlang::t("card.cancel"), CardAct::Cancel)], 0.0);
    }

    /// Every 0.1 s while a job runs (timers): the card follows; a finished job is taken in.
    pub(super) fn jobs_tick(&mut self, c: &mut Ctx) {
        let now = anim::now();
        if self.ed.turning.is_some() {
            self.video_turn_done(c);
        }
        if self.photo_turn.is_some() {
            self.photo_turn_done(c);
        }
        if self.failed_probe.is_some() || self.sound_probe.is_some() {
            self.probes_done(c);
        }
        if self.cover.is_some() {
            self.cover_tick(c);
        }
        if self.fix.is_some() {
            self.fix_tick(c);
        }
        if self.copy_running() {
            self.copy_tick(c);
        }
        if let Some(card) = &self.ed.card {
            if card.until > 0.0 && now >= card.until && self.ed.job.is_none() {
                self.card_close(c.ui);
            }
        }
        let Some(run) = self.ed.job.as_mut() else { return };
        // the swap after Replace / crop Save
        if let Some(sw) = run.swap.clone() {
            let ans = sw.lock().unwrap().take();
            if let Some(ans) = ans {
                let run = self.ed.job.take().unwrap();
                self.swap_done(c, run, ans);
            }
            return;
        }
        let Some(h) = run.handle.as_ref() else { return };
        if !h.finished() {
            let (f, step) = h.progress();
            // (13, 28 Dec 2026: "Saving the clip: saving the clip 45%": a step that only says the job again is left out)
            let text = if step.is_empty() || !own_step(&step) { format!("{}...", run.what) } else { format!("{}: {}", run.what, fvlang::lower_first(&fvlang::message(&step))) };
            let text = fvlang::tf("card.progress", &[("what", &text.to_string()), ("pct", &(fvlang::fmt::percent((f * 100.0).floor())).to_string())]);
            if let Some(card) = &self.ed.card {
                c.ui.set_text(card.label, &text);
                c.ui.set_progress(card.bar, Some(f as f32));
            }
            return;
        }
        let mut run = self.ed.job.take().unwrap();
        let r = run.handle.take().unwrap().wait();
        let took = now - run.t0;
        let r = match r {
            Ok(done) if run.cancelled && !run.over => {
                // finished just as Cancel was pressed: thrown away, nothing replaced
                let made = match &done {
                    fvengine::Done::Video(o) => o.path.clone(),
                    fvengine::Done::Gif(o) => o.path.clone(),
                    fvengine::Done::Photo(o) => o.path.clone(),
                };
                if !same_file(&made, &run.src) {
                    let _ = std::fs::remove_file(&made);
                }
                Err(fvengine::Error::Cancelled)
            }
            r => r,
        };
        match r {
            Ok(done) => self.job_done(c, run, done, took),
            Err(fvengine::Error::Cancelled) => {
                util::log(&format!("job: {}: cancelled", run.what));
                self.ed.t_last = Some("cancelled".into());
                let msg = match &run.after {
                    After::Replace { file, .. } | After::CropSave { file } => fvlang::tf("card.cancelledFile", &[("name", &(card_name(file)).to_string())]),
                    _ => fvlang::t("card.canceled").into(),
                };
                self.card_show(c.ui, &msg, None, &[], now + 3.0);
            }
            Err(fvengine::Error::Failed { message, detail }) => {
                util::log(&format!("job: {}: FAILED: {message} ({detail})", run.what));
                self.ed.t_last = Some(format!("failed: {message}"));
                let msg = match &run.after {
                    After::Replace { file, .. } => fvlang::tf("card.couldntReplace", &[("name", &(files::name(file)).to_string()), ("message", &fvlang::message(&message))]),
                    _ => fvlang::tf("card.couldntFinish", &[("message", &fvlang::message(&message))]),
                };
                self.card_error(c.ui, &msg);
            }
        }
    }

    fn job_done(&mut self, c: &mut Ctx, mut run: Run, done: fvengine::Done, took: f64) {
        let (path, line) = match &done {
            fvengine::Done::Video(o) => (o.path.clone(), format!("{} ({}, {}): {}", files::name(&o.path), secs_text(o.seconds), mb_text(o.bytes), o.how)),
            fvengine::Done::Gif(o) => (o.path.clone(), format!("{} ({}x{}, {} pictures, {})", files::name(&o.path), o.width, o.height, o.frames, mb_text(o.bytes))),
            fvengine::Done::Photo(o) => (o.path.clone(), format!("{} ({}x{}, {})", files::name(&o.path), o.width, o.height, mb_text(o.bytes))),
        };
        util::log(&format!("job: {}: done in {took:.2} s: {line}", run.what));
        let out = match &done {
            fvengine::Done::Video(o) => o.bytes,
            fvengine::Done::Gif(o) => o.bytes,
            fvengine::Done::Photo(o) => o.bytes,
        };
        fvhealth::saved(run.health.0, run.health.1, out);
        if let fvengine::Done::Video(o) = &done {
            for t in &o.tries {
                util::log(&format!("job:   try: {t}"));
            }
        }
        self.ed.t_last = Some(format!("done {took:.2} s: {line}"));
        run.outcome = line;
        if let fvengine::Done::Video(o) = &done {
            run.secs = format!(" ({})", secs_text(o.seconds));
        }
        match run.after.clone() {
            After::Saved => {
                self.ed.last = Some(path.clone());
                let secs = if let fvengine::Done::Video(o) = &done { format!(" ({})", secs_text(o.seconds)) } else { String::new() };
                self.card_show(c.ui, &fvlang::tf("ed.saved", &[("name", &(card_name(&path)).to_string()), ("secs", &secs.to_string())]), None, &[(fvlang::t("card.showInFolder"), CardAct::Show), (fvlang::t("btn.ok"), CardAct::Close)], anim::now() + 8.0);
            }
            After::Clipboard => {
                self.ed.last = Some(path.clone());
                let copied = self.test.is_some() || crate::shell::copy_file(&path, HWND(self.hwnd as _));
                let size = std::fs::metadata(&path).map(|m| mb_text(m.len())).unwrap_or_default();
                // a file that already fit but had to be made anew says why (6 Dec 2026: without one it looked like a bug)
                let why = match &done {
                    fvengine::Done::Video(o) if !o.why.is_empty() => format!(" {}.", fvlang::t("ed.discordWhy")),
                    _ => String::new(),
                };
                // (round 5: it is already copied, so no "Copy to paste" beside it: that button only when copying
                // failed; a GIF doesn't speak of Discord)
                let gif = matches!(done, fvengine::Done::Gif(_));
                let name = card_name(&path);
                let msg = match (copied, gif) {
                    (true, true) => fvlang::tf("ed.savedCopied", &[("name", &name.to_string()), ("size", &size.to_string())]),
                    (true, false) => fvlang::tf("ed.copiedDiscord", &[("name", &name.to_string()), ("size", &size.to_string()), ("why", &why.to_string())]),
                    (false, _) => fvlang::tf("ed.savedBusy", &[("name", &name.to_string()), ("size", &size.to_string()), ("why", &why.to_string())]),
                };
                let btns: &[(&str, CardAct)] = if copied { &[(fvlang::t("card.showInFolder"), CardAct::Show), (fvlang::t("btn.ok"), CardAct::Close)] } else { &[(fvlang::t("card.copyToPaste"), CardAct::Copy), (fvlang::t("card.showInFolder"), CardAct::Show), (fvlang::t("btn.ok"), CardAct::Close)] };
                self.card_show(c.ui, &msg, None, btns, anim::now() + 10.0);
            }
            After::Replace { file, tracks, part, from, to } => self.replace_swap(c, run, path, file, (tracks, part, from, to)),
            After::CropSave { file } => self.crop_swap(c, run, path, file),
        }
    }

    /// Cancel pressed (or Esc on the card).
    pub(super) fn job_cancel(&mut self) {
        if let Some(r) = self.ed.job.as_mut() {
            if let Some(h) = r.handle.as_ref() {
                r.cancelled = true;
                h.cancel();
            }
        }
    }

    /// The window is closing: a running job is cancelled and waited for (nothing half-written stays), a swap
    /// finishes first (it is a few renames).
    pub(super) fn jobs_close(&mut self) {
        self.ed.closing = true;
        self.copy_close();
        let wait = |a: &Arc<Mutex<Option<Result<(), String>>>>| {
            // (no time limit: a swap that is half done must finish, or the file would be missing from its folder)
            while a.lock().unwrap().is_none() {
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
        };
        if let Some(ts) = self.ed.turning.take() {
            wait(&ts.ans);
            if ts.stage == 0 {
                // the turned copy was made but not swapped in: the turn stays remembered
                let _ = std::fs::remove_file(&ts.tmp);
            }
        }
        if let Some(cs) = self.cover.take() {
            // (a few seconds at most: the copy is a song; a half-done swap must finish)
            while cs.ans.lock().unwrap().is_none() {
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            if let (0, Some(Ok(tmp))) = (cs.stage, cs.ans.lock().unwrap().take()) {
                let _ = std::fs::remove_file(tmp); // the checked copy, never swapped in: the song stays as it was
            }
        }
        if let Some(mut r) = self.ed.job.take() {
            if let Some(sw) = r.swap.take() {
                wait(&sw);
            }
            if let Some(h) = r.handle.take() {
                h.cancel();
                // (5 s at most: a decoder that never answers held the window open for ever, and the process after it:
                // second code review, Q1. What the job was writing has a temporary name.)
                let t0 = std::time::Instant::now();
                while !h.finished() && t0.elapsed().as_secs_f64() < 5.0 {
                    std::thread::sleep(std::time::Duration::from_millis(20));
                }
                if h.finished() {
                    let _ = h.wait();
                } else {
                    util::log("job: it didn't stop in 5 s: left behind");
                }
            }
        }
    }

    // ------------------------------------------------------------------ the card

    // (a long name wrapped over three lines of the card: the user, 6 Dec 2026)

    pub(super) fn card_show(&mut self, ui: &mut Ui, text: &str, progress: Option<f32>, btns: &[(&str, CardAct)], until: f64) {
        let same = self.ed.card.as_ref().map(|k| ui.alive(k.id) && k.btns.len() == btns.len() && k.btns.iter().zip(btns).all(|(a, b)| a.1 == b.1) && (progress.is_some() == ui.n(k.bar).shown)).unwrap_or(false);
        if same {
            let k = self.ed.card.as_mut().unwrap();
            ui.set_text(k.label, text);
            if let Some(p) = progress {
                ui.set_progress(k.bar, Some(p));
            }
            k.until = until;
            return;
        }
        self.card_close(ui);
        let w = (ui.w - 32.0).min(560.0).max(260.0);
        let top = if self.fullscreen { 16.0 } else { 64.0 };
        let id = ui.add(ui.root, Kind::Panel { fill: Fill::Pop, radius: 16.0, edge: true, shadow: true }, Style::col().w(Size::Px(w)).pad(16.0, 10.0, 10.0, 10.0).gap(8.0).abs(Align::Center, Align::Start, 0.0, top));
        ui.set_name(id, fvlang::t("card.saving"), "");
        ui.make_layer(id, 24.0);
        let row = ui.add(id, Kind::Spacer, Style::row().w(Size::Fill(1.0)).gap(6.0).align(Align::Center));
        let label = ui.add(row, Kind::Label { text: text.into(), role: TextRole::Body, wrap: true }, Style::leaf().w(Size::Fill(1.0)));
        let mut ids = Vec::new();
        for (t, a) in btns {
            let look = if *a == CardAct::Show || *a == CardAct::Copy || *a == CardAct::Get || *a == CardAct::SaveSubs || *a == CardAct::Open || *a == CardAct::UndoDelete || *a == CardAct::UndoWord { BtnLook::Standard } else { BtnLook::Subtle };
            // as wide as its word measures in the look's font (+ room), never cut: "Update now", longer languages
            let b = ui.add(row, Kind::Button { label: t.to_string(), icon: None, look, toggle: None, on: Anim::new(0.0) }, Style::leaf().h(Size::Px(32.0)));
            let (mw, _) = ui.measure(b, f32::INFINITY, 32.0);
            ui.nm(b).style.w = Size::Px((mw.ceil() + 4.0).max(56.0));
            ui.set_name(b, t, "");
            ids.push((b, *a));
        }
        let bar = ui.add(id, Kind::Progress { value: progress, shown: Anim::new(progress.unwrap_or(0.0)), segments: 0 }, Style::leaf().w(Size::Fill(1.0)));
        ui.show(bar, progress.is_some());
        let mo = ui.theme.motion.clone();
        let l = ui.layer(id);
        l.opacity.set(0.0);
        l.opacity.to_comp(1.0, mo.ms(mo.fast), Curve::Out3);
        if mo.moves() {
            l.dy.set(-8.0);
            l.dy.to_comp(0.0, mo.ms(mo.normal), Curve::Out3);
        }
        self.ed.card = Some(Card { id, label, bar, btns: ids, until });
    }

    pub(super) fn card_error(&mut self, ui: &mut Ui, text: &str) {
        self.card_show(ui, text, None, &[(fvlang::t("btn.ok"), CardAct::Close)], 0.0);
    }

    pub(super) fn card_close(&mut self, ui: &mut Ui) {
        if let Some(k) = self.ed.card.take() {
            if ui.alive(k.id) {
                ui.remove(k.id);
            }
        }
    }

    /// A click on one of the card's buttons; true = it was one.
    pub(super) fn card_event(&mut self, c: &mut Ctx, ev: &Ev) -> bool {
        let Ev::Click(id) = ev else { return false };
        let Some(act) = self.ed.card.as_ref().and_then(|k| k.btns.iter().find(|b| b.0 == *id).map(|b| b.1)) else { return false };
        match act {
            CardAct::Cancel => {
                if !self.copy_cancel() && !self.cap_cancel(c) {
                    self.job_cancel();
                    if let Some(k) = &self.ed.card {
                        c.ui.set_text(k.label, fvlang::t("card.canceling"));
                    }
                }
            }
            CardAct::Get => self.addon_get(c),
            CardAct::MakePlayable => {
                self.card_close(c.ui);
                self.make_playable(c);
            }
            CardAct::SaveSubs => self.subed_save_unsaved(c),
            CardAct::Show => {
                if let Some(p) = &self.ed.last {
                    crate::shell::show_in_folder(p);
                }
                self.card_close(c.ui);
            }
            CardAct::Copy => {
                if let Some(p) = self.ed.last.clone() {
                    if crate::shell::copy_file(&p, HWND(self.hwnd as _)) {
                        c.ui.toast(fvlang::t("card.copied"), I_DONE);
                    }
                }
                self.card_close(c.ui);
            }
            CardAct::Close => {
                // "Not now" on an update offer: said; the next automatic check is in a day
                crate::system::dismiss();
                self.card_close(c.ui);
            }
            CardAct::Open => self.smooth_open(c),
            CardAct::UndoDelete => self.undo_delete(c),
            CardAct::UndoWord => self.words_undo(c),
            CardAct::Update | CardAct::WhatsNew | CardAct::UpdateCancel | CardAct::CopyReport | CardAct::GoBack => self.system_card(c, act),
        }
        true
    }

    pub(super) fn editor_due(&self) -> f64 {
        if self.ed.job.is_some() || self.ed.turning.is_some() || self.photo_turn.is_some() || self.copy_running() || self.failed_probe.is_some() || self.sound_probe.is_some() || self.cover.is_some() || self.fix.is_some() || self.ed.probing.iter().any(|p| !self.probe_known(p)) {
            return anim::now() + 0.1;
        }
        let mut t = f64::INFINITY;
        if let Some(k) = &self.ed.card {
            if k.until > 0.0 {
                t = t.min(k.until);
            }
        }
        if let Some(tr) = &self.ed.trim {
            t = t.min(tr.due());
        }
        t
    }

    // ------------------------------------------------------------------ replace / crop Save: the swap

    fn replace_swap(&mut self, c: &mut Ctx, mut run: Run, clip: PathBuf, file: PathBuf, (tracks, part, from, to): (Option<usize>, f64, f64, Option<f64>)) {
        // every player holding the file lets go; the check and the swap run on their own thread (a probe and the
        // flush of the "Media created" times can take seconds on a big clip)
        self.let_go_of(c, &file);
        self.replacing = Some(file.clone());
        self.card_show(c.ui, &fvlang::tf("card.replacingDots", &[("name", &(card_name(&file)).to_string())]), None, &[], 0.0);
        let ans = Arc::new(Mutex::new(None));
        let (a2, hwnd, f2, c2) = (ans.clone(), self.hwnd, file.clone(), clip.clone());
        let (mute, plain) = (run.mute, run.plain_speed);
        let _ = std::thread::Builder::new().name("replace".into()).spawn(move || {
            com_sta();
            let r = (|| {
                // check: Windows reads it, the length, every sound track kept
                let tracks = tracks.unwrap_or_else(|| fvengine::probe::probe(&f2, false).map(|i| i.sound.tracks).unwrap_or(0));
                let want = if mute { 0 } else { sound_tracks(&f2, tracks) };
                let info = fvengine::probe::probe(&c2, false).ok();
                let ok = info.as_ref().map(|i| (i.seconds - part).abs() <= (0.3f64).max(part * 0.03) && sound_tracks(&c2, i.sound.tracks) == want).unwrap_or(false);
                let whole = mute || !plain || sounds_whole(&f2, &c2, from, to);
                if !ok || !whole || crate::replace::fail_at("check") {
                    util::log(&format!("replace: the clip failed its check ({:?} s, {:?} tracks; wanted {part:.2} s, {want})", info.as_ref().map(|i| i.seconds), info.as_ref().map(|i| i.sound.tracks)));
                    return Err(fvlang::t("card.clipBad").to_string());
                }
                if let Some((cr, md)) = crate::replace::movie_times(&f2) {
                    crate::replace::write_movie_times(&c2, cr, md);
                }
                crate::replace::swap(&f2, &c2, hwnd)
            })();
            let _ = std::fs::remove_file(&c2);
            *a2.lock().unwrap() = Some(r);
        });
        run.swap = Some(ans);
        run.dst = file;
        self.ed.job = Some(run);
    }

    fn crop_swap(&mut self, c: &mut Ctx, mut run: Run, copy: PathBuf, file: PathBuf) {
        self.let_go_of(c, &file);
        self.replacing = Some(file.clone());
        self.card_show(c.ui, &fvlang::tf("card.savingDots", &[("name", &(card_name(&file)).to_string())]), None, &[], 0.0);
        let ans = Arc::new(Mutex::new(None));
        let video = files::media_of(&file) == Some(Media::Video);
        let (a2, hwnd, f2, c2) = (ans.clone(), self.hwnd, file.clone(), copy.clone());
        let _ = std::thread::Builder::new().name("cropsave".into()).spawn(move || {
            com_sta();
            let r = (|| {
                // check: Windows reads the copy (a video: its length too)
                if video {
                    let a = fvengine::probe::probe(&f2, false).map(|i| i.seconds).unwrap_or(0.0);
                    let b = fvengine::probe::probe(&c2, false).map(|i| i.seconds).unwrap_or(-1.0);
                    if (a - b).abs() > (0.3f64).max(a * 0.03) || lost_sound(&f2, &c2) || !sounds_whole(&f2, &c2, 0.0, None) {
                        return Err(fvlang::t("card.cropBad").to_string());
                    }
                    if let Some((cr, md)) = crate::replace::movie_times(&f2) {
                        crate::replace::write_movie_times(&c2, cr, md);
                    }
                } else if crate::images::read_size(&c2).map(|(w, h)| w == 0 || h == 0).unwrap_or(true) {
                    return Err(fvlang::t("card.cropBad").to_string());
                }
                // the original to the Recycle Bin, the copy in its place (creation time kept, date + 10 ms: 1.x's SwapInFile with recycle)
                let kept = if video { fvcaptions::Store::names_now(&f2) } else { Vec::new() };
                crate::replace::swap(&f2, &c2, hwnd).map(|_| {
                    use std::os::windows::fs::MetadataExt;
                    if let Ok(m) = std::fs::metadata(&f2) {
                        let _ = filetime_bump(&f2, m.creation_time(), m.last_write_time() + 100_000);
                    }
                    carry_captions(&f2, &kept);
                })
            })();
            let _ = std::fs::remove_file(&c2);
            *a2.lock().unwrap() = Some(r);
        });
        run.swap = Some(ans);
        run.dst = file;
        self.ed.job = Some(run);
    }

    fn swap_done(&mut self, c: &mut Ctx, run: Run, ans: Result<(), String>) {
        let file = run.dst.clone();
        self.replacing = None;
        let crop = matches!(run.after, After::CropSave { .. });
        match &ans {
            Ok(()) => {
                util::log(&format!("replace: {} replaced ({})", files::name(&file), run.outcome));
                self.ed.t_last = Some(format!("replaced: {}", run.outcome));
                crate::rotations::set(&file, None);
                self.rotations.remove(&file);
                self.probe_forget(&file);
                if let Some(t) = self.ed.trim.as_mut() {
                    t.forget(&file);
                }
                super::trim_ui::strip_cache_forget(&file);
                let f2 = file.clone();
                std::thread::spawn(move || crate::rotations::rebuild_thumbnails(&f2));
                let what = if crop {
                    fvlang::t("ed.theCrop").to_string()
                } else if run.mute {
                    fvlang::t("ed.theNoSound").to_string()
                } else {
                    fvlang::t("ed.theClip").to_string()
                };
                // (from the job itself: cut out of the outcome line, a name with " (" in it, "holiday (1).mp4", gave
                // "with the clip (1).mp4.fvtrim.tmp)", audit item 14)
                let secs = run.secs.clone();
                self.ed.last = Some(file.clone());
                self.card_show(c.ui, &fvlang::tf("ed.replaced", &[("name", &(card_name(&file)).to_string()), ("what", &what.to_string()), ("secs", &secs.to_string())]), None, &[(fvlang::t("card.showInFolder"), CardAct::Show), (fvlang::t("btn.ok"), CardAct::Close)], anim::now() + 10.0);
            }
            Err(why) => {
                util::log(&format!("replace: {} NOT replaced: {why}", files::name(&file)));
                self.ed.t_last = Some(format!("failed: {why}"));
                let key = if crop { "ed.couldntSaveCropInto" } else { "ed.couldntReplaceFile" };
                self.card_error(c.ui, &fvlang::tf(key, &[("name", &files::name(&file)), ("why", &fvlang::message(&why))]));
            }
        }
        // the clip loads from the start; a crop is as long as it was, and so is an original that stayed
        self.reload_file(c, &file, crop || ans.is_err());
    }

    // ------------------------------------------------------------------ whole-file saves

    /// Make compatible copy: H.264 + AAC .mp4 that plays everywhere, upright (the remembered turn saved in).
    pub(super) fn compatible_copy(&mut self, c: &mut Ctx) {
        let Some(p) = self.vid.file.clone().or_else(|| self.shown.clone()) else { return };
        if self.job_busy(c) {
            return;
        }
        let dir = p.parent().map(Path::to_path_buf).unwrap_or_default();
        let name = free_name(&dir, &stem_of(&p), "compatible", "mp4");
        let Some(dst) = ask_save(self.hwnd, &dir, &name, "mp4", fvlang::t("dialog.mp4")) else { return };
        if same_file(&dst, &p) {
            c.ui.toast(fvlang::t("card.compatOver"), I_INFO);
            return;
        }
        let mut job = fvengine::VideoJob::new(&p, &dst, fvengine::Goal::Compatible);
        job.turn = self.rotations.get(&p).copied().unwrap_or(0).rem_euclid(360) as u32;
        job.sound = self.sound_choice(&p, false);
        self.job_start(c, fvengine::Job::Video(job), fvlang::t("trim.makingCompatible"), After::Saved);
    }

    /// Save a frame: the frame on screen as a PNG next to the video (as shown: the remembered turn included).
    pub(super) fn save_frame(&mut self, c: &mut Ctx) {
        let Some(pl) = &self.vid.player else { return };
        let Some(f) = self.vid.file.clone() else { return };
        let turn = self.rotations.get(&f).copied().unwrap_or(0);
        let t = pl.position();
        let Some(bmp) = crate::player::snapshot(&pl.sh, (16384, 16384)).and_then(|b| crate::shell::turned_bitmap(b, turn)) else {
            c.ui.toast(fvlang::t("card.noFrame"), I_INFO);
            return;
        };
        let dir = f.parent().map(Path::to_path_buf).unwrap_or_default();
        let ms = (t * 1000.0).round() as u64;
        let at = format!("{}m{:02}s{:03}", ms / 60000, ms / 1000 % 60, ms % 1000);
        let name = free_name(&dir, &format!("{} {at}", stem_of(&f)), "", "png");
        // 23 Dec 2026: saved right away beside the video under a free name, the card shows it (a save window every time
        // was the slow part, and other players don't ask). Only a folder that can't be written to asks where.
        // `--frame-say-old` = before.
        let now = util::arg("--save-to").map(PathBuf::from).unwrap_or(dir.clone()).join(format!("{name}.png"));
        let quick = !util::flag("--frame-say-old") && crate::shell::write_png(&bmp, &now).is_ok();
        let dst = if quick {
            now
        } else {
            let Some(dst) = ask_save(self.hwnd, &dir, &name, "png", fvlang::t("dialog.png")) else { return };
            crate::shell::own_type(dst, &["png"])
        };
        match if quick { Ok(()) } else { crate::shell::write_png(&bmp, &dst) } {
            Ok(()) => {
                self.ed.last = Some(dst.clone());
                self.ed.t_last = Some(format!("frame saved: {}", dst.display()));
                fvhealth::saved(fvhealth::Saved::Frame, 0, std::fs::metadata(&dst).map(|m| m.len()).unwrap_or(0));
                self.card_show(c.ui, &fvlang::tf("card.saved", &[("name", &(card_name(&dst)).to_string())]), None, &[(fvlang::t("card.showInFolder"), CardAct::Show), (fvlang::t("btn.ok"), CardAct::Close)], anim::now() + 6.0);
            }
            Err(e) => self.card_error(c.ui, &fvlang::tf("card.frameFailed", &[("why", &util::why(&e.to_string()))])),
        }
    }

    /// Convert to JPG / PNG (top "..." menu): a new file next to the photo, the original untouched.
    pub(super) fn convert_photo(&mut self, c: &mut Ctx, ext: &str) {
        let Some(p) = self.shown.clone() else { return };
        if self.is_av() || self.job_busy(c) {
            return;
        }
        let dir = p.parent().map(Path::to_path_buf).unwrap_or_default();
        let name = free_name(&dir, &stem_of(&p), "", ext);
        let dst = dir.join(format!("{name}.{ext}"));
        let dst = util::arg("--save-to").map(|d| Path::new(&d).join(format!("{name}.{ext}"))).unwrap_or(dst);
        let turn = self.rotations.get(&p).copied().unwrap_or(0).rem_euclid(360) as u32;
        let job = fvengine::photo::PhotoJob { src: p.clone(), dst, crop: None, turn, on_white: ext == "jpg" };
        self.job_start(c, fvengine::Job::Photo(job), &fvlang::tf("card.converting", &[("type", &ext.to_uppercase().to_string())]), After::Saved);
    }

    /// Saves a VIDEO's remembered turn into the file (every video track's header; streams untouched): the checked
    /// copy is made on a thread of its own (a big file never holds the window up); then the players let go and it is
    /// swapped in on another thread (creation time kept, date + 10 ms); Windows' thumbnails rebuilt (`video_turn_done`).
    pub(super) fn save_video_turn(&mut self, c: &mut Ctx, p: &Path, turn: i32) {
        let _ = c;
        if self.ed.closing {
            return; // (the turn stays remembered; saved into the file next time)
        }
        if self.ed.turning.is_some() || self.ed.job.is_some() || self.replacing.is_some() {
            // one thing at a time: after the running one
            self.turn_save = Some((p.to_path_buf(), anim::now() + 1.0));
            return;
        }
        let own = fvengine::turn::read_turn(p).unwrap_or(0) as i32;
        let whole = (own + turn).rem_euclid(360) as u32;
        let tmp = free_temp(p, "fvturn", "");
        let ans = Arc::new(Mutex::new(None));
        let (a2, p2, t2) = (ans.clone(), p.to_path_buf(), tmp.clone());
        let _ = std::thread::Builder::new().name("vturn".into()).spawn(move || {
            let r = fvengine::turn::save_turn(&p2, &t2, whole).map_err(|e| e.to_string());
            if r.is_err() {
                let _ = std::fs::remove_file(&t2);
            }
            *a2.lock().unwrap() = Some(r);
        });
        self.ed.turning = Some(TurnSave { p: p.to_path_buf(), turn, tmp, ans, stage: 0, at: None });
    }

    /// A step of the turn save finished: the copy is made (swap it in) or it is in (finish).
    fn video_turn_done(&mut self, c: &mut Ctx) {
        let Some(ts) = self.ed.turning.as_ref() else { return };
        let Some(r) = ts.ans.lock().unwrap().take() else { return };
        let mut ts = self.ed.turning.take().unwrap();
        let p = ts.p.clone();
        if ts.stage == 0 {
            if let Err(e) = r {
                util::log(&format!("turn not saved into {}: {e}", files::name(&p)));
                c.ui.toast(&fvlang::tf("toast.turnRememberedWhy", &[("why", &fvlang::lower_first(&util::why(&e)))]), I_ROTATE);
                return;
            }
            // a turn made while copying: saved after (this copy has the old one)
            if self.rotations.get(&p).copied().unwrap_or(0) != ts.turn {
                let _ = std::fs::remove_file(&ts.tmp);
                self.turn_save = Some((p, anim::now()));
                return;
            }
            ts.at = self.vid.player.as_ref().filter(|_| self.vid.file.as_deref() == Some(p.as_path())).map(|pl| (pl.position(), pl.playing()));
            self.let_go_of(c, &p);
            self.replacing = Some(p.clone());
            let ans = Arc::new(Mutex::new(None));
            let (a2, p2, t2) = (ans.clone(), p.clone(), ts.tmp.clone());
            let _ = std::thread::Builder::new().name("vturnswap".into()).spawn(move || {
                let kept = fvcaptions::Store::names_now(&p2);
                let r = fvengine::turn::swap_in(&p2, &t2, ".fvturn.old").map_err(|e| e.to_string());
                if r.is_ok() {
                    carry_captions(&p2, &kept);
                }
                let _ = std::fs::remove_file(&t2);
                *a2.lock().unwrap() = Some(r);
            });
            ts.ans = ans;
            ts.stage = 1;
            self.ed.turning = Some(ts);
            return;
        }
        self.replacing = None;
        match r {
            Ok(()) => {
                let f2 = p.clone();
                std::thread::spawn(move || crate::rotations::rebuild_thumbnails(&f2));
                crate::rotations::set(&p, None);
                self.rotations.insert(p.clone(), 0);
                util::log(&format!("turn saved into {} ({} degrees)", files::name(&p), ts.turn));
                c.ui.toast(fvlang::t("toast.turnSaved"), I_ROTATE);
            }
            Err(e) => {
                util::log(&format!("turn not saved into {}: {e}", files::name(&p)));
                c.ui.toast(&fvlang::tf("toast.turnRememberedWhy", &[("why", &fvlang::lower_first(&util::why(&e)))]), I_ROTATE);
            }
        }
        self.reload_file(c, &p, true);
        if let (Some((t, playing)), Some(pl)) = (ts.at, self.vid.player.as_ref().filter(|_| self.vid.file.as_deref() == Some(p.as_path()))) {
            pl.seek(t);
            pl.set_playing(playing);
        }
    }

    /// The Sound setting for a save: the trim bar's volumes per source ("Keep the tracks separate" = every track).
    pub(super) fn sound_choice(&mut self, p: &Path, force_separate: bool) -> fvengine::Sound {
        if force_separate || self.s.sound_separate {
            return fvengine::Sound::Separate;
        }
        let n = self.probe_of(p).map(|i| i.sound.names.len()).unwrap_or(0);
        if n < 2 {
            return fvengine::Sound::Auto;
        }
        let v: Vec<f32> = (0..n).map(|i| self.s.sound_vol.get(i).copied().unwrap_or(100) as f32 / 100.0).collect();
        if v.iter().all(|x| (*x - 1.0).abs() < 0.001) { fvengine::Sound::Auto } else { fvengine::Sound::Sources(v) }
    }
}

impl Viewer {
    /// Before trimming / cropping: a turn still waiting to go into the file goes in now (else the part would be
    /// turned twice: once by the file, once by the remembered turn read at the start). False = wait (a video's turn
    /// is being saved; the user is told).
    pub(super) fn turn_settled(&mut self, c: &mut Ctx, p: &Path) -> bool {
        if self.turn_save.as_ref().map(|t| t.0 == p).unwrap_or(false) {
            self.save_turn(c);
        }
        // (a photo's turn being written by the worker, or waiting for it: wait too; review 19 Dec)
        let photo_busy = !util::flag("--turn-crop-old") && self.photo_turn.as_ref().is_some_and(|t| t.0 == p) || self.turn_waiting.iter().any(|w| w == p);
        if self.ed.turning.as_ref().map(|t| t.p == p).unwrap_or(false) || self.replacing.as_deref() == Some(p) || photo_busy {
            c.ui.toast(fvlang::t("card.turnSavingFile"), I_INFO);
            return false;
        }
        true
    }

    /// Leaves trimming and cropping (the file is about to change, or full screen rebuilt the bars).
    pub(super) fn editor_leave(&mut self, c: &mut Ctx) {
        if self.trimming() {
            self.trim_end(c);
        }
        if self.ed.crop.is_some() {
            self.crop_end(c);
        }
    }

    /// Every player and picture of this file lets go (before it is replaced or swapped).
    pub(super) fn let_go_of(&mut self, c: &mut Ctx, p: &Path) {
        if self.vid.file.as_deref() == Some(p) {
            self.video_let_go(c);
        }
        // the filmstrip's pictures of the old file, and its reader
        crate::strip::forget(p, &c.gfx.tx);
        if let Some(s) = self.slots.remove(p) {
            images::release(s.id, self.hwnd, &c.gfx.tx);
            if let Some(q) = s.quick {
                images::release(q, self.hwnd, &c.gfx.tx);
            }
            if let Some(f) = s.full_id {
                images::release(f, self.hwnd, &c.gfx.tx);
            }
        }
        images::invalidate(p);
    }

    /// The file is loaded again after a change to it. `keep_place`: it is as long as before (a turn, a crop, a cover),
    /// so where you left off still counts; else it is forgotten (until 22 Dec 2026 a saved turn forgot it too).
    pub(super) fn reload_file(&mut self, c: &mut Ctx, p: &Path, keep_place: bool) {
        self.let_go_of(c, p);
        if !keep_place || util::flag("--turn-place-old") {
            crate::positions::set(p, None);
        }
        if self.cur.as_deref() == Some(p) {
            self.shown = None;
            self.go_path(c, p.to_path_buf());
            // (no "Continued at ..." card: it never went away)
            let rp = self.vid.resume_pop.take();
            Self::pop_close(c.ui, rp);
        } else {
            self.plan(c);
        }
    }
}

/// Sets a file's creation and modification times (FILETIME ticks).
fn filetime_bump(p: &Path, created: u64, modified: u64) -> bool {
    use windows::Win32::Foundation::{CloseHandle, FILETIME};
    use windows::Win32::Storage::FileSystem::*;
    unsafe {
        let Ok(h) = CreateFileW(&windows::core::HSTRING::from(p.as_os_str()), FILE_WRITE_ATTRIBUTES.0, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, None, OPEN_EXISTING, FILE_FLAGS_AND_ATTRIBUTES(0), None) else { return false };
        let ft = |t: u64| FILETIME { dwLowDateTime: t as u32, dwHighDateTime: (t >> 32) as u32 };
        let ok = SetFileTime(h, Some(&ft(created)), None, Some(&ft(modified))).is_ok();
        let _ = CloseHandle(h);
        ok
    }
}

impl Viewer {
    /// While trimming or cropping the file's bars and the video bar stay hidden, whatever rebuilds or re-shows them
    /// (Settings closing, a look change, a resize, the grid): nothing may ever lie over the trim / crop bar (the user,
    /// 5 Dec 2026). Called at the end of `sync_hidden`, which every rebuild of the bars runs.
    pub(super) fn editor_bars_hide(&mut self, ui: &mut Ui) {
        if self.ed.trim.is_none() && self.ed.crop.is_none() {
            return;
        }
        let ids: Vec<Id> = self.ch.file_only.iter().copied().chain(self.ch.vbar).filter(|&id| ui.alive(id) && ui.n(id).shown).collect();
        for &id in &ids {
            ui.show(id, false);
        }
        let list = if let Some(t) = self.ed.trim.as_mut() { Some(&mut t.hidden) } else { self.ed.crop.as_mut().map(|k| &mut k.hidden) };
        if let Some(h) = list {
            // (ids of bars that were rebuilt are gone, or reused by something else: keep only the current bars')
            let cur: Vec<Id> = self.ch.file_only.iter().copied().chain(self.ch.vbar).collect();
            h.retain(|id| cur.contains(id));
            for id in ids {
                if !h.contains(&id) {
                    h.push(id);
                }
            }
        }
    }
}

// ------------------------------------------------------------------ tests (vtest_editor.rs)
impl Viewer {
    /// The video on screen is ready: its length.
    pub fn t_video_ready(&self) -> Option<f64> {
        let p = self.vid.player.as_ref()?;
        if self.vid.file.as_ref() != self.cur.as_ref() {
            return None;
        }
        let d = p.duration();
        if d > 0.0 { Some(d) } else { None }
    }
    pub fn t_turning(&self) -> bool {
        self.ed.turning.is_some() || self.turn_save.is_some() || self.photo_turn.is_some()
    }
    pub fn t_job_cancel(&mut self) {
        self.job_cancel();
    }
    pub fn t_index_of(&self, name: &str) -> Option<usize> {
        self.files.iter().position(|e| files::name(&e.path) == name)
    }
    pub fn t_go(&mut self, c: &mut Ctx, i: usize) {
        self.go_index(c, i);
    }
    /// The wheel over the middle of the window.
    pub fn t_wheel_here(&mut self, c: &mut Ctx, notches: f32) {
        let (x, y) = (c.ui.w / 2.0, c.ui.h / 3.0);
        self.t_wheel(c, x, y, notches);
    }
    /// The card's buttons, in order.
    pub fn t_card_buttons(&self, ui: &Ui) -> String {
        let Some(k) = &self.ed.card else { return String::new() };
        k.btns.iter().filter(|b| ui.alive(b.0)).map(|b| match &ui.n(b.0).kind {
            Kind::Button { label, .. } => format!("[{label}]"),
            _ => String::new(),
        }).collect::<Vec<_>>().join(" ")
    }
    pub fn t_card_text(&self, c: &Ctx) -> String {
        let Some(k) = &self.ed.card else { return String::new() };
        if !c.ui.alive(k.label) {
            return String::new();
        }
        match &c.ui.n(k.label).kind {
            Kind::Label { text, .. } => text.clone(),
            _ => String::new(),
        }
    }
}

/// A file's name for a message on the card: a long one shortened in the middle with "…", so its end (" (10 MB).mp4")
/// still shows (a long name wrapped over three lines: the user, 6 Dec 2026).
/// The sound tracks in a file: an MP4's own list (Windows' count, `windows`, misses the ones it can't read, such as ALAC
/// in some files: a clip without them passed for whole; code review, 21 Dec 2026), else Windows' count.
fn sound_tracks(p: &Path, windows: usize) -> usize {
    if util::flag("--count-sound-old") {
        return windows;
    }
    fvengine::mp4::open(p).ok().filter(|m| !m.fragmented).map(|m| m.sounds().iter().filter(|t| !t.samples.is_empty()).count()).unwrap_or(windows)
}
/// Every sound track of the original (an MP4 or MOV) is in the copy, as long as it plays between `from` and `to`; a track
/// may be 0.3 s shorter, no more. (Until 28 Dec 2026 a copy that lacked one of two tracks, or the sound after the last
/// picture, took the original's place: second code review, N1.) Also not when the original's pictures or sound are put
/// together from several pieces (an edit list with more than one): the copy holds the first only.
fn sounds_whole(original: &Path, copy: &Path, from: f64, to: Option<f64>) -> bool {
    if util::flag("--whole-sound-old") {
        return true;
    }
    // (an edit may claim more than the track holds)
    let played = |t: &fvengine::mp4::Track| (t.samples.iter().map(|s| s.cts + s.dur as i64).max().unwrap_or(0) as f64 / t.timescale.max(1) as f64 - t.edit_start()).max(0.0) + t.delay();
    let spans = |p: &Path| -> Option<(Vec<f64>, bool)> {
        let m = fvengine::mp4::open(p).ok().filter(|m| !m.fragmented)?;
        let pieces = m.tracks.iter().filter(|t| t.is_video() || t.is_sound()).any(|t| t.edits.iter().filter(|e| e.media_time >= 0 && e.seg > 0).count() > 1);
        Some((m.sounds().iter().filter(|t| !t.samples.is_empty()).map(|t| t.span().min(played(t))).collect(), pieces))
    };
    let Some((had, pieces)) = spans(original) else { return true };
    let Some((mut has, _)) = spans(copy) else { return true };
    if pieces {
        util::log("check: the original is put together from several pieces");
        return false;
    }
    let mut want: Vec<f64> = had.iter().map(|s| s.min(to.unwrap_or(f64::MAX)) - from).filter(|s| *s > 0.3).collect();
    want.sort_by(|a, b| b.total_cmp(a));
    has.sort_by(|a, b| b.total_cmp(a));
    let ok = has.len() >= want.len() && want.iter().zip(&has).all(|(w, h)| h + 0.3 >= *w);
    if !ok {
        util::log(&format!("check: the copy's sound tracks last {has:.2?} s, the original's part {want:.2?} s"));
    }
    ok
}
/// The file's date changed with a saved turn, crop or cover, not what is said in it: its captions and English stay its own.
pub(super) fn carry_captions(p: &Path, old: &[(fvcaptions::Source, String)]) {
    let n = super::captions::cap_config().store.carry(p, old);
    if n > 0 {
        util::log(&format!("captions: {n} kept file(s) go along with {}", files::name(p)));
    }
}
/// The original has sound tracks and its copy has none: the copy never takes its place.
fn lost_sound(original: &Path, copy: &Path) -> bool {
    sound_tracks(original, 0) > 0 && sound_tracks(copy, 1) == 0
}
pub(super) fn card_name(p: &Path) -> String {
    short_name(&files::name(p), 34)
}
pub(super) fn short_name(n: &str, max: usize) -> String {
    let c: Vec<char> = n.chars().collect();
    if c.len() <= max {
        return n.to_string();
    }
    let tail = max * 2 / 5;
    let head = max - tail - 1;
    format!("{}…{}", c[..head].iter().collect::<String>(), c[c.len() - tail..].iter().collect::<String>())
}

// ======================== Tests from the second code review (27 Dec 2026) ========================
#[cfg(test)]
mod s9_names {
    /// Now: "v (clip)" is offered although another window's save is writing it.
    #[test]
    fn s9_m3_name_being_written_is_not_offered() {
        let d = std::env::temp_dir().join("fv-review2").join(format!("s9-m3-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        assert_eq!(super::free_name(&d, "v", "clip", "mp4"), "v (clip)");
        std::fs::write(d.join("v (clip).mp4.fvpart"), b"half").unwrap();
        assert_ne!(super::free_name(&d, "v", "clip", "mp4"), "v (clip)", "two saves get the same name");
    }
}

/// Does this step of the engine say something the card's own words don't ("Saving the clip: writing the file")? The
/// others name the job again ("Saving the clip: saving the clip").
fn own_step(step: &str) -> bool {
    ["Sound", "Writing the file", "Encoding the start", "Adjusting the size"].iter().any(|s| step.starts_with(s))
}
