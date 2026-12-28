// FastViewer's own sound (phase 2). One thread per playing file ("voice"): Media Foundation decodes the file's
// heard sound tracks (48 kHz stereo floats), they are mixed by time, sped up or slowed down (same pitch: WSOLA, or
// like a tape), turned up or down (0-200% x the Even-out level, through a peak limiter), and written to the speakers
// (WASAPI shared mode, its own stream, ~30 ms queued).
//
// The clock: every piece written is remembered with the place in the file it came from. The speakers' own position
// (IAudioClock, with its QPC time stamp) then says exactly which place is being HEARD right now; the picture follows
// that (player.rs), so sound and picture can't drift, at any speed, through loops, holds and pauses.
//
// Pause: the sound already queued plays out (~30 ms) and the last 5 ms fade, the picture stops where the sound stops;
// play goes on from exactly there with a 5 ms fade-in. A jump fades the old sound out over 3 ms and the new one in.
// Loops: the file is read again from the loop's start straight on (no gap); the place counts on ("c", seconds of
// playing since the last jump), so a loop is never a jump for the clock.
//
// Test runs (`--test`): what goes to the speakers is zeros (and the stream's own volume is 0): tests are silent, yet
// timed by the real device. `tap` keeps what would have been heard, for checks.
use crate::stretch::{self, Limiter, Resample, Stretch};
use crate::util;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use windows::{
    Win32::{
        Foundation::*,
        Media::{Audio::*, MediaFoundation::*},
        System::{Com::*, Threading::*},
    },
    core::*,
};

pub const RATE: f64 = 48000.0;

/// Seconds on the QPC clock (the same clock IAudioClock stamps its positions with).
pub fn qpc() -> f64 {
    unsafe {
        let mut c = 0i64;
        let mut f = 0i64;
        let _ = windows::Win32::System::Performance::QueryPerformanceCounter(&mut c);
        let _ = windows::Win32::System::Performance::QueryPerformanceFrequency(&mut f);
        c as f64 / f.max(1) as f64
    }
}

/// What the window asks for (the thread reads it every round).
#[derive(Clone, Debug)]
pub struct Wish {
    pub playing: bool,
    pub speed: f64,
    pub keep_pitch: bool,
    /// Volume x Even-out level (0..4); muted = 0.
    pub gain: f32,
    /// The part that repeats (file seconds), when Repeat or an A-B loop is on.
    pub looping: Option<(f64, f64)>,
    /// Only these sound streams (Media Foundation indexes); None = the usual choice (the mix, or every track).
    pub tracks: Option<Vec<u32>>,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Heard {
    /// Playing place since the last jump (counts on through loops).
    pub c: f64,
    /// Place in the file.
    pub t: f64,
    /// c per second at this moment (the speed of what is heard).
    pub rate: f64,
    pub qpc: f64,
    /// Real sound is being heard (not silence after a pause or at the end).
    pub sounding: bool,
    /// The jump this belongs to.
    pub ver: u64,
}

pub struct VState {
    pub wish: Wish,
    /// A jump asked for: (file seconds, generation).
    pub seek: Option<(f64, u64)>,
    pub quit: bool,
    // published by the thread
    pub heard: Heard,
    /// The end was reached and heard (no loop).
    pub ended: bool,
    pub error: Option<String>,
    pub tracks: usize,
    /// Running loudness of what was made (RMS, tests).
    pub level: f32,
    pub tap: Option<Vec<f32>>,
    /// Seconds queued at the speakers (latency of a change).
    pub queued: f64,
    pub starves: u32,
    pub restarts: u32,
    /// The device it played on is no longer there (headphones pulled out): the window pauses and says so.
    pub gone: bool,
    /// Seconds of the file (0 until it is open).
    pub duration: f64,
}

pub struct Voice {
    pub sh: Arc<(Mutex<VState>, isize)>,
    thread: Option<std::thread::JoinHandle<()>>,
}
unsafe impl Send for Voice {}
unsafe impl Sync for Voice {}

impl Voice {
    /// Starts the sound of `path` at file second `at` (paused unless `wish.playing`).
    pub fn start(path: &Path, at: f64, ver: u64, wish: Wish) -> Voice {
        let ev = unsafe { CreateEventW(None, false, false, None).unwrap_or_default() };
        let st = VState { wish, seek: Some((at, ver)), quit: false, heard: Heard { c: at, t: at, ver, ..Default::default() }, ended: false, error: None, tracks: 0, level: 0.0, tap: None, queued: 0.0, starves: 0, restarts: 0, gone: false, duration: 0.0 };
        let sh = Arc::new((Mutex::new(st), ev.0 as isize));
        let s2 = sh.clone();
        let p = path.to_path_buf();
        let thread = std::thread::Builder::new().name("sound".into()).spawn(move || run(s2, p)).ok();
        Voice { sh, thread }
    }

    pub fn set(&self, f: impl FnOnce(&mut VState)) {
        f(&mut self.sh.0.lock().unwrap());
        unsafe {
            let _ = SetEvent(HANDLE(self.sh.1 as _));
        }
    }

    pub fn wish(&self, w: Wish) {
        self.set(|s| s.wish = w);
    }

    pub fn seek(&self, t: f64, ver: u64) {
        self.set(|s| {
            s.seek = Some((t, ver));
            s.ended = false;
        });
    }

    /// The place heard at QPC time `at` (extrapolated from the last reading, at most 0.1 s).
    pub fn heard_at(&self, at: f64) -> Heard {
        let h = self.sh.0.lock().unwrap().heard;
        if !h.sounding {
            return h;
        }
        let dt = (at - h.qpc).clamp(-0.1, 0.1);
        Heard { c: h.c + dt * h.rate, t: h.t + dt * h.rate, ..h }
    }

    pub fn state<R>(&self, f: impl FnOnce(&VState) -> R) -> R {
        f(&self.sh.0.lock().unwrap())
    }
}

impl Drop for Voice {
    fn drop(&mut self) {
        self.set(|s| s.quit = true);
        if let Some(t) = self.thread.take() {
            // the thread ends within a round (~10 ms); a stuck one is left behind rather than freezing the window
            let t0 = std::time::Instant::now();
            while !t.is_finished() && t0.elapsed().as_millis() < 300 {
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
            if t.is_finished() {
                let _ = t.join();
            } else {
                util::log("sound: a sound thread did not end in 300 ms (left to finish on its own)");
            }
        }
        unsafe {
            let _ = CloseHandle(HANDLE(self.sh.1 as _));
        }
    }
}

// ------------------------------------------------------------------------------------------- reading the file

struct Track {
    idx: u32,
    gain: f32,
    /// Seconds taken off Media Foundation's times (the MP4 edit list) and the frame where the track's edit ends
    /// (AAC padding after it is left out).
    shift: f64,
    end_f: i64,
    /// Decoded frames (stereo), the first at file frame `q0`.
    q: VecDeque<f32>,
    q0: i64,
    /// Frames before this are dropped (after a jump).
    from: i64,
    started: bool,
    eos: bool,
}

impl Track {
    fn end(&self) -> i64 {
        self.q0 + (self.q.len() / 2) as i64
    }
}

struct Source {
    reader: IMFSourceReader,
    tracks: Vec<Track>,
    /// File frame of the next mixed frame.
    at: i64,
    /// Seconds to add to file time to get c (grows by the loop's length at every loop).
    c_off: f64,
    pub duration: f64,
    /// The track (its place in `tracks`) and file frame where the last read failed, and for each track the frame from
    /// which it is given up as unreadable.
    failed: Option<(usize, i64)>,
    stop_at: Vec<i64>,
}

impl Source {
    fn open(path: &Path) -> Result<Source> {
        Self::open_with(path, None)
    }

    fn open_with(path: &Path, only: Option<&[u32]>) -> Result<Source> {
        unsafe {
            let mut attrs = None;
            MFCreateAttributes(&mut attrs, 1)?;
            let reader = MFCreateSourceReaderFromURL(&HSTRING::from(path.as_os_str()), attrs.as_ref())?;
            reader.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false)?;
            let mut audio = Vec::new();
            for i in 0..64u32 {
                let Ok(t) = reader.GetNativeMediaType(i, 0) else { break };
                if t.GetGUID(&MF_MT_MAJOR_TYPE).ok() == Some(MFMediaType_Audio) {
                    audio.push(i);
                }
            }
            if audio.is_empty() {
                return Err(Error::new(MF_E_INVALIDSTREAMNUMBER, "no sound"));
            }
            let mut tracks = Vec::new();
            // phase 2 step 1: the first sound track is heard (sound layouts with several tracks come with tracks.rs)
            let heard: Vec<(u32, f32)> = match only {
                Some(o) if !o.is_empty() && o.iter().all(|x| audio.contains(x)) => o.iter().map(|&s| (s, 1.0)).collect(),
                _ => crate::tracks::heard(path, &audio),
            };
            // (one track Windows can't decode, FLAC beside AAC in an MKV: the whole video had no sound, and the picture
            // ran to its end at once: second code review, H6. That one is left out; with none left, the file's others.)
            let others: Vec<(u32, f32)> = audio.iter().filter(|a| !heard.iter().any(|h| h.0 == **a)).map(|&a| (a, 1.0)).collect();
            let planned = heard.len();
            let mut refused = None;
            for (n, (i, g)) in heard.into_iter().chain(others).enumerate() {
                if n >= planned && !tracks.is_empty() {
                    break;
                }
                reader.SetStreamSelection(i, true)?;
                let mt = MFCreateMediaType()?;
                mt.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
                mt.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_Float)?;
                mt.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 2)?;
                mt.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, 48000)?;
                mt.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 32)?;
                mt.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, 8)?;
                mt.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, 48000 * 8)?;
                if let Err(e) = reader.SetCurrentMediaType(i, None, &mt) {
                    if util::flag("--refused-sound-old") {
                        return Err(e);
                    }
                    util::log(&format!("sound: {}: Windows can't decode sound stream {i} ({:#x}): left out", crate::files::name(path), e.code().0));
                    let _ = reader.SetStreamSelection(i, false);
                    refused = Some(e);
                    continue;
                }
                let tr = crate::mf::track_of(path, &reader, i);
                let shift = tr.as_ref().map(|t| t.shift()).unwrap_or_else(|| crate::mf::base_shift(path));
                let end_f = tr.and_then(|t| t.span()).map(|s| (s * RATE).round() as i64).unwrap_or(i64::MAX);
                tracks.push(Track { idx: i, gain: g, shift, end_f, q: VecDeque::new(), q0: 0, from: 0, started: false, eos: false });
            }
            if let Some(e) = refused.filter(|_| tracks.is_empty()) {
                return Err(e);
            }
            let duration = crate::mf::play_span(path, crate::mf::reader_duration(&reader));
            let stop_at = vec![i64::MAX; tracks.len()];
            Ok(Source { reader, tracks, at: 0, c_off: 0.0, duration, failed: None, stop_at })
        }
    }

    /// Jumps to file second `t` (sample-exact: what comes before it is dropped).
    fn seek(&mut self, t: f64) {
        let f = (t.max(0.0) * RATE).round() as i64;
        unsafe {
            // the earliest raw time any track needs (each drops what comes before its own place)
            let lead = self.tracks.iter().map(|t| t.shift).fold(f64::MAX, f64::min);
            let lead = if lead.is_finite() { lead } else { 0.0 };
            // 0.1 s early: the sound decoder needs the packet before (it drops its first output after a jump)
            let pv = windows::Win32::System::Com::StructuredStorage::PROPVARIANT::from(((t + lead - 0.1).max(0.0) * 1e7) as i64);
            let _ = self.reader.SetCurrentPosition(&GUID::zeroed(), &pv);
        }
        for tr in self.tracks.iter_mut() {
            tr.q.clear();
            tr.q0 = f;
            tr.from = f;
            tr.started = false;
            tr.eos = false;
        }
        self.at = f;
    }

    /// Reads one sample of track `k` into its queue. False = nothing more (end of the track).
    fn read(&mut self, k: usize) -> Result<bool> {
        unsafe {
            let tr = &mut self.tracks[k];
            if tr.eos {
                return Ok(false);
            }
            let mut flags = 0u32;
            let mut ts = 0i64;
            let mut s = None;
            if tr.end() >= self.stop_at[k] {
                tr.eos = true; // unreadable from here on: silence, and the picture plays on
                return Ok(false);
            }
            let mut got = self.reader.ReadSample(tr.idx, 0, None, Some(&mut flags), Some(&mut ts), Some(&mut s));
            // (tests: `--bad-sound <s>`: the file's sound can't be read from that second on)
            if let Some(at) = util::arg("--bad-sound").and_then(|a| a.parse::<f64>().ok()) {
                if tr.end() >= (at * RATE) as i64 && util::arg("--bad-track").is_none_or(|b| b == k.to_string()) {
                    got = Err(windows::Win32::Foundation::E_FAIL.into());
                }
            }
            if let Err(e) = got {
                self.failed = Some((k, tr.end()));
                return Err(e);
            }
            if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                tr.eos = true;
                if util::flag("--sound-debug") {
                    util::log(&format!("sound debug: track {} ends after file frame {}", tr.idx, tr.end()));
                }
                return Ok(false);
            }
            let Some(s) = s else { return Ok(true) };
            let buf = s.ConvertToContiguousBuffer()?;
            let mut p = std::ptr::null_mut();
            let mut len = 0u32;
            buf.Lock(&mut p, None, Some(&mut len))?;
            let data = std::slice::from_raw_parts(p as *const f32, len as usize / 4);
            let f0 = ((ts as f64 / 1e7 - tr.shift) * RATE).round() as i64;
            if util::flag("--sound-debug") && (!tr.started || tr.q.len() < 4096) {
                util::log(&format!("sound debug: track {} sample at {:.4} s, {} frames, started {}", tr.idx, ts as f64 / 1e7, data.len() / 2, tr.started));
            }
            let mut skip = 0usize;
            let mut start = f0;
            if !tr.started {
                // the first piece after a jump: from the place asked for on
                skip = (tr.from - f0).max(0) as usize;
                start = f0.max(tr.from);
                tr.q0 = start;
                tr.started = true;
            } else {
                let end = tr.end();
                if (start - end).abs() > 48 {
                    if start > end {
                        // a gap in the file: silence
                        for _ in 0..(start - end).min(48000 * 5) {
                            tr.q.push_back(0.0);
                            tr.q.push_back(0.0);
                        }
                    } else {
                        skip = (end - start) as usize; // overlap: drop what is already there
                    }
                }
            }
            let mut frames = data.len() / 2;
            if tr.end_f != i64::MAX {
                let room = (tr.end_f - tr.end()).max(0) as usize;
                frames = frames.min(skip + room);
            }
            if skip < frames {
                tr.q.extend(data[skip * 2..frames * 2].iter().copied());
            }
            let _ = buf.Unlock();
            let _ = start;
            Ok(true)
        }
    }

    /// Up to `n` mixed frames from `at` on (stereo appended to `out`), never past `until` (file frame). Returns the
    /// frames made; 0 with `ended` = the file's sound is over.
    fn mix(&mut self, out: &mut Vec<f32>, n: usize, until: i64) -> Result<(usize, bool)> {
        let want_end = (self.at + n as i64).min(until);
        if want_end <= self.at {
            return Ok((0, false));
        }
        // every track needs its sound up to want_end (or has ended)
        for k in 0..self.tracks.len() {
            let mut guard = 0;
            while !self.tracks[k].eos && self.tracks[k].end() < want_end {
                self.read(k)?;
                guard += 1;
                if guard > 400 {
                    break;
                }
            }
        }
        let mut avail = want_end;
        let all_eos = self.tracks.iter().all(|t| t.eos);
        for t in &self.tracks {
            if !t.eos {
                avail = avail.min(t.end());
            }
        }
        if all_eos {
            let last = self.tracks.iter().map(|t| t.end()).max().unwrap_or(self.at);
            if last <= self.at {
                return Ok((0, true));
            }
            avail = avail.min(last);
        }
        let m = (avail - self.at).max(0) as usize;
        let base = out.len();
        out.resize(base + m * 2, 0.0);
        for t in self.tracks.iter_mut() {
            // a track that starts later than `at` (its first sound after a jump, or a later edit) is silent until then
            let lead = (t.q0 - self.at).clamp(0, m as i64) as usize;
            let off = (self.at - t.q0).max(0) as usize;
            let have = (t.q.len() / 2).saturating_sub(off).min(m - lead);
            for i in 0..have {
                out[base + (lead + i) * 2] += t.q[(off + i) * 2] * t.gain;
                out[base + (lead + i) * 2 + 1] += t.q[(off + i) * 2 + 1] * t.gain;
            }
            // drop what is used
            let used = (off + m - lead).min(t.q.len() / 2);
            t.q.drain(..used * 2);
            t.q0 += used as i64;
        }
        self.at += m as i64;
        Ok((m, false))
    }
}

// ------------------------------------------------------------------------------------------- the speakers

struct Block {
    dev0: u64,
    n: u32,
    c0: f64,
    t0: f64,
    /// Seconds of c / t per frame.
    dc: f64,
    real: bool,
    ver: u64,
}

struct Out {
    client: Option<IAudioClient>,
    render: Option<IAudioRenderClient>,
    clock: Option<IAudioClock>,
    freq: f64,
    event: HANDLE,
    buf_frames: u32,
    /// Frames handed to the device since it was made.
    written: u64,
    started: bool,
    /// No device (or none wanted): the position runs on the QPC clock.
    pretend: Option<(f64, f64)>,
    /// The device's id, and when Windows' default was last compared with it (GAPS C14: follow the default speakers).
    dev_id: String,
    checked: f64,
}

impl Out {
    fn open(silent: bool) -> Out {
        let event = unsafe { CreateEventW(None, false, false, None).unwrap_or_default() };
        let mut o = Out { client: None, render: None, clock: None, freq: RATE, event, buf_frames: 4800, written: 0, started: false, pretend: None, dev_id: String::new(), checked: 0.0 };
        if util::flag("--pretend-speakers") {
            o.pretend = Some((0.0, 0.0));
            return o;
        }
        match unsafe { o.make(silent) } {
            Ok(()) => {}
            Err(e) => {
                util::log(&format!("sound: no speakers ({e:?}), the clock runs on its own"));
                o.pretend = Some((0.0, 0.0));
            }
        }
        o
    }

    unsafe fn make(&mut self, silent: bool) -> Result<()> {
        unsafe {
            let en: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let dev = en.GetDefaultAudioEndpoint(eRender, eConsole)?;
            self.dev_id = default_id().unwrap_or_default();
            if self.dev_id.is_empty() && util::arg("--no-speakers-for").is_some() {
                return Err(windows::Win32::Foundation::E_FAIL.into());
            }
            self.checked = qpc();
            let client: IAudioClient = dev.Activate(CLSCTX_ALL, None)?;
            let wf = WAVEFORMATEX { wFormatTag: 3, nChannels: 2, nSamplesPerSec: 48000, nAvgBytesPerSec: 48000 * 8, nBlockAlign: 8, wBitsPerSample: 32, cbSize: 0 };
            client.Initialize(
                AUDCLNT_SHAREMODE_SHARED,
                AUDCLNT_STREAMFLAGS_EVENTCALLBACK | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY,
                400_000,
                0,
                &wf,
                None,
            )?;
            client.SetEventHandle(self.event)?;
            self.buf_frames = client.GetBufferSize()?;
            let render: IAudioRenderClient = client.GetService()?;
            let clock: IAudioClock = client.GetService()?;
            self.freq = clock.GetFrequency()? as f64;
            if silent {
                if let Ok(sv) = client.GetService::<IAudioStreamVolume>() {
                    let _ = sv.SetAllVolumes(&[0.0, 0.0]);
                }
            }
            self.client = Some(client);
            self.render = Some(render);
            self.clock = Some(clock);
            self.written = 0;
            self.started = false;
            Ok(())
        }
    }

    /// Windows' default speakers are now another device than ours (asked at most once a second; 1.x: "Follows
    /// Windows' default speakers (made again when they change)").
    fn default_moved(&mut self) -> bool {
        // (no speakers when it was opened: they may be plugged in now; code review, 21 Dec 2026)
        let none_yet = self.pretend.is_some() && !util::flag("--pretend-speakers") && !util::flag("--no-speakers-old");
        if !none_yet && (self.pretend.is_some() || self.dev_id.is_empty()) {
            return false;
        }
        let now = qpc();
        if now - self.checked < 1.0 {
            return false;
        }
        self.checked = now;
        match default_id() {
            // (the same speakers, but another program had them for itself when they were opened: tried again quietly every 2 s;
            // the video stayed silent until another file was opened: second code review, H5)
            Some(id) if none_yet && id == self.dev_id => {
                self.checked = now + 1.0;
                Out::open(true).pretend.is_none()
            }
            Some(id) => id != self.dev_id || util::flag("--test-speaker-change") && TEST_MOVED.swap(false, std::sync::atomic::Ordering::Relaxed),
            None => false,
        }
    }

    /// Frames waiting at the device.
    fn padding(&mut self) -> Result<u64> {
        if let Some((t0, done)) = self.pretend {
            let played = if self.started { ((qpc() - t0) * RATE + done) as u64 } else { done as u64 };
            return Ok(self.written.saturating_sub(played.min(self.written)));
        }
        unsafe { Ok(self.client.as_ref().unwrap().GetCurrentPadding()? as u64) }
    }

    fn room(&mut self) -> Result<u64> {
        let p = self.padding()?;
        Ok((self.buf_frames as u64).saturating_sub(p))
    }

    fn write(&mut self, frames: &[f32]) -> Result<()> {
        let n = (frames.len() / 2) as u32;
        if n == 0 {
            return Ok(());
        }
        if self.pretend.is_none() {
            unsafe {
                let r = self.render.as_ref().unwrap();
                let p = r.GetBuffer(n)?;
                std::ptr::copy_nonoverlapping(frames.as_ptr() as *const u8, p, frames.len() * 4);
                r.ReleaseBuffer(n, 0)?;
            }
        }
        self.written += n as u64;
        Ok(())
    }

    fn start(&mut self) -> Result<()> {
        if !self.started {
            if let Some(p) = self.pretend.as_mut() {
                p.0 = qpc();
            } else {
                unsafe { self.client.as_ref().unwrap().Start()? };
            }
            self.started = true;
        }
        Ok(())
    }

    fn stop(&mut self) -> Result<()> {
        if self.started {
            if let Some(p) = self.pretend.as_mut() {
                p.1 += (qpc() - p.0) * RATE;
            } else {
                unsafe { self.client.as_ref().unwrap().Stop()? };
            }
            self.started = false;
        }
        Ok(())
    }

    /// (device frame being heard, QPC seconds of that reading).
    fn position(&mut self) -> Result<(f64, f64)> {
        if let Some((t0, done)) = self.pretend {
            let now = qpc();
            let f = if self.started { (now - t0) * RATE + done } else { done };
            // a pretend device plays what it was given, ~20 ms late like a real one
            return Ok(((f - 960.0).clamp(0.0, self.written as f64), now));
        }
        unsafe {
            let mut pos = 0u64;
            let mut q = 0u64;
            self.clock.as_ref().unwrap().GetPosition(&mut pos, Some(&mut q))?;
            Ok((pos as f64 * RATE / self.freq, q as f64 / 1e7))
        }
    }
}

impl Drop for Out {
    fn drop(&mut self) {
        if let Some(c) = &self.client {
            unsafe {
                let _ = c.Stop();
            }
        }
        unsafe {
            let _ = CloseHandle(self.event);
        }
    }
}

// ------------------------------------------------------------------------------------------- the thread

const TARGET: f64 = 0.030; // seconds kept queued at the speakers
const FADE: usize = 240; // 5 ms
const SEEK_FADE: usize = 144; // 3 ms

struct Chain {
    stretch: Stretch,
    tape: Resample,
    /// c and file t at the input frame where the current run began (a jump or start); `wraps` = input frame -> t.
    c_base: f64,
    /// The file time at input frame 0 of the run (c and t differ by the loops played before).
    t_base: f64,
    wraps: VecDeque<(f64, f64)>,
    ver: u64,
    /// Input frames pushed since the run began.
    pushed: f64,
    mode_tape: bool,
    /// The end was reached and the stretcher's last part let out.
    tail_done: bool,
    /// Frames of the next input still to fade in (a new loop's start, GAPS C13).
    fade_in: usize,
}

impl Chain {
    fn t_at(&self, inframe: f64) -> f64 {
        // (input frame of a run part, file t at it): the last part that began at or before `inframe`
        let mut t = self.t_base;
        let mut f0 = 0.0;
        for &(f, tt) in self.wraps.iter() {
            if f <= inframe {
                f0 = f;
                t = tt;
            }
        }
        t + (inframe - f0) / RATE
    }
}

fn run(sh: Arc<(Mutex<VState>, isize)>, path: PathBuf) {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let mut task = 0u32;
        let _ = AvSetMmThreadCharacteristicsW(w!("Playback"), &mut task);
    }
    crate::mf::startup();
    let silent = util::arg("--test").is_some();
    let mut cur_tracks = sh.0.lock().unwrap().wish.tracks.clone();
    let mut src = match Source::open_with(&path, cur_tracks.as_deref()) {
        Ok(s) => s,
        Err(e) => {
            let mut g = sh.0.lock().unwrap();
            g.error = Some(e.message().to_string());
            // no sound will ever come: for the player this sound is at its end (a video then ends with its last
            // picture instead of waiting for ever)
            g.ended = true;
            return;
        }
    };
    {
        let mut g = sh.0.lock().unwrap();
        g.tracks = src.tracks.len();
        g.duration = src.duration;
    }
    let mut out = Out::open(silent);
    let mut lim = Limiter::new();
    let mut blocks: VecDeque<Block> = VecDeque::new();
    let mut chain = Chain { stretch: Stretch::new(), tape: Resample::new(), c_base: 0.0, t_base: 0.0, wraps: VecDeque::new(), ver: 0, pushed: 0.0, mode_tape: false, tail_done: false, fade_in: 0 };
    let mut gain = 0.0f32;
    // fading in (frames left) / out
    let mut fade_in = 0usize;
    let mut fading_out: Option<usize> = None;
    let mut was_playing = false;
    let mut ended_at: Option<u64> = None;
    let mut buf: Vec<f32> = Vec::with_capacity(9600);
    let mut mixed: Vec<f32> = Vec::with_capacity(9600);
    let mut last_err = 0.0f64;
    let mut left: Option<(String, f64)> = None;
    // where the file last failed to give its sound, and how often in a row there
    let mut bad = (usize::MAX, 0i64, 0u32);
    let mut tap_on = util::flag("--tap");
    loop {
        let waits = [out.event, HANDLE(sh.1 as _)];
        unsafe {
            let _ = WaitForMultipleObjects(&waits, false, if out.pretend.is_some() { 5 } else { 20 });
        }
        let (wish, seek, quit) = {
            let mut g = sh.0.lock().unwrap();
            (g.wish.clone(), g.seek.take(), g.quit)
        };
        if quit {
            break;
        }
        let step = (|| -> Result<()> {
            // a jump: the old sound fades out (3 ms), the run starts again at the new place
            if let Some((t, ver)) = seek {
                // (a jump: what couldn't be read before is tried again)
                src.stop_at.fill(i64::MAX);
                bad.2 = 0;
                if out.started && gain > 0.0 && fading_out.is_none() && was_playing {
                    // (a nicety: only what the speakers have room for, and never in the way of the jump itself. Two jumps within
                    // 10 ms found no room, and the second was forgotten: sound and picture stayed apart: second code review, H3)
                    let mut tail = Vec::new();
                    let had = blocks.len();
                    let _ = produce(&mut src, &mut chain, &wish, &mut tail, SEEK_FADE, &mut blocks, true);
                    let made = tail.len() / 2;
                    let n = made.min(out.room().unwrap_or(0) as usize);
                    tail.truncate(n * 2);
                    let mut over = made - n;
                    while over > 0 && blocks.len() > had {
                        let b = blocks.back_mut().unwrap();
                        let cut = over.min(b.n as usize);
                        b.n -= cut as u32;
                        over -= cut;
                        if b.n > 0 {
                            break;
                        }
                        blocks.pop_back();
                    }
                    for i in 0..n {
                        let k = 1.0 - (i as f32 + 1.0) / n.max(1) as f32;
                        tail[i * 2] *= k * gain;
                        tail[i * 2 + 1] *= k * gain;
                    }
                    if n > 0 {
                        let _ = finish(&mut out, &mut lim, &mut tail, &mut blocks, &chain, silent, &sh, tap_on);
                    }
                }
                restart(&mut src, &mut chain, t, t, ver);
                fade_in = FADE;
                ended_at = None;
                let mut g = sh.0.lock().unwrap();
                g.ended = false;
                if !g.heard.sounding || !wish.playing {
                    g.heard = Heard { c: t, t, rate: 0.0, qpc: qpc(), sounding: false, ver };
                }
            }
            if wish.tracks != cur_tracks {
                // other tracks heard: the sound starts again from where it is, with them
                cur_tracks = wish.tracks.clone();
                let h = sh.0.lock().unwrap().heard;
                if let Ok(s) = Source::open_with(&path, cur_tracks.as_deref()) {
                    src = s; // (other tracks: read afresh)
                    sh.0.lock().unwrap().tracks = src.tracks.len();
                }
                restart(&mut src, &mut chain, h.c, h.t, h.ver);
                fade_in = FADE;
            }
            let want_tape = !wish.keep_pitch && (wish.speed - 1.0).abs() > 1e-6;
            if want_tape != chain.mode_tape {
                // switching between same pitch and tape: start the run again from where the sound is
                let h = sh.0.lock().unwrap().heard;
                chain.mode_tape = want_tape;
                restart(&mut src, &mut chain, h.c, h.t, h.ver);
                fade_in = FADE;
            }
            chain.stretch.speed = wish.speed;
            chain.tape.speed = wish.speed;
            // play / pause
            if wish.playing && fading_out.is_some() {
                // played again before the pause finished fading: carry on (no stop, no jump)
                let left = fading_out.take().unwrap_or(0);
                fade_in = FADE - left.min(FADE);
                was_playing = true;
            } else if wish.playing && !was_playing {
                fading_out = None;
                fade_in = FADE;
                was_playing = true;
            } else if !wish.playing && was_playing && fading_out.is_none() {
                fading_out = Some(FADE);
            }
            let target_gain = if wish.gain.is_finite() { wish.gain.clamp(0.0, 4.0) } else { 0.0 };
            if wish.playing || fading_out.is_some() {
                let pad = out.padding()?;
                let want = ((TARGET * RATE) as u64).saturating_sub(pad).min(out.room()?) as usize;
                if want >= 96 || !out.started {
                    let n = want.max(480).min(4800);
                    buf.clear();
                    let made = produce(&mut src, &mut chain, &wish, &mut buf, if let Some(f) = fading_out { f.min(n) } else { n }, &mut blocks, false)?;
                    let made_frames = buf.len() / 2;
                    // gain (glides over 10 ms), fades
                    for i in 0..made_frames {
                        gain += (target_gain - gain) * (1.0 / 480.0);
                        if (target_gain - gain).abs() < 1e-4 {
                            gain = target_gain;
                        }
                        let mut k = gain;
                        if fade_in > 0 {
                            k *= 1.0 - fade_in as f32 / FADE as f32;
                            fade_in -= 1;
                        }
                        if let Some(f) = fading_out.as_mut() {
                            k *= (*f as f32 / FADE as f32).max(0.0);
                            *f = f.saturating_sub(1);
                        }
                        buf[i * 2] *= k;
                        buf[i * 2 + 1] *= k;
                    }
                    if made == 0 && made_frames == 0 {
                        // nothing came: the end (no loop), or the file is slow: keep the speakers fed with silence
                        if src.tracks.iter().all(|t| t.eos) && wish.looping.is_none() {
                            if ended_at.is_none() {
                                ended_at = Some(out.written + stretch::DELAY as u64);
                            }
                        }
                        let fill = want.min(480);
                        mixed.clear();
                        mixed.resize(fill * 2, 0.0);
                        let h = sh.0.lock().unwrap().heard;
                        let dev0 = out.written + stretch::DELAY as u64;
                        blocks.push_back(Block { dev0, n: fill as u32, c0: h.c, t0: h.t, dc: 0.0, real: false, ver: chain.ver });
                        finish(&mut out, &mut lim, &mut mixed, &mut blocks, &chain, silent, &sh, false)?;
                        if ended_at.is_none() {
                            sh.0.lock().unwrap().starves += 1;
                        }
                        // (the end, or paused after the sound's own end: there is nothing left to fade, so the stream stops; it
                        // ran on in silence and kept the PC from sleeping by itself: second code review, H2)
                        if fading_out.is_some() && src.tracks.iter().all(|t| t.eos) {
                            fading_out = None;
                            was_playing = false;
                        }
                    } else {
                        finish(&mut out, &mut lim, &mut buf, &mut blocks, &chain, silent, &sh, tap_on)?;
                    }
                    if fading_out == Some(0) {
                        fading_out = None;
                        was_playing = false;
                        // the limiter's look-ahead still holds the last 2 ms: let them out (silence after)
                        mixed.clear();
                        mixed.resize(stretch::DELAY * 2 + 2, 0.0);
                        let h = blocks.back().map(|b| (b.c0 + b.n as f64 * b.dc, b.t0 + b.n as f64 * b.dc)).unwrap_or((0.0, 0.0));
                        blocks.push_back(Block { dev0: out.written + stretch::DELAY as u64, n: mixed.len() as u32 / 2, c0: h.0, t0: h.1, dc: 0.0, real: false, ver: chain.ver });
                        finish(&mut out, &mut lim, &mut mixed, &mut blocks, &chain, silent, &sh, false)?;
                    }
                }
                out.start()?;
            } else if out.started && out.padding()? == 0 {
                out.stop()?;
            }
            // what is heard now
            let (pos, q) = out.position()?;
            while blocks.len() > 2 && blocks[1].dev0 as f64 + (blocks[1].n as f64) < pos - 48000.0 {
                blocks.pop_front();
            }
            let mut h = None;
            for b in blocks.iter().rev() {
                if pos >= b.dev0 as f64 {
                    let k = (pos - b.dev0 as f64).min(b.n as f64);
                    h = Some(Heard { c: b.c0 + k * b.dc, t: b.t0 + k * b.dc, rate: if pos < b.dev0 as f64 + b.n as f64 { b.dc * RATE } else { 0.0 }, qpc: q, sounding: b.real && pos < (b.dev0 + b.n as u64) as f64 && out.started, ver: b.ver });
                    break;
                }
            }
            let queued = (out.written as f64 - pos).max(0.0) / RATE;
            let mut g = sh.0.lock().unwrap();
            if let Some(h) = h {
                if h.ver == chain.ver || !g.heard.sounding {
                    g.heard = h;
                }
            }
            g.queued = queued;
            if let Some(e) = ended_at {
                if pos >= e as f64 {
                    g.ended = true;
                }
            }
            if tap_on {
                tap_on = g.tap.as_ref().map(|t| t.len() < 48000 * 2 * 120).unwrap_or(true);
            }
            Ok(())
        })();
        // 23 Dec 2026: the device itself went (headphones pulled out, a Bluetooth headset off): what was playing must not
        // go on over the speakers. Windows may name the new default a moment before it calls the old one gone, so the
        // old one is asked about for a second. Another default CHOSEN while the old one is there: it plays on.
        if let Some((id, until)) = left.take() {
            if device_gone(&id) {
                let mut g = sh.0.lock().unwrap();
                if g.wish.playing {
                    util::log("sound: the device it played on is gone");
                    g.gone = true;
                }
            } else if qpc() < until {
                left = Some((id, until));
            }
        }
        let step = match step {
            Ok(()) if TEST_GONE.load(std::sync::atomic::Ordering::Relaxed) == 1 => Err(windows::core::Error::from(windows::Win32::Foundation::E_FAIL)),
            Ok(()) if out.default_moved() => {
                util::log("sound: Windows' default speakers changed: going over to them");
                Err(windows::core::Error::from(windows::Win32::Foundation::E_FAIL))
            }
            s => s,
        };
        if let Err(e) = step {
            // the speakers went away (unplugged, another default device) or the file failed: start over shortly
            let now = qpc();
            if now - last_err > 1.0 {
                util::log(&format!("sound: {:?}, starting over", e));
            }
            last_err = now;
            let pulled = TEST_GONE.load(std::sync::atomic::Ordering::Relaxed) == 1;
            if util::flag("--sound-gone-old") {
                TEST_GONE.store(2, std::sync::atomic::Ordering::Relaxed);
            } else if !out.dev_id.is_empty() || pulled {
                left = Some((out.dev_id.clone(), now + 1.2));
            }
            std::thread::sleep(std::time::Duration::from_millis(200));
            let h = sh.0.lock().unwrap().heard;
            out = Out::open(silent);
            blocks.clear();
            lim = Limiter::new();
            let failed = src.failed.take().filter(|_| !util::flag("--sound-retry-old"));
            let mut stop_at = src.stop_at.clone();
            if let Ok(s) = Source::open_with(&path, cur_tracks.as_deref()) {
                src = s;
                // The file is there but its sound can't be read at this place, ten times in a row (2 s): silence from
                // there. It started over for ever, and the video never ended (code review, 21 Dec 2026). (A network
                // folder that is away doesn't open either: that keeps trying.)
                if let Some((k, f)) = failed {
                    bad = if k == bad.0 && (f - bad.1).abs() < 4800 { (k, f, bad.2 + 1) } else { (k, f, 1) };
                    if bad.2 >= 10 && k < stop_at.len() {
                        util::log(&format!("sound: track {k} can't be read from {:.2} s on: silence from there", f as f64 / RATE));
                        stop_at[k] = stop_at[k].min(f);
                    }
                }
                if stop_at.len() == src.stop_at.len() {
                    src.stop_at = stop_at;
                }
            }
            // (a jump taken just before this: there, not back where it was)
            let (c, t, ver) = seek.map(|(t, v)| (t, t, v)).unwrap_or((h.c, h.t, h.ver));
            restart(&mut src, &mut chain, c, t, ver);
            fade_in = FADE;
            let mut g = sh.0.lock().unwrap();
            if seek.is_some() {
                g.heard = Heard { c, t, rate: 0.0, qpc: qpc(), sounding: false, ver };
            }
            g.restarts += 1;
            fvhealth::sound_stopped();
            g.heard.sounding = false;
        }
    }
}

/// Makes up to `n` output frames (stereo, appended to `buf`) through the stretcher, recording nothing (the caller
/// does, in `finish`): a Block per piece with its place. Handles loops. Returns frames made.
fn produce(src: &mut Source, chain: &mut Chain, wish: &Wish, buf: &mut Vec<f32>, n: usize, blocks: &mut VecDeque<Block>, _fade: bool) -> Result<usize> {
    let start = buf.len() / 2;
    let mut guard = 0;
    while buf.len() / 2 - start < n && guard < 64 {
        guard += 1;
        let have_in = if chain.mode_tape { chain.tape.pending_frames() } else { chain.stretch.pending_frames() };
        // keep ~40 ms of input ahead of the stretcher's needs
        if have_in < 960.0 * 2.0 + n as f64 * wish.speed.max(0.25) {
            let mut m = Vec::with_capacity(4096);
            // a loop without a known end (a song on Repeat): the file's own end
            let looping = wish.looping.map(|(a, b)| (a, if b.is_finite() { b } else if src.duration > a { src.duration } else { f64::INFINITY }));
            let (lo, hi) = match looping {
                Some((a, b)) => ((a * RATE).round() as i64, (b * RATE).round() as i64),
                None => (0, i64::MAX),
            };
            let (k, ended) = src.mix(&mut m, 2048, hi)?;
            // loop seams (1.x 1.30.0, TrackMixer cutFade / fadeInFrom): the old loop's end fades out over the 2.5 ms
            // before its cut and the new loop's first sound fades in over 2.5 ms; every sample still plays, but a seam
            // where the end and the start don't meet is no longer a step
            if wish.looping.is_some() && k > 0 {
                if src.at >= hi {
                    seam_out(&mut m);
                }
                chain.fade_in = seam_in(&mut m, chain.fade_in);
            }
            if k > 0 {
                if chain.mode_tape { chain.tape.push(&m) } else { chain.stretch.push(&m) }
                chain.pushed += k as f64;
            }
            let at_loop_end = wish.looping.is_some() && src.at >= hi;
            let all_ended = ended || (k == 0 && src.tracks.iter().all(|t| t.eos));
            if let Some((a, b)) = looping {
                if !at_loop_end && all_ended && hi != i64::MAX && src.at < hi {
                    // the sound is over before the loop's end (the pictures go on longer): silence up to it, a piece
                    // at a time (one big pad was cut at 2 s: the loop came round early, audit item 7)
                    let pad = ((hi - src.at) as usize).min(2048);
                    let z = vec![0.0f32; pad * 2];
                    if chain.mode_tape { chain.tape.push(&z) } else { chain.stretch.push(&z) }
                    chain.pushed += pad as f64;
                    src.at += pad as i64;
                    continue;
                }
                if at_loop_end || all_ended {
                    let b = if b.is_finite() { b } else { src.at as f64 / RATE };
                    // the end of the loop: pad to its exact length (sound shorter than the picture), go on from its start
                    if src.at < hi && hi != i64::MAX {
                        let pad = ((hi - src.at) as usize).min(48000 * 2);
                        let z = vec![0.0f32; pad * 2];
                        if chain.mode_tape { chain.tape.push(&z) } else { chain.stretch.push(&z) }
                        chain.pushed += pad as f64;
                    }
                    src.seek(a);
                    chain.fade_in = SEAM;
                    src.c_off += b - a;
                    chain.wraps.push_back((chain.pushed, a));
                    while chain.wraps.len() > 8 {
                        chain.wraps.pop_front();
                    }
                    let _ = lo;
                    continue;
                }
            } else if k == 0 && all_ended {
                // the end: let the stretcher's last part out (once), then nothing more
                if !chain.tail_done {
                    chain.tail_done = true;
                    let z = vec![0.0f32; 960 * 2];
                    if chain.mode_tape { chain.tape.push(&z) } else { chain.stretch.push(&z) }
                } else if (if chain.mode_tape { chain.tape.pending_frames() } else { chain.stretch.pending_frames() }) < 960.0 {
                    break;
                }
            }
        }
        let before = buf.len() / 2;
        let left = n - (before - start);
        let ana0 = if chain.mode_tape { chain.tape.ana } else { chain.stretch.ana };
        let got = if chain.mode_tape { chain.tape.pull(buf, left) } else { chain.stretch.pull(buf, left.max(480) / 480 * 480) };
        if got == 0 {
            if left < 480 && !chain.mode_tape {
                break;
            }
            continue;
        }
        push_block(blocks, chain, ana0, got, wish.speed, true);
    }
    Ok(buf.len() / 2 - start)
}

/// Remembers which place `got` new frames (made from input frame `ana0` on, at `speed`) came from. The device frame
/// is filled in by `finish` (blocks with dev0 = u64::MAX are the newest, not yet written).
fn push_block(blocks: &mut VecDeque<Block>, chain: &Chain, ana0: f64, got: usize, speed: f64, real: bool) {
    let c0 = chain.c_base + ana0 / RATE;
    let t0 = chain.t_at(ana0);
    blocks.push_back(Block { dev0: u64::MAX, n: got as u32, c0, t0, dc: speed / RATE, real, ver: chain.ver });
}

/// Limits, taps, writes `frames` and gives the blocks made for them their device frames.
#[allow(clippy::too_many_arguments)]
fn finish(out: &mut Out, lim: &mut Limiter, frames: &mut Vec<f32>, blocks: &mut VecDeque<Block>, _chain: &Chain, silent: bool, sh: &Arc<(Mutex<VState>, isize)>, tap: bool) -> Result<()> {
    let n = frames.len() / 2;
    // the newest blocks (not written yet) get their place at the device: after the limiter's look-ahead
    let mut at = out.written + stretch::DELAY as u64;
    let mut fixed = 0u64;
    for b in blocks.iter_mut() {
        if b.dev0 == u64::MAX {
            b.dev0 = at;
            at += b.n as u64;
            fixed += b.n as u64;
        }
    }
    let _ = fixed;
    lim.process(frames);
    let mut sq = 0.0f64;
    for x in frames.iter() {
        sq += (*x as f64) * (*x as f64);
    }
    {
        let mut g = sh.0.lock().unwrap();
        if n > 0 {
            let rms = (sq / (n * 2) as f64).sqrt() as f32;
            g.level = g.level * 0.8 + rms * 0.2;
        }
        if tap {
            g.tap.get_or_insert_with(Vec::new).extend_from_slice(frames);
        }
    }
    if silent {
        frames.iter_mut().for_each(|x| *x = 0.0);
    }
    out.write(frames)
}

/// Decodes a file's heard sound (the same tracks and mix the player uses) from the start, handing 48 kHz stereo
/// pieces to `f` until the end or until `f` says stop (false). Even out volume measures this.
pub fn decode_heard(path: &Path, mut f: impl FnMut(&[f32]) -> bool) -> bool {
    let Ok(mut src) = Source::open(path) else { return false };
    src.seek(0.0);
    let mut buf = Vec::with_capacity(48000);
    loop {
        buf.clear();
        match src.mix(&mut buf, 24000, i64::MAX) {
            Ok((0, true)) => return true,
            Ok((0, false)) if src.tracks.iter().all(|t| t.eos) => return true,
            Ok(_) => {
                if !buf.is_empty() && !f(&buf) {
                    return false;
                }
            }
            Err(_) => return false,
        }
    }
}

/// The tests' path to a file's sound without a window (decode check).
#[allow(dead_code)]
pub fn probe(path: &Path) -> String {
    match Source::open(path) {
        Ok(s) => format!("{} track(s) heard, {:.2} s", s.tracks.len(), s.duration),
        Err(e) => format!("no sound: {}", e.message()),
    }
}

/// Diagnostic (`--probe-sound <file>`): Media Foundation's own sound times and loudness per 2.7 ms, around the
/// test clips' beeps (exactly at 0, 2, 4... s).
pub fn probe_raw(path: &Path) -> Vec<String> {
    let mut out = Vec::new();
    crate::mf::startup();
    let Ok(mut src) = Source::open(path) else { return out };
    // `--played`: the times as the player plays them (each track's own shift kept), and where every beep starts in
    // the first 6 s: checks the shift rule on clips that beep at known times
    let played = crate::util::flag("--played");
    if !played {
        for t in src.tracks.iter_mut() {
            t.shift = 0.0;
            t.end_f = i64::MAX;
        }
    }
    src.seek(0.0);
    let mut buf = Vec::new();
    let _ = src.mix(&mut buf, 48000 * if played { 6 } else { 3 }, i64::MAX);
    let first = src.tracks.first().map(|t| t.q0).unwrap_or(0);
    out.push(format!("first sample after seek(0) placed at frame {first}"));
    if played {
        out.push(format!("shifts taken off Windows' stamps: {:?}", src.tracks.iter().map(|t| (t.shift * 100000.0).round() / 100000.0).collect::<Vec<_>>()));
        let (mut quiet, mut starts) = (0usize, Vec::new());
        for (k, f) in buf.chunks(2).enumerate() {
            if f[0].abs() > 0.02 {
                if quiet > 2400 {
                    starts.push(format!("{:.4}", k as f64 / RATE));
                }
                quiet = 0;
            } else {
                quiet += 1;
            }
        }
        out.push(format!("beeps start at {} s (as played)", starts.join(" ")));
        return out;
    }
    for (k, chunk) in buf.chunks(256).enumerate() {
        let t = k as f64 * 128.0 / RATE;
        if t < 0.06 || (t > 1.96 && t < 2.06) {
            let rms = (chunk.iter().step_by(2).map(|x| (*x as f64).powi(2)).sum::<f64>() / 128.0).sqrt();
            out.push(format!("{:.4} s: rms {:.3}", t, rms));
        }
    }
    out
}

/// The run starts again at file time `t`, the playing place counting on from `c` (a jump: c = t; a change of tracks,
/// pitch mode or speakers: c goes on from where it was, so the picture's clock never jumps).
fn restart(src: &mut Source, chain: &mut Chain, c: f64, t: f64, ver: u64) {
    src.seek(t);
    chain.stretch.reset();
    chain.tape.reset();
    chain.wraps.clear();
    chain.c_base = c;
    chain.t_base = t;
    chain.pushed = 0.0;
    chain.tail_done = false;
    chain.ver = ver;
    src.c_off = c - t;
}

/// Tests (`--test-speaker-change`): the next check acts as if Windows' default speakers changed.
pub static TEST_MOVED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Tests (the op `soundgone`): 1 = the device is pulled out now, 2 = it was.
pub static TEST_GONE: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// The device with this id is not there any more (or switched off), not merely no longer the default.
fn device_gone(id: &str) -> bool {
    if TEST_GONE.compare_exchange(1, 2, std::sync::atomic::Ordering::Relaxed, std::sync::atomic::Ordering::Relaxed).is_ok() {
        return true;
    }
    unsafe {
        let Ok(en) = CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL) else { return false };
        match en.GetDevice(&windows::core::HSTRING::from(id)).and_then(|d| d.GetState()) {
            Ok(s) => s != DEVICE_STATE_ACTIVE,
            Err(_) => true,
        }
    }
}

/// The id of Windows' default speakers now.
fn default_id() -> Option<String> {
    // (tests: `--no-speakers-for <s>`: none are plugged in for that long after the start)
    if util::arg("--no-speakers-for").and_then(|s| s.parse::<f64>().ok()).is_some_and(|s| util::since_start_ms() < s * 1000.0) {
        return None;
    }
    unsafe {
        let en: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
        let dev = en.GetDefaultAudioEndpoint(eRender, eConsole).ok()?;
        let p = dev.GetId().ok()?;
        let s = p.to_string().ok();
        windows::Win32::System::Com::CoTaskMemFree(Some(p.0 as _));
        s
    }
}

/// Loop seams: 2.5 ms at 48 kHz.
pub const SEAM: usize = 120;
/// The old loop's last 2.5 ms fade out (stereo frames in `m`).
pub fn seam_out(m: &mut [f32]) {
    let frames = m.len() / 2;
    let n = SEAM.min(frames);
    for i in 0..n {
        let g = (n - i) as f32 / (n + 1) as f32;
        let f = frames - n + i;
        m[2 * f] *= g;
        m[2 * f + 1] *= g;
    }
}
/// The new loop's first 2.5 ms fade in; `left` frames of the fade are still to come. Returns what is left after `m`.
pub fn seam_in(m: &mut [f32], left: usize) -> usize {
    if left == 0 {
        return 0;
    }
    let frames = m.len() / 2;
    let done = SEAM - left.min(SEAM);
    let n = left.min(frames);
    for i in 0..n {
        let g = (done + i + 1) as f32 / (SEAM + 1) as f32;
        m[2 * i] *= g;
        m[2 * i + 1] *= g;
    }
    left - n
}

// ======================== Tests from the second code review (27 Dec 2026) ========================
// =====================================================================================================
#[cfg(test)]
mod s6_tests {
    use super::*;
    use std::time::{Duration, Instant};

    fn com() {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }
    }
    /// `secs` of zeros, 48 kHz 16-bit stereo.
    fn wav(name: &str, secs: u32) -> PathBuf {
        let d = std::env::temp_dir().join("fv-review2");
        std::fs::create_dir_all(&d).unwrap();
        let p = d.join(format!("{name}-{}.wav", std::process::id()));
        let n = secs * 48000 * 4;
        let mut b: Vec<u8> = Vec::with_capacity(n as usize + 44);
        b.extend_from_slice(b"RIFF");
        b.extend_from_slice(&(36 + n).to_le_bytes());
        b.extend_from_slice(b"WAVEfmt ");
        b.extend_from_slice(&16u32.to_le_bytes());
        b.extend_from_slice(&1u16.to_le_bytes());
        b.extend_from_slice(&2u16.to_le_bytes());
        b.extend_from_slice(&48000u32.to_le_bytes());
        b.extend_from_slice(&192000u32.to_le_bytes());
        b.extend_from_slice(&4u16.to_le_bytes());
        b.extend_from_slice(&16u16.to_le_bytes());
        b.extend_from_slice(b"data");
        b.extend_from_slice(&n.to_le_bytes());
        b.resize(b.len() + n as usize, 0);
        std::fs::write(&p, b).unwrap();
        p
    }
    fn wish(speed: f64, keep_pitch: bool) -> Wish {
        Wish { playing: true, speed, keep_pitch, gain: 1.0, looping: None, tracks: None }
    }
    fn until(v: &Voice, secs: f64, f: impl Fn(&VState) -> bool) -> bool {
        let t0 = Instant::now();
        while t0.elapsed().as_secs_f64() < secs {
            if v.state(|s| f(s)) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        false
    }
    fn ms(n: u64) {
        std::thread::sleep(Duration::from_millis(n));
    }
    /// Exactly this long (sleep may take 15 ms).
    fn spin_ms(n: f64) {
        let t0 = Instant::now();
        while t0.elapsed().as_secs_f64() * 1000.0 < n {
            std::hint::spin_loop();
        }
    }
    fn speakers() -> bool {
        com();
        let ok = Out::open(true).pretend.is_none();
        if !ok {
            println!("no speakers here: nothing tested");
        }
        ok
    }

    /// Prints only: what Windows really gives (H3 rests on 1920), and which write is refused.
    #[test]
    fn s6_h3_buffer_numbers() {
        if !speakers() {
            return;
        }
        let mut o = Out::open(true);
        println!("buffer: {} frames (asked for 1920)", o.buf_frames);
        for n in [1440usize, 480, 480] {
            let r = o.write(&vec![0.0f32; n * 2]);
            println!("write {n}: {r:?}, waiting now {:?}", o.padding());
        }
    }

    /// Two jumps 2 ms apart while playing (Trim: dragging the playhead during Play selection).
    #[test]
    fn s6_h3_two_quick_jumps() {
        if !speakers() {
            return;
        }
        let p = wav("quick", 60);
        let v = Voice::start(&p, 1.0, 1, wish(1.0, true));
        assert!(until(&v, 5.0, |s| s.heard.sounding && s.heard.t > 1.3), "the sound never started");
        let mut ver = 1;
        let mut lost = 0;
        for i in 0..20 {
            ver += 1;
            v.seek(10.0 + i as f64, ver);
            spin_ms(2.0);
            ver += 1;
            v.seek(11.0 + i as f64, ver);
            ms(700);
            let h = v.state(|s| s.heard);
            if h.ver != ver {
                lost += 1;
                println!("round {i}: asked for {:.0} s (jump {ver}), heard {:.2} s (jump {})", 11.0 + i as f64, h.t, h.ver);
            }
        }
        let again = v.state(|s| s.restarts);
        drop(v);
        let _ = std::fs::remove_file(&p);
        println!("jumps lost: {lost} of 20, starting over: {again}");
        assert_eq!((lost, again), (0, 0), "(jumps the sound never made, times the sound broke off)");
    }

    /// "Change pitch with speed": 1.5x, one skip, back to 1x, one skip.
    #[test]
    fn s6_h3_tape_then_skip() {
        if !speakers() {
            return;
        }
        let p = wav("tape", 60);
        let mut lost = 0;
        for round in 0..5 {
            let v = Voice::start(&p, 1.0, 1, wish(1.5, false));
            assert!(until(&v, 5.0, |s| s.heard.sounding && s.heard.t > 1.3), "the sound never started");
            v.seek(10.0, 2);
            ms(400);
            assert_eq!(v.state(|s| s.heard.ver), 2, "the first skip");
            v.wish(wish(1.0, false));
            ms(400);
            v.seek(30.0, 3);
            ms(800);
            let (h, again) = v.state(|s| (s.heard, s.restarts));
            println!("round {round}: heard {:.2} s (jump {}), starting over {again}", h.t, h.ver);
            if h.ver != 3 {
                lost += 1;
            }
        }
        let _ = std::fs::remove_file(&p);
        assert_eq!(lost, 0, "single skips the sound never made, of 5");
    }

    /// A stream of this process runs at the speakers (what Windows counts as "in use").
    fn session_active() -> bool {
        unsafe {
            let en: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).unwrap();
            let dev = en.GetDefaultAudioEndpoint(eRender, eConsole).unwrap();
            let c: IAudioClient = dev.Activate(CLSCTX_ALL, None).unwrap();
            let wf = c.GetMixFormat().unwrap();
            // (never started: it only joins the process's session, to ask for its state)
            let r = c.Initialize(AUDCLNT_SHAREMODE_SHARED, 0, 1_000_000, 0, wf, None);
            CoTaskMemFree(Some(wf as _));
            r.unwrap();
            let s: IAudioSessionControl = c.GetService().unwrap();
            s.GetState().unwrap() == AudioSessionStateActive
        }
    }

    /// RUN ALONE. The end of a file, as the player leaves it (`tick`: wish.playing = false).
    #[test]
    fn s6_h2_ended_sound_stops() {
        if !speakers() {
            return;
        }
        let p = wav("end", 4);
        let v = Voice::start(&p, 0.0, 1, wish(1.0, true));
        assert!(until(&v, 5.0, |s| s.heard.sounding && s.heard.t > 0.5), "the sound never started");
        assert!(session_active(), "playing: the session should be active");
        v.set(|s| s.wish.playing = false);
        ms(1500);
        assert!(!session_active(), "control: a normal pause stops the stream");
        v.set(|s| s.wish.playing = true);
        assert!(until(&v, 10.0, |s| s.ended), "the end never came");
        v.set(|s| s.wish.playing = false);
        ms(3000);
        let on = session_active();
        drop(v);
        let _ = std::fs::remove_file(&p);
        assert!(!on, "3 s after the end the sound stream still runs");
    }

    /// The state `Out::open` leaves behind when the speakers were there but busy (Activate / Initialize refused).
    /// Passes with the fix "while pretend: try a fresh Out quietly" (not with one that only clears dev_id in `open`).
    #[test]
    fn s6_h5_busy_speakers_tried_again() {
        if !speakers() {
            return;
        }
        let mut o = Out { client: None, render: None, clock: None, freq: RATE, event: HANDLE::default(), buf_frames: 4800, written: 0, started: false, pretend: Some((0.0, 0.0)), dev_id: default_id().unwrap(), checked: 0.0 };
        assert!(o.default_moved(), "the speakers are free again, but nobody tries them");
    }
}

// =====================================================================================================
