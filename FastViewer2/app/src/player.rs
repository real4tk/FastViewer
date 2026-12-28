// FastViewer 2's player (phase 2): pictures from Media Foundation (mf.rs) on a decode thread per file, a pool of
// decoded pictures on the graphics card, one "present" thread for the whole process that wakes on the screen's
// vertical blank and shows each playing video's picture for the moment the next refresh is seen.
//
// The clock: while the file's sound plays, the picture follows what is HEARD (sound.rs: the speakers' own position
// says which place is being heard); without sound (none in the file, or it is not running yet) the player's own clock
// (QPC x speed) runs. Pause, speed changes, holds and loops therefore never move picture and sound apart.
//
// Where it is seen: each player has a composition swap chain (video device). The render thread puts it into the
// window's DirectComposition tree, above the base (where the poster picture is drawn) and below every layer (bars,
// menus, Settings); it also tells the player where it is (`set_place`) and re-draws the picture there in the same
// frame as the window's own drawing, so resizing, zooming and turning never show a gap or a stale place.
use crate::mf::{self, Format, Processor, VDev, VideoReader};
use windows::Win32::Media::MediaFoundation::MF_E_INVALIDSTREAMNUMBER;
use crate::sound::{self, Voice, Wish, qpc};
use crate::util;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, OnceLock, Weak, atomic::{AtomicBool, AtomicU64, Ordering}};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::{Direct3D11::*, Dxgi::{Common::*, *}, Gdi::*},
        UI::WindowsAndMessaging::PostMessageW,
    },
    core::*,
};

/// Posted to the window when something it shows changed (first picture shown, the end reached, a failure).
pub const WM_APP_VIDEO: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 12;

static NEXT_ID: AtomicU64 = AtomicU64::new(1);
/// Players alive (the process waits for them before Media Foundation shuts down).
static LIVE: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// Waits (at most `ms`) until every player has ended its threads.
pub fn wait_all(ms: u64) {
    let t0 = std::time::Instant::now();
    while LIVE.load(Ordering::SeqCst) > 0 && t0.elapsed().as_millis() < ms as u128 {
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

/// Where the picture goes in the window (physical pixels), computed by the UI from the stage's picture.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    /// The swap chain's size (the part of the picture drawn), and its top-left in the window.
    pub w: u32,
    pub h: u32,
    pub x: f32,
    pub y: f32,
    /// The part of the (turned) picture that is drawn: fractions x0, y0, x1, y1.
    pub src: [f64; 4],
    /// The user's quarter turn (0/90/180/270), added to the file's own.
    pub turn: u32,
    /// Extra turn in degrees while a turn animates (the compositor turns the swap chain about its centre).
    pub delta: f32,
    /// The stage (clip) in window pixels: x, y, w, h.
    pub clip: (i32, i32, i32, i32),
}

/// The pictures decoded into, each with the format it was made for (the size may change in the middle of a file:
/// screen shares, joined TS files).
pub type Pictures = Vec<(ID3D11Texture2D, Arc<Format>)>;

/// Puts a decoded picture into place `i`, on a new texture when the picture's size isn't that of the old one (code
/// review, 21 Dec 2026: only the top left part was shown after such a change). True = `pool` got a new texture.
pub fn put_picture(d: &VDev, s: &windows::Win32::Media::MediaFoundation::IMFSample, pool: &mut Arc<Pictures>, i: usize, f: &Format) -> Result<bool> {
    let g = &pool[i].1;
    let same = g.tex_w == f.tex_w && g.tex_h == f.tex_h && g.sub == f.sub && g.crop == f.crop || util::flag("--size-change-old");
    if !same {
        // (one that a change back needs again, or the decoder's next: shared with the others of this size)
        let of = pool.iter().map(|p| p.1.clone()).find(|g| g.tex_w == f.tex_w && g.tex_h == f.tex_h && g.sub == f.sub && g.crop == f.crop).unwrap_or_else(|| Arc::new(f.clone()));
        let t = unsafe { mf::make_pool_texture(d, f)? };
        Arc::make_mut(pool)[i] = (t, of);
    }
    unsafe { mf::copy_sample(d, s, &pool[i].0, if same { &pool[i].1 } else { f })? };
    Ok(!same)
}

#[derive(Clone, Copy)]
struct VFrame {
    c: f64,
    t: f64,
    idx: usize,
    ver: u64,
}

pub struct PState {
    // asked by the window
    quit: bool,
    pub playing: bool,
    pub speed: f64,
    pub looping: Option<(f64, f64)>,
    seek: Option<(f64, u64)>,
    pub ver: u64,
    // the own clock: c at QPC time clk_q, running at `speed` while clk_run
    clk_c: f64,
    clk_q: f64,
    clk_run: bool,
    /// Playing with sound: the clock waits for the sound to be heard (at most until this QPC time).
    hold_until: f64,
    // decoded pictures
    frames: VecDeque<VFrame>,
    free: Vec<usize>,
    pool: Option<Arc<Pictures>>,
    pub fmt: Option<Format>,
    pub error: Option<String>,
    dec_eos: bool,
    /// The picture on screen: its index in the pool, place and generation.
    shown: Option<VFrame>,
    pub shown_t: f64,
    pub ended: bool,
    /// A song: no pictures, only the sound.
    pub audio_only: bool,
    // stats
    pub presented: u64,
    pub skipped: u64,
    pub late: u64,
    pub decoded: u64,
    pub first_ms: f64,
    pub opened_ms: f64,
    pub vblanks: u64,
}

struct Pres {
    swap: Option<IDXGISwapChain1>,
    vp: Option<Processor>,
    place: Option<Place>,
    size: (u32, u32),
    /// The buffers' real size (a little room to grow: resizing only moves the shown part, SetSourceSize).
    buf: (u32, u32),
    /// The picture now in the swap chain (pool index, generation) and whether it was presented at all.
    drawn: Option<(usize, u64)>,
    any: bool,
}

pub struct PShared {
    pub id: u64,
    pub m: Mutex<PState>,
    cv: Condvar,
    pres: Mutex<Pres>,
    pub hwnd: isize,
    voice: Mutex<Option<Voice>>,
    /// Volume / pitch and track choice set before the sound was up (a slow file): taken when it starts. (Until
    /// 20 Dec they were lost: mute pressed while a big video opened, and it played at the old volume.)
    late: Mutex<(Option<(bool, f32)>, Option<Option<Vec<u32>>>)>,
    /// Seconds of the file (0 until known).
    pub path: PathBuf,
}
unsafe impl Send for PShared {}
unsafe impl Sync for PShared {}

/// A file being played (the window holds it while the file is on screen).
/// The sound the last player was told (keep pitch, gain): read by tests.
pub static LAST_SOUND: std::sync::Mutex<(bool, f32)> = std::sync::Mutex::new((false, -1.0));
/// The loop the player has now (tests).
impl Player {
    /// This player's own sound: keep pitch, gain, how loud it really is now (None: it has no sound yet).
    pub fn t_sound(&self) -> Option<(bool, f32, f32)> {
        let v = self.sh.voice.lock().unwrap();
        let g = v.as_ref()?.sh.0.lock().unwrap();
        Some((g.wish.keep_pitch, g.wish.gain, g.level))
    }
    pub fn t_looping(&self) -> Option<(f64, f64)> {
        self.sh.m.lock().unwrap().looping
    }
}

pub struct Player {
    pub sh: Arc<PShared>,
    thread: Option<std::thread::JoinHandle<()>>,
    /// Let go by the jam watchdog (`let_go`): no waiting, no flush on drop.
    abandoned: bool,
}

impl Player {
    /// Opens `path` for playing (paused at `at` seconds unless `play`). The first picture arrives in ~20-50 ms.
    pub fn open(path: &Path, hwnd: isize, at: f64, play: bool, speed: f64, looping: bool, sound_wish: Option<Wish>) -> Player {
        util::mark("player_open");
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        LIVE.fetch_add(1, Ordering::SeqCst);
        let now = qpc();
        let st = PState {
            quit: false,
            playing: play,
            speed,
            looping: None,
            seek: Some((at, 1)),
            ver: 1,
            clk_c: at,
            clk_q: now,
            clk_run: false,
            hold_until: now + 0.4,
            frames: VecDeque::new(),
            free: Vec::new(),
            pool: None,
            fmt: None,
            error: None,
            dec_eos: false,
            shown: None,
            shown_t: at,
            ended: false,
            audio_only: false,
            presented: 0,
            skipped: 0,
            late: 0,
            decoded: 0,
            first_ms: 0.0,
            opened_ms: 0.0,
            vblanks: 0,
        };
        let sh = Arc::new(PShared { id, m: Mutex::new(st), cv: Condvar::new(), pres: Mutex::new(Pres { swap: None, vp: None, place: None, size: (0, 0), buf: (0, 0), drawn: None, any: false }), hwnd, voice: Mutex::new(None), late: Mutex::new((None, None)), path: path.to_path_buf() });
        let s2 = sh.clone();
        let p = path.to_path_buf();
        let thread = std::thread::Builder::new().name("video".into()).spawn(move || decode_thread(s2, p, looping, sound_wish)).ok();
        presenter().add(&sh);
        Player { sh, thread, abandoned: false }
    }

    fn voice<R>(&self, f: impl FnOnce(&Voice) -> R) -> Option<R> {
        self.sh.voice.lock().unwrap().as_ref().map(f)
    }

    pub fn has_sound(&self) -> bool {
        self.sh.voice.lock().unwrap().is_some()
    }

    /// Plays or pauses. Playing with sound: the picture waits (at most 0.4 s) until the sound is heard.
    pub fn set_playing(&self, on: bool) {
        let now = qpc();
        {
            let mut g = self.sh.m.lock().unwrap();
            if g.playing == on {
                return;
            }
            let c = clock_of(&self.sh, &g, now);
            g.clk_c = c;
            g.clk_q = now;
            g.playing = on;
            g.clk_run = false;
            g.hold_until = if on { now + if self.has_sound() { 0.4 } else { 0.0 } } else { 0.0 };
            if on && g.ended {
                g.ended = false;
            }
        }
        self.voice(|v| v.set(|s| s.wish.playing = on));
        self.sh.cv.notify_all();
        presenter().kick();
    }

    pub fn playing(&self) -> bool {
        self.sh.m.lock().unwrap().playing
    }

    /// Jumps to file second `t` (exact: the picture at t, the sound from t).
    pub fn seek(&self, t: f64) {
        let now = qpc();
        let ver;
        {
            let mut g = self.sh.m.lock().unwrap();
            let d = g.fmt.as_ref().map(|f| f.duration).unwrap_or(0.0);
            let t = if d > 0.0 { t.clamp(0.0, (d - 0.001).max(0.0)) } else { t.max(0.0) };
            g.ver += 1;
            ver = g.ver;
            g.seek = Some((t, ver));
            g.clk_c = t;
            g.clk_q = now;
            g.clk_run = false;
            g.hold_until = if g.playing { now + if self.has_sound() { 0.4 } else { 0.0 } } else { 0.0 };
            g.ended = false;
            g.shown_t = t;
        }
        let t2 = self.sh.m.lock().unwrap().seek.map(|s| s.0).unwrap_or(t);
        self.voice(|v| v.seek(t2, ver));
        self.sh.cv.notify_all();
        presenter().kick();
    }

    pub fn set_speed(&self, speed: f64) {
        let now = qpc();
        {
            let mut g = self.sh.m.lock().unwrap();
            let c = clock_of(&self.sh, &g, now);
            g.clk_c = c;
            g.clk_q = now;
            g.speed = speed;
        }
        self.voice(|v| v.set(|s| s.wish.speed = speed));
    }

    pub fn set_sound(&self, keep_pitch: bool, gain: f32) {
        *LAST_SOUND.lock().unwrap() = (keep_pitch, gain);
        let vl = self.sh.voice.lock().unwrap();
        match vl.as_ref() {
            Some(v) => v.set(|s| {
                s.wish.keep_pitch = keep_pitch;
                s.wish.gain = gain;
            }),
            None => self.sh.late.lock().unwrap().0 = Some((keep_pitch, gain)),
        }
    }

    /// Repeat on/off (the whole file) or an A-B part.
    pub fn set_loop(&self, part: Option<(f64, f64)>) {
        {
            let mut g = self.sh.m.lock().unwrap();
            g.looping = part;
            if part.is_some() {
                g.ended = false;
                g.dec_eos = false;
            }
        }
        self.voice(|v| v.set(|s| s.wish.looping = part));
        self.sh.cv.notify_all();
    }

    /// The place in the file now (what is seen/heard), seconds.
    pub fn position(&self) -> f64 {
        let now = qpc();
        let g = self.sh.m.lock().unwrap();
        file_t(&self.sh, &g, now)
    }

    pub fn duration(&self) -> f64 {
        let d = self.sh.m.lock().unwrap().fmt.as_ref().map(|f| f.duration).unwrap_or(0.0);
        if d > 0.0 {
            return d;
        }
        self.voice(|v| v.state(|s| s.duration)).unwrap_or(0.0)
    }

    pub fn audio_only(&self) -> bool {
        self.sh.m.lock().unwrap().audio_only
    }

    pub fn format(&self) -> Option<Format> {
        self.sh.m.lock().unwrap().fmt.clone()
    }

    pub fn error(&self) -> Option<String> {
        self.sh.m.lock().unwrap().error.clone()
    }

    /// The sound could not be opened (the reason), if so.
    pub fn sound_error(&self) -> Option<String> {
        self.sh.voice.lock().unwrap().as_ref().and_then(|v| v.state(|s| s.error.clone()))
    }

    /// The device the sound played on has gone since the last time this was asked.
    pub fn sound_gone(&self) -> bool {
        self.sh.voice.lock().unwrap().as_ref().is_some_and(|v| std::mem::take(&mut v.sh.0.lock().unwrap().gone))
    }

    pub fn ended(&self) -> bool {
        self.sh.m.lock().unwrap().ended
    }

    /// The picture has been presented at least once (the swap chain shows something real).
    pub fn ready(&self) -> bool {
        self.sh.pres.lock().unwrap().any
    }

    /// The decoder owes a picture: none waiting, not at the end, no jump on its way (the jam watchdog's sign; a
    /// long still frame of a screen recording has its next picture waiting, so it never looks like this).
    /// Lets a stuck player go without waiting for its decoder thread (the jam watchdog): the thread is told to stop
    /// and left to end on its own (a hung Windows decoder may never return); nothing is flushed on the way out.
    pub fn let_go(mut self) {
        drop(self.thread.take());
        self.abandoned = true;
    }

    pub fn starved(&self) -> bool {
        let g = self.sh.m.lock().unwrap();
        g.frames.is_empty() && !g.dec_eos && g.seek.is_none() && !g.audio_only && g.error.is_none()
    }

    pub fn stats(&self) -> (u64, u64, u64, u64, f64, f64, u64) {
        let g = self.sh.m.lock().unwrap();
        (g.presented, g.skipped, g.late, g.decoded, g.opened_ms, g.first_ms, g.vblanks)
    }

    /// The sound's own numbers (tests).
    pub fn sound_state<R>(&self, f: impl FnOnce(&sound::VState) -> R) -> Option<R> {
        self.voice(|v| v.state(f))
    }

    pub fn heard(&self) -> Option<sound::Heard> {
        self.voice(|v| v.heard_at(qpc()))
    }

    /// The video's frame rate as read (0 = not known; songs).
    pub fn fps(&self) -> f64 {
        self.sh.m.lock().unwrap().fmt.as_ref().map(|f| f.fps).unwrap_or(0.0)
    }

    /// One picture on (true) or back (false), paused.
    pub fn step_frame(&self, forward: bool) {
        let (fps, t, next) = {
            let g = self.sh.m.lock().unwrap();
            let t = g.shown.map(|s| s.t).unwrap_or(g.shown_t);
            // the picture after the one shown is usually decoded already: its own time stamp is the exact step
            // (uneven frame times, stamps rounded to milliseconds as in MKV)
            let next = g.frames.iter().find(|f| f.ver == g.ver && f.t > t + AT_OR_BEFORE).map(|f| f.t);
            (g.fmt.as_ref().map(|f| f.fps).filter(|f| *f > 1.0).unwrap_or(30.0), t, next)
        };
        self.set_playing(false);
        let d = 1.0 / fps;
        // a jump shows the newest picture at or before its time: half a frame of room either way
        // (back: the previous picture's own time, so the time shown is a picture's, not one between two; 0.008 s
        // after five steps forward and five back, audit part 3)
        self.seek(if forward { next.unwrap_or(t + d * 1.5) } else { (t - d).max(0.0) });
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        {
            let mut g = self.sh.m.lock().unwrap();
            g.quit = true;
            g.playing = false;
        }
        self.sh.cv.notify_all();
        presenter().remove(self.sh.id);
        // the sound goes first (its thread ends within ~10 ms)
        let v = self.sh.voice.lock().unwrap().take();
        drop(v);
        if let Some(t) = self.thread.take() {
            let t0 = std::time::Instant::now();
            while !t.is_finished() && t0.elapsed().as_millis() < 500 {
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
            if t.is_finished() {
                let _ = t.join();
            }
        }
        // its decoder and textures are released: free them now (mf::flush_dev); not for a player let go while its
        // decoder hangs (that thread may still hold the device)
        if !self.abandoned {
            mf::flush_dev();
        }
        LIVE.fetch_sub(1, Ordering::SeqCst);
    }
}

/// The clock (c) at QPC time `at`: the heard sound while it is heard, else the own clock.
fn clock_of(sh: &PShared, g: &PState, at: f64) -> f64 {
    if let Some(v) = sh.voice.lock().unwrap().as_ref() {
        let h = v.heard_at(at);
        if h.sounding && h.ver == g.ver {
            return h.c;
        }
        // paused: where the sound really stopped (its last ~50 ms play out after the click)
        if !g.playing && h.ver == g.ver && g.seek.is_none() && h.c > 0.0 {
            return h.c;
        }
    }
    if g.clk_run { g.clk_c + (at - g.clk_q) * g.speed } else { g.clk_c }
}

/// Tests: every refresh of a playing video: (when it woke, the sound's own place then, the place used, a new picture).
pub static TRACE: Mutex<Option<Vec<(f64, f64, f64, bool)>>> = Mutex::new(None);

/// The place in the file at `at` (the sound's own file time while heard; else from the shown picture).
fn file_t(sh: &PShared, g: &PState, at: f64) -> f64 {
    if let Some(v) = sh.voice.lock().unwrap().as_ref() {
        let h = v.heard_at(at);
        if h.sounding && h.ver == g.ver {
            return wrap_t(g, h.t);
        }
    }
    let c = if g.clk_run { g.clk_c + (at - g.clk_q) * g.speed } else { g.clk_c };
    match g.shown {
        Some(s) if s.ver == g.ver => wrap_t(g, s.t + (c - s.c).max(0.0)),
        _ => g.shown_t,
    }
}

fn wrap_t(g: &PState, t: f64) -> f64 {
    match g.looping {
        Some((a, b)) if b > a && t >= b => a + (t - a) % (b - a),
        _ => {
            let d = g.fmt.as_ref().map(|f| f.duration).unwrap_or(0.0);
            if d > 0.0 { t.min(d) } else { t }
        }
    }
}

// ------------------------------------------------------------------------------------------- decoding

/// A jump to `t` shows the newest picture stamped at or before t + this (1.32.0: 0.5 ms, so a time worked out as
/// frame number / rate never lands a frame early through rounding).
const AT_OR_BEFORE: f64 = 0.0005;

/// Tells the window, with the player's number (news of a player that is gone is left out there).
fn post(sh: &PShared, what: usize) {
    unsafe {
        let _ = PostMessageW(Some(HWND(sh.hwnd as _)), WM_APP_VIDEO, WPARAM(what), LPARAM(sh.id as isize));
    }
}

fn decode_thread(sh: Arc<PShared>, path: PathBuf, looping: bool, sound_wish: Option<Wish>) {
    unsafe {
        let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
    }
    let t0 = std::time::Instant::now();
    let Some(d) = mf::dev() else {
        sh.m.lock().unwrap().error = Some("The graphics card's video decoding isn't available".into());
        post(&sh, 2);
        return;
    };
    let mut r = match VideoReader::open(&path, d) {
        Ok(r) => r,
        Err(e) if e.code() == MF_E_INVALIDSTREAMNUMBER => {
            // a song (no picture): only the sound plays; its clock is the heard sound
            if let Some(ms) = util::arg("--song-open-delay").and_then(|s| s.parse::<u64>().ok()) {
                std::thread::sleep(std::time::Duration::from_millis(ms)); // tests: a slow drive
            }
            if let Some(mut w) = sound_wish {
                let mut g = sh.m.lock().unwrap();
                g.opened_ms = t0.elapsed().as_secs_f64() * 1000.0;
                let mut vl = sh.voice.lock().unwrap();
                // (muted or turned down while it opened: as for a video below; code review, 21 Dec 2026)
                let late = std::mem::take(&mut *sh.late.lock().unwrap());
                if !util::flag("--song-late-old") {
                    if let Some((kp, gain)) = late.0 {
                        (w.keep_pitch, w.gain) = (kp, gain);
                    }
                    if let Some(t) = late.1 {
                        w.tracks = t;
                    }
                }
                let gain = w.gain;
                let v = Voice::start(&path, g.clk_c, g.ver, Wish { playing: g.playing, speed: g.speed, looping: g.looping, ..w });
                util::log(&format!("song: open, its sound starts at gain {gain:.2}"));
                *vl = Some(v);
                drop(vl);
                g.audio_only = true;
                g.seek = None;
            }
            post(&sh, 1);
            return;
        }
        Err(e) => {
            sh.m.lock().unwrap().error = Some(e.message().to_string());
            post(&sh, 2);
            return;
        }
    };
    let fmt = r.fmt.clone();
    let n = if fmt.tex_w * fmt.tex_h > 1920 * 1088 { 5 } else { 8 };
    let mut pool = Vec::new();
    let shape = Arc::new(fmt.clone());
    for _ in 0..n {
        match unsafe { mf::make_pool_texture(d, &fmt) } {
            Ok(t) => pool.push((t, shape.clone())),
            Err(e) => {
                sh.m.lock().unwrap().error = Some(format!("no room on the graphics card for the video ({})", e.message()));
                post(&sh, 2);
                return;
            }
        }
    }
    let span = if fmt.duration > 0.0 { Some((0.0, fmt.duration)) } else { None };
    let (at0, playing, speed) = {
        let mut g = sh.m.lock().unwrap();
        g.pool = Some(Arc::new(pool));
        g.free = (0..n).collect();
        g.fmt = Some(fmt.clone());
        g.opened_ms = t0.elapsed().as_secs_f64() * 1000.0;
        if looping {
            g.looping = span;
        }
        (g.seek.map(|s| s.0).unwrap_or(0.0), g.playing, g.speed)
    };
    let _ = (at0, playing, speed);
    // the sound: its own thread (none when the file has no sound), at the place and jump the player is at now
    if let Some(mut w) = sound_wish {
        if r.sound_streams() > 0 {
            let g = sh.m.lock().unwrap();
            w.playing = g.playing;
            w.speed = g.speed;
            w.looping = g.looping;
            let at = g.seek.map(|s| s.0).unwrap_or(g.clk_c);
            let mut vl = sh.voice.lock().unwrap();
            let late = std::mem::take(&mut *sh.late.lock().unwrap());
            if let Some((kp, gain)) = late.0 {
                w.keep_pitch = kp;
                w.gain = gain;
            }
            if let Some(t) = late.1 {
                w.tracks = t;
            }
            let v = Voice::start(&path, at, g.ver, w);
            *vl = Some(v);
        }
    }
    let mut pool = sh.m.lock().unwrap().pool.clone().unwrap();
    let mut ver = 0u64;
    let mut target = 0.0f64;
    let mut c_off = 0.0f64;
    let mut pending: Option<(f64, usize)> = None; // last picture before the target (shown if nothing comes after it)
    let mut pushed_since_seek = 0u32;
    let half = if fmt.fps > 1.0 { 0.5 / fmt.fps } else { 0.008 };
    let measure_fps = !crate::mp4::tracks(&path).iter().any(|t| t.is_video() && t.fps > 1.0);
    let mut gaps: Vec<f64> = Vec::new();
    let mut round_from = u64::MAX; // pictures decoded when this round of a loop began
    let mut last_t: Option<f64> = None;
    loop {
        let idx;
        {
            let mut g = sh.m.lock().unwrap();
            loop {
                if g.quit {
                    return;
                }
                if let Some((t, sg)) = g.seek.take() {
                    // a jump: drop what was decoded for the old place
                    let old: Vec<VFrame> = g.frames.drain(..).collect();
                    for f in old {
                        g.free.push(f.idx);
                    }
                    if let Some((_, i)) = pending.take() {
                        g.free.push(i);
                    }
                    ver = sg;
                    target = t;
                    c_off = 0.0;
                    g.dec_eos = false;
                    pushed_since_seek = 0;
                    drop(g);
                    let _ = r.seek(t);
                    g = sh.m.lock().unwrap();
                    continue;
                }
                let clock = clock_of(&sh, &g, qpc());
                let ahead = 0.35f64.max(0.5 * g.speed);
                let full = g.free.is_empty() || g.frames.back().map(|f| f.c > clock + ahead && g.frames.len() >= 2).unwrap_or(false);
                let done = g.dec_eos && g.looping.is_none();
                if !full && !done && g.error.is_none() {
                    idx = g.free.pop().unwrap();
                    break;
                }
                g = sh.cv.wait_timeout(g, std::time::Duration::from_millis(40)).unwrap().0;
            }
        }
        // tests only: the decoder hangs here once the picture passed `--jam-at <s>` (a stuck Media Foundation call,
        // what the jam watchdog is for); the first player of the run only, so the repaired one plays on
        if let Some(at) = util::arg("--jam-at").and_then(|s| s.parse::<f64>().ok()) {
            static JAMMED: AtomicBool = AtomicBool::new(false);
            if sh.m.lock().unwrap().shown_t >= at && !JAMMED.swap(true, Ordering::SeqCst) {
                util::log("test: the decoder hangs now (--jam-at)");
                while !sh.m.lock().unwrap().quit {
                    std::thread::sleep(std::time::Duration::from_millis(50));
                }
                return;
            }
        }
        let got = r.read();
        if util::flag("--video-debug") {
            if let Ok(Some((t, _))) = &got {
                if *t < 0.2 || *t > fmt.duration - 0.2 {
                    util::log(&format!("video debug: picture at {t:.4} (c_off {c_off:.3}, shift {:.4})", r.shift));
                }
            }
        }
        let mut g = sh.m.lock().unwrap();
        if g.seek.is_some() || g.ver != ver {
            g.free.push(idx);
            continue;
        }
        let lp = g.looping;
        match got {
            Ok(Some((t, sample))) => {
                if let Some((a, b)) = lp {
                    if t >= b - half * 0.5 {
                        // the loop's end: on from its start (pictures of the next round count on in c)
                        drop(sample);
                        g.free.push(idx);
                        // 2.0.0 (final check): a picture held back for the place asked for goes out first: it IS
                        // the loop's last picture (a jump or a frame step to it while paused showed the loop's
                        // first picture instead, as it was thrown away here. `--loop-last-old` = before)
                        if let Some((pt, i)) = pending.take() {
                            if util::flag("--loop-last-old") {
                                g.free.push(i);
                            } else {
                                g.decoded += 1;
                                pushed_since_seek += 1;
                                g.frames.push_back(VFrame { c: pt + c_off, t: pt, idx: i, ver });
                                presenter().kick();
                            }
                        }
                        drop(g);
                        let _ = r.seek(a);
                        c_off += b - a;
                        target = a;
                        continue;
                    }
                }
                if t <= target + AT_OR_BEFORE {
                    // at or before the place asked for (decoding on from the key frame): keep only the latest. It
                    // is the picture of that moment (the newest at or before it, as while playing; 1.32.0's rule)
                    // and goes out together with the first later one.
                    drop(g);
                    let ok = put_picture(d, &sample, &mut pool, idx, &r.fmt);
                    let mut g = sh.m.lock().unwrap();
                    if matches!(ok, Ok(true)) {
                        g.pool = Some(pool.clone());
                    }
                    let ok = ok.is_ok();
                    if let Some((_, i)) = pending.take() {
                        g.free.push(i);
                    }
                    if ok {
                        pending = Some((t, idx));
                    } else {
                        g.free.push(idx);
                    }
                    continue;
                }
                drop(g);
                let ok = put_picture(d, &sample, &mut pool, idx, &r.fmt);
                drop(sample);
                let mut g = sh.m.lock().unwrap();
                if matches!(ok, Ok(true)) {
                    g.pool = Some(pool.clone());
                }
                if g.ver != ver || g.seek.is_some() {
                    g.free.push(idx);
                    continue;
                }
                if let Err(e) = ok {
                    g.free.push(idx);
                    util::log(&format!("video: copy failed {e:?}"));
                    continue;
                }
                if g.decoded == 0 {
                    g.first_ms = t0.elapsed().as_secs_f64() * 1000.0;
                }
                // not an MP4/MOV (no table of picture times): the rate Windows reports can be wrong (a 30 fps MKV
                // said 15), so it is measured from the first pictures' own time stamps
                if measure_fps && gaps.len() < 12 {
                    if let Some(lt) = last_t.filter(|lt| t > *lt && t - *lt < 1.0) {
                        gaps.push(t - lt);
                        if gaps.len() == 12 {
                            gaps.sort_by(|a, b| a.partial_cmp(b).unwrap());
                            let f = 1.0 / gaps[6];
                            if let Some(fm) = g.fmt.as_mut().filter(|fm| (fm.fps - f).abs() > 0.02 * f) {
                                util::log(&format!("video: {:.3} pictures a second by the time stamps (the file said {:.3})", f, fm.fps));
                                fm.fps = f;
                            }
                        }
                    }
                    last_t = Some(t);
                }
                if let Some((pt, i)) = pending.take() {
                    // the picture of the place asked for
                    g.decoded += 1;
                    pushed_since_seek += 1;
                    g.frames.push_back(VFrame { c: pt + c_off, t: pt, idx: i, ver });
                }
                g.decoded += 1;
                pushed_since_seek += 1;
                g.frames.push_back(VFrame { c: t + c_off, t, idx, ver });
                drop(g);
                presenter().kick();
            }
            Ok(None) => {
                if let Some((a, _b)) = lp {
                    // the file's end inside the loop (pictures shorter than the loop): from the start again
                    g.free.push(idx);
                    // (the picture held back for the place asked for is the file's last one: out first, as at an
                    // A-B loop's end; with Repeat on, a paused jump to the last picture showed the first)
                    if let Some((pt, i)) = pending.take() {
                        if util::flag("--loop-last-old") {
                            g.free.push(i);
                        } else {
                            g.decoded += 1;
                            pushed_since_seek += 1;
                            g.frames.push_back(VFrame { c: pt + c_off, t: pt, idx: i, ver });
                            presenter().kick();
                        }
                    }
                    let len = g.looping.map(|(a, b)| b - a).unwrap_or(0.0);
                    // a whole round without one picture (none of them can be decoded): no hurry with the next one
                    // (one processor core stayed busy; code review, 21 Dec 2026)
                    if g.decoded == round_from && !util::flag("--loop-empty-old") {
                        g = sh.cv.wait_timeout(g, std::time::Duration::from_millis(250)).unwrap().0;
                    }
                    round_from = g.decoded;
                    drop(g);
                    let _ = r.seek(a);
                    c_off += len;
                    target = a;
                    continue;
                }
                // the end: the last picture before the target is better than none
                if pushed_since_seek == 0 {
                    if let Some((t, i)) = pending.take() {
                        g.frames.push_back(VFrame { c: t + c_off, t, idx: i, ver });
                        pushed_since_seek += 1;
                    }
                }
                g.free.push(idx);
                g.dec_eos = true;
                drop(g);
                presenter().kick();
            }
            Err(e) => {
                g.free.push(idx);
                util::log(&format!("video: read failed {e:?}"));
                g.error = Some(e.message().to_string());
                drop(g);
                post(&sh, 2);
            }
        }
    }
}

// ------------------------------------------------------------------------------------------- showing

impl PShared {
    /// The swap chain holds a real picture (the window may put it in its tree).
    pub fn is_shown(&self) -> bool {
        self.pres.lock().unwrap().any
    }
}

/// Where the swap chain goes, from where the stage's picture is drawn: `dst` its rect before turning (DIPs), `ang`
/// its angle now, `target` the angle it turns to, `stage` the visible stage. Only the visible part is drawn (zoomed
/// in, the swap chain stays the size of the window, not of the picture).
pub fn place_for(dst: crate::util::Rect, ang: f32, target: f32, stage: crate::util::Rect, scale: f32) -> Option<Place> {
    if dst.w < 1.0 || dst.h < 1.0 || stage.w < 1.0 || stage.h < 1.0 {
        return None;
    }
    let q = (((target / 90.0).round() as i32).rem_euclid(4) * 90) as u32;
    let delta = ang - (target / 90.0).round() * 90.0;
    let (bw, bh) = if q % 180 == 90 { (dst.h, dst.w) } else { (dst.w, dst.h) };
    let (cx, cy) = (dst.cx(), dst.cy());
    let s = scale;
    let fx0 = (cx - bw / 2.0) * s;
    let fy0 = (cy - bh / 2.0) * s;
    let (fw, fh) = (bw * s, bh * s);
    let clip = ((stage.x * s).floor() as i32, (stage.y * s).floor() as i32, (stage.w * s).ceil() as i32, (stage.h * s).ceil() as i32);
    if delta.abs() > 0.01 {
        // turning: the whole picture, the compositor turns it
        let w = fw.round().clamp(1.0, 8192.0) as u32;
        let h = fh.round().clamp(1.0, 8192.0) as u32;
        return Some(Place { w, h, x: fx0.round(), y: fy0.round(), src: [0.0, 0.0, 1.0, 1.0], turn: q, delta, clip });
    }
    // a picture that fills the stage on an axis but for a fraction of a pixel fills it exactly: each edge rounded on
    // its own put a half-pixel gap on one side only (30 Nov 2026: in the mini player, which has the video's shape, a
    // video's frame line was a pixel thicker on one side; photos are drawn with soft edges and were exact)
    let (mut fx0, mut fy0, mut fw, mut fh) = (fx0, fy0, fw, fh);
    if (fw - clip.2 as f32).abs() < 2.0 && (fx0 - clip.0 as f32).abs() < 2.0 {
        fx0 = clip.0 as f32;
        fw = clip.2 as f32;
    }
    if (fh - clip.3 as f32).abs() < 2.0 && (fy0 - clip.1 as f32).abs() < 2.0 {
        fy0 = clip.1 as f32;
        fh = clip.3 as f32;
    }
    // the visible part, in whole pixels
    let x0 = fx0.round().max(clip.0 as f32);
    let y0 = fy0.round().max(clip.1 as f32);
    let x1 = (fx0 + fw).round().min((clip.0 + clip.2) as f32);
    let y1 = (fy0 + fh).round().min((clip.1 + clip.3) as f32);
    if x1 - x0 < 1.0 || y1 - y0 < 1.0 {
        return None;
    }
    let src = [((x0 - fx0) / fw) as f64, ((y0 - fy0) / fh) as f64, ((x1 - fx0) / fw) as f64, ((y1 - fy0) / fh) as f64];
    Some(Place { w: (x1 - x0) as u32, h: (y1 - y0) as u32, x: x0, y: y0, src: [src[0].clamp(0.0, 1.0), src[1].clamp(0.0, 1.0), src[2].clamp(0.0, 1.0), src[3].clamp(0.0, 1.0)], turn: q, delta: 0.0, clip })
}

/// Where the poster under a live video is drawn (logical units): on the same whole pixels `place_for` gives the
/// video (before clipping), so no soft edge of it shows past the video's edge (13 Dec 2026, the user: a 1-pixel strip
/// of the first frame along a video's edge, where the video's rounded edge fell inside the poster's). While turning
/// (the compositor turns the whole picture) it stays as it was.
pub fn snap_like_video(dst: crate::util::Rect, ang: f32, target: f32, stage: crate::util::Rect, scale: f32) -> crate::util::Rect {
    if dst.w < 1.0 || dst.h < 1.0 || stage.w < 1.0 || stage.h < 1.0 || scale <= 0.0 {
        return dst;
    }
    let q = (((target / 90.0).round() as i32).rem_euclid(4) * 90) as u32;
    let delta = ang - (target / 90.0).round() * 90.0;
    if delta.abs() > 0.01 {
        return dst;
    }
    let (bw, bh) = if q % 180 == 90 { (dst.h, dst.w) } else { (dst.w, dst.h) };
    let (cx, cy) = (dst.cx(), dst.cy());
    let s = scale;
    let (mut fx0, mut fy0, mut fw, mut fh) = ((cx - bw / 2.0) * s, (cy - bh / 2.0) * s, bw * s, bh * s);
    let clip = ((stage.x * s).floor() as i32, (stage.y * s).floor() as i32, (stage.w * s).ceil() as i32, (stage.h * s).ceil() as i32);
    // (as place_for: a picture filling the stage but for a fraction of a pixel fills it exactly)
    if (fw - clip.2 as f32).abs() < 2.0 && (fx0 - clip.0 as f32).abs() < 2.0 {
        fx0 = clip.0 as f32;
        fw = clip.2 as f32;
    }
    if (fh - clip.3 as f32).abs() < 2.0 && (fy0 - clip.1 as f32).abs() < 2.0 {
        fy0 = clip.1 as f32;
        fh = clip.3 as f32;
    }
    let (x0, x1, y0, y1) = (fx0.round(), (fx0 + fw).round(), fy0.round(), (fy0 + fh).round());
    if x1 - x0 < 1.0 || y1 - y0 < 1.0 {
        return dst;
    }
    let (nw, nh) = ((x1 - x0) / s, (y1 - y0) / s);
    let (ncx, ncy) = ((x0 + x1) / 2.0 / s, (y0 + y1) / 2.0 / s);
    let (dw, dh) = if q % 180 == 90 { (nh, nw) } else { (nw, nh) };
    crate::util::Rect::new(ncx - dw / 2.0, ncy - dh / 2.0, dw, dh)
}

/// The render thread's part: the window says where the picture is (same frame as its own drawing). The picture is
/// drawn there now. Returns the swap chain to put in the window's tree (None until the first picture exists).
pub fn set_place(sh: &Arc<PShared>, place: Place) -> Option<IDXGISwapChain1> {
    let d = mf::dev()?;
    let mut p = sh.pres.lock().unwrap();
    let changed = p.place != Some(place);
    p.place = Some(place);
    if changed || p.swap.is_none() {
        if let Err(e) = unsafe { ensure_swap(d, &mut p, place.w.max(1), place.h.max(1)) } {
            util::log(&format!("video: swap chain failed {e:?}"));
            return None;
        }
        // draw the picture already shown at the new place (resizing: same frame as the window)
        if let Some((idx, ver)) = p.drawn {
            let g = sh.m.lock().unwrap();
            let fmt = g.fmt.clone();
            let pool = g.pool.clone();
            drop(g);
            if let (Some(f), Some(pool)) = (fmt, pool) {
                let _ = unsafe { draw(d, &mut p, &pool[idx].0, &pool[idx].1, &f) };
                let _ = ver;
            }
        }
    }
    if p.any { p.swap.clone() } else { None }
}

/// The window no longer shows this player's picture.
pub fn clear_place(sh: &Arc<PShared>) {
    sh.pres.lock().unwrap().place = None;
}

unsafe fn ensure_swap(d: &VDev, p: &mut Pres, w: u32, h: u32) -> Result<()> {
    unsafe {
        if p.swap.is_some() && p.size == (w, h) {
            return Ok(());
        }
        // Exactly the shown size. (Not bigger buffers + SetSourceSize: a composition swap chain stretches its source
        // part to the whole buffer, which showed every video slightly stretched; the user saw it, 28 Nov.)
        let (bw, bh) = (w, h);
        if let Some(vp) = p.vp.as_mut() {
            vp.forget_outputs();
        }
        match &p.swap {
            Some(s) => {
                let _g = d.lock();
                s.ResizeBuffers(2, bw, bh, DXGI_FORMAT_UNKNOWN, DXGI_SWAP_CHAIN_FLAG(0))?;
            }
            None => {
                let desc = DXGI_SWAP_CHAIN_DESC1 {
                    Width: bw,
                    Height: bh,
                    Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                    BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                    BufferCount: 2,
                    Scaling: DXGI_SCALING_STRETCH,
                    SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
                    AlphaMode: DXGI_ALPHA_MODE_IGNORE,
                    ..Default::default()
                };
                p.swap = Some(d.factory.CreateSwapChainForComposition(&d.dxgi, &desc, None)?);
            }
        }
        p.buf = (bw, bh);
        p.size = (w, h);
        Ok(())
    }
}

/// Draws pool picture `src` (format `f`) into the swap chain at the current place and presents it. `first`: the file's
/// first format, which the place is for; a picture of another shape is fitted into it, black beside it.
unsafe fn draw(d: &VDev, p: &mut Pres, src: &ID3D11Texture2D, f: &Format, first: &Format) -> Result<()> {
    unsafe {
        let Some(place) = p.place else { return Ok(()) };
        let Some(swap) = p.swap.clone() else { return Ok(()) };
        if p.vp.as_ref().is_none_or(|v| !v.is_for(f)) {
            p.vp = Some(Processor::new(d, f, place.w, place.h)?);
        }
        let back: ID3D11Texture2D = swap.GetBuffer(0)?;
        // the shown part of the turned picture -> the part of the decoded picture (inverse of the turn)
        let rot = (f.rotation + place.turn) % 360;
        let [mut u0, mut v0, mut u1, mut v1] = place.src;
        let (w, h) = p.size;
        let mut dst = mf::full_rect(w, h);
        let shape = |f: &Format| {
            let (a, b) = f.upright();
            let k = a as f64 / b.max(1) as f64;
            if place.turn % 180 == 90 { 1.0 / k } else { k }
        };
        let (was, now) = (shape(first), shape(f));
        if (now / was - 1.0).abs() > 0.005 {
            // where this picture lies in the place's whole picture (0..1), and the part of it that is seen
            let (sw, sh) = if now > was { (1.0, was / now) } else { (now / was, 1.0) };
            let (sx, sy) = ((1.0 - sw) / 2.0, (1.0 - sh) / 2.0);
            let (a0, b0, a1, b1) = (u0.max(sx), v0.max(sy), u1.min(sx + sw), v1.min(sy + sh));
            if a1 > a0 && b1 > b0 {
                let (kx, ky) = (w as f64 / (u1 - u0).max(1e-9), h as f64 / (v1 - v0).max(1e-9));
                dst = RECT { left: ((a0 - u0) * kx).round() as i32, top: ((b0 - v0) * ky).round() as i32, right: ((a1 - u0) * kx).round() as i32, bottom: ((b1 - v0) * ky).round() as i32 };
                (u0, v0, u1, v1) = ((a0 - sx) / sw, (b0 - sy) / sh, (a1 - sx) / sw, (b1 - sy) / sh);
            }
        }
        let inv = |u: f64, v: f64| -> (f64, f64) {
            match rot {
                90 => (v, 1.0 - u),
                180 => (1.0 - u, 1.0 - v),
                270 => (1.0 - v, u),
                _ => (u, v),
            }
        };
        let (a, b) = (inv(u0, v0), inv(u1, v1));
        let (s0, s1) = (a.0.min(b.0), a.0.max(b.0));
        let (t0, t1) = (a.1.min(b.1), a.1.max(b.1));
        let cw = (f.crop.right - f.crop.left) as f64;
        let ch = (f.crop.bottom - f.crop.top) as f64;
        let sr = RECT {
            left: f.crop.left + (s0 * cw).floor() as i32,
            top: f.crop.top + (t0 * ch).floor() as i32,
            right: (f.crop.left + (s1 * cw).ceil() as i32).min(f.crop.right).max(f.crop.left + 1),
            bottom: (f.crop.top + (t1 * ch).ceil() as i32).min(f.crop.bottom).max(f.crop.top + 1),
        };
        p.vp.as_mut().unwrap().blt(d, src, sr, &back, w, h, dst, rot)?;
        drop(back);
        let _g = d.lock();
        let hr = swap.Present(0, DXGI_PRESENT(0));
        if hr.is_err() {
            return Err(hr.into());
        }
        p.any = true;
        Ok(())
    }
}

// ------------------------------------------------------------------------------------------- the present thread

pub struct Presenter {
    list: Mutex<Vec<Weak<PShared>>>,
    cv: Condvar,
    kicked: Mutex<bool>,
}

static PRESENTER: OnceLock<Presenter> = OnceLock::new();

pub fn presenter() -> &'static Presenter {
    PRESENTER.get_or_init(|| {
        let _ = std::thread::Builder::new().name("present".into()).spawn(present_thread);
        Presenter { list: Mutex::new(Vec::new()), cv: Condvar::new(), kicked: Mutex::new(false) }
    })
}

impl Presenter {
    fn add(&self, sh: &Arc<PShared>) {
        self.list.lock().unwrap().push(Arc::downgrade(sh));
        self.kick();
    }
    fn remove(&self, id: u64) {
        self.list.lock().unwrap().retain(|w| w.upgrade().map(|s| s.id != id).unwrap_or(false));
    }
    pub fn kick(&self) {
        *self.kicked.lock().unwrap() = true;
        self.cv.notify_all();
    }
}

fn present_thread() {
    unsafe {
        let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
        let mut task = 0u32;
        let _ = windows::Win32::System::Threading::AvSetMmThreadCharacteristicsW(w!("Playback"), &mut task);
    }
    let p = presenter();
    let mut blank = crate::gfx::Blank::new();
    let mut period = 1.0 / 60.0;
    let mut prev = 0.0f64;
    let mut iv: Vec<f64> = Vec::new();
    // the screens with a playing window, and the one that is waited for
    let mut paced: (Vec<isize>, isize) = (vec![-1], 0);
    loop {
        let live: Vec<Arc<PShared>> = p.list.lock().unwrap().iter().filter_map(|w| w.upgrade()).collect();
        let busy = live.iter().any(|s| {
            let g = s.m.lock().unwrap();
            g.playing
                || g.frames.front().map(|f| g.shown.map(|x| x.ver != f.ver).unwrap_or(true)).unwrap_or(false)
                || s.voice.lock().unwrap().as_ref().map(|v| v.heard_at(qpc()).sounding).unwrap_or(false)
                // a picture already due (the last one before the sound stopped after a pause)
                || g.frames.front().map(|f| f.ver == g.ver && f.c <= clock_of(s, &g, qpc()) + 0.002 && g.shown.map(|x| x.ver == f.ver).unwrap_or(false)).unwrap_or(false)
        });
        if !busy {
            let mut k = p.kicked.lock().unwrap();
            if !*k {
                k = p.cv.wait_timeout(k, std::time::Duration::from_millis(100)).unwrap().0;
            }
            *k = false;
            prev = 0.0;
            if !busy {
                // nothing playing: one round only for what just arrived (a jump while paused)
                for s in &live {
                    tick(s, qpc());
                }
                continue;
            }
        }
        // wait for the screen's vertical blank: the window's monitor; windows playing on several: the fastest one (the
        // slower one's pictures are then ready in time too; paced by the slower, the faster one's would come late)
        let mut mons: Vec<isize> = Vec::new();
        for s in live.iter().filter(|s| s.m.lock().unwrap().playing) {
            let m = unsafe { MonitorFromWindow(HWND(s.hwnd as _), MONITOR_DEFAULTTONEAREST).0 as isize };
            if !mons.contains(&m) {
                mons.push(m);
            }
        }
        if mons != paced.0 {
            let hz = |m: isize| crate::util::monitor_hz(m);
            let best = mons.iter().copied().max_by_key(|&m| hz(m)).or_else(|| live.first().map(|s| unsafe { MonitorFromWindow(HWND(s.hwnd as _), MONITOR_DEFAULTTONEAREST).0 as isize })).unwrap_or(0);
            paced = (mons, best);
        }
        let (ok, new) = blank.wait(paced.1);
        if new {
            prev = 0.0;
            iv.clear();
        }
        if !ok {
            std::thread::sleep(std::time::Duration::from_millis(8));
        }
        let now = qpc();
        if prev > 0.0 {
            iv.push(now - prev);
            if iv.len() >= 30 {
                iv.sort_by(|a, b| a.partial_cmp(b).unwrap());
                period = iv[iv.len() / 2].clamp(1.0 / 500.0, 1.0 / 24.0);
                iv.clear();
            }
        }
        prev = now;
        // what is presented now is seen at the next refresh
        for s in &live {
            s.m.lock().unwrap().vblanks += 1;
            tick(s, now + period);
        }
    }
}

/// One refresh for one player: the newest picture at or before the moment `at` is seen; drawn if it changed.
fn tick(sh: &Arc<PShared>, at: f64) {
    let Some(d) = mf::dev() else { return };
    let now = qpc();
    let (pick, fmt, pool, ended_now) = {
        let mut g = sh.m.lock().unwrap();
        if g.audio_only {
            // a song: the place is what is heard; the end
            let (h, snd_end) = match sh.voice.lock().unwrap().as_ref() {
                Some(v) => (Some(v.heard_at(now)), v.state(|s| s.ended)),
                None => (None, false),
            };
            if let Some(h) = h.filter(|h| h.sounding && h.ver == g.ver) {
                g.clk_c = h.c;
                g.clk_q = now;
                g.shown_t = wrap_t(&g, h.t);
            }
            if g.playing && g.looping.is_none() && snd_end && !g.ended {
                g.ended = true;
                g.playing = false;
                drop(g);
                if let Some(v) = sh.voice.lock().unwrap().as_ref() {
                    v.set(|s| s.wish.playing = false);
                }
                post(&sh, 3);
            }
            return;
        }
        if g.pool.is_none() {
            return;
        }
        // drop pictures of an older jump
        while g.frames.front().map(|f| f.ver != g.ver).unwrap_or(false) {
            let f = g.frames.pop_front().unwrap();
            g.free.push(f.idx);
        }
        // the clock: hold (waiting for the sound) / run
        if g.playing && !g.clk_run {
            let sounding = sh.voice.lock().unwrap().as_ref().map(|v| {
                let h = v.heard_at(now);
                h.sounding && h.ver == g.ver
            });
            let have_pic = g.shown.map(|s| s.ver == g.ver).unwrap_or(false) || !g.frames.is_empty();
            if sounding == Some(true) || (now >= g.hold_until && have_pic) || (sounding.is_none() && have_pic) {
                g.clk_q = now;
                g.clk_run = true;
            }
        }
        let c = clock_of(sh, &g, at);
        // keep the own clock with the heard sound while it is heard (also the ~50 ms the sound plays on after a
        // pause: the picture stops exactly where the sound stops), so either can take over seamlessly
        // (paused: the place where the sound really stopped, also after it stopped sounding)
        let heard_now = sh.voice.lock().unwrap().as_ref().map(|v| v.heard_at(now)).filter(|h| h.ver == g.ver && (h.sounding || (!g.playing && h.c > 0.0)));
        if let Some(h) = heard_now {
            g.clk_c = h.c;
            g.clk_q = now;
        } else if g.clk_run {
            let cn = clock_of(sh, &g, now);
            g.clk_c = cn;
            g.clk_q = now;
        }
        let fresh = g.shown.map(|s| s.ver != g.ver).unwrap_or(true);
        let mut pick: Option<VFrame> = None;
        if fresh {
            // the first picture after a jump (or the very first): at once
            pick = g.frames.pop_front();
        } else {
            // playing: a picture may show up to 0.3 of a frame early (the refresh nearest its time); standing
            // still: only the picture of that exact moment
            let tol = if g.clk_run { g.fmt.as_ref().map(|f| if f.fps > 1.0 { 0.3 / f.fps } else { 0.004 }).unwrap_or(0.004) } else { AT_OR_BEFORE };
            while g.frames.front().map(|f| f.c <= c + tol).unwrap_or(false) {
                if let Some(old) = pick.take() {
                    g.free.push(old.idx);
                    g.skipped += 1;
                    if util::flag("--video-debug") {
                        let h = sh.voice.lock().unwrap().as_ref().map(|v| v.heard_at(now));
                        util::log(&format!("video debug: skipped picture c {:.4} (clock {:.4}, shown c {:.4}, playing {}, clk_run {}, heard {:?})", old.c, c, g.shown.map(|s| s.c).unwrap_or(-1.0), g.playing, g.clk_run, h.map(|h| (h.c, h.sounding, h.rate))));
                    }
                }
                pick = g.frames.pop_front();
            }
        }
        if let Some(pk) = pick {
            if let Some(old) = g.shown.replace(pk) {
                g.free.push(old.idx);
            }
            g.shown_t = pk.t;
            if !fresh && c - pk.c > 1.5 / g.fmt.as_ref().map(|f| f.fps.max(1.0)).unwrap_or(30.0) {
                g.late += 1;
            }
        }
        // the end (no loop): the sound ended (or there is none) and the last picture is shown
        let mut ended_now = false;
        if g.playing && g.looping.is_none() && g.dec_eos && g.frames.is_empty() && !g.ended {
            // (a sound that couldn't be opened never says "ended" after a jump: it counts as over, audit item 4)
            let snd_end = sh.voice.lock().unwrap().as_ref().map(|v| v.state(|s| s.ended || s.error.is_some())).unwrap_or(true);
            let last_c = g.shown.map(|s| s.c).unwrap_or(0.0);
            let fps = g.fmt.as_ref().map(|f| f.fps.max(1.0)).unwrap_or(30.0);
            if snd_end && c >= last_c + 1.0 / fps {
                g.ended = true;
                g.playing = false;
                g.clk_run = false;
                g.clk_c = c;
                ended_now = true;
            }
        }
        if pick.is_some() {
            g.presented += 1;
        }
        if g.clk_run {
            if let Some(t) = TRACE.lock().unwrap().as_mut() {
                t.push((now, clock_of(sh, &g, now), c, pick.is_some()));
            }
        }
        (pick, g.fmt.clone(), g.pool.clone(), ended_now)
    };
    if ended_now {
        if let Some(v) = sh.voice.lock().unwrap().as_ref() {
            v.set(|s| s.wish.playing = false);
        }
        post(&sh, 3);
    }
    let (Some(pk), Some(f), Some(pool)) = (pick, fmt, pool) else { return };
    sh.cv.notify_all(); // room in the pool: the decoder goes on
    let mut p = sh.pres.lock().unwrap();
    let first = !p.any;
    p.drawn = Some((pk.idx, pk.ver));
    if p.place.is_none() || p.swap.is_none() {
        if first {
            post(&sh, 1);
        }
        return;
    }
    if let Err(e) = unsafe { draw(d, &mut p, &pool[pk.idx].0, &pool[pk.idx].1, &f) } {
        util::log(&format!("video: draw failed {e:?}"));
    }
    if first {
        // the window adds the swap chain to its tree now that it shows a real picture
        post(&sh, 1);
    }
}

/// A copy of the picture on screen as a WIC bitmap at most `max` (upright, as shown): Copy frame, the paused
/// picture for Settings' backdrop and the turn animation.
pub fn snapshot(sh: &Arc<PShared>, max: (u32, u32)) -> Option<windows::Win32::Graphics::Imaging::IWICBitmap> {
    let d = mf::dev()?;
    let (f, pool, idx) = {
        let g = sh.m.lock().unwrap();
        let (pool, idx) = (g.pool.clone()?, g.shown?.idx);
        (Format::clone(&pool[idx].1), pool, idx)
    };
    let (uw, uh) = f.upright();
    let k = (max.0 as f64 / uw as f64).min(max.1 as f64 / uh as f64).min(1.0);
    let (ow, oh) = (((uw as f64 * k).round() as u32).max(1), ((uh as f64 * k).round() as u32).max(1));
    unsafe {
        let mut vp = Processor::new(d, &f, ow, oh).ok()?;
        let desc = D3D11_TEXTURE2D_DESC {
            Width: ow,
            Height: oh,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: D3D11_BIND_RENDER_TARGET.0 as u32,
            ..Default::default()
        };
        let mut out = None;
        d.d3d.CreateTexture2D(&desc, None, Some(&mut out)).ok()?;
        let out = out?;
        vp.blt(d, &pool[idx].0, f.crop, &out, ow, oh, mf::full_rect(ow, oh), f.rotation).ok()?;
        mf::read_back(d, &out, ow, oh).ok()
    }
}

impl Player {
    /// Stops at once (nothing more is shown or heard) and lets the threads end in the background, so switching files
    /// never waits for a decoder.
    pub fn retire(self) {
        {
            let mut g = self.sh.m.lock().unwrap();
            g.quit = true;
            g.playing = false;
        }
        if let Some(v) = self.sh.voice.lock().unwrap().as_ref() {
            v.set(|s| {
                s.wish.playing = false;
                s.wish.gain = 0.0;
            });
        }
        presenter().remove(self.sh.id);
        self.sh.cv.notify_all();
        let _ = std::thread::Builder::new().name("player-end".into()).spawn(move || drop(self));
    }
}

/// Players alive in the process (tests: nothing left playing out of sight).
pub fn live_count() -> usize {
    LIVE.load(Ordering::SeqCst)
}

/// Tests: the time stamp of the picture on screen (file seconds) and the number its eight columns spell (a white
/// column = a 1, the left column the lowest bit: the clips of tests\make-framemap.sh).
pub fn shown_bits(sh: &Arc<PShared>) -> Option<(f64, u32)> {
    let t0 = sh.m.lock().unwrap().shown?.t;
    let b = snapshot(sh, (64, 64))?;
    let t1 = sh.m.lock().unwrap().shown?.t;
    if t0 != t1 {
        return None;
    }
    unsafe {
        let (mut w, mut h) = (0u32, 0u32);
        b.GetSize(&mut w, &mut h).ok()?;
        let mut px = vec![0u8; (w * h * 4) as usize];
        b.CopyPixels(std::ptr::null(), w * 4, &mut px).ok()?;
        let mut n = 0u32;
        for bit in 0..8u32 {
            let x = ((bit as f32 + 0.5) * w as f32 / 8.0) as u32;
            let i = ((h / 2) * w + x.min(w - 1)) as usize * 4;
            if px[i + 1] > 128 {
                n |= 1 << bit;
            }
        }
        Some((t0, n))
    }
}

/// Players the present thread knows that want to play right now (tests).
pub fn playing_count() -> usize {
    presenter().list.lock().unwrap().iter().filter_map(|w| w.upgrade()).filter(|s| s.m.lock().unwrap().playing).count()
}

impl Player {
    /// Only these sound streams (None = the usual: the clip's mix, or every track).
    pub fn set_tracks(&self, t: Option<Vec<u32>>) {
        let vl = self.sh.voice.lock().unwrap();
        match vl.as_ref() {
            Some(v) => v.set(|s| s.wish.tracks = t),
            None => self.sh.late.lock().unwrap().1 = Some(t),
        }
    }
}
