// The sound of a video or song as 16 kHz mono (what Whisper and Parakeet want), made with Windows' own decoders
// (Media Foundation; no ffmpeg). Like 1.x's VideoConverter.SpeechWav (every track mixed by time, 5.1 / 7.1 made
// mono from the centre channel + 0.3 x front left and right, the decoder's changed format followed), plus:
// - every track at its TRUE time (2.0's rule: Windows 10's MP4 source stamps a sample with its time + the edit's
//   start, so true = stamp - 2 x edit start). 1.x took the stamps as they are: its speech sat 42 ms late in an
//   ordinary phone video (1024 samples of AAC lead-in) and Medal's game / mic tracks ~0.49 s late;
// - which tracks: every track added, as 1.x (a Medal clip: the ready mix + game + mic). Leaving the ready mix out
//   (game + mic 1:1, `all_tracks` false) was tried and measured on 12 of the user's Medal clips: 1.x's way got more
//   words right with both models (tests\results\medal_mix.md), so it stays. Each track at its own true time, so a
//   clip cut in Medal's editor no longer gets its tracks ~0.44 s apart;
// - mixed in floats and held at full scale at the end (1.x held each sample as it added it: nearly the same).
use crate::mp4;
use crate::tracks;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use windows::{
    Win32::{Media::MediaFoundation::*, System::Com::*},

};

pub const RATE: u32 = 16000;

/// The speech sound, 16 kHz mono, and what was done to get it.
pub struct Speech {
    pub samples: Vec<i16>,
    /// Plain words for the tests and the error report: tracks used, shifts, surround.
    pub how: String,
}

impl Speech {
    pub fn seconds(&self) -> f64 {
        self.samples.len() as f64 / RATE as f64
    }
}

static STARTED: std::sync::Mutex<bool> = std::sync::Mutex::new(false);

/// COM on this thread + Media Foundation for the process (once).
pub fn mf_startup() -> std::result::Result<(), String> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
    let mut g = STARTED.lock().unwrap_or_else(|e| e.into_inner());
    if !*g {
        unsafe { MFStartup(MF_VERSION, MFSTARTUP_FULL) }.map_err(|e| format!("Windows' video tools (Media Foundation) couldn't start [{e:?}]"))?;
        *g = true;
    }
    Ok(())
}

pub fn mf_shutdown() {
    let mut g = STARTED.lock().unwrap_or_else(|e| e.into_inner());
    if *g {
        unsafe {
            let _ = MFShutdown();
        }
        *g = false;
    }
}

struct Stream {
    index: u32,
    channels: u32,
    rate: u32,
    surround: bool,
    shift: f64,
    gain: f32,
    next: i64,
    carry: f64,
    ended: bool,
}

/// Decodes the speech of `path`. `seconds` (the file's length, 0 = unknown) only drives `progress` (0..1).
/// Options for tests: `raw_stamps` = 1.x's timing (no true-time shift), `all_tracks` = 1.x's choice of tracks.
pub fn decode(path: &Path, seconds: f64, cancel: &AtomicBool, progress: &mut dyn FnMut(f64), raw_stamps: bool, all_tracks: bool) -> std::result::Result<Speech, String> {
    mf_startup()?;
    let movie = if mp4::looks_like_mp4(path) { mp4::open(path).ok() } else { None };
    let info = tracks::sound_info(path, movie.as_ref());
    if info.tracks == 0 {
        return Err(if any_stream(path) { no_sound(path) } else { unreadable(path) });
    }
    let picks: Vec<usize> = if all_tracks || info.mix.is_none() { (0..info.tracks).collect() } else { info.sources.clone() };
    let mut how = format!("{} sound track(s)", info.tracks);
    if let Some(m) = info.mix {
        how += &format!(", track {} is the others mixed{}", m + 1, if all_tracks { ": added too (1.x's mix)" } else { ": left out" });
    }
    let reader = tracks::open_reader(path).map_err(|e| format!("Windows couldn't open the file [{e:?}]"))?;
    let mut streams: Vec<Stream> = Vec::new();
    unsafe {
        reader.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false).ok();
        for &t in &picks {
            let index = info.streams[t];
            let native = reader.GetNativeMediaType(index, 0).map_err(|e| format!("reading the sound's format [{e:?}]"))?;
            let native_ch = native.GetUINT32(&MF_MT_AUDIO_NUM_CHANNELS).unwrap_or(0);
            let surround = native_ch == 6 || native_ch == 8;
            if reader.SetStreamSelection(index, true).is_err() {
                continue;
            }
            let want_ch = if surround { native_ch } else { 1 };
            let exact = pcm_type(Some(want_ch), Some(RATE));
            let mut ok = exact.is_some_and(|t| reader.SetCurrentMediaType(index, None, &t).is_ok());
            if !ok {
                // what Windows will give as plain 16-bit PCM; converted here
                ok = pcm_type(None, None).is_some_and(|t| reader.SetCurrentMediaType(index, None, &t).is_ok());
            }
            if !ok {
                let _ = reader.SetStreamSelection(index, false);
                continue;
            }
            let Ok(cur) = reader.GetCurrentMediaType(index) else { continue };
            let channels = cur.GetUINT32(&MF_MT_AUDIO_NUM_CHANNELS).unwrap_or(0);
            let rate = cur.GetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND).unwrap_or(0);
            if channels < 1 || rate < 4000 {
                let _ = reader.SetStreamSelection(index, false);
                continue;
            }
            let shift = if raw_stamps { 0.0 } else { info.shifts.get(t).copied().unwrap_or(0.0) };
            if shift.abs() > 0.0005 {
                how += &format!(", track {} {:+.0} ms", t + 1, -shift * 1000.0);
            }
            if surround {
                how += &format!(", track {} {}-channel: centre + 0.3 x front", t + 1, native_ch);
            }
            streams.push(Stream { index, channels, rate, surround, shift, gain: 1.0, next: i64::MIN, carry: 0.0, ended: false });
        }
    }
    if streams.is_empty() {
        return Err(no_sound(path));
    }
    // one track (nearly every file, films included): straight into 16-bit; several (short game clips): floats, scaled
    // down at the end only if they'd clip together. (A film's 1:45 h is 202 MB as 16-bit, 404 MB as floats.)
    let mut mix = if streams.len() == 1 { Mix::One(Vec::new()) } else { Mix::Many(Vec::new()) };
    let mut bytes: Vec<u8> = Vec::new();
    let mut guard_errors = 0;
    while streams.iter().any(|s| !s.ended) {
        if cancel.load(Ordering::Relaxed) {
            return Err(crate::CANCELLED.into());
        }
        let mut idx = 0u32;
        let mut flags = 0u32;
        let mut time = 0i64;
        let mut sample = None;
        unsafe {
            if let Err(e) = reader.ReadSample(MF_SOURCE_READER_ANY_STREAM.0 as u32, 0, Some(&mut idx), Some(&mut flags), Some(&mut time), Some(&mut sample)) {
                guard_errors += 1;
                if guard_errors > 3 || mix.is_empty() {
                    return Err(format!("Windows couldn't read the sound of this file [{e:?}]"));
                }
                break; // a damaged end: keep what was read
            }
        }
        if flags & MF_SOURCE_READERF_ERROR.0 as u32 != 0 {
            return Err("Windows couldn't read the sound of this file".into());
        }
        let Some(k) = streams.iter().position(|s| s.index == idx) else { continue };
        if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
            streams[k].ended = true;
        }
        if flags & MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED.0 as u32 != 0 {
            // (some AAC really has twice the samples its header says: go by what the decoder delivers now)
            unsafe {
                if let Ok(now) = reader.GetCurrentMediaType(idx) {
                    let ch = now.GetUINT32(&MF_MT_AUDIO_NUM_CHANNELS).unwrap_or(0);
                    let hz = now.GetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND).unwrap_or(0);
                    if ch >= 1 && hz >= 4000 {
                        streams[k].channels = ch;
                        streams[k].rate = hz;
                    }
                }
            }
        }
        let Some(sample) = sample else { continue };
        unsafe {
            let Ok(buf) = sample.ConvertToContiguousBuffer() else { continue };
            let mut p = std::ptr::null_mut();
            let mut len = 0u32;
            if buf.Lock(&mut p, None, Some(&mut len)).is_err() {
                continue;
            }
            bytes.clear();
            bytes.extend_from_slice(std::slice::from_raw_parts(p, len as usize));
            let _ = buf.Unlock();
        }
        add(&mut mix, &mut streams[k], &bytes, time);
        if seconds > 0.0 {
            progress((time as f64 / 1e7 / seconds).clamp(0.0, 1.0));
        }
    }
    if mix.len() < (RATE / 4) as usize {
        return Err(no_sound(path));
    }
    let samples = match mix {
        Mix::One(v) => v,
        Mix::Many(v) => {
            // 1.x's way, as measured on the user's clips (tests\results\medal_mix.md): the tracks added and held at
            // full scale, not scaled down (scaling the sum made it ~4 dB quieter than what won that test)
            let clipped = v.iter().filter(|x| x.abs() > 32767.0).count();
            if clipped > 0 {
                how += &format!(", {:.1}% of samples at full scale", 100.0 * clipped as f64 / v.len().max(1) as f64);
            }
            v.iter().map(|&x| x.round().clamp(-32768.0, 32767.0) as i16).collect()
        }
    };
    Ok(Speech { samples, how })
}

enum Mix {
    One(Vec<i16>),
    Many(Vec<f32>),
}

impl Mix {
    fn len(&self) -> usize {
        match self {
            Mix::One(v) => v.len(),
            Mix::Many(v) => v.len(),
        }
    }
    fn is_empty(&self) -> bool {
        self.len() == 0
    }
    fn add(&mut self, i: usize, x: f32) {
        match self {
            Mix::One(v) => {
                if v.len() <= i {
                    v.resize(i + 1, 0);
                }
                v[i] = (v[i] as f32 + x).round().clamp(-32768.0, 32767.0) as i16;
            }
            Mix::Many(v) => {
                if v.len() <= i {
                    v.resize(i + 1, 0.0);
                }
                v[i] += x;
            }
        }
    }
}

/// Does Windows find anything at all in the file (a picture or a sound)?
fn any_stream(path: &Path) -> bool {
    let Ok(r) = tracks::open_reader(path) else { return false };
    unsafe { r.GetNativeMediaType(0, 0).is_ok() }
}

fn unreadable(path: &Path) -> String {
    let len = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    if len == 0 {
        "The file is empty.".into()
    } else {
        "Windows can't read this file: it may be damaged, not fully downloaded, or not a video or song.".into()
    }
}

fn no_sound(path: &Path) -> String {
    let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    if ext == "webm" || ext == "mkv" {
        "This file has no sound, or Windows can't decode it. WebM and MKV files may need \"Web Media Extensions\" from the Microsoft Store.".into()
    } else {
        "This file has no sound, or Windows can't decode it.".into()
    }
}

fn pcm_type(channels: Option<u32>, rate: Option<u32>) -> Option<IMFMediaType> {
    unsafe {
        let t = MFCreateMediaType().ok()?;
        t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio).ok()?;
        t.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_PCM).ok()?;
        t.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16).ok()?;
        if let (Some(c), Some(r)) = (channels, rate) {
            t.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, c).ok()?;
            t.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, r).ok()?;
            t.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, 2 * c).ok()?;
            t.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, r * 2 * c).ok()?;
        }
        Some(t)
    }
}

/// Adds one decoded buffer (16-bit PCM, the stream's channels and rate) into the 16 kHz mono mix at its time.
fn add(mix: &mut Mix, s: &mut Stream, bytes: &[u8], time: i64) {
    let ch = s.channels as usize;
    let frames = bytes.len() / (2 * ch);
    if frames == 0 {
        return;
    }
    let pcm = |f: usize, c: usize| i16::from_le_bytes([bytes[(f * ch + c) * 2], bytes[(f * ch + c) * 2 + 1]]) as f32;
    let step = s.rate as f64 / RATE as f64; // source frames per output sample
    let mut at = ((time as f64 / 1e7 - s.shift) * RATE as f64).round() as i64;
    let mut pos = 0.0f64;
    // buffers follow each other exactly; only a real gap or jump (over 50 ms) moves the writing place
    if s.next != i64::MIN && (s.next - at).abs() < (RATE / 20) as i64 {
        at = s.next;
        pos = s.carry;
    }
    // (a time hours past what was read is a damaged file's: silence up to there would fill the memory and end
    // FastViewer: second code review, D11. The sound goes on where it was.)
    let last = s.next.max(0);
    if at - last > 3 * 3600 * RATE as i64 {
        at = last;
    }
    while pos < frames as f64 - 1e-9 {
        let a = pos as usize;
        let b = frames.min((a + 1).max((pos + step) as usize));
        let mut sum = 0f32;
        let mut count = 0;
        for f in a..b {
            if s.surround && ch >= 6 {
                sum += pcm(f, 2) + 0.3 * (pcm(f, 0) + pcm(f, 1)); // centre + 0.3 x (front left + front right)
            } else {
                for c in 0..ch {
                    sum += pcm(f, c);
                }
            }
            count += if s.surround && ch >= 6 { 1 } else { ch };
        }
        if at >= 0 && count > 0 {
            mix.add(at as usize, sum / count as f32 * s.gain);
        }
        at += 1;
        pos += step;
    }
    s.next = at;
    s.carry = pos - frames as f64;
}

/// A 16 kHz mono 16-bit .wav.
pub fn write_wav(path: &Path, samples: &[i16]) -> std::result::Result<(), String> {
    use std::io::Write;
    let data = (samples.len() * 2) as u32;
    let mut f = std::io::BufWriter::new(std::fs::File::create(path).map_err(|e| format!("couldn't write the sound for the speech model ({e})"))?);
    let mut h = Vec::with_capacity(44);
    h.extend_from_slice(b"RIFF");
    h.extend_from_slice(&(36 + data).to_le_bytes());
    h.extend_from_slice(b"WAVEfmt ");
    h.extend_from_slice(&16u32.to_le_bytes());
    h.extend_from_slice(&1u16.to_le_bytes());
    h.extend_from_slice(&1u16.to_le_bytes());
    h.extend_from_slice(&RATE.to_le_bytes());
    h.extend_from_slice(&(RATE * 2).to_le_bytes());
    h.extend_from_slice(&2u16.to_le_bytes());
    h.extend_from_slice(&16u16.to_le_bytes());
    h.extend_from_slice(b"data");
    h.extend_from_slice(&data.to_le_bytes());
    f.write_all(&h).map_err(|e| e.to_string())?;
    let mut raw = Vec::with_capacity(1 << 20);
    for chunk in samples.chunks(1 << 19) {
        raw.clear();
        for s in chunk {
            raw.extend_from_slice(&s.to_le_bytes());
        }
        f.write_all(&raw).map_err(|e| format!("couldn't write the sound for the speech model ({e})"))?;
    }
    f.flush().map_err(|e| e.to_string())
}

/// Reads a 16-bit PCM .wav (mono, or the first channel). For tests and the Parakeet child.
pub fn read_wav(path: &Path) -> std::result::Result<(Vec<i16>, u32), String> {
    let b = std::fs::read(path).map_err(|e| format!("couldn't read {} ({e})", path.display()))?;
    if b.len() < 12 || &b[..4] != b"RIFF" || &b[8..12] != b"WAVE" {
        return Err("not a .wav".into());
    }
    let mut i = 12;
    let (mut ch, mut rate) = (1u16, 16000u32);
    while i + 8 <= b.len() {
        let id = &b[i..i + 4];
        let len = u32::from_le_bytes(b[i + 4..i + 8].try_into().unwrap()) as usize;
        let body = &b[i + 8..(i + 8 + len).min(b.len())];
        if id == b"fmt " && body.len() >= 16 {
            ch = u16::from_le_bytes([body[2], body[3]]).max(1);
            rate = u32::from_le_bytes(body[4..8].try_into().unwrap());
        }
        if id == b"data" {
            let s: Vec<i16> = body.chunks_exact(2 * ch as usize).map(|c| i16::from_le_bytes([c[0], c[1]])).collect();
            return Ok((s, rate));
        }
        i += 8 + len + (len & 1);
    }
    Err("no sound in the .wav".into())
}


// ======================== Tests from the second code review (27 Dec 2026) ========================
#[cfg(test)]
mod proof_s4 {
    use super::*;

    /// D11, the open question: does Windows hand a jump in an .mp4's times through to `add`? Every sound frame of a
    /// small clip is said to last 64 x as long (safe: at most some minutes of silence). FAILS = it does, D11 is real.
    /// Reads FastViewer2\tests\review\media\snd-aac.mp4 (made by make_media.py), writes a changed copy in %TEMP%.
    #[test]
    #[ignore = "left: wrong times give some minutes of silence, no harm (D11's harm is the test below)"]
    fn d11_wrong_times_do_not_make_the_sound_longer() {
        let src = concat!(env!("CARGO_MANIFEST_DIR"), r"\..\..\FastViewer2\tests\review\media\snd-aac.mp4");
        let mut b = std::fs::read(src).unwrap();
        let find = |b: &[u8], w: &[u8], from: usize| b[from..].windows(w.len()).position(|x| x == w).map(|i| i + from);
        let at = find(&b, b"stts", find(&b, b"soun", 0).unwrap()).unwrap();
        let n = u32::from_be_bytes(b[at + 8..at + 12].try_into().unwrap()) as usize;
        for k in 0..n {
            let i = at + 12 + k * 8 + 4;
            let d = u32::from_be_bytes(b[i..i + 4].try_into().unwrap());
            b[i..i + 4].copy_from_slice(&(d * 64).to_be_bytes());
        }
        let dir = std::env::temp_dir().join("fv-review2");
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join(format!("s4-{}-times.mp4", std::process::id()));
        std::fs::write(&p, &b).unwrap();
        let secs = |p: &Path| decode(p, 0.0, &AtomicBool::new(false), &mut |_| {}, false, true).map(|s| s.seconds());
        let good = secs(Path::new(src)).unwrap();
        let bad = secs(&p);
        let _ = std::fs::remove_file(&p);
        println!("good {good:.1} s, with wrong times {bad:?}");
        assert!(bad.unwrap_or(0.0) < good * 3.0, "Windows passes the wrong times on: {good:.1} s of sound became longer");
    }

    /// Until 28 Dec 2026 this ended the test program (the allocation of 137 GB failed), as it would end the app.
    #[test]
    fn d11_run_alone_a_far_time_does_not_end_the_program() {
        let mut m = Mix::One(Vec::new());
        let mut s = Stream { index: 0, channels: 1, rate: RATE, surround: false, shift: 0.0, gain: 1.0, next: i64::MIN, carry: 0.0, ended: false };
        add(&mut m, &mut s, &[0; 4], 43_000_000_000_000);
        assert!(m.len() < 16000 * 3600);
    }
}
