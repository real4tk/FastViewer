// Which of a file's sound tracks are heard, and how loud (1.26's SoundLayout, phase 2).
// Medal clips carry a ready mix (game + 0.25 x mic), the game and the microphone; playing every track would double
// the game. Found by listening: the first seconds of every track at 8 kHz mono, then for each track a least-squares
// fit against the others (each moved up to 25 ms to line up); under 6% of its energy left = it is the others mixed.
// Then only that track is heard (it is exactly what the clip's maker heard). No mix: every track is heard, summed.
// Media Foundation's stream order does not follow the file on Windows 10, which doesn't matter here: every track is
// tried as the mix. Kept per file (path, size, date), in memory and in %LOCALAPPDATA%\FastViewer2\tracks.txt (1.x
// kept them in its tracks.txt; 1 Dec 2026: 2.0 repeated the 0.1-0.3 s of listening on every run). Tests keep
// nothing on disk unless --tracks <file>. The neighbours of the file on screen are learnt ahead (`learn_ahead`), so
// "Only game" / "Only mic" starts on the right track at once.
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use windows::Win32::Media::MediaFoundation::*;
use windows::core::*;

#[derive(Clone, Debug, Default)]
pub struct Layout {
    /// Media Foundation stream indexes of the sound tracks.
    pub streams: Vec<u32>,
    /// Index into `streams` of the track that is the others mixed.
    pub mix: Option<usize>,
    pub how: String,
    /// Streams Windows can't decode: never offered as a source (found while listening; not kept on disk).
    pub refused: Vec<u32>,
}

static CACHE: Mutex<Option<HashMap<(PathBuf, u64, u64), Layout>>> = Mutex::new(None);
/// The sources a listener can choose, per file (stream, name).
static SOURCES: Mutex<Option<HashMap<(PathBuf, u64, u64), Vec<(u32, String)>>>> = Mutex::new(None);
static LOADED: std::sync::Once = std::sync::Once::new();

fn store() -> Option<PathBuf> {
    if let Some(f) = crate::util::arg("--tracks") {
        return Some(PathBuf::from(f));
    }
    if crate::util::arg("--test").is_some() {
        return None;
    }
    std::env::var_os("LOCALAPPDATA").map(|d| PathBuf::from(d).join("FastViewer2").join("tracks.txt"))
}

/// Reads tracks.txt once: "2|streams|mix|sources|size|ms|path" lines (the last line of a file wins; 5000 kept).
fn load() {
    LOADED.call_once(|| {
        let Some(f) = store() else { return };
        let Ok(t) = std::fs::read_to_string(&f) else { return };
        let lines: Vec<&str> = t.lines().collect();
        let mut c = CACHE.lock().unwrap();
        let mut s = SOURCES.lock().unwrap();
        let (c, s) = (c.get_or_insert_with(HashMap::new), s.get_or_insert_with(HashMap::new));
        for l in &lines {
            let p: Vec<&str> = l.splitn(7, '|').collect();
            if p.len() != 7 || p[0] != "2" {
                continue;
            }
            let streams: Vec<u32> = p[1].split(',').filter_map(|x| x.parse().ok()).collect();
            let mix = p[2].parse::<usize>().ok();
            let src: Vec<(u32, String)> = p[3].split(';').filter_map(|x| x.split_once(':').and_then(|(a, b)| a.parse().ok().map(|a| (a, b.to_string())))).collect();
            let (Ok(size), Ok(ms)) = (p[4].parse::<u64>(), p[5].parse::<u64>()) else { continue };
            let k = (PathBuf::from(p[6]), size, ms);
            c.insert(k.clone(), Layout { streams, mix, how: "remembered".into(), refused: Vec::new() });
            s.insert(k, src);
        }
        if lines.len() > 5000 {
            let keep: String = lines[lines.len() - 5000..].iter().map(|l| format!("{l}\r\n")).collect();
            let _ = std::fs::write(&f, keep);
        }
    });
}

fn remember(k: &(PathBuf, u64, u64), l: &Layout, src: &[(u32, String)]) {
    let Some(f) = store() else { return };
    if let Some(d) = f.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    let streams: Vec<String> = l.streams.iter().map(|s| s.to_string()).collect();
    let names: Vec<String> = src.iter().map(|(s, n)| format!("{s}:{n}")).collect();
    let line = format!("2|{}|{}|{}|{}|{}|{}\r\n", streams.join(","), l.mix.map(|m| m.to_string()).unwrap_or("-".into()), names.join(";"), k.1, k.2, k.0.display());
    use std::io::Write;
    if let Ok(mut fh) = std::fs::OpenOptions::new().create(true).append(true).open(&f) {
        let _ = fh.write_all(line.as_bytes());
    }
}

/// The sources of `path` if they are known already (remembered, or learnt ahead): no waiting.
pub fn sources_known(path: &Path) -> Option<Vec<(u32, String)>> {
    load();
    SOURCES.lock().unwrap().as_ref().and_then(|m| m.get(&key(path)).cloned())
}

static AHEAD: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());
static AHEAD_WAKE: std::sync::Condvar = std::sync::Condvar::new();
static AHEAD_STARTED: std::sync::Once = std::sync::Once::new();

/// Learns the sources of these videos on one background thread (lowest priority), the ones not known yet. The list
/// replaces what was still waiting (the user moved on).
pub fn learn_ahead(paths: Vec<PathBuf>) {
    let want: Vec<PathBuf> = paths.into_iter().filter(|p| sources_known(p).is_none()).collect();
    if want.is_empty() {
        return;
    }
    AHEAD_STARTED.call_once(|| {
        let _ = std::thread::Builder::new().name("tracks ahead".into()).spawn(|| {
            unsafe {
                let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
                let _ = windows::Win32::System::Threading::SetThreadPriority(windows::Win32::System::Threading::GetCurrentThread(), windows::Win32::System::Threading::THREAD_MODE_BACKGROUND_BEGIN);
            }
            crate::mf::startup();
            loop {
                let p = {
                    let mut q = AHEAD.lock().unwrap();
                    while q.is_empty() {
                        q = AHEAD_WAKE.wait(q).unwrap();
                    }
                    q.remove(0)
                };
                if sources_known(&p).is_none() {
                    let streams = crate::mf::sound_stream_indexes(&p);
                    let _ = sources(&p, &streams);
                }
            }
        });
    });
    *AHEAD.lock().unwrap() = want;
    AHEAD_WAKE.notify_one();
}

fn key(p: &Path) -> (PathBuf, u64, u64) {
    let m = std::fs::metadata(p).ok();
    let size = m.as_ref().map(|m| m.len()).unwrap_or(0);
    let t = m.and_then(|m| m.modified().ok()).and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_millis() as u64).unwrap_or(0);
    (p.to_path_buf(), size, t)
}

/// The Sound volumes per source (settings line soundVol=, percent; missing = 100), set by the window.
static GAINS: Mutex<Vec<u32>> = Mutex::new(Vec::new());
pub fn set_gains(v: &[u32]) {
    *GAINS.lock().unwrap() = v.to_vec();
}
fn gain(k: usize) -> f32 {
    GAINS.lock().unwrap().get(k).copied().unwrap_or(100) as f32 / 100.0
}

/// (stream index, gain) for every heard track of `streams` (the file's sound streams in Media Foundation's order).
/// 1.x (SoundPlay.HeardGains, GAPS C7): hearing everything = every SOURCE at its Sound volume, a ready mix (Medal's
/// track 1) silent; two tracks with the same sound: just one. Until 1 Dec 2026 2.0 played the ready mix (mic at 25 %).
pub fn heard(path: &Path, streams: &[u32]) -> Vec<(u32, f32)> {
    if streams.len() <= 1 {
        return streams.iter().map(|&s| (s, 1.0)).collect();
    }
    let l = layout(path, streams);
    let sources: Vec<u32> = match l.mix {
        Some(m) => streams.iter().enumerate().filter(|(i, _)| *i != m).map(|(_, &s)| s).collect(),
        None => streams.to_vec(),
    };
    let sources: Vec<u32> = sources.into_iter().filter(|s| !l.refused.contains(s)).collect();
    if sources.len() < 2 && l.mix.is_none() && !l.refused.is_empty() {
        return vec![(sources.first().copied().unwrap_or(streams[0]), 1.0)];
    }
    if sources.len() < 2 {
        // a mix and one source (the same sound): the mix
        return vec![(streams[l.mix.unwrap_or(0)], 1.0)];
    }
    let mut out: Vec<(u32, f32)> = sources.iter().enumerate().map(|(k, &s)| (s, gain(k))).filter(|(_, g)| *g > 0.0).collect();
    if out.is_empty() {
        // every source at 0: silence, not an error
        out.push((sources[0], 0.0));
    }
    out
}

/// The layout (from memory, or found now: ~0.1-0.3 s the first time).
pub fn layout(path: &Path, streams: &[u32]) -> Layout {
    load();
    let k = key(path);
    if let Some(l) = CACHE.lock().unwrap().as_ref().and_then(|m| m.get(&k).cloned()) {
        return l;
    }
    // one at a time: the sound, the loudness and the track names may ask at once (the first finds it, the rest read it)
    static BUSY: Mutex<()> = Mutex::new(());
    let _one = BUSY.lock().unwrap();
    if let Some(l) = CACHE.lock().unwrap().as_ref().and_then(|m| m.get(&k).cloned()) {
        return l;
    }
    let t0 = std::time::Instant::now();
    let mut l = Layout { streams: streams.to_vec(), ..Default::default() };
    match listen(path, streams, 8.0) {
        Some((heard, refused)) => {
            l.refused = refused;
            for c in 0..heard.len() {
                let left = mix_fit(&heard, c);
                l.how += &format!("track {} as the mix leaves {}; ", c + 1, if left < 0.0 { "?".into() } else { format!("{:.1}%", left * 100.0) });
                if left >= 0.0 && left < 0.06 && l.mix.is_none() {
                    l.mix = Some(c);
                }
            }
        }
        None => l.how = "couldn't listen".into(),
    }
    crate::util::log(&format!("tracks: {} ({} sound tracks): mix {:?} ({}) in {:.0} ms", crate::files::name(path), streams.len(), l.mix, l.how, t0.elapsed().as_secs_f64() * 1000.0));
    CACHE.lock().unwrap().get_or_insert_with(HashMap::new).insert(k, l.clone());
    l
}

/// The first `secs` of each stream at 8 kHz mono (16 kHz asked of Windows, halved).
/// and the streams Windows can't decode (they stay silent here, so the numbers keep in step). None = nothing to hear.
fn listen(path: &Path, streams: &[u32], secs: f64) -> Option<(Vec<Vec<f32>>, Vec<u32>)> {
    const ASKED: u32 = 16000;
    let want = (8000.0 * secs) as usize;
    unsafe {
        let mut attrs = None;
        MFCreateAttributes(&mut attrs, 1).ok()?;
        let r = MFCreateSourceReaderFromURL(&HSTRING::from(path.as_os_str()), attrs.as_ref()).ok()?;
        r.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false).ok()?;
        let mut refused = Vec::new();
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
            if r.SetCurrentMediaType(i, None, &mt).is_err() {
                let _ = r.SetStreamSelection(i, false);
                refused.push(i);
            }
        }
        // each track at its own edit-corrected time (Medal edits shift tracks against each other)
        if refused.len() == streams.len() {
            return None;
        }
        let shifts: Vec<f64> = streams.iter().map(|&i| crate::mf::track_of(path, &r, i).map(|t| t.shift()).unwrap_or_else(|| crate::mf::base_shift(path))).collect();
        let mut heard = vec![vec![0f32; want]; streams.len()];
        let mut full: Vec<bool> = streams.iter().map(|s| refused.contains(s)).collect();
        let mut next = vec![i64::MIN; streams.len()];
        let mut guard = 0;
        while full.iter().any(|f| !f) && guard < 20000 {
            guard += 1;
            let mut idx = 0u32;
            let mut flags = 0u32;
            let mut time = 0i64;
            let mut s = None;
            r.ReadSample(MF_SOURCE_READER_ANY_STREAM.0 as u32, 0, Some(&mut idx), Some(&mut flags), Some(&mut time), Some(&mut s)).ok()?;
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
        Some((heard, refused))
    }
}

/// How much of track `mix` is left (0..1 of its energy) after taking away the best blend of the others, each moved
/// up to 25 ms to line up. -1 when the track is silent here.
fn mix_fit(heard: &[Vec<f32>], mix: usize) -> f64 {
    const REACH: i64 = 200;
    const EDGE: usize = 512;
    let n = heard[mix].len();
    if n < 4 * EDGE {
        return -1.0;
    }
    let target = &heard[mix];
    let energy: f64 = target[EDGE..n - EDGE].iter().map(|x| (*x as f64).powi(2)).sum();
    if energy / ((n - 2 * EDGE) as f64) < 400.0 {
        return -1.0;
    }
    let mut others = Vec::new();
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
        lags.push(best);
    }
    if others.is_empty() {
        return 1.0;
    }
    let all_common = vec![common; others.len()];
    // a mix is the others ADDED (game = mix - 0.25 x mic fits as well as the mix does, but with a minus)
    let ok = |(l, c): (f64, f64)| if c > -0.05 { l } else { 1.0 };
    ok(left_after(target, &others, &lags, energy, EDGE)).min(ok(left_after(target, &others, &all_common, energy, EDGE)))
}

fn left_after(target: &[f32], others: &[&Vec<f32>], lags: &[i64], energy: f64, edge: usize) -> (f64, f64) {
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
    (((energy - explained) / energy).clamp(0.0, 1.0), c.iter().cloned().fold(f64::MAX, f64::min))
}

/// The file's own order of Media Foundation's sound streams: for each stream (same order as `streams`), its place
/// among the file's sound tracks. Matched by the sizes of the first packets (the file's stsz against what the stream
/// hands out undecoded), as 1.22's FileOrder did. None when it can't be told (not an MP4, a file made in pieces).
pub fn file_order(path: &Path, streams: &[u32]) -> Option<Vec<usize>> {
    let tracks: Vec<crate::mp4::Track> = crate::mp4::tracks(path).into_iter().filter(|t| t.is_sound()).collect();
    if tracks.len() != streams.len() || tracks.iter().any(|t| t.sizes.len() < 8) {
        return None;
    }
    let mut sizes: Vec<Vec<u32>> = Vec::new();
    unsafe {
        let mut attrs = None;
        MFCreateAttributes(&mut attrs, 1).ok()?;
        let r = MFCreateSourceReaderFromURL(&HSTRING::from(path.as_os_str()), attrs.as_ref()).ok()?;
        for &i in streams {
            r.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false).ok()?;
            r.SetStreamSelection(i, true).ok()?;
            let pv = windows::Win32::System::Com::StructuredStorage::PROPVARIANT::from(0i64);
            let _ = r.SetCurrentPosition(&GUID::zeroed(), &pv);
            let mut v = Vec::new();
            for _ in 0..24 {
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
    // each stream gets the track whose sizes match most (in order from the start)
    let mut taken = vec![false; tracks.len()];
    let mut out = vec![usize::MAX; streams.len()];
    for (k, sv) in sizes.iter().enumerate() {
        let mut best = (0usize, usize::MAX);
        for (j, t) in tracks.iter().enumerate() {
            if taken[j] {
                continue;
            }
            let m = sv.iter().zip(t.sizes.iter()).filter(|(a, b)| a == b).count();
            if m > best.0 {
                best = (m, j);
            }
        }
        if best.1 == usize::MAX || best.0 < sv.len().min(8) / 2 {
            return None;
        }
        taken[best.1] = true;
        out[k] = tracks[best.1].nth;
    }
    Some(out)
}

/// Names for the sources a listener can choose (file order): Medal's "Game" and "Mic" when the first track is the mix
/// of two, else "Track n". Returns (stream index, name) for every source (the mix left out).
pub fn sources(path: &Path, streams: &[u32]) -> Vec<(u32, String)> {
    let k = key(path);
    if let Some(s) = sources_known(path) {
        return s;
    }
    if streams.len() < 2 {
        // (one track or none: nothing to choose; remembered so it is never asked again)
        SOURCES.lock().unwrap().get_or_insert_with(HashMap::new).insert(k.clone(), Vec::new());
        remember(&k, &Layout { streams: streams.to_vec(), ..Default::default() }, &[]);
        return Vec::new();
    }
    let out = sources_found(path, streams);
    SOURCES.lock().unwrap().get_or_insert_with(HashMap::new).insert(k.clone(), out.clone());
    let l = layout(path, streams);
    remember(&k, &l, &out);
    out
}

fn sources_found(path: &Path, streams: &[u32]) -> Vec<(u32, String)> {
    let l = layout(path, streams);
    let order = file_order(path, streams);
    let mut src: Vec<(usize, u32)> = streams.iter().enumerate().filter(|(k, s)| Some(*k) != l.mix && !l.refused.contains(s)).map(|(k, &s)| (order.as_ref().map(|o| o[k]).unwrap_or(k), s)).collect();
    src.sort();
    let mix_first = match (l.mix, &order) {
        (Some(m), Some(o)) => o[m] == 0,
        _ => false,
    };
    src.iter()
        .enumerate()
        .map(|(i, (pos, s))| {
            let name = if mix_first && src.len() == 2 { [fvlang::t("track.game"), fvlang::t("track.mic")][i].to_string() } else { fvlang::tf("track.n", &[("n", &(pos + 1).to_string())]) };
            (*s, name)
        })
        .collect()
}
