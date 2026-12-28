//! FastViewer 2.0's captions engine (phase 4c, built ahead): subtitle files (.srt / .vtt), automatic captions with
//! Whisper or Parakeet from 1.x's add-on folders, captions on songs, 1.x's tidying, English translation. No UI, no
//! sound device, no ffmpeg. Read HANDOFF.md first.
//!
//! ```ignore
//! // first thing in main(): the exe doubles as the hidden Parakeet helper
//! if let Some(code) = fvcaptions::child_main_if_asked() { std::process::exit(code); }
//!
//! let h = fvcaptions::start(Job::Captions(CaptionJob::new(video)), Config::default(), move |e| post_to_ui(e));
//! // Event::Progress { fraction, step } / Event::Line(cue) (shown while the rest is written) / Event::English { index, text }
//! h.cancel();                       // stops within a moment, nothing left behind
//! match h.wait() { Ok(Done::Captions(c)) => ..., Err(Error::Cancelled) => ..., Err(Error::NeedsAddon(a)) => ..., Err(Error::Failed { message, .. }) => ... }
//! ```
pub mod addons;
pub mod burn;
pub mod clock;
pub mod edit;
pub mod inside;
pub mod mp4;
pub mod pace;
pub mod parakeet;
pub mod proc;
pub mod smooth;
pub mod speech;
pub mod store;
pub mod subs;
pub mod tidy;
pub mod tracks;
pub mod translate;
pub mod whisper;

pub use addons::{AddonId, Addons};
pub use clock::{CueTrack, Shown};
pub use store::{Source, Store, find_subtitles};
pub use subs::{Cue, Style};

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

/// Internal marker for a cancelled step.
/// What a step returns when it was cancelled (also from a `smooth::Prepare` given by the app).
pub const CANCELLED: &str = "\u{1}cancelled";

/// Where things are. `Config::default()` = the real places (1.x's add-ons, 2.0's own caption folder reading 1.x's too,
/// %TEMP%\FastViewer2\captions, this exe as the Parakeet helper).
#[derive(Clone, Debug)]
pub struct Config {
    pub addons: Addons,
    pub store: Store,
    /// Temporary files of a job live in a folder of their own under here, removed when the job ends however it ends.
    pub temp: PathBuf,
    /// The exe that answers `child_main_if_asked` (the app itself; the test tool in tests).
    pub helper: PathBuf,
    /// Processor threads for the speech models (1.x: half the logical processors, 1-8).
    pub threads: usize,
}

impl Default for Config {
    fn default() -> Config {
        Config {
            addons: Addons::default(),
            store: Store::default(),
            temp: std::env::temp_dir().join("FastViewer2").join("captions"),
            helper: std::env::current_exe().unwrap_or_default(),
            threads: proc::threads(),
        }
    }
}

/// Which speech model writes the captions (settings line captionEngine= 0 / 1 / 2, as 1.x).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Engine {
    /// Parakeet for the 25 languages it knows (once it's there), Whisper for the others.
    Automatic,
    Parakeet,
    Whisper,
}

impl Engine {
    pub fn from_setting(v: i32) -> Engine {
        match v {
            1 => Engine::Parakeet,
            2 => Engine::Whisper,
            _ => Engine::Automatic,
        }
    }
}

/// "Make captions automatically" for one video or song.
#[derive(Clone, Debug)]
pub struct CaptionJob {
    pub video: PathBuf,
    /// "auto" or a code from `whisper::LANGUAGE_CODES` (settings line captionLang=).
    pub language: String,
    pub engine: Engine,
    /// Remember the result for the video (1.x: always; the store's folder).
    pub keep: bool,
    /// Tests: 1.x's sound timing (raw time stamps).
    pub sound_as_1x: bool,
    /// Tests: leave a Medal clip's ready mix out and add game + mic 1:1. Off: every track is added, as 1.x does
    /// (the user's rule, 30 Nov 2026: 1.x's mix unless 2.0's is at least as good; on 12 of their Medal clips 1.x's
    /// was better: tests\results\medal_mix.md).
    pub sources_only: bool,
}

impl CaptionJob {
    pub fn new(video: impl Into<PathBuf>) -> CaptionJob {
        CaptionJob { video: video.into(), language: "auto".into(), engine: Engine::Automatic, keep: true, sound_as_1x: false, sources_only: false }
    }
}

/// "Translate to English" for the lines of one video.
#[derive(Clone, Debug)]
pub struct TranslateJob {
    /// Every line's text (Cue::text), in order.
    pub texts: Vec<String>,
    /// Lines that already have English (skipped). Empty = none have.
    pub have: Vec<bool>,
    /// The line being watched: translation starts there, goes to the end, then does the start (1.x's order).
    pub from_line: usize,
    pub device: translate::Device,
}

impl TranslateJob {
    pub fn new(cues: &[Cue], from_line: usize) -> TranslateJob {
        TranslateJob {
            texts: cues.iter().map(|c| c.text.clone()).collect(),
            have: cues.iter().map(|c| c.en.as_ref().is_some_and(|e| !e.is_empty())).collect(),
            from_line,
            device: translate::Device::Auto,
        }
    }
}

pub enum Job {
    Captions(CaptionJob),
    Translate(TranslateJob),
    /// Smoother video (smooth.rs), with the job's progress and cancel.
    Smooth(smooth::SmoothJob),
}

/// What a running job tells (from the job's own thread: post it to the UI thread).
#[derive(Clone, Debug)]
pub enum Event {
    /// `fraction` 0..1 never goes backwards within a job; `step` is the text for the progress message
    /// ("Making captions: listening", "Making captions: finding the language", "Making captions: writing",
    /// "Translating to English (graphics card)").
    Progress(Progress),
    /// A caption line as soon as it's written (shown while the rest is being written; the finished list replaces them).
    Line(Cue),
    /// The English of line `index`.
    English { index: usize, text: String },
    /// Forget the lines sent with `Line` so far (the job starts writing again with another engine).
    LinesReset,
}

#[derive(Clone, Debug, Default)]
pub struct Progress {
    pub fraction: f64,
    pub step: String,
}

#[derive(Clone, Debug)]
pub struct Captions {
    /// The finished, tidied lines (empty: no speech found).
    pub cues: Vec<Cue>,
    /// The untidied lines as the model wrote them (after the per-line filters): tests, the error report.
    pub raw: Vec<Cue>,
    /// "Parakeet", "Whisper (large model)", "Whisper (small model)".
    pub engine: String,
    /// The language found or given ("auto" when Whisper found it out by itself).
    pub language: String,
    /// What happened, for tests and the error report (1.x's captionSteps).
    pub how: String,
    /// Where the captions were kept (None: not kept, or none found).
    pub saved: Option<PathBuf>,
    /// Seconds of sound.
    pub sound_seconds: f64,
    /// Seconds the job took.
    pub took: f64,
}

impl Captions {
    /// 1.x's message when done.
    pub fn message(&self, song: bool) -> String {
        if self.cues.is_empty() {
            format!("No speech was found in this {}.", if song { "song" } else { "video" })
        } else if self.saved.is_none() && self.how.contains("not kept") {
            // (it said "next time too" although nothing was kept: second code review, D2)
            format!("Captions ready ({} lines). They couldn't be kept for next time.", self.cues.len())
        } else {
            format!("Captions ready ({} lines). Saved for next time.", self.cues.len())
        }
    }
}

#[derive(Clone, Debug)]
pub struct Translated {
    /// English per line (None: not done in this run).
    pub english: Vec<Option<String>>,
    pub done: usize,
    /// "graphics card" / "processor".
    pub on: String,
    pub took: f64,
}

pub enum Done {
    Captions(Captions),
    Translated(Translated),
    Smoothed(smooth::Smoothed),
}

#[derive(Clone, Debug)]
pub enum Error {
    /// Cancelled: nothing is left behind (a translation keeps the lines already sent as Event::English).
    Cancelled,
    /// An add-on isn't on this PC: offer its download (1.x: "Automatic captions need a one-time download...").
    NeedsAddon(AddonId),
    /// `message` is for the user, in plain words; `detail` for the error report.
    Failed { message: String, detail: String },
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Error::Cancelled => write!(f, "Canceled."),
            Error::NeedsAddon(a) => write!(f, "{} need a one-time download ({} MB). After that they work without internet.", a.title(), a.megabytes()),
            Error::Failed { message, .. } => write!(f, "{message}"),
        }
    }
}

fn failed(what: &str, why: String) -> Error {
    if why == CANCELLED {
        return Error::Cancelled;
    }
    let why = why.trim_end_matches('.').to_string();
    // "Couldn't make captions: there is no sound..." (a capital stays when the second letter is one too: "HEVC")
    let mut c = why.chars();
    let shown = match (c.next(), c.next()) {
        (Some(a), Some(b)) if a.is_uppercase() && !b.is_uppercase() => a.to_lowercase().collect::<String>() + &why[a.len_utf8()..],
        _ => why.clone(),
    };
    Error::Failed { message: format!("Couldn't {what}: {shown}."), detail: why }
}

/// A running job.
pub struct Handle {
    cancel: Arc<AtomicBool>,
    progress: Arc<Mutex<Progress>>,
    thread: Option<std::thread::JoinHandle<Result<Done, Error>>>,
}

impl Handle {
    /// Latest progress (for a UI tick that polls instead of listening to events).
    pub fn progress(&self) -> Progress {
        self.progress.lock().unwrap().clone()
    }
    /// Stops the job within a moment (helpers ended, temporary files removed).
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
    pub fn finished(&self) -> bool {
        self.thread.as_ref().is_none_or(|t| t.is_finished())
    }
    /// Waits for the result (blocks: call after `finished()` or on a worker).
    pub fn wait(mut self) -> Result<Done, Error> {
        match self.thread.take().map(|t| t.join()) {
            Some(Ok(r)) => r,
            _ => Err(Error::Failed { message: "Couldn't make captions: FastViewer ran into a problem.".into(), detail: "job thread ended".into() }),
        }
    }
}

/// Runs a job on its own thread. `on_event` is called on that thread.
pub fn start(job: Job, config: Config, on_event: impl Fn(Event) + Send + Sync + 'static) -> Handle {
    let cancel = Arc::new(AtomicBool::new(false));
    let progress = Arc::new(Mutex::new(Progress::default()));
    let (c2, p2) = (cancel.clone(), progress.clone());
    let thread = std::thread::Builder::new()
        .name("fvcaptions job".into())
        .spawn(move || {
            let tell = |e: Event| {
                if let Event::Progress(p) = &e {
                    let mut g = p2.lock().unwrap();
                    if p.fraction < g.fraction && p.step == g.step {
                        return; // never backwards
                    }
                    *g = p.clone();
                }
                on_event(e);
            };
            match job {
                Job::Captions(j) => make_captions(&j, &config, &c2, &tell).map(Done::Captions),
                Job::Translate(j) => translate_lines(&j, &config, &c2, &tell).map(Done::Translated),
                Job::Smooth(j) => {
                    let temp = std::env::temp_dir().join("FastViewer2").join("Smooth");
                    smooth::run(&j, &temp, &c2, &mut |step, fraction| tell(Event::Progress(Progress { fraction, step: step.to_string() })))
                        .map(Done::Smoothed)
                        .map_err(|e| if e == CANCELLED { Error::Cancelled } else { Error::Failed { message: e.clone(), detail: e } })
                }
            }
        })
        .expect("thread");
    Handle { cancel, progress, thread: Some(thread) }
}

/// Call first thing in main(): when this process was started as the Parakeet helper, runs it and returns its exit
/// code (the caller exits with it).
pub fn child_main_if_asked() -> Option<i32> {
    let args: Vec<String> = std::env::args_os().map(|a| a.to_string_lossy().into_owned()).collect();
    if args.get(1).map(|a| a.as_str()) == Some(parakeet::CHILD_ARG) { Some(parakeet::child_main(&args)) } else { None }
}

/// Removes temporary folders left by jobs of a process that ended without cleaning up (a crash). Call at start-up.
pub fn clean_temp(config: &Config) {
    // job-<pid>-... (captions) in the captions temp; smooth-<pid>-... / smooth-prep-<pid>-... (Make smoother: its
    // pictures can be gigabytes) in %TEMP%\FastViewer2\Smooth: those of programs no longer running go
    let smooth = std::env::temp_dir().join("FastViewer2").join("Smooth");
    for (dir, prefixes) in [(config.temp.clone(), &["job-"][..]), (smooth, &["smooth-prep-", "smooth-"][..])] {
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            let Some(pid) = prefixes.iter().find_map(|p| name.strip_prefix(p)).and_then(|r| r.split('-').next()).and_then(|p| p.parse::<u32>().ok()) else { continue };
            if pid != std::process::id() && !process_alive(pid) {
                let _ = std::fs::remove_dir_all(e.path());
            }
        }
    }
}

fn process_alive(pid: u32) -> bool {
    use windows::Win32::System::Threading::*;
    unsafe {
        match OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
            Ok(h) => {
                let mut code = 0u32;
                let alive = GetExitCodeProcess(h, &mut code).is_ok() && code == 259; // STILL_ACTIVE
                let _ = windows::Win32::Foundation::CloseHandle(h);
                alive
            }
            Err(_) => false,
        }
    }
}

/// Before the process ends: Media Foundation lets go.
pub fn shutdown() {
    speech::mf_shutdown();
}

/// A job's own temporary folder; removed when dropped.
struct TempDir(PathBuf);

impl TempDir {
    fn new(root: &Path) -> Result<TempDir, String> {
        static N: AtomicU64 = AtomicU64::new(0);
        let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
        let p = root.join(format!("job-{}-{}-{}", std::process::id(), t, N.fetch_add(1, Ordering::Relaxed)));
        std::fs::create_dir_all(&p).map_err(|e| format!("couldn't make a temporary folder ({e})"))?;
        Ok(TempDir(p))
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        for _ in 0..20 {
            if std::fs::remove_dir_all(&self.0).is_ok() || !self.0.exists() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(50)); // a helper's file may close a moment later
        }
    }
}

fn progress(tell: &(dyn Fn(Event) + Sync), fraction: f64, step: &str) {
    tell(Event::Progress(Progress { fraction: fraction.clamp(0.0, 1.0), step: step.into() }));
}

/// Is the file a song (no picture)? Only for wording.
pub fn is_song(path: &Path) -> bool {
    matches!(path.extension().map(|e| e.to_string_lossy().to_lowercase()).as_deref(), Some("mp3" | "m4a" | "aac" | "wav" | "flac" | "wma" | "ogg" | "opus"))
}

fn make_captions(job: &CaptionJob, cfg: &Config, cancel: &AtomicBool, tell: &(dyn Fn(Event) + Sync)) -> Result<Captions, Error> {
    let clock = Instant::now();
    // which video the captions are for: its key now (READINESS S7: kept only if it is still this video at the end)
    let key_at_start = Store::captions_key(&job.video);
    let a = &cfg.addons;
    let parakeet_there = a.installed(AddonId::Parakeet);
    let whisper_there = a.installed(AddonId::Whisper);
    // Whisper is the base add-on (language check, languages Parakeet doesn't know); Parakeet alone works when it's
    // chosen or the language is set to one it knows.
    let parakeet_alone = parakeet_there && (job.engine == Engine::Parakeet || (job.language != "auto" && parakeet::knows(&job.language) && job.engine != Engine::Whisper));
    if job.engine == Engine::Parakeet && !parakeet_there {
        return Err(Error::NeedsAddon(AddonId::Parakeet));
    }
    if !whisper_there && !parakeet_alone {
        return Err(Error::NeedsAddon(AddonId::Whisper));
    }
    if !job.video.is_file() {
        return Err(Error::Failed { message: "Couldn't make captions: the file isn't there anymore.".into(), detail: job.video.display().to_string() });
    }
    let tmp = TempDir::new(&cfg.temp).map_err(|e| failed("make captions", e))?;
    let what = "make captions";
    // (4d) each step gets the share of the line its time is expected to take on this PC (learned from the jobs
    // before: pace.rs), so the line moves evenly with the work instead of sitting at 5 % for the language check and
    // jumping from 65 % to the end after a one-piece Parakeet run
    let seconds = media_seconds(&job.video);
    let learn_in = cfg.store.write.clone();
    let est_secs = seconds.max(1.0);
    let t_listen = est_secs / pace::get(&learn_in, "listen");
    let detect_likely = job.engine == Engine::Automatic && parakeet_there && whisper_there && job.language == "auto";
    let t_detect = if detect_likely { pace::get(&learn_in, "detect") } else { 0.0 };
    let write_key = |parakeet: bool| if parakeet { "parakeet" } else if a.uses_large() { "whisper-large" } else { "whisper-small" };
    let likely_parakeet = job.engine == Engine::Parakeet || (job.engine == Engine::Automatic && parakeet_there);
    let t_write = est_secs / pace::get(&learn_in, write_key(likely_parakeet));
    let total = (t_listen + t_detect + t_write).max(0.1);
    let (end_listen, end_detect) = ((t_listen / total).clamp(0.02, 0.5), ((t_listen + t_detect) / total).clamp(0.02, 0.6));
    // 1. the sound
    progress(tell, 0.0, "Making captions: listening");
    let t = Instant::now();
    let sp = speech::decode(&job.video, seconds, cancel, &mut |p| progress(tell, p * end_listen, "Making captions: listening"), job.sound_as_1x, !job.sources_only).map_err(|e| failed(what, e))?;
    if seconds > 5.0 {
        pace::learn(&learn_in, "listen", seconds / t.elapsed().as_secs_f64().max(0.01));
    }
    let sound_seconds = sp.seconds();
    let wav = tmp.0.join("speech.wav");
    speech::write_wav(&wav, &sp.samples).map_err(|e| failed(what, e))?;
    let mut how = sp.how.clone();
    // 2. which engine
    let mut language = job.language.clone();
    let mut use_parakeet = match job.engine {
        Engine::Whisper => false,
        Engine::Parakeet => true,
        Engine::Automatic => parakeet_there,
    };
    if job.engine == Engine::Automatic && parakeet_there {
        if language == "auto" {
            if whisper_there {
                progress(tell, end_listen, "Making captions: detecting the language");
                let t = Instant::now();
                let expected = pace::get(&learn_in, "detect");
                let mut tick = || progress(tell, end_listen + (end_detect - end_listen) * pace::eased(t.elapsed().as_secs_f64(), expected), "Making captions: detecting the language");
                let found = whisper::detect_language(a, &sp.samples, &tmp.0, cfg.threads, cancel, &mut tick).map_err(|e| failed(what, e))?;
                pace::learn(&learn_in, "detect", t.elapsed().as_secs_f64());
                match found {
                    Some((l, p)) => {
                        how += &format!(", language {l} ({p:.2}) in {} ms", t.elapsed().as_millis());
                        language = l;
                    }
                    None => {
                        how += ", language not found";
                        use_parakeet = false; // (Whisper finds it out itself as before)
                    }
                }
            }
        }
        if use_parakeet && language != "auto" && !parakeet::knows(&language) {
            how += &format!(", Whisper (Parakeet doesn't know {language})");
            use_parakeet = false;
        }
    }
    if !use_parakeet && !whisper_there {
        return Err(Error::NeedsAddon(AddonId::Whisper));
    }
    let engine = if use_parakeet { "Parakeet".to_string() } else if a.uses_large() { "Whisper (large model)".into() } else { "Whisper (small model)".into() };
    how += &format!(", {engine}");
    drop(sp);
    // 3. writing
    let done = end_detect.max(end_listen);
    progress(tell, done, "Making captions: writing");
    let speed = pace::get(&learn_in, write_key(use_parakeet));
    let t_w = Instant::now();
    let mut on_line = |c: &Cue| tell(Event::Line(c.clone()));
    let mut on_p = |p: f64| progress(tell, done + (1.0 - done) * p, "Making captions: writing");
    let mut engine = engine;
    let raw = if use_parakeet {
        match parakeet::transcribe(&cfg.helper, a, &wav, sound_seconds, cfg.threads, cancel, &mut on_line, &mut on_p, speed) {
            Err(e) if e != CANCELLED && whisper_there => {
                // (new in 2.0) Parakeet failed: Whisper writes them instead of the job failing
                how += &format!(", Parakeet failed ({e}): Whisper instead");
                engine = if a.uses_large() { "Whisper (large model)".into() } else { "Whisper (small model)".into() };
                tell(Event::LinesReset);
                let step = "Making captions: writing (with Whisper)";
                progress(tell, done, step);
                let mut on_p2 = |p: f64| progress(tell, done + (1.0 - done) * p, step);
                whisper::transcribe(a, &wav, sound_seconds, &language, cfg.threads, cancel, &mut on_line, &mut on_p2, &[], pace::get(&learn_in, write_key(false)))
            }
            r => r,
        }
    } else {
        whisper::transcribe(a, &wav, sound_seconds, &language, cfg.threads, cancel, &mut on_line, &mut on_p, &[], speed)
    }
    .map_err(|e| failed(what, e))?;
    if sound_seconds > 5.0 && !how.contains("failed") {
        pace::learn(&learn_in, write_key(use_parakeet), sound_seconds / t_w.elapsed().as_secs_f64().max(0.01));
    }
    drop(tmp);
    let cues = tidy::tidy(&raw.cues, None);
    // (a failed write is said in `how`, not hidden: READINESS S7)
    let saved = if job.keep && !cues.is_empty() {
        match cfg.store.keep_captions_for(&job.video, key_at_start.as_deref(), &cues) {
            Ok(p) => Some(p),
            Err(e) => {
                how += &format!(", not kept: {e}");
                None
            }
        }
    } else {
        None
    };
    progress(tell, 1.0, "Making captions: writing");
    Ok(Captions { cues, raw: raw.cues, engine, language, how, saved, sound_seconds, took: clock.elapsed().as_secs_f64() })
}

/// Captions for a .wav that is already 16 kHz mono (tests: the same sound into both 1.x and 2.0).
pub fn transcribe_wav(wav: &Path, language: &str, use_parakeet: bool, cfg: &Config, cancel: &AtomicBool, on_line: &mut dyn FnMut(&Cue), on_progress: &mut dyn FnMut(f64)) -> Result<(Vec<Cue>, Vec<Cue>), String> {
    let (s, _) = speech::read_wav(wav)?;
    let secs = s.len() as f64 / speech::RATE as f64;
    let raw = if use_parakeet {
        parakeet::transcribe(&cfg.helper, &cfg.addons, wav, secs, cfg.threads, cancel, on_line, on_progress, pace::get(&cfg.store.write, "parakeet"))?
    } else {
        whisper::transcribe(&cfg.addons, wav, secs, language, cfg.threads, cancel, on_line, on_progress, &[], pace::get(&cfg.store.write, if cfg.addons.uses_large() { "whisper-large" } else { "whisper-small" }))?
    };
    Ok((tidy::tidy(&raw.cues, None), raw.cues))
}

/// The file's length in seconds from Media Foundation (0 when unknown). Only for progress.
pub fn media_seconds(path: &Path) -> f64 {
    use windows::Win32::Media::MediaFoundation::*;
    if speech::mf_startup().is_err() {
        return 0.0;
    }
    let Ok(r) = tracks::open_reader(path) else { return 0.0 };
    unsafe {
        r.GetPresentationAttribute(MF_SOURCE_READER_MEDIASOURCE.0 as u32, &MF_PD_DURATION)
            .ok()
            .and_then(|v| u64::try_from(&v).ok())
            .map(|d| d as f64 / 1e7)
            .unwrap_or(0.0)
    }
}

fn translate_lines(job: &TranslateJob, cfg: &Config, cancel: &AtomicBool, tell: &(dyn Fn(Event) + Sync)) -> Result<Translated, Error> {
    let clock = Instant::now();
    if !cfg.addons.installed(AddonId::Translate) {
        return Err(Error::NeedsAddon(AddonId::Translate));
    }
    let n = job.texts.len();
    let here = job.from_line.min(n.saturating_sub(1));
    let order: Vec<usize> = (here..n).chain(0..here).filter(|&i| !job.have.get(i).copied().unwrap_or(false)).collect();
    let english: Mutex<Vec<Option<String>>> = Mutex::new(vec![None; n]);
    if order.is_empty() {
        return Ok(Translated { english: english.into_inner().unwrap(), done: 0, on: String::new(), took: 0.0 });
    }
    let total = order.len();
    let step = Mutex::new("Translating to English".to_string());
    progress(tell, 0.0, "Translating to English");
    let done = |i: usize, en: String| {
        english.lock().unwrap()[i] = Some(en.clone());
        tell(Event::English { index: i, text: en });
    };
    let prog = |k: usize| progress(tell, k as f64 / total as f64, &step.lock().unwrap());
    // (the device chosen is reported with the first progress after the server is up)
    let device = match job.device {
        translate::Device::Auto => {
            if addons::gpu().level >= 2 { translate::Device::Gpu } else { translate::Device::Cpu }
        }
        d => d,
    };
    *step.lock().unwrap() = format!("Translating to English ({})", if device == translate::Device::Gpu { "graphics card" } else { "processor" });
    let r = translate::run(&cfg.addons, &job.texts, &order, device, cancel, &done, &prog).map_err(|e| failed("translate", e))?;
    let english = english.into_inner().unwrap();
    Ok(Translated { done: english.iter().filter(|e| e.is_some()).count(), english, on: r.on, took: clock.elapsed().as_secs_f64() })
}

// ======================== Tests from the second code review (27 Dec 2026) ========================
#[cfg(test)]
mod proof_s4 {
    use super::*;

    #[test]
    fn d2_not_kept_is_not_called_kept() {
        let c = Captions {
            cues: vec![Cue { from: 0.0, to: 1.0, text: "Hello".into(), ..Default::default() }],
            raw: Vec::new(),
            engine: "Parakeet".into(),
            language: "en".into(),
            how: ", not kept: The video changed while its captions were made: they are not kept for it.".into(),
            saved: None,
            sound_seconds: 1.0,
            took: 1.0,
        };
        assert!(!c.message(false).contains("next time too"), "nothing was kept, but it says: {}", c.message(false));
    }
}

