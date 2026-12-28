// fvengine: FastViewer 2.0's editor engine (phase 4b). No UI, no sound device, no ffmpeg: Media Foundation and
// Direct3D 11 only. See ..\HANDOFF.md for how to use it.
//
// Every job is a plain struct handed to `start` (runs on its own thread: progress, cancel, result) or to the
// matching `run_*` function (runs on the caller's thread). Errors are sentences a user can read (`Error::Failed`
// carries the technical detail separately, for the error report).
pub mod audio;
pub mod clip;
pub mod flac;
pub mod gif;
pub mod h264;
pub mod hevc;
pub mod mf;
pub mod mp3;
pub mod mp4;
pub mod mux;
pub mod photo;
pub mod probe;
pub mod song;
pub mod stretch;
pub mod turn;
pub mod venc;
pub mod video;

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

/// Internal errors are plain sentences, optionally followed by technical detail in square brackets
/// ("... failed [0x80070005 Access is denied]"). A cancelled job is this exact text.
pub const CANCELLED: &str = "cancelled";

#[derive(Clone, Debug, PartialEq)]
pub enum Error {
    Cancelled,
    /// `message`: for the user, in plain words. `detail`: error numbers and the like, for the error report.
    Failed { message: String, detail: String },
}

impl Error {
    pub fn from_text(s: String) -> Error {
        if s == CANCELLED {
            return Error::Cancelled;
        }
        match s.rfind(" [") {
            Some(i) if s.ends_with(']') => Error::Failed { message: s[..i].to_string(), detail: s[i + 2..s.len() - 1].to_string() },
            _ => Error::Failed { message: s, detail: String::new() },
        }
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Cancelled => write!(f, "Canceled."),
            Error::Failed { message, .. } => write!(f, "{message}"),
        }
    }
}

/// Puts a finished temporary file in place of `dst` in ONE step: Windows' rename replaces a file that is already
/// there, so the old file stays whole until the new one is in its place (deleting it first lost both when the
/// rename then failed: audit 11 Dec, item 3). A virus scanner or the search indexer may hold a brand-new file for a
/// moment: tried again for up to 1 s (not for a read-only `dst`, which never lets go). On failure the old file is
/// untouched and the finished new one is kept beside it under a free name ("name (new).mp4"; a long encode isn't
/// thrown away: review 12 Dec), else removed.
pub fn replace_file(part: &std::path::Path, dst: &std::path::Path) -> std::io::Result<()> {
    replace_or_keep(part, dst).map_err(|(e, _)| e)
}

/// `replace_file` for a save: the error in plain words (`what`: "The GIF can't be put in place"), naming the kept file.
pub fn put_in_place(part: &std::path::Path, dst: &std::path::Path, what: &str) -> Result<(), String> {
    match replace_or_keep(part, dst) {
        Ok(()) => Ok(()),
        Err((e, Some(kept))) => Err(format!("The new file can't be saved under that name, so it was kept as {} [{e}]", kept.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default())),
        Err((e, None)) => Err(plain_io(what, &e)),
    }
}

fn replace_or_keep(part: &std::path::Path, dst: &std::path::Path) -> Result<(), (std::io::Error, Option<std::path::PathBuf>)> {
    let read_only = std::fs::metadata(dst).map(|m| m.permissions().readonly()).unwrap_or(false);
    let mut tries = 0;
    loop {
        match std::fs::rename(part, dst) {
            Ok(()) => return Ok(()),
            Err(e) if !read_only && tries < 20 && matches!(e.raw_os_error(), Some(5) | Some(32) | Some(33)) => {
                tries += 1;
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            Err(e) => {
                let stem = dst.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                let ext = dst.extension().map(|s| format!(".{}", s.to_string_lossy())).unwrap_or_default();
                let free = (1..100).map(|n| dst.with_file_name(if n == 1 { format!("{stem} (new){ext}") } else { format!("{stem} (new {n}){ext}") })).find(|p| !p.exists());
                if let Some(k) = free {
                    if std::fs::rename(part, &k).is_ok() {
                        return Err((e, Some(k)));
                    }
                }
                let _ = std::fs::remove_file(part);
                return Err((e, None));
            }
        }
    }
}

/// A file error in plain words.
pub fn plain_io(what: &str, e: &std::io::Error) -> String {
    let why = match e.raw_os_error() {
        Some(112) | Some(39) => "the disk is full".to_string(),
        Some(32) | Some(33) => "another app is using the file".to_string(),
        Some(5) => "Windows won't allow it (the folder is protected, or the file is read-only or open elsewhere)".to_string(),
        Some(2) | Some(3) => "the file or folder isn't there".to_string(),
        Some(206) => "the path is too long".to_string(),
        Some(19) => "the disk is write-protected".to_string(),
        _ => match e.kind() {
            std::io::ErrorKind::UnexpectedEof => "the file is incomplete".to_string(),
            _ => "Windows reported an error".to_string(),
        },
    };
    format!("{what}: {why} [{e}]")
}

/// Which sound goes into the saved video.
/// A picture drawn over a copy's pictures (phase 4c: burned-in captions): premultiplied BGRA, `w` x `h`, at (x, y).
#[derive(Clone, Debug)]
pub struct Overlay {
    pub bgra: Vec<u8>,
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

/// Captions burned into a copy: for the picture shown at `t` seconds of the ORIGINAL (its own clock), `w` x `h`
/// pixels, what to draw over it (None: nothing then). Called on the job's thread, picture after picture. A job with
/// one is always encoded (no picture can be copied as it is).
#[derive(Clone)]
pub struct Burn(pub Arc<dyn Fn(f64, u32, u32) -> Option<Arc<Overlay>> + Send + Sync>);
impl std::fmt::Debug for Burn {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Burn")
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Sound {
    /// As 1.x by default: one track as it is; several tracks (a Medal clip) mixed into one, every source at 100%.
    Auto,
    /// A volume per source, in the order of `probe::Info::sound.names` ("Game", "Mic"...): 1.0 = 100%, 0 = left
    /// out, up to 2.0. One source at 1.0 is copied without re-encoding; so is Medal's own ready mix when the
    /// volumes are exactly what it holds.
    Sources(Vec<f32>),
    /// Every track saved as its own track ("Keep the tracks separate").
    Separate,
    Mute,
}

/// What the saved video should be.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Goal {
    /// Save clip: the same pictures and sound, untouched wherever possible.
    KeepQuality,
    /// Save clip, "Smaller file": the same part with the same exact start, end and sound timing, the picture
    /// encoded anew as H.264 at about what 1.x's Save clip spent (0.12 bits a pixel a picture: about half a Medal
    /// clip's size). The sound is still copied where it can be. A video that already spends no more than that is
    /// copied as with `KeepQuality` (encoding it again would only make it worse, not smaller).
    Smaller,
    /// H.264 + AAC in an .mp4 that plays everywhere, upright, normal (non-HDR) colours, one sound track.
    Compatible,
    /// Send to Discord: fits in `bytes` with the best picture that allows (megabytes x 990000 as 1.x counts).
    Fit { bytes: u64 },
}

#[derive(Clone, Debug)]
pub struct VideoJob {
    pub src: PathBuf,
    /// Written through "<dst>.fvpart" and put in place when whole. An existing file is replaced.
    pub dst: PathBuf,
    /// The part to keep, in seconds as the viewer shows them. None = from the start / to the end.
    pub from: Option<f64>,
    pub to: Option<f64>,
    /// The viewer's own turn on top of the file's (clockwise: 0, 90, 180, 270): the copy looks as it is shown.
    pub turn: u32,
    /// The part of the picture to keep: x, y, width, height, each 0..1 of the picture as shown.
    pub crop: Option<[f64; 4]>,
    pub sound: Sound,
    /// Even out volume: the sound this much louder or quieter (1 = as it is).
    pub level: f32,
    /// Keep speed: this many times as fast (1 = normal).
    pub speed: f64,
    /// At another speed: the same pitch (true), or the pitch moves with the speed.
    pub keep_pitch: bool,
    pub goal: Goal,
    /// Never use the graphics card's encoder (tests, comparisons).
    pub software: bool,
    /// Overrides for tests and special cases (0 = the engine decides).
    pub video_bitrate: u32,
    pub audio_bitrate: u32,
    pub max_short: u32,
    pub max_long: u32,
    pub max_fps: f64,
    /// Captions drawn into every picture (phase 4c, "Save a copy with captions", Send to Discord with captions).
    pub burn: Option<Burn>,
}

impl VideoJob {
    pub fn new(src: impl Into<PathBuf>, dst: impl Into<PathBuf>, goal: Goal) -> VideoJob {
        VideoJob { src: src.into(), dst: dst.into(), from: None, to: None, turn: 0, crop: None, sound: Sound::Auto, level: 1.0, speed: 1.0, keep_pitch: true, goal, software: false, video_bitrate: 0, audio_bitrate: 0, max_short: 0, max_long: 0, max_fps: 0.0, burn: None }
    }
}

/// The kind of file a job's result is, as the ending its name needs: "mp4", "mov", "m4a", "mp3", "flac" or "wav".
/// Ask before naming the new file: a part of an MP3 / FLAC / WAV stays what it was when nothing about its sound is
/// changed (a WAV always), anything else that is only sound becomes an .m4a; a .mov that Save clip copies stays .mov.
/// A job whose `dst` ends in .m4a always gets an .m4a (AAC), also from an MP3.
pub fn result_ext(job: &VideoJob) -> &'static str {
    if let Some(e) = song::kept_as(job) {
        return e;
    }
    let src = job.src.as_path();
    let speed = if job.speed > 0.0 { job.speed } else { 1.0 };
    if mp4::looks_like_mp4(src) {
        match mp4::open(src) {
            Ok(m) if m.video().is_none() && !m.sounds().is_empty() => "m4a",
            Ok(m) if &m.brand == b"qt  " && matches!(job.goal, Goal::KeepQuality) && job.crop.is_none() && (speed - 1.0).abs() < 0.001 => "mov",
            _ => "mp4",
        }
    } else if song::kind(src).is_some() || (mf::startup().is_ok() && !clip::has_picture(src)) {
        "m4a"
    } else {
        "mp4"
    }
}

/// What was made.
#[derive(Clone, Debug, Default)]
pub struct Outcome {
    pub path: PathBuf,
    pub bytes: u64,
    pub seconds: f64,
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    /// In plain words what was done ("picture: copied as it is, the first 12 pictures encoded anew; sound: ...").
    pub how: String,
    /// Nothing but (at most) the start was re-encoded.
    pub copied: bool,
    pub frames_copied: u64,
    pub frames_encoded: u64,
    /// Of those, the ones at the start of the clip (the rest are at its end).
    pub frames_encoded_start: u64,
    pub sound_tracks: usize,
    pub sound_copied: bool,
    pub encoder: String,
    pub video_bitrate: u32,
    /// Send to Discord: one line per try.
    pub tries: Vec<String>,
    /// Send to Discord, when the file already fit but could not be sent as it is: why it was made anew, for the
    /// user ("Converted to H.264 so it plays in Discord"); empty otherwise (6 Dec 2026: a 2.5 MB HEVC clip was
    /// re-encoded without a word and looked like a bug).
    pub why: String,
    /// Seconds it took.
    pub took: f64,
}

#[derive(Clone, Debug)]
pub struct Progress {
    /// 0..1 over the whole job.
    pub fraction: f64,
    /// What is happening, for the progress message ("Saving the clip", "Fitting it once more (try 2)").
    pub step: String,
}

/// Saves a video on this thread. `cancel`: set it to stop (the result is then `Error::Cancelled` and nothing is
/// left behind).
pub fn run_video(job: &VideoJob, cancel: &AtomicBool, progress: &mut dyn FnMut(Progress)) -> Result<Outcome, Error> {
    let mut last = -1.0f64;
    let mut step = String::new();
    let mut p = |x: Progress| {
        // (never backwards within a step, and not more often than it changes visibly)
        let f = x.fraction.clamp(0.0, 1.0);
        if x.step != step || f >= last + 0.002 {
            if x.step != step {
                step = x.step.clone();
                last = f;
            } else {
                last = f.max(last);
            }
            progress(Progress { fraction: last, step: x.step });
        }
    };
    let r = clip::run(job, cancel, &mut p);
    if r.is_err() {
        let _ = std::fs::remove_file(format!("{}.fvpart", job.dst.display()));
    }
    r.map_err(Error::from_text)
}

/// Any job, for `start`.
#[derive(Clone, Debug)]
pub enum Job {
    Video(VideoJob),
    Gif(gif::GifJob),
    Photo(photo::PhotoJob),
}

#[derive(Clone, Debug)]
pub enum Done {
    Video(Outcome),
    Gif(gif::GifOutcome),
    Photo(photo::PhotoOutcome),
}

/// A job running on its own thread.
pub struct Handle {
    cancel: Arc<AtomicBool>,
    state: Arc<Mutex<(f64, String)>>,
    thread: Option<std::thread::JoinHandle<Result<Done, Error>>>,
}

impl Handle {
    /// Asks the job to stop; `wait` then returns `Error::Cancelled` (unless it had just finished).
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
    /// The latest progress (0..1) and step, for polling from a UI tick instead of a callback.
    pub fn progress(&self) -> (f64, String) {
        self.state.lock().map(|g| g.clone()).unwrap_or((0.0, String::new()))
    }
    pub fn finished(&self) -> bool {
        self.thread.as_ref().map(|t| t.is_finished()).unwrap_or(true)
    }
    /// Waits for the job and returns what it made.
    pub fn wait(mut self) -> Result<Done, Error> {
        match self.thread.take() {
            Some(t) => t.join().unwrap_or_else(|_| Err(Error::Failed { message: "The job stopped unexpectedly".into(), detail: "panic".into() })),
            None => Err(Error::Cancelled),
        }
    }
}

/// Starts a job on its own thread. `on_progress` is called from that thread (post it to the UI thread); the same
/// numbers can be polled with `Handle::progress`.
pub fn start(job: Job, on_progress: impl Fn(Progress) + Send + 'static) -> Handle {
    let cancel = Arc::new(AtomicBool::new(false));
    let state = Arc::new(Mutex::new((0.0, String::new())));
    let (c2, s2) = (cancel.clone(), state.clone());
    let thread = std::thread::Builder::new()
        .name("fvengine-job".into())
        .spawn(move || {
            let mut p = |x: Progress| {
                if let Ok(mut g) = s2.lock() {
                    *g = (x.fraction, x.step.clone());
                }
                on_progress(x);
            };
            let r = match &job {
                Job::Video(j) => run_video(j, &c2, &mut p).map(Done::Video),
                Job::Gif(j) => gif::run_gif(j, &c2, &mut p).map(Done::Gif),
                Job::Photo(j) => photo::run_photo_cancel(j, &c2).map(Done::Photo),
            };
            unsafe { windows::Win32::System::Com::CoUninitialize() };
            r
        })
        .expect("thread");
    Handle { cancel, state, thread: Some(thread) }
}

/// Call once before the process ends, after every job is done (Media Foundation must let go first).
pub fn shutdown() {
    mf::shutdown();
}

#[cfg(test)]
mod replace_tests {
    use std::os::windows::fs::OpenOptionsExt;
    // FILE_SHARE_READ only: a virus scanner or indexer reading the brand-new file (no rename, no delete meanwhile)
    const SHARE_READ: u32 = 0x1;

    fn files(tag: &str) -> (std::path::PathBuf, std::path::PathBuf) {
        let d = std::env::temp_dir().join(format!("fvengine-replace-{tag}-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&d);
        let (dst, part) = (d.join("clip.mp4"), d.join("clip.mp4.fvpart"));
        std::fs::write(&dst, b"OLD").unwrap();
        std::fs::write(&part, b"NEW").unwrap();
        (dst, part)
    }

    /// The way before the fix: delete, then rename. With the new file held (a scanner) the delete works, the rename
    /// fails: the original is gone and the new file is left as a ".fvpart" nobody looks for. (The fault the fix removes.)
    #[test]
    fn old_way_loses_the_original() {
        let (dst, part) = files("old");
        let h = std::fs::OpenOptions::new().read(true).share_mode(SHARE_READ).open(&part).unwrap();
        let removed = std::fs::remove_file(&dst).is_ok();
        let renamed = std::fs::rename(&part, &dst).is_ok();
        drop(h);
        assert!(removed && !renamed, "removed {removed} renamed {renamed}");
        assert!(!dst.exists(), "the original was lost");
    }

    /// The original gets its name back although something reads it for a moment (one try, before 22 Dec 2026).
    #[test]
    fn put_back_waits_for_a_reader() {
        let (dst, _) = files("back");
        let old = dst.with_extension("mp4.old");
        std::fs::rename(&dst, &old).unwrap();
        let h = std::fs::OpenOptions::new().read(true).share_mode(SHARE_READ).open(&old).unwrap();
        assert!(std::fs::rename(&old, &dst).is_err(), "one try fails");
        let t = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(400));
            drop(h);
        });
        assert!(crate::turn::put_back(&old, &dst));
        t.join().unwrap();
        assert_eq!(std::fs::read(&dst).unwrap(), b"OLD");
    }

    /// The fix: the new file held for good: the original stays whole.
    #[test]
    fn replace_keeps_old_when_new_is_held() {
        let (dst, part) = files("held");
        let h = std::fs::OpenOptions::new().read(true).share_mode(SHARE_READ).open(&part).unwrap();
        let r = super::replace_file(&part, &dst);
        drop(h);
        assert!(r.is_err());
        assert_eq!(std::fs::read(&dst).unwrap(), b"OLD");
    }

    /// The review (12 Dec): the place held for good: the old file stays whole and the finished new one is kept beside
    /// it as "name (new)", named in the message.
    #[test]
    fn replace_keeps_new_when_place_is_held() {
        let (dst, part) = files("place");
        let h = std::fs::OpenOptions::new().read(true).share_mode(SHARE_READ).open(&dst).unwrap();
        let r = super::put_in_place(&part, &dst, "x");
        drop(h);
        let kept = dst.with_file_name(format!("{} (new).{}", dst.file_stem().unwrap().to_string_lossy(), dst.extension().unwrap().to_string_lossy()));
        assert!(r.as_ref().err().map(|m| m.contains("kept as")).unwrap_or(false), "{r:?}");
        assert_eq!(std::fs::read(&dst).unwrap(), b"OLD");
        assert!(kept.exists() && !part.exists());
        let _ = std::fs::remove_file(&kept);
    }

    /// The fix: the new file held for a moment (300 ms): it goes in place once it is let go.
    #[test]
    fn replace_waits_for_a_short_hold() {
        let (dst, part) = files("short");
        let h = std::fs::OpenOptions::new().read(true).share_mode(SHARE_READ).open(&part).unwrap();
        let t = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(300));
            drop(h);
        });
        super::replace_file(&part, &dst).unwrap();
        t.join().unwrap();
        assert_eq!(std::fs::read(&dst).unwrap(), b"NEW");
    }

    #[test]
    fn replace_puts_new_in_place() {
        let (dst, part) = files("ok");
        super::replace_file(&part, &dst).unwrap();
        assert_eq!(std::fs::read(&dst).unwrap(), b"NEW");
        assert!(!part.exists());
    }
}
