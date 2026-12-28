// COPY of FastViewer2-engine's audio.rs (its first part: what a file's sound tracks are), taken 30 Nov 2026 so this
// crate stands alone. Keep the two in step (phase 4c can make 2.0 use one of them).
// Nothing here opens a sound device.
use crate::mp4::Movie;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use windows::{
    Win32::{
        Media::MediaFoundation::*,
        System::Com::StructuredStorage::PROPVARIANT,
    },
    core::*,
};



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

pub fn open_reader(path: &Path) -> Result<IMFSourceReader> {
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

