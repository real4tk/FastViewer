//! FastViewer 2.0's health log and fun stats.
//!
//! **Recording** (any thread, never touches the disk, never waits on another thread for more than the few
//! microseconds the writer needs to swap a thread's numbers out): `shown`, `folder`, `played`, `decode_failed`,
//! `sound_stopped`, `flash_frame`, `error`, `saved`, `count`, `memory_after_idle`. Each window thread adds into its
//! own small accumulator behind its own lock (nobody else takes it except the writer, once a minute), so a call costs
//! about as much as a few additions (measured: `fvhealth bench`).
//!
//! **Writing**: `start` runs one below-normal "health" thread that, once a minute when something was recorded (and
//! just before midnight), takes every thread's numbers and adds them to the file (`store::commit`). It also samples
//! the process's memory every 10 s for the day's highest. Nothing is written while nothing happens.
//!
//! **Reading** (on a worker thread: it writes first so the numbers are current): `diagnostics()` for "Copy
//! diagnostics", `stats()` for Settings > About's "Your stats".
#![allow(clippy::new_without_default)]

pub mod block;
pub mod date;
pub mod hist;
pub mod report;
pub mod store;
pub mod sys;
#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

use block::{Block, Folder, Span, Stutter, SLOW_MS};
use date::Date;

pub use report::{diagnostics_text, Stats};
pub use store::Written;

/// What came on screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Photo,
    Video,
    Song,
}

/// How it came on screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum How {
    /// Next / previous / a grid or strip click / the wheel: the switch time ("shown N ms after asked").
    Switch,
    /// A file handed to a running FastViewer (double-clicked in Explorer while it waits in the background).
    Open,
    /// The first file after FastViewer started: from the process start to the picture on screen.
    Cold,
}

/// A video or song that stopped playing (switched away, closed, ended). Report it once per time it played.
#[derive(Clone, Debug)]
pub struct Played<'a> {
    pub path: &'a Path,
    pub song: bool,
    /// Seconds on the clock while it played (pauses not counted), and seconds of the media that went by (more at 2x).
    pub wall_secs: f64,
    pub media_secs: f64,
    /// Pictures shown and pictures that were due but not shown (videos; 0 for songs).
    pub frames_shown: u64,
    pub frames_dropped: u64,
    /// The longest time the picture stood still while it should have moved, ms (0 if not measured).
    pub longest_stall_ms: f64,
    /// The video's frame rate (for the diagnostics: a 120 fps clip drops more easily).
    pub fps: f64,
}

impl Default for Played<'_> {
    fn default() -> Self {
        Played { path: Path::new(""), song: false, wall_secs: 0.0, media_secs: 0.0, frames_shown: 0, frames_dropped: 0, longest_stall_ms: 0.0, fps: 0.0 }
    }
}

/// Things saved with the editor (fun stats: clips saved, GIFs made, space saved by Smaller file).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Saved {
    Clip,
    SmallerFile,
    CompatibleCopy,
    Gif,
    Discord,
    Crop,
    Frame,
    Convert,
    ReplaceOriginal,
    Turn,
}

impl Saved {
    pub fn key(self) -> &'static str {
        match self {
            Saved::Clip => "clip",
            Saved::SmallerFile => "smaller",
            Saved::CompatibleCopy => "compatible",
            Saved::Gif => "gif",
            Saved::Discord => "discord",
            Saved::Crop => "crop",
            Saved::Frame => "frame",
            Saved::Convert => "convert",
            Saved::ReplaceOriginal => "replace",
            Saved::Turn => "turn",
        }
    }
}

/// Little things counted for the fun stats.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fun {
    Rotate,
    FullScreen,
    MiniPlayer,
    Hold2x,
    Slideshow,
    Deleted,
    Grid,
    Zoom,
}

impl Fun {
    pub fn key(self) -> &'static str {
        match self {
            Fun::Rotate => "rotate",
            Fun::FullScreen => "fullscreen",
            Fun::MiniPlayer => "mini",
            Fun::Hold2x => "hold",
            Fun::Slideshow => "slideshow",
            Fun::Deleted => "deleted",
            Fun::Grid => "grid",
            Fun::Zoom => "zoom",
        }
    }
}

// ---------------------------------------------------------------------------------------------- the recorders

/// A thread's numbers since the writer last took them. Folders are numbered (`FOLDERS`) so a switch only indexes.
#[derive(Default)]
struct Acc {
    folder: Option<u32>,
    /// Day block without its date (the writer gives it one); folders, stutters and clips are kept below.
    b: Option<Block>,
    /// (folder number, its numbers): the few folders this thread showed since the last drain.
    folders: Vec<(u32, FolderAcc)>,
    stutters: Vec<Stutter>,
    clips: Vec<(String, f64)>,
}

#[derive(Default, Clone, Copy)]
struct FolderAcc {
    n: u64,
    slow: u64,
    worst: f64,
    watched: f64,
}

impl Acc {
    #[inline]
    fn b(&mut self) -> &mut Block {
        self.b.get_or_insert_with(|| Block::new(Span::Day(Date::default())))
    }
    #[inline]
    fn f(&mut self) -> Option<&mut FolderAcc> {
        let id = self.folder?;
        let i = match self.folders.iter().position(|f| f.0 == id) {
            Some(i) => i,
            None => {
                self.folders.push((id, FolderAcc::default()));
                self.folders.len() - 1
            }
        };
        Some(&mut self.folders[i].1)
    }
}

type Shard = Arc<Mutex<Acc>>;

static ON: AtomicBool = AtomicBool::new(false);
static SHARDS: Mutex<Vec<Shard>> = Mutex::new(Vec::new());

thread_local! {
    static SHARD: Shard = {
        let s: Shard = Arc::new(Mutex::new(Acc::default()));
        SHARDS.lock().unwrap_or_else(|e| e.into_inner()).push(s.clone());
        s
    };
}

/// A time or amount as recorded: anything not finite or below 0 counts as 0, and nothing over ~11 days.
#[inline]
fn fin(x: f64) -> f64 {
    if x.is_finite() && x > 0.0 { x.min(1e9) } else { 0.0 }
}

/// Paths in the file stay short (a long-path name could otherwise fill the 64 KB alone).
pub const MAX_PATH_CHARS: usize = 260;
fn short_path(s: &str) -> String {
    match s.char_indices().nth(MAX_PATH_CHARS) {
        Some((i, _)) => format!("{}…", &s[..i]),
        None => s.to_string(),
    }
}

#[inline]
fn with(f: impl FnOnce(&mut Acc)) {
    if !ON.load(Ordering::Relaxed) {
        return;
    }
    let _ = SHARD.try_with(|s| {
        let mut a = s.lock().unwrap_or_else(|e| e.into_inner());
        f(&mut a);
    });
}

/// Folder numbers: path -> number, so a thread's switches count per folder without touching strings.
struct Folders {
    ids: HashMap<String, u32>,
    list: Vec<(String, u64)>,
}

static FOLDERS: Mutex<Option<Folders>> = Mutex::new(None);
const MAX_FOLDERS: usize = 4096;

/// The window on this thread now shows files from `dir` (call when the folder changes, not on every switch).
pub fn folder(dir: &Path, files: usize) {
    if !ON.load(Ordering::Relaxed) {
        return;
    }
    let key = short_path(&dir.to_string_lossy());
    let id = {
        let mut g = FOLDERS.lock().unwrap_or_else(|e| e.into_inner());
        let fs = g.get_or_insert_with(|| Folders { ids: HashMap::new(), list: Vec::new() });
        let lower = key.to_lowercase();
        match fs.ids.get(&lower) {
            Some(&i) => {
                let e = &mut fs.list[i as usize].1;
                *e = (*e).max(files as u64);
                Some(i)
            }
            None if fs.list.len() < MAX_FOLDERS => {
                let i = fs.list.len() as u32;
                fs.ids.insert(lower, i);
                fs.list.push((key, files as u64));
                Some(i)
            }
            None => None,
        }
    };
    // also makes this thread's accumulator now, so the first switch doesn't pay for it
    with(|a| {
        a.folder = id;
        a.b();
    });
}

/// A file came on screen `ms` after it was asked for. The one call on the switching path: a histogram bucket, a few
/// additions, under this thread's own lock.
#[inline]
pub fn shown(kind: Kind, how: How, ms: f64) {
    let ms = fin(ms);
    with(|a| {
        let b = a.b();
        match kind {
            Kind::Photo => b.photos += 1,
            Kind::Video => b.videos += 1,
            Kind::Song => b.songs += 1,
        }
        match how {
            How::Switch => {
                b.switch.add(ms);
                let slow = ms >= SLOW_MS;
                if slow {
                    b.slow += 1;
                }
                if ms >= block::BLINK_MS {
                    b.over_blink += 1;
                }
                if let Some(f) = a.f() {
                    f.n += 1;
                    if slow {
                        f.slow += 1;
                    }
                    if ms > f.worst {
                        f.worst = ms;
                    }
                }
            }
            How::Open => b.open.add(ms),
            How::Cold => {
                if kind == Kind::Photo { b.cold_photo.add(ms) } else { b.cold_video.add(ms) }
            }
        }
    });
}

/// A video or song stopped playing. Played for less than a second (skipped past while switching) counts its
/// pictures but not as "played".
pub fn played(p: &Played) {
    let p = Played { path: p.path, song: p.song, wall_secs: fin(p.wall_secs), media_secs: fin(p.media_secs), frames_shown: p.frames_shown, frames_dropped: p.frames_dropped, longest_stall_ms: fin(p.longest_stall_ms), fps: fin(p.fps) };
    with(|a| {
        let real = p.wall_secs >= 1.0;
        let dropped = p.frames_dropped;
        // stuttered: pictures dropped often enough to see (3 or more, and over 0.5 % of them), or a stall of a
        // quarter second
        let stuttered = (dropped >= 3 && dropped as f64 > 0.005 * (p.frames_shown + dropped) as f64) || p.longest_stall_ms >= 250.0;
        {
            let b = a.b();
            let v = &mut b.video;
            if real {
                v.n += 1;
                v.watched += p.wall_secs;
                v.media += p.media_secs.max(0.0);
                if p.song {
                    v.music += p.wall_secs;
                }
            }
            v.shown += p.frames_shown;
            v.dropped += dropped;
            if stuttered {
                v.stuttered += 1;
            }
        }
        if real {
            if let Some(f) = a.f() {
                f.watched += p.wall_secs;
            }
        }
        let path = short_path(&p.path.to_string_lossy());
        if real {
            match a.clips.iter().position(|c| c.0 == *path) {
                Some(i) => a.clips[i].1 += p.wall_secs,
                None if a.clips.len() < 200 => a.clips.push((path.clone(), p.wall_secs)),
                None => {}
            }
        }
        if stuttered {
            match a.stutters.iter().position(|s| s.path == *path) {
                Some(i) => {
                    let s = &mut a.stutters[i];
                    s.dropped += dropped;
                    s.shown += p.frames_shown;
                    s.stall = s.stall.max(p.longest_stall_ms);
                }
                None if a.stutters.len() < 50 => a.stutters.push(Stutter { path: path.clone(), dropped, shown: p.frames_shown, stall: p.longest_stall_ms, fps: p.fps, drive: String::new() }),
                None => {}
            }
        }
    });
}

/// A file couldn't be shown (a picture or video that wouldn't decode). Only its type is kept.
pub fn decode_failed(path: &Path) {
    let ext = path.extension().map(|e| format!(".{}", e.to_string_lossy().to_lowercase())).unwrap_or_default();
    let ext = if report::KNOWN_TYPES.contains(&ext.as_str()) { ext } else { "other".to_string() };
    with(|a| *a.b().decode.entry(ext).or_insert(0) += 1);
}

/// The sound stopped by itself while a video or song played (the player noticed and restarted it, or gave up).
pub fn sound_stopped() {
    with(|a| a.b().sound_stopped += 1);
}

/// A flat (black / grey) frame was seen between two files.
pub fn flash_frame() {
    with(|a| a.b().flash += 1);
}

/// An error was written to errors.txt (fvsystem's ErrorLog).
pub fn error() {
    with(|a| a.b().errors += 1);
}

/// Something was saved with the editor: `bytes_in` = the source, `bytes_out` = the result (for Smaller file's
/// "space saved"; pass 0, 0 when it doesn't matter).
pub fn saved(what: Saved, bytes_in: u64, bytes_out: u64) {
    with(|a| {
        let b = a.b();
        *b.saved.entry(what.key().to_string()).or_insert(0) += 1;
        if what == Saved::SmallerFile && bytes_in > 0 {
            b.smaller_in += bytes_in;
            b.smaller_out += bytes_out.min(bytes_in);
        }
    });
}

pub fn count(what: Fun) {
    with(|a| *a.b().counts.entry(what.key().to_string()).or_insert(0) += 1);
}

/// The memory (Task Manager's number, MB) after the app let go of what it didn't need (2.0's idle trim).
pub fn memory_after_idle(mb: f64) {
    let mb = fin(mb);
    if mb == 0.0 {
        return;
    }
    with(|a| {
        let b = a.b();
        b.idle_sum += mb;
        b.idle_n += 1;
        b.idle_max = b.idle_max.max(mb);
    });
}

// ---------------------------------------------------------------------------------------------- the writer

#[derive(Clone, Debug)]
pub struct Config {
    /// The log file: %LOCALAPPDATA%\FastViewer2\health.txt (`default_path`).
    pub path: PathBuf,
    /// "2.0.0-beta.1": each day notes the versions that ran.
    pub version: String,
    /// Settings > About > "Keep a health log" (on by default).
    pub enabled: bool,
    pub write_every: Duration,
    pub memory_every: Duration,
    pub limit: usize,
}

impl Config {
    pub fn new(version: &str) -> Config {
        Config { path: default_path(), version: version.to_string(), enabled: true, write_every: Duration::from_secs(60), memory_every: Duration::from_secs(10), limit: store::LIMIT }
    }
}

/// %LOCALAPPDATA%\FastViewer2\health.txt (beside fvsystem's errors.txt).
pub fn default_path() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    base.join("FastViewer2").join("health.txt")
}

struct State {
    cfg: Config,
    /// Taken from the threads but not written yet (a write failed, or a reader is about to write).
    pending: Vec<Block>,
    /// The day's highest memory already handed over (a sample below it needs no write).
    peak_day: Option<(Date, f64)>,
    stop: bool,
    /// When the last write happened and what it cost (for the measuring).
    last: Option<Written>,
    writes: u64,
    writer_cycles: u64,
}

struct Core {
    st: Mutex<State>,
    cv: Condvar,
    /// One drain + write at a time inside this process (the file lock handles other processes).
    io: Mutex<()>,
    thread: Mutex<Option<std::thread::JoinHandle<()>>>,
}

static CORE: OnceLock<Core> = OnceLock::new();

/// Starts the health log: recording on (if `cfg.enabled`) and the writer thread. Call once, early in main()
/// (after fvsystem's error handlers). A second call only changes the settings.
pub fn start(cfg: Config) {
    let on = cfg.enabled;
    let mut fresh = false;
    let core = CORE.get_or_init(|| {
        fresh = true;
        Core { st: Mutex::new(State { cfg: cfg.clone(), pending: Vec::new(), peak_day: None, stop: false, last: None, writes: 0, writer_cycles: 0 }), cv: Condvar::new(), io: Mutex::new(()), thread: Mutex::new(None) }
    });
    if !fresh {
        let mut st = core.st.lock().unwrap_or_else(|e| e.into_inner());
        st.cfg = cfg;
        st.stop = false;
        core.cv.notify_all();
    }
    ON.store(on, Ordering::Relaxed);
    let mut th = core.thread.lock().unwrap_or_else(|e| e.into_inner());
    if th.is_none() {
        *th = std::thread::Builder::new().name("health".into()).stack_size(256 * 1024).spawn(writer).ok();
    }
}

/// Settings > About > "Keep a health log". Off: nothing more is recorded; what was recorded stays (and is written).
pub fn set_enabled(on: bool) {
    ON.store(on, Ordering::Relaxed);
    if let Some(c) = CORE.get() {
        c.st.lock().unwrap_or_else(|e| e.into_inner()).cfg.enabled = on;
        c.cv.notify_all();
    }
}

pub fn enabled() -> bool {
    ON.load(Ordering::Relaxed)
}

pub fn path() -> Option<PathBuf> {
    CORE.get().map(|c| c.st.lock().unwrap_or_else(|e| e.into_inner()).cfg.path.clone())
}

/// Takes every thread's numbers into `pending` (dated `day`, the hour's count into `hour`).
fn drain(core: &Core, day: Date, hour: u8) {
    let mut taken: Vec<Acc> = Vec::new();
    // a switch may be waiting for one of these locks: don't hold them at below-normal priority
    let _prio = sys::NormalPriority::new();
    {
        let mut shards = SHARDS.lock().unwrap_or_else(|e| e.into_inner());
        // a thread that ended leaves its shard with nobody else holding it; one ending DURING the drain keeps it
        // until the next drain, so its last numbers are taken first
        let dead: Vec<bool> = shards.iter().map(|s| Arc::strong_count(s) == 1).collect();
        for s in shards.iter() {
            let mut a = s.lock().unwrap_or_else(|e| e.into_inner());
            if a.b.is_some() || !a.clips.is_empty() || !a.stutters.is_empty() || !a.folders.is_empty() {
                let folder = a.folder;
                taken.push(std::mem::take(&mut *a));
                a.folder = folder;
            }
        }
        let mut i = 0;
        shards.retain(|_| {
            i += 1;
            !dead[i - 1]
        });
    }
    drop(_prio);
    if taken.is_empty() {
        return;
    }
    let names: Vec<(String, u64)> = FOLDERS.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(|f| f.list.clone()).unwrap_or_default();
    let mut st = core.st.lock().unwrap_or_else(|e| e.into_inner());
    let version = st.cfg.version.clone();
    let mut day_b = Block::new(Span::Day(day));
    day_b.note_version(&version);
    for mut a in taken {
        if let Some(b) = a.b.take() {
            let opens = b.opens();
            day_b.merge(&b);
            day_b.hours[hour as usize % 24] += opens;
        }
        for (i, f) in a.folders.iter() {
            if f.n == 0 && f.watched == 0.0 {
                continue;
            }
            let Some((path, files)) = names.get(*i as usize) else { continue };
            let one = Block { folders: vec![Folder { path: path.clone(), n: f.n, slow: f.slow, worst: f.worst, watched: f.watched, files: *files, drive: String::new() }], ..Block::new(Span::Day(day)) };
            day_b.merge(&one);
        }
        let mut extra = Block::new(Span::Day(day));
        extra.stutters = std::mem::take(&mut a.stutters);
        extra.clips = std::mem::take(&mut a.clips);
        day_b.merge(&extra);
    }
    put_pending(&mut st.pending, day_b);
}

fn put_pending(p: &mut Vec<Block>, b: Block) {
    match p.iter_mut().find(|x| x.span == b.span) {
        Some(x) => x.merge(&b),
        None => p.push(b),
    }
}

/// Drive kinds asked once per drive letter (a folder's drive and a stuttering video's drive).
fn fill_drives(blocks: &mut [Block], cache: &mut HashMap<String, &'static str>) {
    let mut kind = |path: &str| -> String {
        let key: String = if path.starts_with("\\\\") { "\\\\".into() } else { path.chars().take(2).collect::<String>().to_uppercase() };
        cache.entry(key).or_insert_with(|| sys::drive_kind(path)).to_string()
    };
    for b in blocks {
        for f in &mut b.folders {
            if f.drive.is_empty() {
                f.drive = kind(&f.path);
            }
        }
        for s in &mut b.stutters {
            if s.drive.is_empty() {
                s.drive = kind(&s.path);
            }
        }
    }
}

static DRIVES: Mutex<Option<HashMap<String, &'static str>>> = Mutex::new(None);

/// Takes what every thread recorded and writes it now (on the calling thread). Readers call this first; the app
/// calls it once more at exit (`shutdown`). Returns what the write cost; Ok(None) when there was nothing to write.
pub fn flush() -> std::io::Result<Option<Written>> {
    let Some(core) = CORE.get() else { return Ok(None) };
    let _io = core.io.lock().unwrap_or_else(|e| e.into_inner());
    let (day, hour) = sys::local_now();
    drain(core, day, hour);
    let (path, limit, mut pending) = {
        let mut st = core.st.lock().unwrap_or_else(|e| e.into_inner());
        if st.pending.iter().all(|b| b.is_empty()) {
            st.pending.clear();
            return Ok(None);
        }
        (st.cfg.path.clone(), st.cfg.limit, std::mem::take(&mut st.pending))
    };
    {
        let mut d = DRIVES.lock().unwrap_or_else(|e| e.into_inner());
        fill_drives(&mut pending, d.get_or_insert_with(HashMap::new));
    }
    let r = store::commit(&path, &pending, day, limit);
    let mut st = core.st.lock().unwrap_or_else(|e| e.into_inner());
    match r {
        Ok(w) => {
            st.writes += 1;
            st.last = Some(w.clone());
            Ok(Some(w))
        }
        Err(e) => {
            // keep it for the next write (merged per day, so it stays small)
            for b in pending {
                put_pending(&mut st.pending, b);
            }
            Err(e)
        }
    }
}

/// Final write and the writer thread stopped. Call at exit (after the last window closed).
pub fn shutdown() {
    let Some(core) = CORE.get() else { return };
    {
        core.st.lock().unwrap_or_else(|e| e.into_inner()).stop = true;
        core.cv.notify_all();
    }
    if let Some(t) = core.thread.lock().unwrap_or_else(|e| e.into_inner()).take() {
        let _ = t.join();
    }
    let _ = flush();
}

/// How the writer did so far: (writes, the last write, the writer thread's CPU cycles).
pub fn writer_info() -> (u64, Option<Written>, u64) {
    match CORE.get() {
        Some(c) => {
            let st = c.st.lock().unwrap_or_else(|e| e.into_inner());
            (st.writes, st.last.clone(), st.writer_cycles)
        }
        None => (0, None, 0),
    }
}

fn writer() {
    sys::quiet_thread("health");
    let core = CORE.get().expect("started");
    let mut last_write = Instant::now();
    let mut last_mem = Instant::now() - Duration::from_secs(3600);
    loop {
        let (every, mem_every, on) = {
            let st = core.st.lock().unwrap_or_else(|e| e.into_inner());
            if st.stop {
                return;
            }
            (st.cfg.write_every, st.cfg.memory_every, st.cfg.enabled)
        };
        // the next thing due: a memory sample, a write, or the end of the day (written 1 s before midnight)
        let to_midnight = Duration::from_secs((86_399u32.saturating_sub(sys::local_secs_of_day())).max(1) as u64);
        let next_write = every.saturating_sub(last_write.elapsed());
        let next_mem = if on { mem_every.saturating_sub(last_mem.elapsed()) } else { Duration::from_secs(3600) };
        let wait = next_write.min(next_mem).min(to_midnight).max(Duration::from_millis(50));
        {
            let st = core.st.lock().unwrap_or_else(|e| e.into_inner());
            let (st, _) = core.cv.wait_timeout(st, wait).unwrap_or_else(|e| e.into_inner());
            if st.stop {
                return;
            }
        }
        let c0 = sys::thread_cycles();
        if on && last_mem.elapsed() >= mem_every {
            last_mem = Instant::now();
            let mb = sys::private_ws_mb();
            let (day, _) = sys::local_now();
            let mut st = core.st.lock().unwrap_or_else(|e| e.into_inner());
            let known = match st.peak_day {
                Some((d, p)) if d == day => p,
                _ => 0.0,
            };
            if mb > known + 0.5 {
                st.peak_day = Some((day, mb));
                let mut b = Block::new(Span::Day(day));
                b.mem_peak = mb;
                put_pending(&mut st.pending, b);
            }
        }
        let end_of_day = sys::local_secs_of_day() >= 86_398;
        if last_write.elapsed() >= every || end_of_day {
            last_write = Instant::now();
            let _ = flush();
            if end_of_day {
                std::thread::sleep(Duration::from_secs(2));
            }
        }
        let used = sys::thread_cycles().saturating_sub(c0);
        core.st.lock().unwrap_or_else(|e| e.into_inner()).writer_cycles += used;
    }
}

// ---------------------------------------------------------------------------------------------- reading

/// The log as it is now (written first, so it includes the last minute). Call on a worker thread.
pub fn read() -> store::Log {
    let _ = flush();
    match path() {
        Some(p) => store::read(&p),
        None => store::Log::new(),
    }
}

/// "Copy diagnostics": a short English summary of the last 7 days for a bug report (no file or folder names).
/// Call on a worker thread, then put the text on the clipboard on the window's thread.
pub fn diagnostics(version: &str) -> String {
    let log = read();
    report::diagnostics_text(&log, sys::local_now().0, version, 7)
}

/// Settings > About > "Your stats" (all-time, from the whole log). Call on a worker thread.
pub fn stats() -> Stats {
    let log = read();
    report::stats(&log, sys::local_now().0)
}

/// Deletes the log (a "Start over" in Settings, if the app offers one). What was recorded but not written goes too.
pub fn clear() -> std::io::Result<()> {
    let Some(core) = CORE.get() else { return Ok(()) };
    let _io = core.io.lock().unwrap_or_else(|e| e.into_inner());
    for s in SHARDS.lock().unwrap_or_else(|e| e.into_inner()).iter() {
        let mut a = s.lock().unwrap_or_else(|e| e.into_inner());
        let folder = a.folder;
        *a = Acc::default();
        a.folder = folder;
    }
    let path = {
        let mut st = core.st.lock().unwrap_or_else(|e| e.into_inner());
        st.pending.clear();
        st.peak_day = None;
        st.cfg.path.clone()
    };
    let _l = store::lock(&path, 2000)?;
    let _ = std::fs::remove_file(store::with_ext(&path, "tmp"));
    match std::fs::remove_file(&path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}
