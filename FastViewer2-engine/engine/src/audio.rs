// Sound: what a file's sound tracks are (Medal: ready mix, game, microphone), decoding and mixing the chosen ones
// by time, another speed (same pitch or not), a limiter, and the AAC encoder. Everything in 48 kHz stereo floats.
// Nothing here opens a sound device.
use crate::mp4::Movie;
use crate::stretch::{Limiter, Resample, Stretch};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use windows::{
    Win32::{
        Media::MediaFoundation::*,
        System::Com::{StructuredStorage::PROPVARIANT, *},
    },
    core::*,
};

pub const RATE: u32 = 48000;

/// What a file's sound tracks are, in the file's own order.
#[derive(Clone, Debug, Default)]
pub struct SoundInfo {
    /// How many sound tracks.
    pub tracks: usize,
    /// The track that already holds the others mixed together (Medal: the first).
    pub mix: Option<usize>,
    /// The tracks that make up the sound (all of them, or all but the ready mix).
    pub sources: Vec<usize>,
    /// "Game", "Mic" (Medal's order when the first track is the mix), else "Track n".
    pub names: Vec<String>,
    /// How loud each source is inside the ready mix (Medal: 1.0 and 0.25); empty without a mix.
    pub mix_gains: Vec<f64>,
    /// Media Foundation's stream number of each track.
    pub streams: Vec<u32>,
    /// Seconds to take off Media Foundation's time stamps of each track.
    pub shifts: Vec<f64>,
    /// Where each track's real sound ends (seconds; f64::MAX = unknown).
    pub ends: Vec<f64>,
    pub how: String,
}

static CACHE: Mutex<Option<HashMap<(PathBuf, u64, u64), SoundInfo>>> = Mutex::new(None);

fn key(p: &Path) -> (PathBuf, u64, u64) {
    let m = std::fs::metadata(p).ok();
    let size = m.as_ref().map(|m| m.len()).unwrap_or(0);
    let t = m.and_then(|m| m.modified().ok()).and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_millis() as u64).unwrap_or(0);
    (p.to_path_buf(), size, t)
}

fn open_reader(path: &Path) -> Result<IMFSourceReader> {
    unsafe {
        let mut attrs = None;
        MFCreateAttributes(&mut attrs, 1)?;
        MFCreateSourceReaderFromURL(&HSTRING::from(path.as_os_str()), attrs.as_ref())
    }
}

fn sound_streams(r: &IMFSourceReader) -> Vec<u32> {
    let mut out = Vec::new();
    unsafe {
        for i in 0..64u32 {
            let Ok(t) = r.GetNativeMediaType(i, 0) else { break };
            if t.GetGUID(&MF_MT_MAJOR_TYPE).ok() == Some(MFMediaType_Audio) {
                out.push(i);
            }
        }
    }
    out
}

/// For each of Media Foundation's sound streams: its place among the file's sound tracks. Windows 10's MP4 source
/// hands the tracks out in an order of its own and its stream numbers say nothing, so each stream's first packets
/// (undecoded) are matched by size with the file's own tables. None: it can't be told (then Windows' order is taken).
fn file_order(path: &Path, streams: &[u32], movie: &Movie) -> Option<Vec<usize>> {
    let tracks = movie.sounds();
    if tracks.len() != streams.len() {
        return None;
    }
    if tracks.len() == 1 {
        return Some(vec![0]);
    }
    let mut sizes: Vec<Vec<u32>> = Vec::new();
    unsafe {
        let r = open_reader(path).ok()?;
        for &i in streams {
            r.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false).ok()?;
            r.SetStreamSelection(i, true).ok()?;
            let pv = PROPVARIANT::from(0i64);
            let _ = r.SetCurrentPosition(&GUID::zeroed(), &pv);
            let mut v = Vec::new();
            for _ in 0..32 {
                let mut flags = 0u32;
                let mut s = None;
                if r.ReadSample(i, 0, None, Some(&mut flags), None, Some(&mut s)).is_err() || flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                    break;
                }
                if let Some(s) = s {
                    v.push(s.GetTotalLength().unwrap_or(0));
                }
            }
            sizes.push(v);
        }
    }
    let mut taken = vec![false; tracks.len()];
    let mut out = vec![usize::MAX; streams.len()];
    for (k, sv) in sizes.iter().enumerate() {
        let mut best = (0usize, usize::MAX);
        for (j, t) in tracks.iter().enumerate() {
            if taken[j] {
                continue;
            }
            let m = sv.iter().zip(t.samples.iter()).filter(|(a, b)| **a == b.size).count();
            if m > best.0 {
                best = (m, j);
            }
        }
        if best.1 == usize::MAX || best.0 < sv.len().min(8) / 2 {
            return None;
        }
        taken[best.1] = true;
        out[k] = best.1;
    }
    Some(out)
}

/// Windows can decode every sound track it lists.
pub fn all_decode(path: &Path, info: &SoundInfo) -> bool {
    let Ok(r) = open_reader(path) else { return true };
    info.streams.iter().all(|&i| unsafe {
        let _ = r.SetStreamSelection(i, true);
        let float = || -> Result<IMFMediaType> {
            let mt = MFCreateMediaType()?;
            mt.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
            mt.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_Float)?;
            Ok(mt)
        };
        float().and_then(|mt| r.SetCurrentMediaType(i, None, &mt)).is_ok()
    })
}

/// What the file's sound tracks are (found by listening the first time: 0.1-0.3 s; then remembered for the process).
pub fn sound_info(path: &Path, movie: Option<&Movie>) -> SoundInfo {
    let k = key(path);
    if let Some(l) = CACHE.lock().unwrap().as_ref().and_then(|m| m.get(&k).cloned()) {
        return l;
    }
    let mut info = SoundInfo::default();
    let Ok(r) = open_reader(path) else { return info };
    let streams = sound_streams(&r);
    drop(r);
    info.tracks = streams.len();
    // the file's order
    let order = movie.and_then(|m| file_order(path, &streams, m));
    let mut by_track = streams.clone();
    if let Some(o) = &order {
        for (k, &place) in o.iter().enumerate() {
            by_track[place] = streams[k];
        }
    } else if streams.len() > 1 && movie.is_some() {
        info.how += "Windows' order; ";
    }
    info.streams = by_track;
    let sounds = movie.map(|m| m.sounds()).unwrap_or_default();
    let known = sounds.len() == info.tracks;
    info.shifts = (0..info.tracks).map(|i| if known { sounds[i].mf_shift() } else { 0.0 }).collect();
    info.ends = (0..info.tracks).map(|i| if known { sounds[i].span() } else { f64::MAX }).collect();
    info.sources = (0..info.tracks).collect();
    if info.tracks >= 2 {
        match listen(path, &info.streams, &info.shifts, 12.0) {
            Some(heard) => {
                // the file's order known: only its first track can be the ready mix; else any of them
                let tries = if order.is_some() || movie.is_none() { 1 } else { heard.len() };
                for c in 0..tries {
                    let (left, gains) = mix_fit(&heard, c);
                    info.how += &format!("track {} as the mix leaves {}; ", c + 1, if left < 0.0 { "?".into() } else { format!("{:.1}%", left * 100.0) });
                    if left >= 0.0 && left < 0.06 && info.mix.is_none() {
                        info.mix = Some(c);
                        info.mix_gains = gains;
                    }
                }
            }
            None => info.how += "couldn't listen",
        }
    }
    if let Some(m) = info.mix {
        info.sources.retain(|x| *x != m);
        // (silent tracks added nothing to the fit: they count as 0 in the mix)
        if info.mix_gains.len() != info.sources.len() {
            info.mix_gains = vec![1.0; info.sources.len()];
        }
    }
    info.names = info.sources.iter().enumerate().map(|(k, s)| if info.mix == Some(0) && k == 0 { "Game".to_string() } else if info.mix == Some(0) && k == 1 { "Mic".to_string() } else { format!("Track {}", s + 1) }).collect();
    CACHE.lock().unwrap().get_or_insert_with(HashMap::new).insert(k, info.clone());
    info
}

/// The first `secs` of each stream at 8 kHz mono (16 kHz asked of Windows, halved).
fn listen(path: &Path, streams: &[u32], shifts: &[f64], secs: f64) -> Option<Vec<Vec<f32>>> {
    const ASKED: u32 = 16000;
    let want = (8000.0 * secs) as usize;
    unsafe {
        let r = open_reader(path).ok()?;
        r.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false).ok()?;
        for &i in streams {
            r.SetStreamSelection(i, true).ok()?;
            let mt = MFCreateMediaType().ok()?;
            mt.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio).ok()?;
            mt.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_PCM).ok()?;
            mt.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16).ok()?;
            mt.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 1).ok()?;
            mt.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, ASKED).ok()?;
            mt.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, 2).ok()?;
            mt.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, ASKED * 2).ok()?;
            r.SetCurrentMediaType(i, None, &mt).ok()?;
        }
        let mut heard = vec![vec![0f32; want]; streams.len()];
        let mut full = vec![false; streams.len()];
        let mut next = vec![i64::MIN; streams.len()];
        let mut guard = 0;
        while full.iter().any(|f| !f) && guard < 40000 {
            guard += 1;
            let mut idx = 0u32;
            let mut flags = 0u32;
            let mut time = 0i64;
            let mut s = None;
            r.ReadSample(MF_SOURCE_READER_ANY_STREAM.0 as u32, 0, Some(&mut idx), Some(&mut flags), Some(&mut time), Some(&mut s)).ok()?;
            if flags & MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED.0 as u32 != 0 {
                return None; // the sound turned out different from its header: no comparing
            }
            let Some(k) = streams.iter().position(|&x| x == idx) else { continue };
            if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                full[k] = true;
            }
            let Some(s) = s else { continue };
            if full[k] {
                continue;
            }
            let Ok(b) = s.ConvertToContiguousBuffer() else { continue };
            let mut p = std::ptr::null_mut();
            let mut len = 0u32;
            if b.Lock(&mut p, None, Some(&mut len)).is_err() {
                continue;
            }
            let data = std::slice::from_raw_parts(p as *const i16, len as usize / 2);
            let mut at = ((time as f64 / 1e7 - shifts[k]) * ASKED as f64).round() as i64;
            if next[k] != i64::MIN && (next[k] - at).abs() < ASKED as i64 / 20 {
                at = next[k];
            }
            next[k] = at + data.len() as i64;
            for (f, v) in data.iter().enumerate() {
                let a = at + f as i64;
                if a < 0 {
                    continue;
                }
                let to = (a / 2) as usize;
                if to >= want {
                    full[k] = true;
                    break;
                }
                heard[k][to] += *v as f32 / 2.0;
            }
            let _ = b.Unlock();
        }
        Some(heard)
    }
}

/// How much of track `mix` is left (0..1 of its energy) after taking away the best blend of the others, each moved
/// up to 25 ms to line up, and how loud each other track is in it. -1 when the track is silent here.
fn mix_fit(heard: &[Vec<f32>], mix: usize) -> (f64, Vec<f64>) {
    const REACH: i64 = 200;
    const EDGE: usize = 512;
    let n = heard[mix].len();
    if n < 4 * EDGE {
        return (-1.0, Vec::new());
    }
    let target = &heard[mix];
    let energy: f64 = target[EDGE..n - EDGE].iter().map(|x| (*x as f64).powi(2)).sum();
    if energy / ((n - 2 * EDGE) as f64) < 400.0 {
        return (-1.0, Vec::new());
    }
    let mut others = Vec::new();
    let mut which = Vec::new();
    let mut lags = Vec::new();
    let mut common = 0i64;
    let mut strongest = 0.0f64;
    for (k, other) in heard.iter().enumerate() {
        if k == mix {
            continue;
        }
        let own: f64 = (EDGE..n - EDGE).step_by(2).map(|i| (other[i] as f64).powi(2)).sum();
        if own / (((n - 2 * EDGE) / 2) as f64) < 16.0 {
            continue;
        }
        let (mut best, mut best_sum) = (0i64, 0.0f64);
        for lag in -REACH..=REACH {
            let mut s = 0.0f64;
            let mut i = EDGE;
            while i < n - EDGE {
                s += target[i] as f64 * other[(i as i64 + lag) as usize] as f64;
                i += 3;
            }
            if s.abs() > best_sum.abs() {
                best_sum = s;
                best = lag;
            }
        }
        let m = best_sum.abs() / (own * energy / 2.0).sqrt().max(1e-9);
        if m > strongest {
            strongest = m;
            common = best;
        }
        others.push(other);
        which.push(k);
        lags.push(best);
    }
    let count = heard.len() - 1;
    if others.is_empty() {
        return (1.0, Vec::new());
    }
    let all_common = vec![common; others.len()];
    let a = left_after(target, &others, &lags, energy, EDGE);
    let b = left_after(target, &others, &all_common, energy, EDGE);
    // a mix is the others ADDED (game = mix - 0.25 x mic fits as well as the mix does, but with a minus)
    let ok = |x: &(f64, Vec<f64>)| if x.1.iter().cloned().fold(f64::MAX, f64::min) > -0.05 { x.0 } else { 1.0 };
    let pick = if ok(&a) <= ok(&b) { a } else { b };
    let left = ok(&pick);
    // gains in the order of the other tracks (silent ones 0)
    let mut gains = vec![0.0; count];
    for (j, &k) in which.iter().enumerate() {
        gains[if k > mix { k - 1 } else { k }] = pick.1[j];
    }
    (left, gains)
}

fn left_after(target: &[f32], others: &[&Vec<f32>], lags: &[i64], energy: f64, edge: usize) -> (f64, Vec<f64>) {
    let m = others.len();
    let n = target.len();
    let at = |p: usize, i: usize| others[p][(i as i64 + lags[p]) as usize] as f64;
    let mut a = vec![vec![0f64; m]; m];
    let mut b = vec![0f64; m];
    for p in 0..m {
        for q in p..m {
            let s: f64 = (edge..n - edge).map(|i| at(p, i) * at(q, i)).sum();
            a[p][q] = s;
            a[q][p] = s;
        }
        b[p] = (edge..n - edge).map(|i| at(p, i) * target[i] as f64).sum();
    }
    let (mut a2, mut b2) = (a.clone(), b.clone());
    for p in 0..m {
        let piv = if a2[p][p].abs() < 1e-6 { 1e-6 } else { a2[p][p] };
        for q in p + 1..m {
            let r = a2[q][p] / piv;
            for j in p..m {
                a2[q][j] -= r * a2[p][j];
            }
            b2[q] -= r * b2[p];
        }
    }
    let mut c = vec![0f64; m];
    for p in (0..m).rev() {
        let mut s = b2[p];
        for j in p + 1..m {
            s -= a2[p][j] * c[j];
        }
        c[p] = s / if a2[p][p].abs() < 1e-6 { 1e-6 } else { a2[p][p] };
    }
    let explained: f64 = (0..m).map(|p| c[p] * b[p]).sum();
    (((energy - explained) / energy).clamp(0.0, 1.0), c)
}

/// One track that goes into the sound, and how loud.
#[derive(Clone, Copy, Debug)]
pub struct Pick {
    /// Place among the file's sound tracks.
    pub track: usize,
    pub gain: f32,
}

struct MixTrack {
    gain: f32,
    next: i64,
    started: bool,
    ended: bool,
    /// Nothing of this track from this frame on (its real end: the encoder's padding is cut).
    cut: i64,
    channels: usize,
    hz: u32,
    float: bool,
    bits: u32,
}

/// Decodes the picked tracks from `t0` to `t1` (true times, seconds) and hands out the mix in order, 48 kHz stereo
/// floats, starting exactly at `t0`. Every track sits at its own time (Medal's editor shifts tracks against each
/// other). Returns the frames handed out.
pub fn mix_range(path: &Path, info: &SoundInfo, picks: &[Pick], t0: f64, t1: f64, cancel: &AtomicBool, out: &mut dyn FnMut(&[f32]) -> std::result::Result<(), String>) -> std::result::Result<u64, String> {
    let io = |e: Error, what: &str| format!("{what} [0x{:08X} {}]", e.code().0 as u32, e.message());
    let total = ((t1 - t0) * RATE as f64).round().max(0.0) as i64;
    if picks.is_empty() || total == 0 {
        return Ok(0);
    }
    unsafe {
        let r = open_reader(path).map_err(|e| crate::mf::plain_open(&e, "The sound can't be read"))?;
        r.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false).map_err(|e| io(e, "The sound can't be read"))?;
        let mut tracks: Vec<MixTrack> = Vec::new();
        let mut slot_of: HashMap<u32, usize> = HashMap::new();
        let mut min_shift = f64::MAX;
        for p in picks {
            let Some(&stream) = info.streams.get(p.track) else { continue };
            if r.SetStreamSelection(stream, true).is_err() {
                continue;
            }
            let mt = MFCreateMediaType().map_err(|e| io(e, "The sound can't be read"))?;
            let set = (|| -> Result<()> {
                mt.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
                mt.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_Float)?;
                mt.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 2)?;
                mt.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, RATE)?;
                mt.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 32)?;
                mt.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, 8)?;
                mt.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, RATE * 8)?;
                r.SetCurrentMediaType(stream, None, &mt)
            })();
            if let Err(e) = set {
                return Err(format!("Windows can't decode this file's sound (track {}) [0x{:08X} {}]", p.track + 1, e.code().0 as u32, e.message()));
            }
            let end = info.ends.get(p.track).copied().unwrap_or(f64::MAX);
            let cut = if end == f64::MAX { i64::MAX } else { ((end - t0) * RATE as f64).round() as i64 };
            slot_of.insert(stream, tracks.len());
            tracks.push(MixTrack { gain: p.gain, next: 0, started: false, ended: false, cut, channels: 2, hz: RATE, float: true, bits: 32 });
            min_shift = min_shift.min(info.shifts.get(p.track).copied().unwrap_or(0.0));
        }
        if tracks.is_empty() {
            return Ok(0);
        }
        let shift_of: HashMap<u32, f64> = picks.iter().filter_map(|p| info.streams.get(p.track).map(|s| (*s, info.shifts.get(p.track).copied().unwrap_or(0.0)))).collect();
        if t0 > 0.05 {
            // a little early: the decoder has settled by the time the part starts
            let pv = PROPVARIANT::from(((t0 + min_shift - 0.15).max(0.0) * 1e7) as i64);
            r.SetCurrentPosition(&GUID::zeroed(), &pv).map_err(|e| io(e, "Jumping to the start of the part failed"))?;
        }
        let mut sum: Vec<f32> = vec![0.0; RATE as usize * 2];
        let mut start = 0i64; // frames handed out so far
        let mut frames = 0i64; // frames in `sum`
        let mut conv: Vec<f32> = Vec::new();
        let mut handed = 0u64;
        loop {
            if cancel.load(Ordering::Relaxed) {
                return Err(crate::CANCELLED.into());
            }
            let all_done = tracks.iter().all(|t| t.ended);
            // hand out what every track has reached
            let mut ready = frames;
            if !all_done {
                for t in &tracks {
                    if !t.ended {
                        ready = ready.min(if t.started { (t.next - start).max(0) } else { 0 });
                    }
                }
                ready = ready.max(frames - RATE as i64 * 20); // a track that stays quiet for 20 s doesn't hold up the rest
            }
            let ready = ready.min(total - start).max(0);
            if ready >= 4096 || (all_done && ready > 0) {
                let n = ready as usize;
                out(&sum[..n * 2])?;
                handed += n as u64;
                sum.copy_within(n * 2..frames as usize * 2, 0);
                let keep = (frames as usize - n) * 2;
                sum[keep..frames as usize * 2].iter_mut().for_each(|x| *x = 0.0);
                start += ready;
                frames -= ready;
            }
            if all_done || start >= total {
                break;
            }
            let mut idx = 0u32;
            let mut flags = 0u32;
            let mut time = 0i64;
            let mut s = None;
            r.ReadSample(MF_SOURCE_READER_ANY_STREAM.0 as u32, 0, Some(&mut idx), Some(&mut flags), Some(&mut time), Some(&mut s)).map_err(|e| io(e, "The sound couldn't be read. The file may be damaged"))?;
            if flags & MF_SOURCE_READERF_ERROR.0 as u32 != 0 {
                return Err("The sound couldn't be read. The file may be damaged".into());
            }
            let Some(&k) = slot_of.get(&idx) else {
                if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 && slot_of.is_empty() {
                    break;
                }
                continue;
            };
            if flags & MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED.0 as u32 != 0 {
                // the decoder found out more once it started (some AAC has twice the samples its header says)
                if let Ok(now) = r.GetCurrentMediaType(idx) {
                    let t = &mut tracks[k];
                    t.channels = now.GetUINT32(&MF_MT_AUDIO_NUM_CHANNELS).unwrap_or(2).max(1) as usize;
                    t.hz = now.GetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND).unwrap_or(RATE).max(4000);
                    t.float = now.GetGUID(&MF_MT_SUBTYPE).ok() == Some(MFAudioFormat_Float);
                    t.bits = now.GetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE).unwrap_or(if t.float { 32 } else { 16 });
                }
            }
            if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                tracks[k].ended = true;
            }
            let Some(s) = s else { continue };
            let Ok(b) = s.ConvertToContiguousBuffer() else { continue };
            let mut p = std::ptr::null_mut();
            let mut len = 0u32;
            if b.Lock(&mut p, None, Some(&mut len)).is_err() {
                continue;
            }
            let t = &mut tracks[k];
            // to stereo floats at 48 kHz
            let data: &[f32] = if t.float && t.channels == 2 && t.hz == RATE {
                std::slice::from_raw_parts(p as *const f32, len as usize / 4)
            } else {
                conv.clear();
                let ch = t.channels;
                let get = |f: usize, c: usize| -> f32 {
                    let c = c.min(ch - 1);
                    if t.float {
                        *(p as *const f32).add(f * ch + c)
                    } else if t.bits == 16 {
                        *(p as *const i16).add(f * ch + c) as f32 / 32768.0
                    } else {
                        0.0
                    }
                };
                let in_frames = len as usize / (ch * (t.bits as usize / 8).max(1));
                let out_frames = (in_frames as u64 * RATE as u64 / t.hz as u64) as usize;
                for f in 0..out_frames {
                    let x = f as f64 * t.hz as f64 / RATE as f64;
                    let i = (x.floor() as usize).min(in_frames.saturating_sub(1));
                    let j = (i + 1).min(in_frames.saturating_sub(1));
                    let w = (x - i as f64) as f32;
                    conv.push(get(i, 0) * (1.0 - w) + get(j, 0) * w);
                    conv.push(get(i, 1) * (1.0 - w) + get(j, 1) * w);
                }
                &conv
            };
            let n = (data.len() / 2) as i64;
            let shift = shift_of.get(&idx).copied().unwrap_or(0.0);
            let mut at = ((time as f64 / 1e7 - shift - t0) * RATE as f64).round() as i64;
            // buffers follow each other exactly; only a real gap or jump (over 50 ms) moves the writing place
            if t.started && (t.next - at).abs() < RATE as i64 / 20 {
                at = t.next;
            }
            t.next = at + n;
            t.started = true;
            if at >= total || at >= t.cut {
                t.ended = true;
            }
            let lo = (start - at).max(0); // already handed out, or before the part
            let hi = n.min(t.cut.saturating_sub(at)).min(total - at);
            if hi > lo {
                let need = (at + hi - start) as usize;
                if need * 2 > sum.len() {
                    sum.resize((need * 2).max(sum.len() * 2), 0.0);
                }
                let g = t.gain;
                let base = ((at + lo - start) * 2) as usize;
                let src = &data[(lo * 2) as usize..(hi * 2) as usize];
                for (o, v) in sum[base..base + src.len()].iter_mut().zip(src) {
                    *o += *v * g;
                }
                frames = frames.max(need as i64);
            }
            let _ = b.Unlock();
        }
        Ok(handed)
    }
}

/// The AAC encoder (Windows' own, AAC-LC): 48 kHz stereo in, raw AAC packets of 1024 frames out.
pub struct AacEnc {
    mft: IMFTransform,
    /// AudioSpecificConfig (for the track's description).
    pub config: Vec<u8>,
    pub bitrate: u32,
    pub packets: Vec<Vec<u8>>,
    pending: Vec<i16>,
    fed: u64,
    out_size: u32,
    provides: bool,
}
unsafe impl Send for AacEnc {}

const CLSID_AAC_ENCODER: GUID = GUID::from_u128(0x93AF0C51_2275_45d2_A35B_F2BA21CAED00);
/// Frames of silence put in front of every newly encoded track (one AAC packet), skipped by its edit list.
pub const AAC_DELAY: u32 = 1024;

impl AacEnc {
    /// `bitrate`: 96000, 128000, 160000 or 192000.
    pub fn new(bitrate: u32) -> std::result::Result<AacEnc, String> {
        let bitrate = [96000u32, 128000, 160000, 192000].into_iter().min_by_key(|b| (*b as i64 - bitrate as i64).abs()).unwrap();
        let made: Result<AacEnc> = (|| unsafe {
            let mft: IMFTransform = CoCreateInstance(&CLSID_AAC_ENCODER, None, CLSCTX_INPROC_SERVER)?;
            let o = MFCreateMediaType()?;
            o.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
            o.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_AAC)?;
            o.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
            o.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, RATE)?;
            o.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 2)?;
            o.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, bitrate / 8)?;
            o.SetUINT32(&MF_MT_AAC_PAYLOAD_TYPE, 0)?;
            o.SetUINT32(&MF_MT_AAC_AUDIO_PROFILE_LEVEL_INDICATION, 0x29)?;
            let i = MFCreateMediaType()?;
            i.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
            i.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_PCM)?;
            i.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
            i.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, RATE)?;
            i.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 2)?;
            i.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, 4)?;
            i.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, RATE * 4)?;
            // (this encoder wants its input type first)
            mft.SetInputType(0, &i, 0)?;
            mft.SetOutputType(0, &o, 0)?;
            let cur = mft.GetOutputCurrentType(0)?;
            let n = cur.GetBlobSize(&MF_MT_USER_DATA).unwrap_or(0) as usize;
            let mut blob = vec![0u8; n];
            if n > 0 {
                cur.GetBlob(&MF_MT_USER_DATA, &mut blob, None)?;
            }
            // 12 bytes of HEAACWAVEINFO's tail, then the AudioSpecificConfig
            let config = if blob.len() > 12 { blob[12..].to_vec() } else { vec![0x11, 0x90] }; // AAC-LC, 48 kHz, stereo
            let info = mft.GetOutputStreamInfo(0)?;
            let provides = info.dwFlags & (MFT_OUTPUT_STREAM_PROVIDES_SAMPLES.0 as u32 | MFT_OUTPUT_STREAM_CAN_PROVIDE_SAMPLES.0 as u32) != 0;
            let _ = mft.ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0);
            let _ = mft.ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0);
            Ok(AacEnc { mft, config, bitrate, packets: Vec::new(), pending: Vec::new(), fed: 0, out_size: info.cbSize.max(8192), provides })
        })();
        made.map_err(|e| format!("Windows' AAC sound encoder couldn't start [0x{:08X} {}]", e.code().0 as u32, e.message()))
    }

    /// Stereo floats (already limited to -1..1).
    pub fn push(&mut self, frames: &[f32]) -> std::result::Result<(), String> {
        self.pending.extend(frames.iter().map(|v| (v.clamp(-1.0, 1.0) * 32767.0).round() as i16));
        // whole pieces of 1024 frames at a time
        while self.pending.len() >= 1024 * 2 * 8 {
            let rest = self.pending.split_off(1024 * 2 * 8);
            let piece = std::mem::replace(&mut self.pending, rest);
            self.feed(&piece)?;
        }
        Ok(())
    }

    fn feed(&mut self, pcm: &[i16]) -> std::result::Result<(), String> {
        let e = |e: Error| format!("Encoding the sound failed [0x{:08X} {}]", e.code().0 as u32, e.message());
        unsafe {
            let bytes = pcm.len() * 2;
            let buf = MFCreateMemoryBuffer(bytes as u32).map_err(e)?;
            let mut p = std::ptr::null_mut();
            buf.Lock(&mut p, None, None).map_err(e)?;
            std::ptr::copy_nonoverlapping(pcm.as_ptr() as *const u8, p, bytes);
            buf.Unlock().map_err(e)?;
            buf.SetCurrentLength(bytes as u32).map_err(e)?;
            let s = MFCreateSample().map_err(e)?;
            s.AddBuffer(&buf).map_err(e)?;
            s.SetSampleTime((self.fed as i128 * 10_000_000 / RATE as i128) as i64).map_err(e)?;
            s.SetSampleDuration(((pcm.len() / 2) as i64) * 10_000_000 / RATE as i64).map_err(e)?;
            self.fed += (pcm.len() / 2) as u64;
            self.mft.ProcessInput(0, &s, 0).map_err(e)?;
            self.drain_out()
        }
    }

    fn drain_out(&mut self) -> std::result::Result<(), String> {
        unsafe {
            loop {
                let mut ob = MFT_OUTPUT_DATA_BUFFER::default();
                if !self.provides {
                    let buf = MFCreateMemoryBuffer(self.out_size).map_err(|e| e.message())?;
                    let s = MFCreateSample().map_err(|e| e.message())?;
                    s.AddBuffer(&buf).map_err(|e| e.message())?;
                    ob.pSample = std::mem::ManuallyDrop::new(Some(s));
                }
                let mut status = 0u32;
                let mut arr = [ob];
                let r = self.mft.ProcessOutput(0, &mut arr, &mut status);
                let [mut ob] = arr;
                let sample = std::mem::ManuallyDrop::take(&mut ob.pSample);
                let _ = std::mem::ManuallyDrop::take(&mut ob.pEvents);
                match r {
                    Ok(()) => {
                        if let Some(s) = sample {
                            if let Ok(b) = s.ConvertToContiguousBuffer() {
                                let mut p = std::ptr::null_mut();
                                let mut len = 0u32;
                                if b.Lock(&mut p, None, Some(&mut len)).is_ok() {
                                    if len > 0 {
                                        self.packets.push(std::slice::from_raw_parts(p, len as usize).to_vec());
                                    }
                                    let _ = b.Unlock();
                                }
                            }
                        }
                    }
                    Err(e) if e.code() == MF_E_TRANSFORM_NEED_MORE_INPUT => return Ok(()),
                    Err(e) => return Err(format!("Encoding the sound failed [0x{:08X} {}]", e.code().0 as u32, e.message())),
                }
            }
        }
    }

    /// The last packets. Returns the frames of sound that were put in.
    pub fn finish(&mut self) -> std::result::Result<u64, String> {
        // whole packets: the last one filled up with silence (the track's length says where the sound ends)
        let mut rest = std::mem::take(&mut self.pending);
        let real = self.fed + (rest.len() / 2) as u64;
        while rest.len() % (1024 * 2) != 0 {
            rest.push(0);
        }
        // and the encoder's own delay flushed out with two more packets of silence
        rest.extend(std::iter::repeat(0i16).take(1024 * 2 * 2));
        self.feed(&rest)?;
        unsafe {
            let _ = self.mft.ProcessMessage(MFT_MESSAGE_NOTIFY_END_OF_STREAM, 0);
            let _ = self.mft.ProcessMessage(MFT_MESSAGE_COMMAND_DRAIN, 0);
        }
        self.drain_out()?;
        Ok(real)
    }
}

/// The steps between the mix and the encoder: another speed, the limiter.
pub struct Chain {
    stretch: Option<Stretch>,
    resample: Option<Resample>,
    limiter: Option<Limiter>,
    skip: usize,
    scratch: Vec<f32>,
    pub out_frames: u64,
}

impl Chain {
    /// `speed` 1 = as it is. `keep_pitch`: the same pitch at another speed (else it moves with the speed, like a
    /// tape). `limit`: the sum may go over full scale (several tracks, a gain over 1).
    pub fn new(speed: f64, keep_pitch: bool, limit: bool) -> Chain {
        let sped = (speed - 1.0).abs() > 0.001;
        let mut c = Chain { stretch: None, resample: None, limiter: None, skip: 0, scratch: Vec::new(), out_frames: 0 };
        if sped && keep_pitch {
            let mut s = Stretch::new();
            s.speed = speed;
            c.stretch = Some(s);
        } else if sped {
            let mut r = Resample::new();
            r.speed = speed;
            c.resample = Some(r);
        }
        if limit {
            c.limiter = Some(Limiter::new());
            c.skip = crate::stretch::DELAY; // the limiter looks ahead: its first frames are that much older sound
        }
        c
    }

    fn after_speed(&mut self, sink: &mut dyn FnMut(&[f32]) -> std::result::Result<(), String>) -> std::result::Result<(), String> {
        if self.scratch.is_empty() {
            return Ok(());
        }
        if let Some(l) = self.limiter.as_mut() {
            l.process(&mut self.scratch);
        }
        let drop = self.skip.min(self.scratch.len() / 2);
        self.skip -= drop;
        let rest = &self.scratch[drop * 2..];
        self.out_frames += (rest.len() / 2) as u64;
        let r = if rest.is_empty() { Ok(()) } else { sink(rest) };
        self.scratch.clear();
        r
    }

    pub fn push(&mut self, frames: &[f32], sink: &mut dyn FnMut(&[f32]) -> std::result::Result<(), String>) -> std::result::Result<(), String> {
        if let Some(s) = self.stretch.as_mut() {
            s.push(frames);
            s.pull(&mut self.scratch, usize::MAX / 4);
        } else if let Some(r) = self.resample.as_mut() {
            r.push(frames);
            r.pull(&mut self.scratch, usize::MAX / 4);
        } else {
            self.scratch.extend_from_slice(frames);
        }
        self.after_speed(sink)
    }

    /// The end: what the stretcher and the limiter still hold. `want_frames`: how long the sound should be (0 = as
    /// it comes).
    pub fn finish(&mut self, want_frames: u64, sink: &mut dyn FnMut(&[f32]) -> std::result::Result<(), String>) -> std::result::Result<(), String> {
        // silence pushes the last real sound out of the stretcher (it needs a window and its search room) and limiter
        let pad = vec![0f32; 2 * 4096];
        if self.stretch.is_some() || self.resample.is_some() {
            if let Some(s) = self.stretch.as_mut() {
                s.push(&pad);
                s.pull(&mut self.scratch, usize::MAX / 4);
            } else if let Some(r) = self.resample.as_mut() {
                r.push(&pad[..8]);
                r.pull(&mut self.scratch, usize::MAX / 4);
            }
        }
        if self.limiter.is_some() {
            self.scratch.extend_from_slice(&pad[..crate::stretch::DELAY * 2 + 2]);
        }
        if want_frames > 0 {
            // exactly as long as asked (the padding above is silence, never sound)
            let have = self.out_frames as i64 + (self.scratch.len() / 2) as i64 - self.skip as i64;
            if have > want_frames as i64 {
                let cut = (have - want_frames as i64) as usize;
                let keep = (self.scratch.len() / 2).saturating_sub(cut);
                self.scratch.truncate(keep * 2);
            }
        }
        self.after_speed(sink)
    }
}

/// An mp4a sample entry (AAC-LC in an esds box) for a newly encoded track.
pub fn aac_entry(config: &[u8], bitrate: u32, channels: u16, rate: u32) -> Vec<u8> {
    fn desc(tag: u8, body: &[u8]) -> Vec<u8> {
        let mut o = vec![tag];
        // the long form of the length (four bytes), as every muxer writes it
        let n = body.len() as u32;
        o.extend_from_slice(&[0x80 | ((n >> 21) & 0x7F) as u8, 0x80 | ((n >> 14) & 0x7F) as u8, 0x80 | ((n >> 7) & 0x7F) as u8, (n & 0x7F) as u8]);
        o.extend_from_slice(body);
        o
    }
    let dsi = desc(5, config);
    let mut dcd = vec![0x40, 0x15, 0, 0, 0]; // AAC, audio stream, buffer size
    dcd.extend_from_slice(&(bitrate * 3 / 2).to_be_bytes());
    dcd.extend_from_slice(&bitrate.to_be_bytes());
    dcd.extend_from_slice(&dsi);
    let dcd = desc(4, &dcd);
    let sl = desc(6, &[2]);
    let mut es = vec![0, 0, 0]; // ES id, flags
    es.extend_from_slice(&dcd);
    es.extend_from_slice(&sl);
    let es = desc(3, &es);
    let mut esds = Vec::new();
    esds.extend_from_slice(&((12 + es.len()) as u32).to_be_bytes());
    esds.extend_from_slice(b"esds");
    esds.extend_from_slice(&[0, 0, 0, 0]);
    esds.extend_from_slice(&es);
    let mut e = Vec::new();
    e.extend_from_slice(&((36 + esds.len()) as u32).to_be_bytes());
    e.extend_from_slice(b"mp4a");
    e.extend_from_slice(&[0, 0, 0, 0, 0, 0, 0, 1]); // reserved, data reference 1
    e.extend_from_slice(&[0; 8]);
    e.extend_from_slice(&channels.to_be_bytes());
    e.extend_from_slice(&16u16.to_be_bytes());
    e.extend_from_slice(&[0; 4]);
    e.extend_from_slice(&(rate << 16).to_be_bytes());
    e.extend_from_slice(&esds);
    e
}

// ======================== Tests from the second code review (27 Dec 2026) ========================
// Overflow checks off (build.sh's "quick" profile inherits release): zeros at the start. With them on: a panic.
#[cfg(test)]
mod s10_o2 {
    use super::*;
    #[test]
    fn o2_a_part_starts_with_sound() {
        crate::mf::startup().unwrap();
        let d = std::env::temp_dir().join("fv-review2");
        std::fs::create_dir_all(&d).unwrap();
        let p = d.join(format!("o2-{}.wav", std::process::id()));
        let n = 48000u32 * 3;
        let mut b = Vec::new();
        b.extend_from_slice(b"RIFF");
        b.extend_from_slice(&(36 + n * 4).to_le_bytes());
        b.extend_from_slice(b"WAVEfmt ");
        b.extend_from_slice(&16u32.to_le_bytes());
        b.extend_from_slice(&1u16.to_le_bytes());
        b.extend_from_slice(&2u16.to_le_bytes());
        b.extend_from_slice(&48000u32.to_le_bytes());
        b.extend_from_slice(&192000u32.to_le_bytes());
        b.extend_from_slice(&4u16.to_le_bytes());
        b.extend_from_slice(&16u16.to_le_bytes());
        b.extend_from_slice(b"data");
        b.extend_from_slice(&(n * 4).to_le_bytes());
        for _ in 0..n * 2 {
            b.extend_from_slice(&8000i16.to_le_bytes());
        }
        std::fs::write(&p, &b).unwrap();
        let i = sound_info(&p, None);
        assert_eq!(i.tracks, 1);
        let mut worst = 0;
        for t0 in [0.0301, 1.0333, 1.0777, 1.2011] {
            let mut v: Vec<f32> = Vec::new();
            mix_range(&p, &i, &[Pick { track: 0, gain: 1.0 }], t0, t0 + 1.0, &AtomicBool::new(false), &mut |f| {
                v.extend_from_slice(f);
                Ok(())
            })
            .unwrap();
            assert!((v[60000] - 0.244).abs() < 0.01, "the middle is right: {}", v[60000]);
            let quiet = v.iter().take_while(|x| x.abs() < 0.2).count() / 2;
            println!("t0 {t0}: {quiet} silent frames at the start ({:.1} ms)", quiet as f64 / 48.0);
            worst = worst.max(quiet);
        }
        let _ = std::fs::remove_file(&p);
        assert!(worst < 10, "{worst} silent frames where the file has sound");
    }
}

